//! Persistent settings: one JSON file, atomic writes, values clamped on load.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: String, // "dark" | "light"
    pub accent: String,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub text_color: String,
    pub active_color: String,
    pub bg_opacity: f32,
    pub blur: f32,
    pub border_opacity: f32,
    pub corner_radius: f32,
    pub line_spacing: f32,
    pub align: String,     // "left" | "center" | "right"
    pub animation: String, // "smooth" | "fade" | "none"
    /// "rise_glow" | "shimmer" | "word_lift" | "plain_sweep"
    pub lyric_style: String,
    pub artwork_background: bool,
    /// What the artwork background looks like: "blur" | "topography" (slowly drifting contour map) | "topography_still".
    pub artwork_style: String,
}

/// Apple Music lyrics use SF Pro Display. Apple's font cannot be redistributed, so we list it first
/// (used when installed) and fall back to the bundled Inter, which has a very similar look.
pub const DEFAULT_FONT: &str = "\"SF Pro Display\", \"Inter Variable\", Inter, \"Segoe UI Variable Display\", \"Segoe UI\", \"Microsoft YaHei UI\", \"Yu Gothic UI\", \"Malgun Gothic\", system-ui, sans-serif";
const OLD_DEFAULT_FONT: &str = "Segoe UI Variable Display, Segoe UI, system-ui, sans-serif";

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            accent: "#7c8cff".into(),
            font_family: DEFAULT_FONT.into(),
            font_size: 24.0,
            font_weight: 700,
            text_color: "#ffffffb3".into(),
            active_color: "#ffffff".into(),
            bg_opacity: 0.45,
            blur: 24.0,
            border_opacity: 0.18,
            corner_radius: 22.0,
            line_spacing: 1.5,
            align: "center".into(),
            animation: "smooth".into(),
            lyric_style: "rise_glow".into(),
            artwork_background: true,
            artwork_style: "blur".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    pub always_on_top: bool,
    pub click_through: bool,
    pub opacity: f32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub mode: String,     // "compact" | "lyrics" | "full"
    pub backdrop: String, // "css" | "acrylic" | "mica"
    pub visible: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self { always_on_top: true, click_through: false, opacity: 1.0, x: None, y: None, width: 460, height: 260, mode: "lyrics".into(), backdrop: "css".into(), visible: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub start_with_windows: bool,
    pub minimize_to_tray: bool,
    pub launch_minimized: bool,
    pub shortcut_toggle: String,
    pub shortcut_play_pause: String,
    /// "local" (own player) or "system" (follow the Windows now-playing session, e.g. Spotify).
    pub source: String,
    /// Look for a new version a few seconds after start (you still choose when to install).
    pub check_updates: bool,
}

