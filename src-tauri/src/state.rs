use glasslyrics_audio::AudioEngine;
use glasslyrics_core::cache::Cache;
use glasslyrics_core::engine::{Candidate, LyricsEngine};
use glasslyrics_core::model::Lyrics;
use glasslyrics_core::settings::Settings;
use glasslyrics_library::TrackInfo;
use glasslyrics_sysmedia::SysMedia;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;

#[derive(Default)]
pub struct Queue {
    pub items: Vec<PathBuf>,
    pub index: Option<usize>,
}

/// What the UI shows about the lyrics lookup. Sent as the `lyrics-update` event
/// and returned by `get_lyrics_state` so a window opened later can catch up.
#[derive(Debug, Clone, Serialize, Default)]
pub struct LyricsUpdate {
    /// "idle" | "searching" | "found" | "choose" | "none" | "error"
    pub status: String,
    pub lyrics: Option<Lyrics>,
    pub candidates: Vec<Candidate>,
    pub errors: Vec<(String, String)>,
    pub message: Option<String>,
}

impl LyricsUpdate {
    pub fn status(s: &str) -> Self {
        Self { status: s.into(), ..Default::default() }
    }
}

pub struct AppState {
    pub settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub engine: RwLock<LyricsEngine>,
    pub cache: Arc<Cache>,
    pub audio: AudioEngine,
    pub sys: SysMedia,
    pub queue: Mutex<Queue>,
    pub track: Mutex<Option<TrackInfo>>,
    pub artwork: Mutex<Option<String>>,
    pub lyrics: Mutex<LyricsUpdate>,
    /// Incremented on every track change so late lyric lookups for an old track are dropped.
    pub generation: AtomicU64,
    /// The user's Spicy Lyrics key (also held in the OS credential store); shared with the provider.
    pub spicy_key: glasslyrics_core::providers::spicy::KeySlot,
    pub pending_update: Mutex<Option<tauri_plugin_updater::Update>>,
}

impl AppState {
    pub fn save_settings(&self) {
        let s = self.settings.lock().unwrap().clone();
        if let Err(e) = s.save(&self.settings_path) {
            eprintln!("could not save settings: {e}");
        }
    }
}
