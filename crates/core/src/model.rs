//! Provider-independent lyrics model. Every provider converts into this.

use serde::{Deserialize, Serialize};

/// What we know about the track being played.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackQuery {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<f64>,
    pub isrc: Option<String>,
}

/// Metadata the provider reports about the recording it matched.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackMeta {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<f64>,
}

/// Best sync granularity available. Ordering: `Word` is best.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncKind {
    None,
    Plain,
    Line,
    Word,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordTiming {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricLine {
    /// `None` for plain (unsynchronized) lines.
    pub start_ms: Option<u64>,
    pub end_ms: Option<u64>,
    pub text: String,
    pub words: Vec<WordTiming>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    pub meta: TrackMeta,
    /// Provider id, e.g. "lrclib" or "local-lrc".
    pub provider: String,
    pub source_url: Option<String>,
    pub language: Option<String>,
    pub sync: SyncKind,
    pub instrumental: bool,
    pub lines: Vec<LyricLine>,
}

impl Lyrics {
    pub fn plain_text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}