impl Default for General {
    fn default() -> Self {
        Self { start_with_windows: false, minimize_to_tray: true, launch_minimized: false, shortcut_toggle: "Ctrl+Alt+L".into(), shortcut_play_pause: "Ctrl+Alt+P".into(), source: "local".into(), check_updates: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderSettings {
    pub order: Vec<String>,
    pub disabled: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibrarySettings {
    pub folders: Vec<String>,
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub window: WindowSettings,
    pub general: General,
    pub providers: ProviderSettings,
    pub library: LibrarySettings,
}

fn clamp(v: f32, lo: f32, hi: f32, default: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { default }
}

/// Only allow `#rgb`, `#rrggbb`, `#rrggbbaa` so values are safe to place into CSS.
fn safe_color(s: &str, default: &str) -> String {
    let ok = s.starts_with('#') && matches!(s.len(), 4 | 7 | 9) && s[1..].bytes().all(|b| b.is_ascii_hexdigit());
    if ok { s.to_string() } else { default.to_string() }
}

/// Font stacks go into CSS too: allow only a conservative character set.
fn safe_font(s: &str, default: &str) -> String {
    let ok = !s.is_empty() && s.len() <= 200 && s.chars().all(|c| c.is_alphanumeric() || " ,-_.'\"".contains(c));
    if ok { s.to_string() } else { default.to_string() }
}

fn one_of(s: &str, allowed: &[&str], default: &str) -> String {
    if allowed.contains(&s) { s.to_string() } else { default.to_string() }
}

impl Settings {
    pub fn sanitize(&mut self) {
        let d = Appearance::default();
        let a = &mut self.appearance;
        a.theme = one_of(&a.theme, &["dark", "light"], &d.theme);
        a.accent = safe_color(&a.accent, &d.accent);
        a.text_color = safe_color(&a.text_color, &d.text_color);
        a.active_color = safe_color(&a.active_color, &d.active_color);
        a.font_family = safe_font(&a.font_family, &d.font_family);
        a.font_size = clamp(a.font_size, 12.0, 72.0, d.font_size);
        a.font_weight = a.font_weight.clamp(100, 900);
        a.bg_opacity = clamp(a.bg_opacity, 0.0, 1.0, d.bg_opacity);
        a.blur = clamp(a.blur, 0.0, 60.0, d.blur);
        a.border_opacity = clamp(a.border_opacity, 0.0, 1.0, d.border_opacity);
        a.corner_radius = clamp(a.corner_radius, 0.0, 48.0, d.corner_radius);
        a.line_spacing = clamp(a.line_spacing, 1.0, 3.0, d.line_spacing);
        a.align = one_of(&a.align, &["left", "center", "right"], &d.align);
        a.animation = one_of(&a.animation, &["smooth", "fade", "none"], &d.animation);
        a.artwork_style = one_of(&a.artwork_style, &["blur", "topography", "topography_still"], &d.artwork_style);
        a.lyric_style = one_of(&a.lyric_style, &["rise_glow", "shimmer", "word_lift", "plain_sweep"], &d.lyric_style);

        let w = &mut self.window;
        w.opacity = clamp(w.opacity, 0.2, 1.0, 1.0);
        w.width = w.width.clamp(240, 4000);
        w.height = w.height.clamp(120, 3000);
        w.mode = one_of(&w.mode, &["compact", "lyrics", "full"], "lyrics");
        w.backdrop = one_of(&w.backdrop, &["css", "acrylic", "mica"], "css");

        self.general.source = one_of(&self.general.source, &["local", "system"], "local");
        self.library.recent.truncate(20);
        self.library.folders.truncate(50);
    }

    /// Missing file -> defaults. Unreadable JSON -> defaults, original kept as `<name>.bad`.
    /// A file that is valid JSON but has a few bad values keeps every good value (only the bad ones fall back),
    /// so an update that changes a field's type can never wipe the user's appearance settings.
    pub fn load(path: &Path) -> Settings {
        let mut s = match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) => Self::from_value_lenient(&v),
                Err(_) => {
                    let _ = fs::rename(path, path.with_extension("json.bad"));
                    Settings::default()
                }
            },
            Err(_) => Settings::default(),
        };
        // Settings saved by v0.1.0 still hold the old default font; move them to the new default.
        if s.appearance.font_family == OLD_DEFAULT_FONT {
            s.appearance.font_family = DEFAULT_FONT.into();
            if s.appearance.font_weight == 600 {
                s.appearance.font_weight = 700;
            }
        }
        s.sanitize();
        s
    }

    /// Overlay each stored value onto the defaults, keeping it only if the result still deserializes.
    pub fn from_value_lenient(v: &serde_json::Value) -> Settings {
        use serde_json::Value;
        if let Ok(s) = serde_json::from_value::<Settings>(v.clone()) {
            return s; // the normal case: every value is valid
        }
        let mut merged = serde_json::to_value(Settings::default()).unwrap_or(Value::Null);
        if let Some(src) = v.as_object() {
            for (section, vals) in src {
                let Some(vals) = vals.as_object() else { continue };
                if !merged.get(section).is_some_and(Value::is_object) {
                    continue;
                }
                for (k, val) in vals {
                    let prev = merged[section].get(k).cloned();
                    merged[section][k] = val.clone();
                    if serde_json::from_value::<Settings>(merged.clone()).is_err() {
                        // This value is unusable: put the default back (or drop an unknown key).
                        match prev {
                            Some(p) => merged[section][k] = p,
                            None => { merged[section].as_object_mut().map(|o| o.remove(k)); }
                        }
                    }
                }
            }
        }
        serde_json::from_value(merged).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(io::Error::other)?)?;
        fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let mut s = Settings::default();
        s.appearance.blur = 10.0;
        s.window.x = Some(5);
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        // Older/partial file: unknown fields ignored, missing ones defaulted.
        fs::write(&p, r#"{"appearance":{"blur":12.0},"future_field":1}"#).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.appearance.blur, 12.0);
        assert_eq!(l.appearance.font_size, 24.0);
    }

    #[test]
    fn one_bad_value_does_not_reset_everything_else() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        // font_size has the wrong type, a removed field is present, and everything else is the user's choice.
        fs::write(&p, r##"{"appearance":{"theme":"light","accent":"#ff00aa","font_size":"big","lyric_style":"shimmer","old_removed_field":1,"artwork_background":true},
            "window":{"mode":"full"},"general":{"source":"system","check_updates":"yes"},"library":{"folders":["C:/Music"]}}"##).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.appearance.theme, "light");
        assert_eq!(l.appearance.accent, "#ff00aa");
        assert_eq!(l.appearance.lyric_style, "shimmer");
        assert!(l.appearance.artwork_background);
        assert_eq!(l.appearance.artwork_style, "blur"); // missing in an older file -> default
        assert_eq!(l.appearance.font_size, Appearance::default().font_size); // only the bad value fell back
        assert_eq!(l.window.mode, "full");
        assert_eq!(l.general.source, "system");
        assert!(l.general.check_updates); // bad type -> default (true)
        assert_eq!(l.library.folders, vec!["C:/Music".to_string()]);
        assert!(!dir.path().join("settings.json.bad").exists(), "a partly-bad file is not thrown away");
    }

