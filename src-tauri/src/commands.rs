//! Tauri commands called by the frontend. Thin wrappers over the tested crates.

use crate::lyrics as lyr;
use crate::playback::{self, PlayerState};
use crate::shell;
use crate::state::{AppState, LyricsUpdate};
use glasslyrics_core::engine::ProviderStatus;
use glasslyrics_core::model::{Lyrics, TrackQuery};
use glasslyrics_core::settings::Settings;
use glasslyrics_library as library;
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};

type Res<T> = Result<T, String>;

// ---------- settings ----------

#[tauri::command]
pub fn get_settings(st: State<AppState>) -> Settings {
    st.settings.lock().unwrap().clone()
}

#[tauri::command]
pub async fn save_settings(app: AppHandle, st: State<'_, AppState>, mut settings: Settings) -> Res<Settings> {
    settings.sanitize();
    let prev = st.settings.lock().unwrap().clone();
    // The backend owns live window geometry; the UI must not overwrite it with stale values.
    settings.window.x = prev.window.x;
    settings.window.y = prev.window.y;
    settings.window.width = prev.window.width;
    settings.window.height = prev.window.height;
    settings.window.visible = prev.window.visible;
    // Per-mode sizes are also owned by the backend (it records them as the window is resized).
    settings.window.sizes = prev.window.sizes.clone();
    settings.window.positions = prev.window.positions.clone();
    if prev.window.mode != settings.window.mode {
        // Make sure the mode we are leaving remembers its current size even if it was never resized this session.
        if settings.window.sizes.get(&prev.window.mode).is_none() {
            let scale = app.get_webview_window("float").and_then(|w| w.scale_factor().ok()).unwrap_or(1.0).max(0.5);
            settings.window.sizes.set(&prev.window.mode, ((prev.window.width as f64 / scale).round() as u32, (prev.window.height as f64 / scale).round() as u32));
        }
        if let (Some(x), Some(y)) = (prev.window.x, prev.window.y) {
            settings.window.positions.set(&prev.window.mode, (x, y));
        }
    }
    *st.settings.lock().unwrap() = settings.clone();

    {
        let mut engine = st.engine.write().await;
        let order = settings.providers.order.clone();
        engine.set_priority(&order);
        for info in engine.statuses(vec![]) {
            engine.set_enabled(&info.info.id, !settings.providers.disabled.contains(&info.info.id));
        }
    }
    shell::apply_settings(&app, &prev, &settings);
    st.save_settings();
    let _ = app.emit("settings-changed", settings.clone());
    Ok(settings)
}

// ---------- player ----------

#[tauri::command]
pub async fn player_open(app: AppHandle, st: State<'_, AppState>, paths: Vec<String>, autoplay: bool) -> Res<library::TrackInfo> {
    // Opening a file means the user wants the built-in player.
    if playback::is_system_source(&app) {
        {
            let mut s = st.settings.lock().unwrap();
            s.general.source = "local".into();
        }
        playback::switch_source(&app, "local");
        let snapshot = st.settings.lock().unwrap().clone();
        st.save_settings();
        let _ = app.emit("settings-changed", snapshot);
    }
    let items: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| library::is_audio(p)).collect();
    if items.is_empty() {
        return Err("No supported audio files (MP3, FLAC, WAV, M4A, OGG).".into());
    }
    let first = items[0].clone();
    {
        let mut q = st.queue.lock().unwrap();
        q.items = items;
        q.index = Some(0);
    }
    playback::load_track(&app, first, autoplay).await
}

#[tauri::command]
pub async fn player_play_index(app: AppHandle, st: State<'_, AppState>, index: usize) -> Res<library::TrackInfo> {
    let path = {
        let mut q = st.queue.lock().unwrap();
        let p = q.items.get(index).cloned().ok_or("index out of range")?;
        q.index = Some(index);
        p
    };
    playback::load_track(&app, path, true).await
}

#[tauri::command]
pub fn player_toggle(app: AppHandle) {
    shell::toggle_play(&app);
}

#[tauri::command]
pub fn player_pause(app: AppHandle, st: State<AppState>) {
    if playback::is_system_source(&app) {
        if st.sys.latest().map(|s| s.playing).unwrap_or(false) {
            st.sys.control(glasslyrics_sysmedia::Control::TogglePlay);
        }
        return;
    }
    st.audio.pause();
    playback::emit_player_state(&app);
}

