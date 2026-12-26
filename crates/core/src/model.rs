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
    /// Which side a duet line sits on (second singer = `End`). Only set by sources that know the singers.
    #[serde(default)]
    pub align: Align,
    /// Background / backing vocal shown small under the line, e.g. the "(ooh)" in "Hello (ooh)".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Word timing of the backing vocal, when the source has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub background_words: Vec<WordTiming>,
}

impl LyricLine {
    pub fn new(start_ms: Option<u64>, end_ms: Option<u64>, text: String, words: Vec<WordTiming>) -> Self {
        Self { start_ms, end_ms, text, words, align: Align::Start, background: None, background_words: vec![] }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Start,
    End,
}

/// One attributed party, e.g. the uploader of a community sync. `url` is only ever an https link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreditPart {
    pub label: String,
    pub name: String,
    pub url: Option<String>,
}

/// Attribution a provider requires us to show with its lyrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Credit {
    /// Display name of the provider that answered, e.g. "LRCLIB".
    pub provider: String,
    pub parts: Vec<CreditPart>,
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
    /// Attribution to display with the lyrics (required by some providers).
    #[serde(default)]
    pub credit: Option<Credit>,
}

impl Lyrics {
    pub fn plain_text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}
