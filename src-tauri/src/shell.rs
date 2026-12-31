//! Windows integration: windows, backdrop, tray, global shortcuts, autostart, settings side effects.

use crate::state::AppState;
use glasslyrics_core::settings::Settings;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Window, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Areas (logical px, `[x, y, w, h]` relative to the floating window) that must stay clickable in click-through mode.
static HIT_REGIONS: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());
/// What the poller last told the window: 0 = unknown, 1 = clicks go to the player, 2 = clicks pass through.
static CT_STATE: AtomicU8 = AtomicU8::new(0);
/// Resize events before this time (ms since epoch) come from our own mode switch, not from the user.
static IGNORE_RESIZE_UNTIL: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn set_hit_regions(rects: Vec<[f64; 4]>) {
    let clean: Vec<[f64; 4]> = rects.into_iter().filter(|r| r.iter().all(|v| v.is_finite()) && r[2] > 0.0 && r[3] > 0.0).take(8).collect();
    *HIT_REGIONS.lock().unwrap() = clean;
    CT_STATE.store(0, Ordering::Relaxed);
}

/// Click-through windows ignore the mouse entirely, so the small transport buttons could never be clicked.
/// While click-through is on and the player is visible, look at the cursor ~25 times a second and let the
/// window take mouse input only while the cursor is over one of the registered button areas.
pub fn spawn_click_through_poller(app: AppHandle) {
    std::thread::spawn(move || loop {
        let active = app.state::<AppState>().settings.lock().unwrap().window.click_through;
        let w = app.get_webview_window("float");
        let Some(w) = w.filter(|w| active && w.is_visible().unwrap_or(false)) else {
            CT_STATE.store(0, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(300));
            continue;
        };
        if let (Ok(cur), Ok(pos), Ok(scale)) = (w.cursor_position(), w.outer_position(), w.scale_factor()) {
            let (x, y) = ((cur.x - pos.x as f64) / scale, (cur.y - pos.y as f64) / scale);
            let over = HIT_REGIONS.lock().unwrap().iter().any(|r| x >= r[0] - 3.0 && y >= r[1] - 3.0 && x <= r[0] + r[2] + 3.0 && y <= r[1] + r[3] + 3.0);
            let want = if over { 1 } else { 2 };
            if CT_STATE.swap(want, Ordering::Relaxed) != want {
                let _ = w.set_ignore_cursor_events(!over);
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    });
}

pub fn mode_size(mode: &str) -> (u32, u32) {
    match mode {
        "compact" => (420, 120),
        "full" => (520, 580),
        "vinyl" => (980, 600),
        "typo" => (900, 560),
        _ => (460, 260),
    }
}

/// Acrylic and Mica fill the window's whole rectangle, so with a rounded interface a faint square edge showed outside
/// the corners. Ask Windows 11 to round the window (and so the backdrop) itself; the interface switches to the same
/// small radius while a Windows backdrop is on (see `data-bd` in glass.css). Needs Windows 11; older builds ignore it.
/// (Clipping the window with SetWindowRgn instead made Windows draw a title bar, so that is not used.)
#[cfg(windows)]
fn round_corners(w: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    let Ok(h) = w.hwnd() else { return };
    let hwnd = HWND(h.0 as *mut core::ffi::c_void);
    let pref: u32 = 2; // DWMWCP_ROUND
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(33), &pref as *const u32 as *const core::ffi::c_void, core::mem::size_of::<u32>() as u32);
    }
}
#[cfg(not(windows))]
fn round_corners(_w: &tauri::WebviewWindow) {}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn show_float(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("float") {
        let _ = w.show();
        set_visible_flag(app, true);
    }
}

pub fn hide_float(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("float") {
        let _ = w.hide();
        set_visible_flag(app, false);
        app.state::<AppState>().save_settings(); // persist position/size once, on hide
    }
}

pub fn toggle_float(app: &AppHandle) {
    let visible = app.get_webview_window("float").and_then(|w| w.is_visible().ok()).unwrap_or(false);
    if visible { hide_float(app) } else { show_float(app) }
    let _ = app.emit("float-visibility", !visible);
}

fn set_visible_flag(app: &AppHandle, v: bool) {
    app.state::<AppState>().settings.lock().unwrap().window.visible = v;
}

pub fn set_click_through(app: &AppHandle, enabled: bool) {
    CT_STATE.store(0, Ordering::Relaxed);
    if let Some(w) = app.get_webview_window("float") {
        let _ = w.set_ignore_cursor_events(enabled);
    }
    let snapshot = {
        let st = app.state::<AppState>();
        let mut s = st.settings.lock().unwrap();
        s.window.click_through = enabled;
        s.clone()
    };
    let _ = app.emit("settings-changed", snapshot);
}

