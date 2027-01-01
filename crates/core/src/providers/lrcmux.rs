//! LRCMux (https://lrcmux.dev): open, key-less lyrics aggregator. Uses `GET /get?format=json` (documented query parameters:
//! artist, title, album, isrc, duration, level=word|line|none). Response: `lines[{start,end,text,words[{start,end,text}]}]`,
//! `meta{instrumental, level, source{id,name,url}}`, `track{...}`.
//! The time unit is not stated on the docs page: it is detected from the documented `track.duration` (seconds).

use super::lrclib::Lrclib;
use crate::model::{Credit, CreditPart, LyricLine, Lyrics, SyncKind, TrackMeta, TrackQuery, WordTiming};
use crate::provider::{LyricsProvider, ProviderError, ProviderInfo};
use async_trait::async_trait;
use serde_json::Value;

pub const ID: &str = "lrcmux";
const BASE: &str = "https://api.lrcmux.dev";

pub struct Lrcmux {
    http: Lrclib,
}

impl Lrcmux {
    pub fn new(app_version: &str, homepage: &str) -> Result<Self, ProviderError> {
        Ok(Self { http: Lrclib::with_base(app_version, homepage, BASE)? })
    }
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0)
}

/// Multiplier that converts the response's times to milliseconds. Times beyond ~3x the track length (seconds) can only be ms.
fn unit_factor(v: &Value, raw: &[Value]) -> f64 {
    let max = raw.iter().filter_map(|l| num(l, "end").or_else(|| num(l, "start"))).fold(0.0_f64, f64::max);
    let dur = v.get("track").and_then(|t| num(t, "duration")).filter(|d| *d > 0.0);
    let ms = match dur {
        Some(d) => max > d * 3.0,
        None => max > 3_600.0,
    };
    if ms { 1.0 } else { 1000.0 }
}

