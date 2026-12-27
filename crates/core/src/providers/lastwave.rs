//! Lastwave Lyrics API (https://github.com/Clash-Projects/LastWaveLyricsAPI, hosted at https://clashgram.org).
//! Open, key-less, read-only. Uses `GET /v1/lyrics` (word/line/plain timing, documented in the API docs) and falls back to
//! the LRCLIB-compatible `GET /api/get`. Lyrics belong to their respective owners; credit: Lastwave Lyrics (clashgram.org).

use super::lrclib::{parse_track, Lrclib};
use crate::model::{Credit, CreditPart, LyricLine, Lyrics, SyncKind, TrackMeta, TrackQuery, WordTiming};
use crate::provider::{LyricsProvider, ProviderError, ProviderInfo};
use async_trait::async_trait;
use serde_json::Value;

pub const ID: &str = "lastwave";
const BASE: &str = "https://clashgram.org/api";
const V1: &str = "https://clashgram.org/v1";

pub struct Lastwave {
    /// Base `https://clashgram.org/v1` (native endpoint, word timing).
    v1: Lrclib,
    /// Base `https://clashgram.org/api` (LRCLIB-compatible fallback).
    compat: Lrclib,
}

impl Lastwave {
    pub fn new(app_version: &str, homepage: &str) -> Result<Self, ProviderError> {
        Ok(Self { v1: Lrclib::with_base(app_version, homepage, V1)?, compat: Lrclib::with_base(app_version, homepage, BASE)? })
    }
}

fn ms(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0 && *n < 86_400_000.0).map(|n| n as u64)
}

/// Convert a `/v1/lyrics` response (`syncType` word|line|plain, `lines[]` with optional `words[]`) into normalized lyrics.
pub fn parse_v1(v: &Value) -> Option<Lyrics> {
    let title = v.get("title").and_then(Value::as_str)?.trim().to_string();
    let artist = v.get("artist").and_then(Value::as_str)?.trim().to_string();
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    let album = v.get("album").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
    let duration = ms(v, "durationMs").map(|d| d as f64 / 1000.0);
    let kind = v.get("syncType").and_then(Value::as_str).unwrap_or("");
    let raw = v.get("lines").and_then(Value::as_array)?;
    let mut lines: Vec<LyricLine> = Vec::new();
    let mut any_word = false;
    let mut any_time = false;
    for l in raw.iter().take(5000) {
        let text = l.get("text").and_then(Value::as_str).unwrap_or("").trim_end().to_string();
        let start = ms(l, "start");
        let end = ms(l, "end");
        let mut words: Vec<WordTiming> = Vec::new();
        if let Some(ws) = l.get("words").and_then(Value::as_array) {
            for w in ws.iter().take(500) {
                if let (Some(t), Some(s)) = (w.get("text").and_then(Value::as_str), ms(w, "start")) {
                    let e = ms(w, "end").unwrap_or(s).max(s);
                    words.push(WordTiming { start_ms: s, end_ms: e, text: t.to_string() });
                }
            }
        }
        // Some responses carry no whitespace inside the word texts; rebuild the gaps so words don't run together.
        if words.len() > 1 && !words.iter().any(|w| w.text.starts_with(char::is_whitespace) || w.text.ends_with(char::is_whitespace)) {
            let n = words.len();
            for w in words.iter_mut().take(n - 1) {
                w.text.push(' ');
            }
        }
        if words.iter().any(|w| w.end_ms > w.start_ms) {
            any_word = true;
        } else {
            words.clear();
        }
        if start.is_some() {
            any_time = true;
        }
        lines.push(LyricLine::new(start, end, text, words));
    }
    if lines.is_empty() {
        return None;
    }
    let sync = if kind == "plain" || !any_time {
        SyncKind::Plain
    } else if any_word {
        SyncKind::Word
    } else {
        SyncKind::Line
    };
    if sync == SyncKind::Plain {
        for l in &mut lines {
            l.start_ms = None;
            l.end_ms = None;
            l.words.clear();
        }
    }
    let id = v.get("id").and_then(Value::as_i64);
    Some(Lyrics {
        meta: TrackMeta { title, artist, album, duration_secs: duration },
        provider: ID.to_string(),
        source_url: id.map(|i| format!("{V1}/lyrics#{i}")),
        language: None,
        sync,
        instrumental: false,
        lines,
        credit: None,
    })
}

fn relabel(mut l: Lyrics) -> Lyrics {
    l.provider = ID.to_string();
    l.source_url = l.source_url.map(|u| u.replace("https://lrclib.net/api", BASE));
    l.credit = Some(Credit {
        provider: "Lastwave Lyrics".into(),
        parts: vec![CreditPart { label: "Source".into(), name: "clashgram.org".into(), url: Some("https://clashgram.org".into()) }],
    });
    l
}

