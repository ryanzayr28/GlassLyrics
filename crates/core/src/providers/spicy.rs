//! Spicy Lyrics — official developer API (https://developers.spicylyrics.org), used with the user's own key.
//!
//! Access is invite-only and each person running an open-source app needs their own secret key, so the key is
//! never bundled: the user pastes it in Providers and the shell keeps it in the Windows Credential Manager.
//! Endpoints: `GET /v1/tracks/search` (find the track) and `GET /v1/lyrics/{id}` (get the sync).
//! Terms honoured here: attribution travels with the lyrics (`Lyrics::credit`), cached copies expire within 30
//! days (see `cache::SPICY_TTL_SECS`), nothing is exported or bulk-fetched, and lookups are limited to 3 per song.

use crate::lrc::plain_lines;
use crate::model::{Credit, CreditPart, LyricLine, Lyrics, SyncKind, TrackMeta, TrackQuery, WordTiming};
use crate::provider::{LyricsProvider, ProviderError, ProviderInfo};
use async_trait::async_trait;
use serde_json::Value;
use std::sync::{Arc, RwLock};
use std::time::Duration;

pub const ID: &str = "spicy_lyrics";
const BASE: &str = "https://api.spicylyrics.org";
const MAX_LOOKUPS: usize = 3;
const MAX_LINES: usize = 5000;

/// Shared, replaceable API key (set from the OS credential store or the Providers page).
#[derive(Clone, Default)]
pub struct KeySlot(Arc<RwLock<Option<String>>>);

impl KeySlot {
    pub fn set(&self, key: Option<String>) {
        *self.0.write().unwrap() = key;
    }
    pub fn get(&self) -> Option<String> {
        self.0.read().unwrap().clone()
    }
}

/// Secret keys look like `sl_sk_…`. Reject anything else before it is stored or sent anywhere.
pub fn validate_key(raw: &str) -> Result<String, String> {
    let k = raw.trim();
    if !k.starts_with("sl_sk_") {
        return Err("A Spicy Lyrics secret key starts with sl_sk_. Publishable keys (sl_pk_) cannot be used here.".into());
    }
    if k.len() < 12 || k.len() > 200 || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("That does not look like a valid key.".into());
    }
    Ok(k.to_string())
}

pub struct SpicyLyrics {
    client: reqwest::Client,
    base: String,
    key: KeySlot,
}

impl SpicyLyrics {
    pub fn new(app_version: &str, homepage: &str, key: KeySlot) -> Result<Self, ProviderError> {
        Self::with_base(app_version, homepage, BASE, key)
    }