#[tauri::command]
pub async fn player_next(app: AppHandle) -> Res<()> {
    if playback::is_system_source(&app) {
        app.state::<AppState>().sys.control(glasslyrics_sysmedia::Control::Next);
        return Ok(());
    }
    playback::advance(&app, 1).await
}

#[tauri::command]
pub async fn player_prev(app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    if playback::is_system_source(&app) {
        st.sys.control(glasslyrics_sysmedia::Control::Previous);
        return Ok(());
    }
    // Standard behaviour: restart the track if more than 3 s in, otherwise go back.
    if st.audio.snapshot().position_ms > 3000 {
        return player_seek(app, st, 0);
    }
    playback::advance(&app, -1).await
}

#[tauri::command]
pub fn player_seek(app: AppHandle, st: State<AppState>, ms: u64) -> Res<()> {
    if playback::is_system_source(&app) {
        // Best effort through Windows media controls; the other app decides whether it honours the request.
        st.sys.control(glasslyrics_sysmedia::Control::Seek(ms));
        return Ok(());
    }
    st.audio.seek_ms(ms)?;
    playback::emit_player_state(&app);
    Ok(())
}

/// Per-song lyrics timing offset (ms, positive = lyrics later) for the track that is playing.
#[tauri::command]
pub fn lyrics_offset_get(st: State<AppState>) -> i64 {
    let Some(t) = st.track.lock().unwrap().clone() else { return 0 };
    st.cache.offset_get(&t.title, &t.artist)
}

#[tauri::command]
pub fn lyrics_offset_set(app: AppHandle, st: State<AppState>, ms: i64) -> i64 {
    let Some(t) = st.track.lock().unwrap().clone() else { return 0 };
    let v = st.cache.offset_set(&t.title, &t.artist, ms);
    let _ = app.emit("lyrics-offset", v); // every window re-times its lyrics
    v
}

#[tauri::command]
pub fn player_volume(app: AppHandle, st: State<AppState>, volume: f32) {
    st.audio.set_volume(volume);
    playback::emit_player_state(&app);
}

/// Volume shown by the floating window's slider: the built-in player's volume, or (when following another app,
/// whose own volume Windows does not expose to us) the Windows master volume.
#[tauri::command]
pub fn volume_get(app: AppHandle) -> f32 {
    if playback::is_system_source(&app) {
        glasslyrics_sysmedia::system_volume().unwrap_or(1.0)
    } else {
        playback::player_state(&app).volume
    }
}

#[tauri::command]
pub fn volume_set(app: AppHandle, st: State<AppState>, volume: f32) {
    let v = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { return };
    if playback::is_system_source(&app) {
        glasslyrics_sysmedia::set_system_volume(v);
    } else {
        st.audio.set_volume(v);
        playback::emit_player_state(&app);
    }
}

/// Position source for lyric sync. The UI interpolates between these samples and re-anchors on each one.
#[tauri::command]
pub fn player_state(app: AppHandle) -> PlayerState {
    playback::player_state(&app)
}

#[derive(Serialize)]
pub struct CurrentTrack {
    track: Option<library::TrackInfo>,
    artwork: Option<String>,
    queue_len: usize,
    queue_index: Option<usize>,
}

#[tauri::command]
pub fn get_current_track(st: State<AppState>) -> CurrentTrack {
    let q = st.queue.lock().unwrap();
    CurrentTrack { track: st.track.lock().unwrap().clone(), artwork: st.artwork.lock().unwrap().clone(), queue_len: q.items.len(), queue_index: q.index }
}

#[derive(Serialize)]
pub struct NextUp {
    title: String,
    artist: String,
}

/// The next song in the built-in player's queue (nothing when following another app, whose queue Windows does not share).
#[tauri::command]
pub fn next_up(st: State<AppState>) -> Option<NextUp> {
    let path = {
        let q = st.queue.lock().unwrap();
        q.items.get(q.index? + 1)?.clone()
    };
    let info = library::read_track(&path).ok()?;
    Some(NextUp { title: info.title, artist: info.artist })
}

// ---------- lyrics ----------

#[tauri::command]
pub fn get_lyrics_state(st: State<AppState>) -> LyricsUpdate {
    st.lyrics.lock().unwrap().clone()
}

