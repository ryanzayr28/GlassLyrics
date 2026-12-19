//! Track loading, queue handling and the `track-changed` / `player-state` events.

use crate::state::AppState;
use base64::Engine as _;
use glasslyrics_library as library;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize, Clone)]
pub struct PlayerState {
    pub loaded: bool,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub volume: f32,
}

pub fn player_state(app: &AppHandle) -> PlayerState {
    let st = app.state::<AppState>();
    let s = st.audio.snapshot();
    // Prefer the decoder duration; fall back to the tag duration.
    let duration_ms = s.duration_ms.or_else(|| st.track.lock().unwrap().as_ref().and_then(|t| t.duration_secs).map(|d| (d * 1000.0) as u64));
    PlayerState { loaded: s.loaded, playing: s.playing, position_ms: s.position_ms, duration_ms, volume: s.volume }
}

pub fn emit_player_state(app: &AppHandle) {
    let _ = app.emit("player-state", player_state(app));
}

#[derive(Serialize, Clone)]
struct TrackChanged {
    track: Option<library::TrackInfo>,
    artwork: Option<String>,
}

fn artwork_data_url(path: &std::path::Path) -> Option<String> {
    let (mime, bytes) = library::read_artwork(path)?;
    // Only well-known image types are passed on to the UI.
    if !matches!(mime.as_str(), "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/bmp") {
        return None;
    }
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Load a file, make it the current track, and start the lyrics lookup.
pub async fn load_track(app: &AppHandle, path: PathBuf, autoplay: bool) -> Result<library::TrackInfo, String> {
    let st = app.state::<AppState>();
    let p = path.clone();
    let (info, artwork) = tauri::async_runtime::spawn_blocking(move || {
        let info = library::read_track(&p)?;
        let art = if info.has_artwork { artwork_data_url(&p) } else { None };
        Ok::<_, String>((info, art))
    })
    .await
    .map_err(|e| e.to_string())??;

    // Decoder failures (corrupt file, no device) surface here and leave the old track untouched.
    st.audio.load(&path, autoplay)?;

    {
        let mut s = st.settings.lock().unwrap();
        s.library.recent.retain(|r| r != &info.path);
        s.library.recent.insert(0, info.path.clone());
        s.library.recent.truncate(20);
    }
    *st.track.lock().unwrap() = Some(info.clone());
    *st.artwork.lock().unwrap() = artwork.clone();
    let generation = st.generation.fetch_add(1, Ordering::SeqCst) + 1;

    let _ = app.emit("track-changed", TrackChanged { track: Some(info.clone()), artwork });
    emit_player_state(app);

    let app2 = app.clone();
    tauri::async_runtime::spawn(async move { crate::lyrics::lookup_for_current(app2, generation).await });
    Ok(info)
}

/// Move through the queue. `delta` is +1 (next) or -1 (previous). Stops at the ends.
pub async fn advance(app: &AppHandle, delta: i32) -> Result<(), String> {
    let st = app.state::<AppState>();
    let next = {
        let q = st.queue.lock().unwrap();
        let Some(i) = q.index else { return Ok(()) };
        let n = i as i64 + delta as i64;
        if n < 0 || n as usize >= q.items.len() {
            None
        } else {
            Some((n as usize, q.items[n as usize].clone()))
        }
    };
    match next {
        Some((idx, path)) => {
            st.queue.lock().unwrap().index = Some(idx);
            load_track(app, path, true).await.map(|_| ())
        }
        None => {
            // End of queue after a natural finish: leave the last track loaded but stopped.
            emit_player_state(app);
            Ok(())
        }
    }
}