/// Real desktop blur/transparency (not just CSS). Errors are non-fatal: older Windows builds
/// do not support every backdrop, and the CSS fallback still looks right.
pub fn apply_backdrops(app: &AppHandle, float_backdrop: &str) {
    if let Some(main) = app.get_webview_window("main") {
        if let Err(e) = window_vibrancy::apply_acrylic(&main, Some((16, 16, 28, 90))) {
            eprintln!("main window acrylic unavailable: {e}");
        }
    }
    if let Some(f) = app.get_webview_window("float") {
        let _ = window_vibrancy::clear_acrylic(&f);
        let _ = window_vibrancy::clear_mica(&f);
        let r = match float_backdrop {
            "acrylic" => window_vibrancy::apply_acrylic(&f, Some((16, 16, 28, 90))),
            "mica" => window_vibrancy::apply_mica(&f, Some(true)),
            _ => Ok(()),
        };
        if let Err(e) = r {
            eprintln!("float backdrop '{float_backdrop}' unavailable: {e}");
        }
    }
    for label in ["main", "float"] {
        if let Some(w) = app.get_webview_window(label) {
            round_corners(&w);
        }
    }
}

/// Keep a restored position only if it is still on a connected monitor.
fn position_visible(w: &tauri::WebviewWindow, x: i32, y: i32) -> bool {
    w.available_monitors()
        .map(|ms| {
            ms.iter().any(|m| {
                let p = m.position();
                let s = m.size();
                x >= p.x - 50 && y >= p.y - 50 && x < p.x + s.width as i32 - 50 && y < p.y + s.height as i32 - 50
            })
        })
        .unwrap_or(true)
}

pub fn restore_float_geometry(app: &AppHandle) {
    let Some(w) = app.get_webview_window("float") else { return };
    let s = app.state::<AppState>().settings.lock().unwrap().window.clone();
    let _ = w.set_size(PhysicalSize::new(s.width, s.height));
    match (s.x, s.y) {
        (Some(x), Some(y)) if position_visible(&w, x, y) => {
            let _ = w.set_position(PhysicalPosition::new(x, y));
        }
        _ => {
            let _ = w.center();
        }
    }
    let _ = w.set_always_on_top(s.always_on_top);
    let _ = w.set_skip_taskbar(!s.show_in_taskbar);
    let _ = w.set_ignore_cursor_events(s.click_through);
}

pub fn register_shortcuts(app: &AppHandle) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let g = app.state::<AppState>().settings.lock().unwrap().general.clone();
    if let Ok(sc) = g.shortcut_toggle.parse::<Shortcut>() {
        if let Err(e) = gs.on_shortcut(sc, |app, _s, ev| {
            if ev.state() == ShortcutState::Pressed {
                toggle_float(app);
            }
        }) {
            eprintln!("could not register toggle shortcut: {e}");
        }
    }
    if let Ok(sc) = g.shortcut_play_pause.parse::<Shortcut>() {
        if let Err(e) = gs.on_shortcut(sc, |app, _s, ev| {
            if ev.state() == ShortcutState::Pressed {
                toggle_play(app);
            }
        }) {
            eprintln!("could not register play/pause shortcut: {e}");
        }
    }
    if let Ok(sc) = g.shortcut_cycle_mode.parse::<Shortcut>() {
        if let Err(e) = gs.on_shortcut(sc, |app, _s, ev| {
            if ev.state() == ShortcutState::Pressed {
                // The floating window owns the mode change (same path as its mode button).
                let _ = app.emit_to("float", "cycle-mode", ());
            }
        }) {
            eprintln!("could not register mode shortcut: {e}");
        }
    }
}

