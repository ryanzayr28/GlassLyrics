//! Lastwave Lyrics API (https://github.com/Clash-Projects/LastWaveLyricsAPI, hosted at https://clashgram.org).
//! Open, key-less, read-only. We use its documented LRCLIB-compatible `GET /api/get` endpoint (line-synced LRC / plain).
//! Its own `/v1/lyrics` and TTML word-level output are not used yet because their exact response format is not
//! documented on the project page. Lyrics belong to their respective owners; credit: Lastwave Lyrics (clashgram.org).

use super::lrclib::{parse_track, Lrclib};
use crate::model::{Credit, CreditPart, Lyrics, SyncKind, TrackQuery};
use crate::provider::{LyricsProvider, ProviderError, ProviderInfo};
use async_trait::async_trait;
use serde_json::Value;

pub const ID: &str = "lastwave";
const BASE: &str = "https://clashgram.org/api";

pub struct Lastwave {
    inner: Lrclib,
}

impl Lastwave {
    pub fn new(app_version: &str, homepage: &str) -> Result<Self, ProviderError> {
        Ok(Self { inner: Lrclib::with_base(app_version, homepage, BASE)? })
    }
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
            best_sync: SyncKind::Line,
            requires_key: false,
            supported: true,
            note: "Open API (clashgram.org), no key. Uses its LRCLIB-compatible endpoint: line-synced and plain lyrics. Its word-by-word TTML output is not used yet. Rate limited; sends a descriptive User-Agent.".into(),
            fallback: false,
        }
    }

    async fn search(&self, q: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError> {
        let mut p = vec![("track_name", q.title.clone()), ("artist_name", q.artist.clone())];
        if let Some(a) = &q.album {
            p.push(("album_name", a.clone()));
        }
        if let Some(d) = q.duration_secs {
            p.push(("duration", format!("{}", d.round() as i64)));
        }
        Ok(self.inner.get_json("/get", &p).await?.as_ref().and_then(parse_track).map(relabel).into_iter().collect())
    }

    async fn test(&self) -> Result<(), ProviderError> {
        // A 404 (unknown track) still proves the service is reachable and answering.
        match self.inner.get_json("/get", &[("track_name", "test".to_string()), ("artist_name", "test".to_string())]).await? {
            Some(Value::Object(_)) | None => Ok(()),
            Some(_) => Err(ProviderError::InvalidResponse("expected a JSON object".into())),
        }
    }
}
