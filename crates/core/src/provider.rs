//! The provider trait. Adding a provider = implement this and register it.

use crate::model::{Lyrics, SyncKind, TrackQuery};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProviderError {
    #[error("network error: {0}")]
    Network(String),
    #[error("rate limited{}", .retry_after_secs.map(|s| format!(" (retry after {s}s)")).unwrap_or_default())]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("authentication required or rejected")]
    Auth,
    #[error("temporarily unavailable (HTTP {0})")]
    Unavailable(u16),
    #[error("invalid response: {0}")]
    InvalidResponse(String),
}

/// Static description shown in the Providers settings page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    pub website: String,
    pub best_sync: SyncKind,
    pub requires_key: bool,
    /// Whether this build contains a working integration at all.
    pub supported: bool,
    /// Why a provider is unsupported, or any important note.
    pub note: String,
    /// Only asked when earlier providers found nothing confident (saves a keyed provider's quota).
    #[serde(default)]
    pub fallback: bool,
}

#[async_trait]
pub trait LyricsProvider: Send + Sync {
    fn info(&self) -> ProviderInfo;

    /// False while the provider needs setup (e.g. an API key) and cannot be asked yet.
    fn is_configured(&self) -> bool {
        true
    }

    /// Return candidate recordings with lyrics already normalized.
    /// Scoring/selection is the engine's job, not the provider's.
    async fn search(&self, query: &TrackQuery) -> Result<Vec<Lyrics>, ProviderError>;

    /// Cheap connectivity probe used by "Test connection". Must be a real request.
    async fn test(&self) -> Result<(), ProviderError>;
}
