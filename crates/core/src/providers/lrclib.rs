//! LRCLIB (https://lrclib.net) — public, key-less API.
//! Endpoints used: GET /api/get, GET /api/search. Read-only; we never publish.

use crate::lrc::{parse_lrc, plain_lines};
use crate::model::{Lyrics, SyncKind, TrackMeta, TrackQuery};
use crate::provider::{LyricsProvider, ProviderError, ProviderInfo};
use async_trait::async_trait;
use serde_json::Value;
use std::time::Duration;

pub const ID: &str = "lrclib";
const BASE: &str = "https://lrclib.net/api";

pub struct Lrclib {
    client: reqwest::Client,
    base: String,
}

impl Lrclib {
    /// `app_version`/`homepage` build the recommended `App/ver (url)` User-Agent.
    pub fn new(app_version: &str, homepage: &str) -> Result<Self, ProviderError> {
        Self::with_base(app_version, homepage, BASE)
    }

    pub fn with_base(app_version: &str, homepage: &str, base: &str) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .user_agent(format!("GlassLyrics/{app_version} ({homepage})"))
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .pool_idle_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        Ok(Self { client, base: base.trim_end_matches('/').to_string() })
    }

    pub(crate) async fn get_json(&self, path: &str, params: &[(&str, String)]) -> Result<Option<Value>, ProviderError> {
        let resp = self
            .client
            .get(format!("{}{}", self.base, path))
            .query(params)
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        match status {
            200 => {
                let v = resp.json::<Value>().await.map_err(|e| ProviderError::InvalidResponse(e.to_string()))?;
                Ok(Some(v))
            }
            404 => Ok(None),
            401 | 403 => Err(ProviderError::Auth),
            429 => {
                let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
                Err(ProviderError::RateLimited { retry_after_secs: retry })
            }
            s => Err(ProviderError::Unavailable(s)),
        }
    }
}

/// Convert one LRCLIB track object into normalized lyrics.
/// Validates all fields; returns `None` for objects with no usable title/artist.
pub fn parse_track(v: &Value) -> Option<Lyrics> {
    let title = v.get("trackName").or_else(|| v.get("name")).and_then(Value::as_str)?.trim().to_string();
    let artist = v.get("artistName").and_then(Value::as_str)?.trim().to_string();
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    let album = v.get("albumName").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
    let duration = v.get("duration").and_then(Value::as_f64).filter(|d| d.is_finite() && *d >= 0.0 && *d < 86_400.0);
    let instrumental = v.get("instrumental").and_then(Value::as_bool).unwrap_or(false);
    let id = v.get("id").and_then(Value::as_i64);

    let synced = v.get("syncedLyrics").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    let plain = v.get("plainLyrics").and_then(Value::as_str).filter(|s| !s.trim().is_empty());

    let (sync, lines) = if let Some(s) = synced.and_then(|s| parse_lrc(s).ok()) {
        (s.sync, s.lines)
    } else if let Some(p) = plain {
        (SyncKind::Plain, plain_lines(p))
    } else {
        (SyncKind::None, vec![])
    };
    if lines.is_empty() && !instrumental {
        return None;
    }

    Some(Lyrics {
        meta: TrackMeta { title, artist, album, duration_secs: duration },
        provider: ID.to_string(),
        source_url: id.map(|i| format!("https://lrclib.net/api/get/{i}")),
        language: None,
        sync: if instrumental { SyncKind::None } else { sync },
        instrumental,
        lines,
        credit: None,
    })
}

#[async_trait]
impl LyricsProvider for Lrclib {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: ID.into(),
            name: "LRCLIB".into(),
            website: "https://lrclib.net".into(),
            best_sync: SyncKind::Line,
            requires_key: false,
            supported: true,
            note: "Official public API, no key. Line-synced and plain lyrics. Word-level data exists in newer API versions but is not used yet.".into(),
            fallback: false,
        }
    }

    async fn search(&self, q: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError> {
        let mut out: Vec<Lyrics> = Vec::new();

        // Exact lookup first (cheap, server prefers synced lyrics).
        let mut p = vec![("track_name", q.title.clone()), ("artist_name", q.artist.clone())];
        if let Some(a) = &q.album {
            p.push(("album_name", a.clone()));
        }
        if let Some(d) = q.duration_secs {
            p.push(("duration", format!("{}", d.round() as i64)));
        }
        if let Some(v) = self.get_json("/get", &p).await? {
            if let Some(l) = parse_track(&v) {
                out.push(l);
            }
        }

        // Always also search so the engine can offer alternates when the match is uncertain.
        let sp = vec![("track_name", q.title.clone()), ("artist_name", q.artist.clone())];
        if let Some(Value::Array(items)) = self.get_json("/search", &sp).await? {
            for item in items.iter().take(20) {
                if let Some(l) = parse_track(item) {
                    let dup = out.iter().any(|o| o.source_url == l.source_url);
                    if !dup {
                        out.push(l);
                    }
                }
            }
        }
        Ok(out)
    }

    async fn test(&self) -> Result<(), ProviderError> {
        match self.get_json("/search", &[("q", "test".to_string())]).await? {
            Some(Value::Array(_)) => Ok(()),
            Some(_) => Err(ProviderError::InvalidResponse("expected a JSON array".into())),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_synced_track() {
        let v = json!({"id": 7, "trackName": "Song", "artistName": "Artist", "albumName": "Alb", "duration": 183.4,
            "instrumental": false, "plainLyrics": "a\nb", "syncedLyrics": "[00:01.00]a\n[00:02.00]b"});
        let l = parse_track(&v).unwrap();
        assert_eq!(l.sync, SyncKind::Line);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.meta.duration_secs, Some(183.4));
        assert_eq!(l.provider, "lrclib");
    }

    #[test]
    fn falls_back_to_plain_and_rejects_empty() {
        let plain = json!({"trackName": "S", "artistName": "A", "plainLyrics": "x\ny", "syncedLyrics": null});
        assert_eq!(parse_track(&plain).unwrap().sync, SyncKind::Plain);
        let empty = json!({"trackName": "S", "artistName": "A", "plainLyrics": null, "syncedLyrics": null});
        assert!(parse_track(&empty).is_none());
        let inst = json!({"trackName": "S", "artistName": "A", "instrumental": true});
        let l = parse_track(&inst).unwrap();
        assert!(l.instrumental && l.sync == SyncKind::None);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_track(&json!({"foo": 1})).is_none());
        assert!(parse_track(&json!({"trackName": "", "artistName": "A"})).is_none());
        let bad_dur = json!({"trackName": "S", "artistName": "A", "duration": -5, "plainLyrics": "x"});
        assert_eq!(parse_track(&bad_dur).unwrap().meta.duration_secs, None);
    }
}