/// Manual search: returns every plausible version so the user can choose.
#[tauri::command]
pub async fn lyrics_search(app: AppHandle, st: State<'_, AppState>, title: String, artist: String) -> Res<LyricsUpdate> {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return Err("Enter both a title and an artist.".into());
    }
    let (album, duration) = st.track.lock().unwrap().as_ref().map(|t| (t.album.clone(), t.duration_secs)).unwrap_or((None, None));
    let q = TrackQuery { title, artist, album, duration_secs: duration, isrc: None };
    let (cands, errors) = st.engine.read().await.search_all(&q).await;
    let update = if cands.is_empty() {
        let msg = if errors.is_empty() { "No lyrics found." } else { "Lyrics providers could not be reached." };
        LyricsUpdate { status: if errors.is_empty() { "none" } else { "error" }.into(), errors, message: Some(msg.into()), ..Default::default() }
    } else {
        LyricsUpdate { status: "choose".into(), candidates: cands, errors, message: Some("Pick the correct version.".into()), ..Default::default() }
    };
    lyr::set_update(&app, update.clone());
    Ok(update)
}

/// The "wrong lyrics" button: switch to the next version the providers found.
#[tauri::command]
pub async fn lyrics_next_version(app: AppHandle) -> Res<String> {
    lyr::next_version(&app).await
}

#[tauri::command]
pub fn lyrics_select(app: AppHandle, lyrics: Lyrics) {
    lyr::apply_choice(&app, lyrics);
}

#[tauri::command]
pub async fn lyrics_import(app: AppHandle, st: State<'_, AppState>, path: String) -> Res<()> {
    let track = st.track.lock().unwrap().clone().ok_or("Open a track first.")?;
    let p = PathBuf::from(&path);
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if ext != "lrc" && ext != "ttml" {
        return Err("Only .lrc and .ttml files can be imported.".into());
    }
    let text = library::read_lrc_file(&p)?;
    let l = if ext == "ttml" { lyr::lyrics_from_ttml(&text, &track, Some(path))? } else { lyr::lyrics_from_lrc(&text, &track, "lrc-import", Some(path))? };
    lyr::apply_choice(&app, l);
    Ok(())
}

// ---------- providers ----------

#[tauri::command]
pub async fn providers_status(st: State<'_, AppState>) -> Res<Vec<ProviderStatus>> {
    Ok(st.engine.read().await.statuses(vec![]))
}

#[tauri::command]
pub async fn provider_test(st: State<'_, AppState>, id: String) -> Res<Vec<ProviderStatus>> {
    // The result (success or failure) is recorded in the engine's status either way.
    let _ = st.engine.read().await.test_provider(&id).await;
    Ok(st.engine.read().await.statuses(vec![]))
}

// ---------- library ----------

#[tauri::command]
pub async fn library_scan(st: State<'_, AppState>) -> Res<Vec<library::TrackInfo>> {
    let folders: Vec<PathBuf> = st.settings.lock().unwrap().library.folders.iter().map(PathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || {
        library::scan_folders(&folders).iter().filter_map(|p| library::read_track(p).ok()).collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn library_add_folder(app: AppHandle, st: State<AppState>, path: String) -> Res<()> {
    if !PathBuf::from(&path).is_dir() {
        return Err("Not a folder.".into());
    }
    {
        let mut s = st.settings.lock().unwrap();
        if !s.library.folders.contains(&path) {
            s.library.folders.push(path);
        }
    }
    st.save_settings();
    let _ = app.emit("settings-changed", st.settings.lock().unwrap().clone());
    Ok(())
}

#[tauri::command]
pub fn library_remove_folder(app: AppHandle, st: State<AppState>, path: String) {
    st.settings.lock().unwrap().library.folders.retain(|f| f != &path);
    st.save_settings();
    let _ = app.emit("settings-changed", st.settings.lock().unwrap().clone());
}

// ---------- cache / windows / app ----------

#[derive(Serialize)]
pub struct CacheInfo {
    hits: u64,
    misses: u64,
    bytes: u64,
}

#[tauri::command]
pub fn cache_stats(st: State<AppState>) -> CacheInfo {
    let s = st.cache.stats();
    CacheInfo { hits: s.hits, misses: s.misses, bytes: s.bytes }
}

#[tauri::command]
pub fn cache_clear(st: State<AppState>) {
    st.cache.clear();
}

/// Full screen for the floating player (vinyl mode). Returns whether it is full screen now.
#[tauri::command]
pub fn float_fullscreen(app: AppHandle, on: Option<bool>) -> bool {
    let Some(w) = app.get_webview_window("float") else { return false };
    let now = w.is_fullscreen().unwrap_or(false);
    let want = on.unwrap_or(!now);
    if want != now {
        let _ = w.set_fullscreen(want);
    }
    want
}

#[tauri::command]
pub fn window_action(app: AppHandle, action: String) {
    match action.as_str() {
        "show-main" => shell::show_main(&app),
        "toggle-float" => shell::toggle_float(&app),
        "show-float" => shell::show_float(&app),
        "hide-float" => shell::hide_float(&app),
        "main-minimize" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.minimize();
            }
        }
        "main-close" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.close();
            }
        }
        "main-maximize" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = if w.is_maximized().unwrap_or(false) { w.unmaximize() } else { w.maximize() };
            }
        }
        "float-click-through-off" => shell::set_click_through(&app, false),
        "quit" => app.exit(0),
        _ => {}
    }
}