    #[test]
    fn old_default_font_is_migrated_and_bad_style_reset() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        fs::write(&p, format!(r#"{{"appearance":{{"font_family":"{OLD_DEFAULT_FONT}","font_weight":600,"lyric_style":"nope"}}}}"#)).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.appearance.font_family, DEFAULT_FONT);
        assert_eq!(l.appearance.font_weight, 700);
        assert_eq!(l.appearance.lyric_style, "rise_glow");
        // A font the user chose themselves is left alone.
        fs::write(&p, r#"{"appearance":{"font_family":"Georgia, serif","font_weight":600}}"#).unwrap();
        let l = Settings::load(&p);
        assert_eq!((l.appearance.font_family.as_str(), l.appearance.font_weight), ("Georgia, serif", 600));
    }

    #[test]
    fn corrupt_file_is_preserved_and_defaults_used() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        fs::write(&p, "{not json").unwrap();
        assert_eq!(Settings::load(&p), Settings::default());
        assert!(dir.path().join("settings.json.bad").exists());
    }

    #[test]
    fn sanitize_clamps_and_blocks_css_injection() {
        let mut s = Settings::default();
        s.appearance.blur = 9999.0;
        s.appearance.bg_opacity = f32::NAN;
        s.appearance.accent = "red; background:url(http://x)".into();
        s.appearance.font_family = "A; } body { display:none".into();
        s.window.width = 1;
        s.window.mode = "weird".into();
        s.sanitize();
        assert_eq!(s.appearance.blur, 60.0);
        assert_eq!(s.appearance.bg_opacity, 0.45);
        assert_eq!(s.appearance.accent, "#7c8cff");
        assert_eq!(s.appearance.font_family, Appearance::default().font_family);
        assert_eq!(s.window.width, 240);
        assert_eq!(s.window.mode, "lyrics");
    }
}
