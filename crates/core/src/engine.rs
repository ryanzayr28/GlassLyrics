//! Orchestrates providers: priority order, fallback, confidence scoring,
//! and honest per-provider status (never "connected" until a request succeeded).

use crate::matching::{confidence, AUTO_ACCEPT, MIN_CANDIDATE};
use crate::model::{Lyrics, SyncKind, TrackQuery};
use crate::provider::{LyricsProvider, ProviderError, ProviderInfo};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderState {
    /// Implemented and enabled, but no request has succeeded yet.
    Available,
    /// At least one real request succeeded.
    Connected,
    Disabled,
    Unsupported,
    AuthRequired,
    RateLimited,
    TemporarilyUnavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderStatus {
    pub info: ProviderInfo,
    pub state: ProviderState,
    pub enabled: bool,
    pub priority: usize,
    pub last_success_unix: Option<u64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub lyrics: Lyrics,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FindOutcome {
    /// A confident match; safe to display.
    Auto(Candidate),
    /// Plausible versions found but none confident: the user must choose.
    NeedsChoice(Vec<Candidate>),
    NotFound,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FindResult {
    pub outcome: FindOutcome,
    /// (provider id, error) for providers that failed during this search.
    pub errors: Vec<(String, String)>,
}

#[derive(Default, Clone)]
struct Runtime {
    enabled: bool,
    ever_ok: bool,
    last_success: Option<u64>,
    last_error: Option<(ProviderState, String)>,
}

pub struct LyricsEngine {
    providers: Vec<Arc<dyn LyricsProvider>>, // priority order
    runtime: Mutex<HashMap<String, Runtime>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn state_for(e: &ProviderError) -> ProviderState {
    match e {
        ProviderError::Auth => ProviderState::AuthRequired,
        ProviderError::RateLimited { .. } => ProviderState::RateLimited,
        _ => ProviderState::TemporarilyUnavailable,
    }
}

/// Rank: sync quality first (word > line > plain), then confidence.
fn better(a: &Candidate, b: &Candidate) -> bool {
    (a.lyrics.sync, a.confidence) > (b.lyrics.sync, b.confidence)
}

impl LyricsEngine {
    pub fn new(providers: Vec<Arc<dyn LyricsProvider>>) -> Self {
        let runtime = providers.iter().map(|p| (p.info().id, Runtime { enabled: true, ..Default::default() })).collect();
        Self { providers, runtime: Mutex::new(runtime) }
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) {
        if let Some(r) = self.runtime.lock().unwrap().get_mut(id) {
            r.enabled = enabled;
        }
    }

    /// Reorder by provider id; unknown ids are ignored, omitted ones keep relative order at the end.
    pub fn set_priority(&mut self, order: &[String]) {
        let mut rest = std::mem::take(&mut self.providers);
        let mut new = Vec::with_capacity(rest.len());
        for id in order {
            if let Some(pos) = rest.iter().position(|p| &p.info().id == id) {
                new.push(rest.remove(pos));
            }
        }
        new.extend(rest);
        self.providers = new;
    }

    fn record(&self, id: &str, res: &Result<(), ProviderError>) {
        let mut g = self.runtime.lock().unwrap();
        let r = g.entry(id.to_string()).or_default();
        match res {
            Ok(()) => {
                r.ever_ok = true;
                r.last_success = Some(now());
                r.last_error = None;
            }
            Err(e) => r.last_error = Some((state_for(e), e.to_string())),
        }
    }

    pub async fn test_provider(&self, id: &str) -> Result<(), ProviderError> {
        let p = self.providers.iter().find(|p| p.info().id == id).cloned().ok_or_else(|| ProviderError::InvalidResponse("unknown provider".into()))?;
        let res = p.test().await;
        self.record(id, &res);
        res
    }

    /// Status for implemented providers plus the unsupported catalog entries.
    pub fn statuses(&self, unsupported: Vec<ProviderInfo>) -> Vec<ProviderStatus> {
        let g = self.runtime.lock().unwrap();
        let mut out: Vec<ProviderStatus> = self
            .providers
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let info = p.info();
                let r = g.get(&info.id).cloned().unwrap_or_default();
                let unconfigured = r.enabled && !p.is_configured();
                let state = if !r.enabled {
                    ProviderState::Disabled
                } else if unconfigured {
                    ProviderState::AuthRequired
                } else if let Some((s, _)) = &r.last_error {
                    *s
                } else if r.ever_ok {
                    ProviderState::Connected
                } else {
                    ProviderState::Available
                };
                ProviderStatus { info, state, enabled: r.enabled, priority: i, last_success_unix: r.last_success, last_error: if unconfigured { Some("Needs your API key (see the note below)".into()) } else { r.last_error.map(|e| e.1) } }
            })
            .collect();
        let base = out.len();
        out.extend(unsupported.into_iter().enumerate().map(|(i, info)| ProviderStatus {
            info,
            state: ProviderState::Unsupported,
            enabled: false,
            priority: base + i,
            last_success_unix: None,
            last_error: None,
        }));
        out
    }

    /// Manual search: every plausible candidate from every enabled provider (no early stop),
    /// best confidence first, so the user can pick the right recording.
    pub async fn search_all(&self, q: &TrackQuery) -> (Vec<Candidate>, Vec<(String, String)>) {
        let mut all: Vec<Candidate> = Vec::new();
        let mut errors = Vec::new();
        for p in &self.providers {
            let info = p.info();
            if !self.runtime.lock().unwrap().get(&info.id).map(|r| r.enabled).unwrap_or(false) {
                continue;
            }
            if !p.is_configured() {
                continue;
            }
            match p.search(q).await {
                Ok(found) => {
                    self.record(&info.id, &Ok(()));
                    for l in found {
                        let c = confidence(q, &l.meta);
                        if c >= MIN_CANDIDATE {
                            all.push(Candidate { lyrics: l, confidence: c });
                        }
                    }
                }
                Err(e) => {
                    self.record(&info.id, &Err(e.clone()));
                    errors.push((info.id.clone(), e.to_string()));
                }
            }
        }
        all.sort_by(|a, b| b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal).then(b.lyrics.sync.cmp(&a.lyrics.sync)));
        (all, errors)
    }

    pub async fn find(&self, q: &TrackQuery) -> FindResult {
        let mut all: Vec<Candidate> = Vec::new();
        let mut errors = Vec::new();

        for (i, p) in self.providers.iter().enumerate() {
            let info = p.info();
            if !self.runtime.lock().unwrap().get(&info.id).map(|r| r.enabled).unwrap_or(false) {
                continue;
            }
            if !p.is_configured() {
                continue;
            }
            let have_confident = |all: &[Candidate]| all.iter().any(|c| c.confidence >= AUTO_ACCEPT && !c.lyrics.instrumental);
            // Fallback-only providers are asked only when nothing confident has been found yet.
            if info.fallback && have_confident(&all) {
                continue;
            }
            match p.search(q).await {
                Ok(found) => {
                    self.record(&info.id, &Ok(()));
                    for l in found {
                        let c = confidence(q, &l.meta);
                        if c >= MIN_CANDIDATE {
                            all.push(Candidate { lyrics: l, confidence: c });
                        }
                    }
                }
                Err(e) => {
                    self.record(&info.id, &Err(e.clone()));
                    errors.push((info.id.clone(), e.to_string()));
                    continue;
                }
            }
            // Stop early when nothing later could beat what we have (fallback-only providers never count).
            let best_auto = all.iter().filter(|c| c.confidence >= AUTO_ACCEPT && !c.lyrics.instrumental).map(|c| c.lyrics.sync).max();
            if let Some(best) = best_auto {
                let later_best = self.providers[i + 1..].iter().map(|p| p.info()).filter(|i| !i.fallback).map(|i| i.best_sync).max().unwrap_or(SyncKind::None);
                if best >= later_best || best == SyncKind::Word {
                    break;
                }
            }
        }

        all.sort_by(|a, b| if better(a, b) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater });
        let outcome = match all.iter().find(|c| c.confidence >= AUTO_ACCEPT) {
            Some(_) => {
                // Best sync among confident results.
                let mut confident: Vec<_> = all.iter().filter(|c| c.confidence >= AUTO_ACCEPT).cloned().collect();
                confident.sort_by(|a, b| if better(a, b) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater });
                FindOutcome::Auto(confident.remove(0))
            }
            None if !all.is_empty() => {
                // Offer by confidence first when nothing is confident.
                all.sort_by(|a, b| b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal));
                FindOutcome::NeedsChoice(all)
            }
            None => FindOutcome::NotFound,
        };
        FindResult { outcome, errors }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LyricLine, TrackMeta};
    use async_trait::async_trait;

    struct Mock {
        id: &'static str,
        sync: SyncKind,
        result: Result<Vec<Lyrics>, ProviderError>,
    }

    #[async_trait]
    impl LyricsProvider for Mock {
        fn info(&self) -> ProviderInfo {
            ProviderInfo { id: self.id.into(), name: self.id.into(), website: String::new(), best_sync: self.sync, requires_key: false, supported: true, note: String::new(), fallback: false }
        }
        async fn search(&self, _q: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError> {
            self.result.clone()
        }
        async fn test(&self) -> Result<(), ProviderError> {
            self.result.clone().map(|_| ())
        }
    }

    fn lyr(id: &str, title: &str, dur: f64, sync: SyncKind) -> Lyrics {
        Lyrics {
            meta: TrackMeta { title: title.into(), artist: "The Weeknd".into(), album: None, duration_secs: Some(dur) },
            provider: id.into(),
            source_url: None,
            language: None,
            sync,
            instrumental: false,
            lines: vec![LyricLine { start_ms: Some(0), end_ms: None, text: "x".into(), words: vec![] }],
            credit: None,
        }
    }

    fn q() -> TrackQuery {
        TrackQuery { title: "Blinding Lights".into(), artist: "The Weeknd".into(), album: None, duration_secs: Some(200.0), isrc: None }
    }

    #[tokio::test]
    async fn falls_back_when_first_provider_fails() {
        let a: Arc<dyn LyricsProvider> = Arc::new(Mock { id: "a", sync: SyncKind::Line, result: Err(ProviderError::Unavailable(503)) });
        let b: Arc<dyn LyricsProvider> = Arc::new(Mock { id: "b", sync: SyncKind::Line, result: Ok(vec![lyr("b", "Blinding Lights", 200.0, SyncKind::Line)]) });
        let e = LyricsEngine::new(vec![a, b]);
        let r = e.find(&q()).await;
        assert!(matches!(r.outcome, FindOutcome::Auto(ref c) if c.lyrics.provider == "b"));
        assert_eq!(r.errors.len(), 1);
        let st = e.statuses(vec![]);
        assert_eq!(st[0].state, ProviderState::TemporarilyUnavailable);
        assert_eq!(st[1].state, ProviderState::Connected);
    }

    struct Gated {
        inner: Mock,
        configured: bool,
        fallback: bool,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }
    #[async_trait]
    impl LyricsProvider for Gated {
        fn info(&self) -> ProviderInfo {
            ProviderInfo { fallback: self.fallback, ..self.inner.info() }
        }
        fn is_configured(&self) -> bool {
            self.configured
        }
        async fn search(&self, q: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.search(q).await
        }
        async fn test(&self) -> Result<(), ProviderError> {
            self.inner.test().await
        }
    }

    fn gated(id: &'static str, sync: SyncKind, found: Vec<Lyrics>, configured: bool, fallback: bool) -> (Arc<dyn LyricsProvider>, Arc<std::sync::atomic::AtomicUsize>) {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        (Arc::new(Gated { inner: Mock { id, sync, result: Ok(found) }, configured, fallback, calls: calls.clone() }), calls)
    }

    #[tokio::test]
    async fn fallback_provider_is_skipped_when_primary_found_a_confident_match() {
        let (a, _) = gated("a", SyncKind::Line, vec![lyr("a", "Blinding Lights", 200.0, SyncKind::Line)], true, false);
        let (b, b_calls) = gated("b", SyncKind::Word, vec![lyr("b", "Blinding Lights", 200.0, SyncKind::Word)], true, true);
        let e = LyricsEngine::new(vec![a, b]);
        let r = e.find(&q()).await;
        assert!(matches!(r.outcome, FindOutcome::Auto(ref c) if c.lyrics.provider == "a"));
        assert_eq!(b_calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn fallback_provider_is_used_when_primary_finds_nothing() {
        let (a, _) = gated("a", SyncKind::Line, vec![], true, false);
        let (b, b_calls) = gated("b", SyncKind::Word, vec![lyr("b", "Blinding Lights", 200.0, SyncKind::Word)], true, true);
        let e = LyricsEngine::new(vec![a, b]);
        let r = e.find(&q()).await;
        assert!(matches!(r.outcome, FindOutcome::Auto(ref c) if c.lyrics.provider == "b"));
        assert_eq!(b_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn unconfigured_provider_is_never_asked_and_reports_auth_required() {
        let (a, _) = gated("a", SyncKind::Line, vec![], true, false);
        let (b, b_calls) = gated("b", SyncKind::Word, vec![lyr("b", "Blinding Lights", 200.0, SyncKind::Word)], false, true);
        let e = LyricsEngine::new(vec![a, b]);
        let r = e.find(&q()).await;
        assert!(matches!(r.outcome, FindOutcome::NotFound));
        assert!(r.errors.is_empty());
        assert_eq!(b_calls.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(e.statuses(vec![])[1].state, ProviderState::AuthRequired);
    }

    #[tokio::test]
    async fn never_auto_accepts_wrong_version() {
        let a: Arc<dyn LyricsProvider> = Arc::new(Mock { id: "a", sync: SyncKind::Line, result: Ok(vec![lyr("a", "Blinding Lights (Live)", 245.0, SyncKind::Line)]) });
        let e = LyricsEngine::new(vec![a]);
        let r = e.find(&q()).await;
        assert!(!matches!(r.outcome, FindOutcome::Auto(_)));
    }

    #[tokio::test]
    async fn prefers_word_sync_among_confident_matches() {
        let a: Arc<dyn LyricsProvider> = Arc::new(Mock { id: "a", sync: SyncKind::Line, result: Ok(vec![lyr("a", "Blinding Lights", 200.0, SyncKind::Line)]) });
        let b: Arc<dyn LyricsProvider> = Arc::new(Mock { id: "b", sync: SyncKind::Word, result: Ok(vec![lyr("b", "Blinding Lights", 200.0, SyncKind::Word)]) });
        let e = LyricsEngine::new(vec![a, b]);
        let r = e.find(&q()).await;
        assert!(matches!(r.outcome, FindOutcome::Auto(ref c) if c.lyrics.provider == "b"));
    }

    #[tokio::test]
    async fn search_all_returns_every_plausible_version_ranked() {
        let a: Arc<dyn LyricsProvider> = Arc::new(Mock {
            id: "a",
            sync: SyncKind::Line,
            result: Ok(vec![lyr("a", "Blinding Lights (Live)", 245.0, SyncKind::Line), lyr("a", "Blinding Lights", 200.0, SyncKind::Plain), lyr("a", "Totally Different", 200.0, SyncKind::Line)]),
        });
        let e = LyricsEngine::new(vec![a]);
        let (c, errs) = e.search_all(&q()).await;
        assert!(errs.is_empty());
        assert_eq!(c.len(), 2); // unrelated title filtered out
        assert_eq!(c[0].lyrics.meta.title, "Blinding Lights"); // exact version ranks first
    }

    #[tokio::test]
    async fn disabled_provider_is_skipped_and_untested_is_not_connected() {
        let a: Arc<dyn LyricsProvider> = Arc::new(Mock { id: "a", sync: SyncKind::Line, result: Ok(vec![]) });
        let e = LyricsEngine::new(vec![a]);
        assert_eq!(e.statuses(vec![])[0].state, ProviderState::Available);
        e.set_enabled("a", false);
        assert_eq!(e.statuses(vec![])[0].state, ProviderState::Disabled);
        assert!(matches!(e.find(&q()).await.outcome, FindOutcome::NotFound));
    }
}