#[derive(Serialize)]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
    data_dir: String,
}

#[tauri::command]
pub fn app_info(app: AppHandle) -> AppInfo {
    AppInfo { name: "GlassLyrics", version: env!("CARGO_PKG_VERSION"), data_dir: app.path().app_data_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() }
}

// ---------- updates ----------

#[derive(Serialize, Clone)]
pub struct UpdateInfo {
    version: String,
    current: String,
    notes: Option<String>,
}

fn info_of(u: &tauri_plugin_updater::Update) -> UpdateInfo {
    UpdateInfo { version: u.version.clone(), current: u.current_version.clone(), notes: u.body.clone() }
}

/// Ask the update server (GitHub releases) whether a newer, correctly signed version exists.
pub async fn run_update_check(app: &AppHandle) -> Res<Option<UpdateInfo>> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| e.to_string())?;
    let found = updater.check().await.map_err(|e| {
        let m = e.to_string();
        // GitHub answers 404 for latest.json until the first release has been published.
        if m.contains("valid release JSON") { "No update has been published yet, or GitHub could not be reached. Try again later.".to_string() } else { m }
    })?;
    let info = found.as_ref().map(info_of);
    *app.state::<AppState>().pending_update.lock().unwrap() = found;
    let _ = app.emit("update-available", info.clone());
    Ok(info)
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Res<Option<UpdateInfo>> {
    run_update_check(&app).await
}

#[tauri::command]
pub fn get_update_state(st: State<AppState>) -> Option<UpdateInfo> {
    st.pending_update.lock().unwrap().as_ref().map(info_of)
}

/// Download, verify the signature, and run the installer. It replaces the old version in place
/// (no manual uninstall) and the app restarts on the new version.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Res<()> {
    let update = app.state::<AppState>().pending_update.lock().unwrap().clone().ok_or("No update is waiting. Check for updates first.")?;
    // Save settings/geometry first: on Windows the app exits as soon as the installer starts.
    app.state::<AppState>().audio.stop();
    app.state::<AppState>().save_settings();
    let h = app.clone();
    let mut got: u64 = 0;
    update
        .download_and_install(
            move |chunk, total| {
                got += chunk as u64;
                let _ = h.emit("update-progress", serde_json::json!({ "downloaded": got, "total": total }));
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    app.restart();
}

/// The floating player tells the backend which areas must stay clickable while click-through is on.
#[tauri::command]
pub fn set_hit_regions(rects: Vec<[f64; 4]>) {
    shell::set_hit_regions(rects);
}

/// Open an https link (e.g. a lyrics credit) in the default browser. Only https, no whitespace.
#[tauri::command]
pub fn open_external(url: String) -> Res<()> {
    if !url.starts_with("https://") || url.len() > 300 || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '^' || c == '&' || c == '|' || c == '<' || c == '>') {
        return Err("Only plain https links can be opened.".into());
    }
    #[cfg(windows)]
    {
        // explorer.exe hands the URL to the default browser without going through a shell.
        std::process::Command::new("explorer.exe").arg(&url).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
    Ok(())
}
