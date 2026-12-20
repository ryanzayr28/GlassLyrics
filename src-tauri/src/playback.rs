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

pub fn is_system_source(app: &AppHandle) -> bool {
    app.state::<AppState>().settings.lock().unwrap().general.source == "system"
}

pub fn player_state(app: &AppHandle) -> PlayerState {
    let st = app.state::<AppState>();
    if is_system_source(app) {
        // Position comes from the Windows media session, extrapolated between 1 s polls.
        return match st.sys.latest() {
            Some(s) => PlayerState { loaded: true, playing: s.playing, position_ms: s.position_at(std::time::Instant::now()), duration_ms: s.duration_ms, volume: 1.0 },
            None => PlayerState { loaded: false, playing: false, position_ms: 0, duration_ms: None, volume: 1.0 },
        };
    }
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

/// Only well-known image types are passed on to the UI. If the mime type is missing, sniff the header.
fn data_url(mime: &str, bytes: &[u8]) -> Option<String> {
    let sniffed = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        ""
    };
    let mime = if matches!(mime, "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/bmp") { mime } else { sniffed };
    if mime.is_empty() {
        return None;
    }
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn artwork_data_url(path: &std::path::Path) -> Option<String> {
    let (mime, bytes) = library::read_artwork(path)?;
    data_url(&mime, &bytes)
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

/// Called by the system-media thread. `track_changed` = a different song (or the session appeared/vanished).
pub fn sys_changed(app: &AppHandle, snap: Option<glasslyrics_sysmedia::MediaSnapshot>, track_changed: bool) {
    if !is_system_source(app) {
        return;
    }
    let st = app.state::<AppState>();
    if track_changed {
        let generation = st.generation.fetch_add(1, Ordering::SeqCst) + 1;
        match snap {
            Some(s) => {
                let info = library::TrackInfo {
                    path: format!("system:{}", s.app_id),
                    title: s.title.clone(),
                    artist: s.artist.clone(),
                    album: Some(s.album.clone()).filter(|a| !a.is_empty()),
                    duration_secs: s.duration_ms.map(|d| d as f64 / 1000.0),
                    has_artwork: false,
                    has_lrc: false,
                };
                let art = s.artwork.as_ref().and_then(|a| data_url(&a.mime, &a.bytes));
                *st.track.lock().unwrap() = Some(info.clone());
                *st.artwork.lock().unwrap() = art.clone();
                let _ = app.emit("track-changed", TrackChanged { track: Some(info), artwork: art });
                emit_player_state(app);
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move { crate::lyrics::lookup_for_current(app2, generation).await });
            }
            None => {
                *st.track.lock().unwrap() = None;
                *st.artwork.lock().unwrap() = None;
                let _ = app.emit("track-changed", TrackChanged { track: None, artwork: None });
                crate::lyrics::set_update(app, crate::state::LyricsUpdate::status("idle"));
                emit_player_state(app);
            }
        }
    } else {
        // Same song: its real length may have arrived after the title (Windows publishes the timeline a moment later).
        // Lyrics searched without it, or with a wrong one, may be missing or the wrong recording: look again.
        if let Some(nd) = snap.as_ref().and_then(|s| s.duration_ms).map(|d| d as f64 / 1000.0) {
            let relook = {
                let mut t = st.track.lock().unwrap();
                match t.as_mut() {
                    Some(info) if info.duration_secs.map(|d| (d - nd).abs() > 1.5).unwrap_or(true) => {
                        info.duration_secs = Some(nd);
                        let u = st.lyrics.lock().unwrap();
                        match u.status.as_str() {
                            "found" => u.lyrics.as_ref().and_then(|l| l.meta.duration_secs).map(|ld| (ld - nd).abs() > 5.0).unwrap_or(false),
                            _ => true,
                        }
                    }
                    _ => false,
                }
            };
            if relook {
                let generation = st.generation.fetch_add(1, Ordering::SeqCst) + 1;
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move { crate::lyrics::lookup_for_current(app2, generation).await });
            }
        }
        // The cover may also have arrived after the title (some apps publish it late).
        if let Some(a) = snap.as_ref().and_then(|s| s.artwork.as_ref()) {
            if st.artwork.lock().unwrap().is_none() {
                if let Some(url) = data_url(&a.mime, &a.bytes) {
                    *st.artwork.lock().unwrap() = Some(url.clone());
                    let track = st.track.lock().unwrap().clone();
                    let _ = app.emit("track-changed", TrackChanged { track, artwork: Some(url) });
                }
            }
        }
        emit_player_state(app);
    }
}

/// Switch between the built-in player ("local") and following the Windows now-playing session ("system").
pub fn switch_source(app: &AppHandle, source: &str) {
    let st = app.state::<AppState>();
    st.generation.fetch_add(1, Ordering::SeqCst);
    *st.track.lock().unwrap() = None;
    *st.artwork.lock().unwrap() = None;
    let _ = app.emit("track-changed", TrackChanged { track: None, artwork: None });
    crate::lyrics::set_update(app, crate::state::LyricsUpdate::status("idle"));
    if source == "system" {
        st.audio.pause();
        st.sys.set_enabled(true); // the thread polls immediately and reports the current song
    } else {
        st.sys.set_enabled(false);
    }
    emit_player_state(app);
}