pub fn parse(v: &Value) -> Option<Lyrics> {
    let track = v.get("track")?;
    let title = track.get("title").and_then(Value::as_str)?.trim().to_string();
    let artist = track.get("artist").and_then(Value::as_str)?.trim().to_string();
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    let album = track.get("album").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
    let duration = num(track, "duration");
    let meta = v.get("meta");
    let instrumental = meta.and_then(|m| m.get("instrumental")).and_then(Value::as_bool).unwrap_or(false);
    let level = meta.and_then(|m| m.get("level")).and_then(Value::as_str).unwrap_or("");
    let raw: &[Value] = v.get("lines").and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]);
    let f = unit_factor(v, raw);
    let to_ms = |x: Option<f64>| x.map(|n| (n * f).round() as u64).filter(|n| *n < 86_400_000);

    let mut lines: Vec<LyricLine> = Vec::new();
    let (mut any_word, mut any_time) = (false, false);
    for l in raw.iter().take(5000) {
        let text = l.get("text").and_then(Value::as_str).unwrap_or("").trim_end().to_string();
        let start = to_ms(num(l, "start"));
        let end = to_ms(num(l, "end"));
        let mut words: Vec<WordTiming> = Vec::new();
        if let Some(ws) = l.get("words").and_then(Value::as_array) {
            for w in ws.iter().take(500) {
                if let (Some(t), Some(s)) = (w.get("text").and_then(Value::as_str), to_ms(num(w, "start"))) {
                    let e = to_ms(num(w, "end")).unwrap_or(s).max(s);
                    words.push(WordTiming { start_ms: s, end_ms: e, text: t.to_string() });
                }
            }
        }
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
    if lines.is_empty() && !instrumental {
        return None;
    }
    let sync = if level == "none" || !any_time {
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
    let src = meta.and_then(|m| m.get("source"));
    let src_name = src.and_then(|s| s.get("name")).and_then(Value::as_str).filter(|s| !s.is_empty());
    let src_url = src.and_then(|s| s.get("url")).and_then(Value::as_str).filter(|u| u.starts_with("https://") || u.starts_with("http://"));
    let mut parts = vec![CreditPart { label: "Via".into(), name: "LRCMux".into(), url: Some("https://lrcmux.dev".into()) }];
    if let Some(n) = src_name {
        parts.push(CreditPart { label: "Source".into(), name: n.to_string(), url: src_url.map(str::to_string) });
    }
    Some(Lyrics {
        meta: TrackMeta { title, artist, album, duration_secs: duration },
        provider: ID.to_string(),
        source_url: src_url.map(str::to_string),
        language: None,
        sync,
        instrumental,
        lines,
        credit: Some(Credit { provider: "LRCMux".into(), parts }),
    })
}

#[async_trait]
impl LyricsProvider for Lrcmux {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: ID.into(),
            name: "LRCMux".into(),
            website: "https://lrcmux.dev".into(),
            best_sync: SyncKind::Word,
            requires_key: false,
            supported: true,
            note: "Open aggregator API (api.lrcmux.dev), no key. Returns the best result across its own upstream sources, word-by-word when available; the actual source is shown in the credit.".into(),
            fallback: false,
        }
    }

    async fn search(&self, q: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError> {
        let mut p = vec![("format", "json".to_string()), ("level", "word".to_string())];
        if let Some(i) = q.isrc.as_ref().filter(|i| !i.trim().is_empty()) {
            p.push(("isrc", i.trim().to_string()));
        }
        p.push(("title", q.title.clone()));
        p.push(("artist", q.artist.clone()));
        if let Some(a) = &q.album {
            p.push(("album", a.clone()));
        }
        if let Some(d) = q.duration_secs {
            p.push(("duration", format!("{}", d.round() as i64)));
        }
        Ok(self.http.get_json("/get", &p).await?.as_ref().and_then(parse).into_iter().collect())
    }

    async fn test(&self) -> Result<(), ProviderError> {
        // A 404 (unknown track) still proves the service is reachable and answering.
        match self.http.get_json("/get", &[("format", "json".to_string()), ("title", "test".to_string()), ("artist", "test".to_string())]).await? {
            Some(Value::Object(_)) | None => Ok(()),
            Some(_) => Err(ProviderError::InvalidResponse("expected a JSON object".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(scale: u64) -> Value {
        json!({"lines": [
            {"start": 8 * scale, "end": 12 * scale, "text": "Oh I just", "words": [
              {"start": 8 * scale, "end": 9 * scale, "text": "Oh"}, {"start": 9 * scale, "end": 10 * scale, "text": "I"}, {"start": 10 * scale, "end": 12 * scale, "text": "just"}]},
            {"start": 13 * scale, "end": 15 * scale, "text": "Next"}],
          "meta": {"instrumental": false, "level": "word", "source": {"id": "x", "name": "Src", "url": "https://example.org"}},
          "track": {"title": "S", "artist": "A", "album": "B", "duration": 200, "isrc": "X"}})
    }

    #[test]
    fn parses_ms_and_seconds() {
        for (scale, first) in [(1000u64, 8000u64), (1, 8000)] {
            let l = parse(&sample(scale)).unwrap();
            assert_eq!(l.sync, SyncKind::Word);
            assert_eq!(l.lines[0].start_ms, Some(first));
            assert_eq!(l.lines[0].words.len(), 3);
            let joined: String = l.lines[0].words.iter().map(|w| w.text.as_str()).collect();
            assert_eq!(joined, "Oh I just");
            assert_eq!(l.meta.duration_secs, Some(200.0));
            assert_eq!(l.credit.as_ref().unwrap().parts.len(), 2);
        }
    }

    #[test]
    fn plain_instrumental_and_garbage() {
        let plain = json!({"lines": [{"text": "a"}], "meta": {"level": "none"}, "track": {"title": "S", "artist": "A"}});
        assert_eq!(parse(&plain).unwrap().sync, SyncKind::Plain);
        let ins = json!({"lines": [], "meta": {"instrumental": true}, "track": {"title": "S", "artist": "A"}});
        assert!(parse(&ins).unwrap().instrumental);
        assert!(parse(&json!({"foo": 1})).is_none());
        assert!(parse(&json!({"lines": [], "track": {"title": "S", "artist": "A"}})).is_none());
    }
}