    pub fn with_base(app_version: &str, homepage: &str, base: &str, key: KeySlot) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .user_agent(format!("GlassLyrics/{app_version} ({homepage})"))
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        Ok(Self { client, base: base.trim_end_matches('/').to_string(), key })
    }

    async fn get_json(&self, path: &str, params: &[(&str, String)]) -> Result<Option<Value>, ProviderError> {
        let key = self.key.get().ok_or(ProviderError::Auth)?;
        let resp = self
            .client
            .get(format!("{}{}", self.base, path))
            .bearer_auth(key)
            .query(params)
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        match resp.status().as_u16() {
            200 => resp.json::<Value>().await.map(Some).map_err(|e| ProviderError::InvalidResponse(e.to_string())),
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

fn secs_to_ms(v: Option<&Value>) -> Option<u64> {
    let s = v?.as_f64()?;
    if s.is_finite() && (0.0..86_400.0).contains(&s) { Some((s * 1000.0).round() as u64) } else { None }
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || *c == ' ').collect::<String>().trim().chars().take(500).collect()
}

fn https_url(v: Option<&Value>) -> Option<String> {
    let u = v?.as_str()?;
    (u.starts_with("https://") && u.len() <= 300 && !u.chars().any(|c| c.is_whitespace() || c.is_control())).then(|| u.to_string())
}

/// Attribution required by the developer terms: always the provider; for community syncs also uploader and maker.
fn credit_of(body: &Value) -> Credit {
    let source = body.get("source").and_then(Value::as_str).unwrap_or("unknown");
    let provider = match source {
        "spicy_lyrics" => "Spicy Lyrics",
        "apple_music" => "Apple Music",
        "spotify" => "Spotify",
        _ => "Unknown source",
    };
    let mut parts = Vec::new();
    if source == "spicy_lyrics" {
        if let Some(attr) = body.get("UploadAttribution") {
            for (label, key) in [("Uploaded by", "Uploader"), ("Made by", "Maker")] {
                if let Some(p) = attr.get(key) {
                    if let Some(name) = p.get("username").and_then(Value::as_str).map(clean).filter(|n| !n.is_empty()) {
                        parts.push(CreditPart { label: label.into(), name, url: https_url(p.get("url")) });
                    }
                }
            }
        }
    }
    Credit { provider: provider.into(), parts }
}

/// Group syllables into words (`IsPartOfWord` means "continues into the next syllable").
fn syllable_line(lead: &Value) -> Option<LyricLine> {
    let syls = lead.get("Syllables")?.as_array()?;
    let mut words: Vec<WordTiming> = Vec::new();
    let mut open: Option<WordTiming> = None;
    for s in syls {
        let text = s.get("Text").and_then(Value::as_str).map(|t| t.replace(['\n', '\r'], " ")).unwrap_or_default();
        let (Some(start), Some(end)) = (secs_to_ms(s.get("StartTime")), secs_to_ms(s.get("EndTime"))) else { continue };
        let end = end.max(start);
        let part = s.get("IsPartOfWord").and_then(Value::as_bool).unwrap_or(false);
        match open.as_mut() {
            Some(w) => {
                w.text.push_str(&text);
                w.end_ms = end.max(w.end_ms);
            }
            None => open = Some(WordTiming { start_ms: start, end_ms: end, text }),
        }
        if !part {
            if let Some(mut w) = open.take() {
                w.text = w.text.trim().to_string();
                if !w.text.is_empty() {
                    words.push(w);
                }
            }
        }
    }
    if let Some(mut w) = open.take() {
        w.text = w.text.trim().to_string();
        if !w.text.is_empty() {
            words.push(w);
        }
    }
    let first = words.first()?.start_ms;
    let last = words.last()?.end_ms;
    let text = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    Some(LyricLine {
        start_ms: secs_to_ms(lead.get("StartTime")).or(Some(first)),
        end_ms: secs_to_ms(lead.get("EndTime")).or(Some(last)),
        text: clean(&text),
        words,
    })
}

/// Convert a `GET /v1/lyrics/{id}` response into normalized lyrics. Background vocals are not shown.
pub fn parse_lyrics(resp: &Value, meta: TrackMeta, source_url: Option<String>) -> Option<Lyrics> {
    let body = resp.get("Body")?;
    let ty = body.get("Type").and_then(Value::as_str)?;
    let (sync, mut lines): (SyncKind, Vec<LyricLine>) = match ty {
        "Syllable" => {
            let l = body.get("Content")?.as_array()?.iter().take(MAX_LINES).filter_map(|c| c.get("Lead").and_then(syllable_line)).collect();
            (SyncKind::Word, l)
        }
        "Line" => {
            let l = body
                .get("Content")?
                .as_array()?
                .iter()
                .take(MAX_LINES)
                .filter_map(|c| {
                    let text = clean(c.get("Text")?.as_str()?);
                    let start = secs_to_ms(c.get("StartTime"))?;
                    (!text.is_empty()).then(|| LyricLine { start_ms: Some(start), end_ms: secs_to_ms(c.get("EndTime")).map(|e| e.max(start)), text, words: vec![] })
                })
                .collect();
            (SyncKind::Line, l)
        }
        "Static" => {
            let raw: Vec<String> = body.get("Lines")?.as_array()?.iter().take(MAX_LINES).filter_map(|l| l.get("Text").and_then(Value::as_str).map(clean)).collect();
            (SyncKind::Plain, plain_lines(&raw.join("\n")))
        }
        _ => return None,
    };
    if sync != SyncKind::Plain {
        lines.sort_by_key(|l| l.start_ms); // the sync engine binary-searches by start time
    }
    if lines.is_empty() {
        return None;
    }
    Some(Lyrics { meta, provider: ID.into(), source_url, language: None, sync, instrumental: false, lines, credit: Some(credit_of(body)) })
}

#[async_trait]
impl LyricsProvider for SpicyLyrics {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: ID.into(),
            name: "Spicy Lyrics".into(),
            website: "https://developers.spicylyrics.org".into(),
            best_sync: SyncKind::Word,
            requires_key: true,
            supported: true,
            note: "Used only when LRCLIB finds nothing. Official developer API: access is by invitation (see developers.spicylyrics.org), and you need your own secret key (sl_sk_…). It is stored in the Windows Credential Manager, never in settings or logs. Word-level sync when available; the provider is credited with the lyrics, and cached copies expire after 25 days as its terms require.".into(),
            fallback: true,
        }
    }

    fn is_configured(&self) -> bool {
        self.key.get().is_some()
    }

    async fn search(&self, q: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError> {
        let mut p = vec![("title", q.title.chars().take(200).collect::<String>()), ("artist", q.artist.chars().take(200).collect::<String>()), ("limit", "5".to_string())];
        if let Some(a) = q.album.as_ref().filter(|a| !a.is_empty()) {
            p.push(("album", a.chars().take(200).collect()));
        }
        if let Some(d) = q.duration_secs.filter(|d| *d > 0.0 && *d <= 86_400.0) {
            p.push(("duration", format!("{}", d.round() as i64)));
        }
        let Some(found) = self.get_json("/v1/tracks/search", &p).await? else { return Ok(vec![]) };
        let results = found.pointer("/Body/results").and_then(Value::as_array).cloned().unwrap_or_default();
        // Exact matches first, then the rest in the order given; never more than MAX_LOOKUPS lyric requests.
        let mut ordered: Vec<&Value> = results.iter().filter(|r| r.get("tier").and_then(Value::as_str) == Some("exact")).collect();
        ordered.extend(results.iter().filter(|r| r.get("tier").and_then(Value::as_str) != Some("exact")));

        let mut out = Vec::new();
        for r in ordered.into_iter().take(MAX_LOOKUPS) {
            let id = r.pointer("/ids/spotify").and_then(Value::as_str).or_else(|| r.get("id").and_then(Value::as_str));
            let Some(id) = id.filter(|i| !i.is_empty() && i.len() <= 64 && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) else { continue };
            let title = r.get("title").and_then(Value::as_str).map(clean).unwrap_or_default();
            let artist = r.get("artists").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(clean).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            if title.is_empty() || artist.is_empty() {
                continue;
            }
            let meta = TrackMeta {
                title,
                artist,
                album: r.get("album").and_then(Value::as_str).map(clean).filter(|a| !a.is_empty()),
                duration_secs: r.get("duration").and_then(Value::as_f64).filter(|d| d.is_finite() && *d > 0.0 && *d < 86_400.0),
            };
            if let Some(resp) = self.get_json(&format!("/v1/lyrics/{id}"), &[]).await? {
                if let Some(l) = parse_lyrics(&resp, meta, Some(format!("{}/v1/lyrics/{id}", BASE))) {
                    out.push(l);
                }
            }
        }
        Ok(out)
    }

    async fn test(&self) -> Result<(), ProviderError> {
        // A real, cheap authenticated request: one search.
        match self.get_json("/v1/tracks/search", &[("q", "test".to_string()), ("limit", "1".to_string())]).await? {
            Some(v) if v.get("Body").is_some() => Ok(()),
            Some(_) => Err(ProviderError::InvalidResponse("unexpected response shape".into())),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn meta() -> TrackMeta {
        TrackMeta { title: "Song".into(), artist: "Artist".into(), album: None, duration_secs: Some(200.0) }
    }

    #[test]
    fn syllables_become_words_with_ms_timing_and_credit() {
        let v = json!({"Body": {"Type": "Syllable", "source": "spicy_lyrics",
            "UploadAttribution": {"Uploader": {"username": "up", "url": "https://x.test/u"}, "Maker": {"username": "mk", "url": "javascript:alert(1)"}},
            "Content": [
              {"Type": "Vocal", "Lead": {"StartTime": 1.0, "EndTime": 3.0, "Syllables": [
                {"Text": "Hel", "StartTime": 1.0, "EndTime": 1.4, "IsPartOfWord": true},
                {"Text": "lo", "StartTime": 1.4, "EndTime": 1.9, "IsPartOfWord": false},
                {"Text": "world", "StartTime": 2.0, "EndTime": 3.0, "IsPartOfWord": false}]}},
              {"Type": "Vocal", "Lead": {"StartTime": 0.2, "EndTime": 0.9, "Syllables": [{"Text": "Early", "StartTime": 0.2, "EndTime": 0.9, "IsPartOfWord": false}]}}
            ]}});
        let l = parse_lyrics(&v, meta(), None).unwrap();
        assert_eq!(l.sync, SyncKind::Word);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].text, "Early"); // sorted by start
        let hello = &l.lines[1];
        assert_eq!(hello.text, "Hello world");
        assert_eq!((hello.start_ms, hello.end_ms), (Some(1000), Some(3000)));
        assert_eq!(hello.words[0].text, "Hello");
        assert_eq!((hello.words[0].start_ms, hello.words[0].end_ms), (1000, 1900));
        let c = l.credit.unwrap();
        assert_eq!(c.provider, "Spicy Lyrics");
        assert_eq!(c.parts[0].name, "up");
        assert_eq!(c.parts[0].url.as_deref(), Some("https://x.test/u"));
        assert_eq!(c.parts[1].url, None, "non-https links are dropped");
    }

    #[test]
    fn line_and_static_types() {
        let line = json!({"Body": {"Type": "Line", "source": "apple_music", "Content": [{"Text": "a", "StartTime": 2.5, "EndTime": 4.0}, {"Text": "  ", "StartTime": 5.0, "EndTime": 6.0}]}});
        let l = parse_lyrics(&line, meta(), None).unwrap();
        assert_eq!((l.sync, l.lines.len(), l.lines[0].start_ms), (SyncKind::Line, 1, Some(2500)));
        let c = l.credit.unwrap();
        assert_eq!((c.provider.as_str(), c.parts.len()), ("Apple Music", 0));
        let st = json!({"Body": {"Type": "Static", "Lines": [{"Text": "x"}, {"Text": "y"}]}});
        let l = parse_lyrics(&st, meta(), None).unwrap();
        assert_eq!((l.sync, l.lines.len()), (SyncKind::Plain, 2));
        assert_eq!(l.credit.unwrap().provider, "Unknown source");
    }

    #[test]
    fn rejects_garbage_and_bad_times() {
        assert!(parse_lyrics(&json!({"Body": {"Type": "Nope"}}), meta(), None).is_none());
        assert!(parse_lyrics(&json!({"foo": 1}), meta(), None).is_none());
        let bad = json!({"Body": {"Type": "Line", "Content": [{"Text": "a", "StartTime": -1.0, "EndTime": 2.0}, {"Text": "b", "StartTime": 1e12, "EndTime": 2.0}]}});
        assert!(parse_lyrics(&bad, meta(), None).is_none());
    }

    #[test]
    fn key_validation() {
        assert!(validate_key("sl_sk_abcdef123456").is_ok());
        assert!(validate_key("  sl_sk_abcdef123456\n").is_ok());
        assert!(validate_key("sl_pk_abcdef123456").is_err());
        assert!(validate_key("sl_sk_ bad key!!").is_err());
        assert!(validate_key("sl_sk_").is_err());
    }

    /// Tiny HTTP server: answers each request in turn and records (request line, authorization header).
    async fn serve(responses: Vec<(u16, String)>) -> (String, Arc<std::sync::Mutex<Vec<(String, Option<String>)>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let l2 = log.clone();
        tokio::spawn(async move {
            for (status, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap();
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let first = text.lines().next().unwrap_or("").to_string();
                let auth = text.lines().find(|l| l.to_ascii_lowercase().starts_with("authorization:")).map(|l| l[14..].trim().to_string());
                l2.lock().unwrap().push((first, auth));
                let resp = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body);
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });
        (format!("http://{addr}"), log)
    }

    fn query() -> TrackQuery {
        TrackQuery { title: "Song".into(), artist: "Artist".into(), album: Some("Alb".into()), duration_secs: Some(200.4), isrc: None }
    }

    #[tokio::test]
    async fn search_flow_sends_bearer_key_and_parses_lyrics() {
        let search = json!({"Body": {"results": [
            {"id": "abc123", "ids": {"spotify": "abc123"}, "title": "Song", "artists": ["Artist"], "album": "Alb", "duration": 200, "tier": "exact"}]}, "Status": 200}).to_string();
        let lyrics = json!({"Body": {"Type": "Line", "source": "apple_music", "Content": [{"Text": "hi", "StartTime": 1.0, "EndTime": 2.0}]}, "Status": 200}).to_string();
        let (base, log) = serve(vec![(200, search), (200, lyrics)]).await;
        let slot = KeySlot::default();
        slot.set(Some("sl_sk_testkey123456".into()));
        let p = SpicyLyrics::with_base("0", "https://example.test", &base, slot).unwrap();
        let out = p.search(&query()).await.unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].meta.title, "Song");
        assert_eq!(out[0].lines[0].start_ms, Some(1000));
        let log = log.lock().unwrap();
        assert!(log[0].0.starts_with("GET /v1/tracks/search?"), "{}", log[0].0);
        assert!(log[0].0.contains("title=Song") && log[0].0.contains("artist=Artist") && log[0].0.contains("duration=200"), "{}", log[0].0);
        assert_eq!(log[0].1.as_deref(), Some("Bearer sl_sk_testkey123456"));
        assert!(log[1].0.starts_with("GET /v1/lyrics/abc123 "), "{}", log[1].0);
    }

    #[tokio::test]
    async fn lyrics_404_is_skipped_and_errors_are_mapped() {
        let search = json!({"Body": {"results": [{"id": "abc", "title": "Song", "artists": ["Artist"], "tier": "exact"}]}}).to_string();
        let (base, _) = serve(vec![(200, search), (404, "{\"error\":\"lyrics_not_found\"}".into())]).await;
        let slot = KeySlot::default();
        slot.set(Some("sl_sk_testkey123456".into()));
        let p = SpicyLyrics::with_base("0", "x", &base, slot.clone()).unwrap();
        assert!(p.search(&query()).await.unwrap().is_empty());

        let (base, _) = serve(vec![(401, "{}".into())]).await;
        let p = SpicyLyrics::with_base("0", "x", &base, slot.clone()).unwrap();
        assert_eq!(p.search(&query()).await.unwrap_err(), ProviderError::Auth);
        let (base, _) = serve(vec![(503, "{}".into())]).await;
        let p = SpicyLyrics::with_base("0", "x", &base, slot).unwrap();
        assert_eq!(p.search(&query()).await.unwrap_err(), ProviderError::Unavailable(503));
    }

    #[tokio::test]
    async fn without_a_key_nothing_is_sent() {
        let p = SpicyLyrics::with_base("0", "x", "http://127.0.0.1:1", KeySlot::default()).unwrap();
        assert!(!p.is_configured());
        assert_eq!(p.search(&query()).await.unwrap_err(), ProviderError::Auth);
        assert!(p.info().fallback && p.info().requires_key);
    }
}