pub fn toggle_play(app: &AppHandle) {
    let st = app.state::<AppState>();
    if crate::playback::is_system_source(app) {
        st.sys.control(glasslyrics_sysmedia::Control::TogglePlay);
        return;
    }
    if st.audio.snapshot().playing { st.audio.pause() } else { st.audio.play() }
    crate::playback::emit_player_state(app);
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show GlassLyrics", true, None::<&str>)?;
    let float = MenuItem::with_id(app, "float", "Show / hide floating player", true, None::<&str>)?;
    let play = MenuItem::with_id(app, "play", "Play / pause", true, None::<&str>)?;
    let click = MenuItem::with_id(app, "clickthrough", "Toggle click-through", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &float, &play, &click, &quit])?;
    let mut builder = TrayIconBuilder::with_id("main-tray").tooltip("GlassLyrics").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "float" => toggle_float(app),
            "play" => toggle_play(app),
            "clickthrough" => {
                let cur = app.state::<AppState>().settings.lock().unwrap().window.click_through;
                set_click_through(app, !cur);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    match (window.label(), event) {
        ("main", WindowEvent::CloseRequested { api, .. }) => {
            let to_tray = app.state::<AppState>().settings.lock().unwrap().general.minimize_to_tray;
            if to_tray {
                api.prevent_close();
                let _ = window.hide();
            } else {
                app.exit(0);
            }
        }
        ("float", WindowEvent::CloseRequested { api, .. }) => {
            api.prevent_close();
            hide_float(app);
        }
        // Geometry is kept in memory only; it is written to disk when the window is hidden or the app exits.
        ("float", WindowEvent::Moved(p)) => {
            // Full screen is temporary: it must not become the remembered position or size.
            if window.is_visible().unwrap_or(false) && !window.is_fullscreen().unwrap_or(false) {
                let st = app.state::<AppState>();
                let mut s = st.settings.lock().unwrap();
                s.window.x = Some(p.x);
                s.window.y = Some(p.y);
                // Remember it for the current mode, unless this move is our own mode switch.
                if now_ms() > IGNORE_RESIZE_UNTIL.load(Ordering::Relaxed) {
                    let mode = s.window.mode.clone();
                    s.window.positions.set(&mode, (p.x, p.y));
                }
            }
        }
        ("float", WindowEvent::Resized(sz)) => {
            if window.is_visible().unwrap_or(false) && sz.width > 0 && !window.is_fullscreen().unwrap_or(false) {
                let st = app.state::<AppState>();
                let mut s = st.settings.lock().unwrap();
                s.window.width = sz.width;
                s.window.height = sz.height;
                // Remember this size for the current mode (unless it is our own mode switch resizing the window).
                if now_ms() > IGNORE_RESIZE_UNTIL.load(Ordering::Relaxed) {
                    let scale = window.scale_factor().unwrap_or(1.0).max(0.5);
                    let logical = ((sz.width as f64 / scale).round() as u32, (sz.height as f64 / scale).round() as u32);
                    let mode = s.window.mode.clone();
                    s.window.sizes.set(&mode, logical);
                }
            }
        }
        _ => {}
    }
}

/// Apply everything that a settings change implies outside the webview.
pub fn apply_settings(app: &AppHandle, prev: &Settings, new: &Settings) {
    if let Some(f) = app.get_webview_window("float") {
        let _ = f.set_always_on_top(new.window.always_on_top);
        let _ = f.set_skip_taskbar(!new.window.show_in_taskbar);
        CT_STATE.store(0, Ordering::Relaxed);
        let _ = f.set_ignore_cursor_events(new.window.click_through);
        if prev.window.mode != new.window.mode {
            // Leaving the vinyl mode also leaves full screen.
            if f.is_fullscreen().unwrap_or(false) {
                let _ = f.set_fullscreen(false);
            }
            // The size this mode had last time (or its default), scaled to this monitor.
            let (w, h) = new.window.sizes.get(&new.window.mode).unwrap_or_else(|| mode_size(&new.window.mode));
            let scale = f.scale_factor().unwrap_or(1.0);
            let (pw, ph) = ((w as f64 * scale).round() as u32, (h as f64 * scale).round() as u32);
            IGNORE_RESIZE_UNTIL.store(now_ms() + 600, Ordering::Relaxed);
            let _ = f.set_size(PhysicalSize::new(pw, ph));
            // ...and the spot it had last time, if that is still on a connected monitor.
            // (Window calls go through the main thread, so they must never be made while the settings lock is held:
            // the main thread's resize/move handlers take that lock too, and the app would freeze.)
            let spot = new.window.positions.get(&new.window.mode).filter(|&(x, y)| position_visible(&f, x, y));
            if let Some((x, y)) = spot {
                let _ = f.set_position(PhysicalPosition::new(x, y));
            }
            let st = app.state::<AppState>();
            let mut s = st.settings.lock().unwrap();
            s.window.width = pw;
            s.window.height = ph;
            if let Some((x, y)) = spot {
                s.window.x = Some(x);
                s.window.y = Some(y);
            }
        }
    }
    if prev.window.backdrop != new.window.backdrop {
        apply_backdrops(app, &new.window.backdrop);
    }
    if prev.general.source != new.general.source {
        crate::playback::switch_source(app, &new.general.source);
    }
    if prev.general.start_with_windows != new.general.start_with_windows {
        let al = app.autolaunch();
        let r = if new.general.start_with_windows { al.enable() } else { al.disable() };
        if let Err(e) = r {
            eprintln!("autostart change failed: {e}");
        }
    }
    if prev.general.shortcut_toggle != new.general.shortcut_toggle || prev.general.shortcut_play_pause != new.general.shortcut_play_pause || prev.general.shortcut_cycle_mode != new.general.shortcut_cycle_mode {
        register_shortcuts(app);
    }
}