#[async_trait]
impl LyricsProvider for Lastwave {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: ID.into(),
            name: "Lastwave Lyrics".into(),
            website: "https://github.com/Clash-Projects/LastWaveLyricsAPI".into(),
            best_sync: SyncKind::Word,
            requires_key: false,
            supported: true,
            note: "Open API (clashgram.org), no key. Word-by-word, line-synced and plain lyrics (native /v1/lyrics, with an LRCLIB-compatible fallback). Rate limited; sends a descriptive User-Agent.".into(),
            fallback: false,
        }
    }

    async fn search(&self, q: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError> {
        let mut out: Vec<Lyrics> = Vec::new();
        let mut p = vec![("title", q.title.clone()), ("artist", q.artist.clone())];
        if let Some(a) = &q.album {
            p.push(("album", a.clone()));
        }
        if let Some(d) = q.duration_secs {
            p.push(("duration", format!("{}", d.round() as i64)));
        }
        // Native endpoint first (has word timing); an ISRC, when known, is the most exact key.
        if let Some(i) = q.isrc.as_ref().filter(|i| !i.trim().is_empty()) {
            if let Ok(Some(v)) = self.v1.get_json("/lyrics", &[("isrc", i.trim().to_string())]).await {
                out.extend(parse_v1(&v).map(relabel));
            }
        }
        if out.is_empty() {
            match self.v1.get_json("/lyrics", &p).await {
                Ok(Some(v)) => out.extend(parse_v1(&v).map(relabel)),
                Ok(None) => {}
                Err(ProviderError::Auth) => return Err(ProviderError::Auth),
                Err(ProviderError::RateLimited { retry_after_secs }) => return Err(ProviderError::RateLimited { retry_after_secs }),
                Err(_) => {} // fall back to the LRCLIB-compatible endpoint below
            }
        }
        if out.is_empty() {
            let mut c = vec![("track_name", q.title.clone()), ("artist_name", q.artist.clone())];
            if let Some(a) = &q.album {
                c.push(("album_name", a.clone()));
            }
            if let Some(d) = q.duration_secs {
                c.push(("duration", format!("{}", d.round() as i64)));
            }
            if let Some(v) = self.compat.get_json("/get", &c).await? {
                out.extend(parse_track(&v).map(relabel));
            }
        }
        Ok(out)
    }

    async fn test(&self) -> Result<(), ProviderError> {
        // A 404 (unknown track) still proves the service is reachable and answering.
        match self.compat.get_json("/get", &[("track_name", "test".to_string()), ("artist_name", "test".to_string())]).await? {
            Some(Value::Object(_)) | None => Ok(()),
            Some(_) => Err(ProviderError::InvalidResponse("expected a JSON object".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_word_synced_response() {
        let v = json!({"id": 2, "title": "Wildest Dreams", "artist": "Taylor Swift", "album": "1989", "durationMs": 220420,
            "syncType": "word", "source": "lastwave", "lines": [
              {"start": 8410, "end": 12200, "text": "He said, \"Let's\"", "words": [
                {"text": "He ", "start": 8410, "end": 8690}, {"text": "said, ", "start": 8690, "end": 9120}]},
              {"start": 12300, "end": 14000, "text": "Next line"}]});
        let l = parse_v1(&v).unwrap();
        assert_eq!(l.sync, SyncKind::Word);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].words.len(), 2);
        assert_eq!(l.lines[0].words[0].text, "He ");
        assert!(l.lines[1].words.is_empty());
        assert_eq!(l.meta.duration_secs, Some(220.42));
    }

    #[test]
    fn words_without_spaces_get_gaps() {
        let v = json!({"title": "S", "artist": "A", "syncType": "word", "lines": [{"start": 0, "end": 900, "text": "Oh I just", "words": [
            {"text": "Oh", "start": 0, "end": 300}, {"text": "I", "start": 300, "end": 500}, {"text": "just", "start": 500, "end": 900}]}]});
        let l = parse_v1(&v).unwrap();
        let joined: String = l.lines[0].words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(joined, "Oh I just");
    }

    #[test]
    fn line_plain_and_garbage() {
        let line = json!({"title": "S", "artist": "A", "syncType": "line", "lines": [{"start": 1000, "end": 2000, "text": "a"}]});
        assert_eq!(parse_v1(&line).unwrap().sync, SyncKind::Line);
        let plain = json!({"title": "S", "artist": "A", "syncType": "plain", "lines": [{"text": "a"}, {"text": "b"}]});
        let p = parse_v1(&plain).unwrap();
        assert_eq!(p.sync, SyncKind::Plain);
        assert!(p.lines[0].start_ms.is_none());
        assert!(parse_v1(&json!({"foo": 1})).is_none());
        assert!(parse_v1(&json!({"title": "S", "artist": "A", "lines": []})).is_none());
        let bad = json!({"title": "S", "artist": "A", "syncType": "line", "lines": [{"start": -5, "text": "a"}]});
        assert_eq!(parse_v1(&bad).unwrap().sync, SyncKind::Plain);
    }
}
