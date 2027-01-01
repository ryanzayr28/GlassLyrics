#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod lyrics;
mod playback;
mod shell;
mod state;

use glasslyrics_audio::AudioEngine;
use glasslyrics_core::cache::Cache;
use glasslyrics_core::engine::LyricsEngine;
use glasslyrics_core::provider::LyricsProvider;
use glasslyrics_core::providers::lastwave::Lastwave;
use glasslyrics_core::providers::lrcmux::Lrcmux;
use glasslyrics_core::providers::lrclib::Lrclib;
use glasslyrics_core::settings::Settings;
use state::{AppState, LyricsUpdate, Queue};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent};
use tauri_plugin_autostart::MacosLauncher;
use tokio::sync::RwLock;

const HOMEPAGE: &str = "https://github.com/ryanzayr28/GlassLyrics";

/// When the app version changes, keep a copy of the settings the previous version wrote (`settings.backup-<old>.json`).
/// Settings live in the app-data folder, which updates never touch; this is a safety net, not the mechanism.
fn keep_settings_backup(dir: &std::path::Path, settings_path: &std::path::Path) {
    let marker = dir.join("last_version.txt");
    let current = env!("CARGO_PKG_VERSION");
    let previous = std::fs::read_to_string(&marker).unwrap_or_default();
    let previous = previous.trim();
    if previous != current {
        if !previous.is_empty() && settings_path.exists() && previous.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
            let _ = std::fs::copy(settings_path, dir.join(format!("settings.backup-{previous}.json")));
        }
        let _ = std::fs::write(&marker, current);
    }
}

fn main() {
    let app = tauri::Builder::default()
        // Must be registered first: a second launch just brings the first window forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| shell::show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .setup(|app| {
            let handle = app.handle().clone();
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;

            let settings_path = dir.join("settings.json");
            keep_settings_backup(&dir, &settings_path);
            let settings = Settings::load(&settings_path);
            let cache = Arc::new(Cache::open(&dir.join("cache.sqlite")).map_err(|e| format!("cache: {e}"))?);
            cache.purge_expired();
            cache.purge_provider("spicy_lyrics"); // removed in 0.4.0

            let lrclib: Arc<dyn LyricsProvider> = Arc::new(Lrclib::new(env!("CARGO_PKG_VERSION"), HOMEPAGE).map_err(|e| e.to_string())?);
            let lastwave: Arc<dyn LyricsProvider> = Arc::new(Lastwave::new(env!("CARGO_PKG_VERSION"), HOMEPAGE).map_err(|e| e.to_string())?);
            let lrcmux: Arc<dyn LyricsProvider> = Arc::new(Lrcmux::new(env!("CARGO_PKG_VERSION"), HOMEPAGE).map_err(|e| e.to_string())?);
            let mut engine = LyricsEngine::new(vec![lrclib, lastwave, lrcmux]);
            engine.set_priority(&settings.providers.order);
            for s in engine.statuses(vec![]) {
                engine.set_enabled(&s.info.id, !settings.providers.disabled.contains(&s.info.id));
            }

            // When a track ends by itself, move to the next one in the queue.
            let h = handle.clone();
            let audio = AudioEngine::spawn(move || {
                let h = h.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = playback::advance(&h, 1).await;
                });
            });

            let h = handle.clone();
            let sys = glasslyrics_sysmedia::SysMedia::spawn(move |snap, track_changed| playback::sys_changed(&h, snap, track_changed));
            let start_in_system = settings.general.source == "system";

            let launch_minimized = settings.general.launch_minimized || std::env::args().any(|a| a == "--minimized");
            let float_backdrop = settings.window.backdrop.clone();
            let reopen_float = settings.window.visible;

            app.manage(AppState {
                settings: Mutex::new(settings),
                settings_path,
                engine: RwLock::new(engine),
                cache,
                audio,
                sys,
                queue: Mutex::new(Queue::default()),
                track: Mutex::new(None),
                artwork: Mutex::new(None),
                lyrics: Mutex::new(LyricsUpdate::status("idle")),
                generation: AtomicU64::new(0),
                pending_update: Mutex::new(None),
            });

            if start_in_system {
                app.state::<AppState>().sys.set_enabled(true);
            }
            shell::apply_backdrops(&handle, &float_backdrop);
            shell::restore_float_geometry(&handle);
            shell::setup_tray(&handle)?;
            shell::register_shortcuts(&handle);
            shell::spawn_click_through_poller(handle.clone());

            if !launch_minimized {
                shell::show_main(&handle);
            }
            if reopen_float {
                shell::show_float(&handle);
            }
            // Look for a new version shortly after start, off the startup path. Nothing is installed without a click.
            if app.state::<AppState>().settings.lock().unwrap().general.check_updates {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                    let _ = commands::run_update_check(&h).await;
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| shell::on_window_event(window, event))
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::player_open,
            commands::player_play_index,
            commands::player_toggle,
            commands::player_pause,
            commands::player_next,
            commands::player_prev,
            commands::player_seek,
            commands::float_fullscreen,
            commands::lyrics_next_version,
            commands::lyrics_offset_get,
            commands::lyrics_offset_set,
            commands::player_volume,
            commands::player_state,
            commands::get_current_track,
            commands::next_up,
            commands::get_lyrics_state,
            commands::lyrics_search,
            commands::lyrics_select,
            commands::lyrics_import,
            commands::providers_status,
            commands::provider_test,
            commands::library_scan,
            commands::library_add_folder,
            commands::library_remove_folder,
            commands::cache_stats,
            commands::cache_clear,
            commands::window_action,
            commands::app_info,
            commands::check_update,
            commands::install_update,
            commands::get_update_state,
            commands::volume_get,
            commands::volume_set,
            commands::set_hit_regions,
            commands::open_external,
        ])
        .build(tauri::generate_context!())
        .expect("error while building GlassLyrics");

    app.run(|app, event| {
        // Persist once on a clean shutdown (position/size are only kept in memory while dragging).
        if let RunEvent::Exit = event {
            let st = app.state::<AppState>();
            st.audio.stop();
            st.sys.shutdown();
            st.save_settings();
        }
    });
}
