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
    /// "rise_glow" | "shimmer" | "word_lift" | "plain_sweep" | "rise_word" | "bubbly"
    pub lyric_style: String,
    pub artwork_background: bool,
    /// What the artwork background looks like: "blur" | "topography" (slowly drifting contour map) | "topography_still".
    pub artwork_style: String,
    /// Floating-player background: "solid" | "custom_gradient" | "album_gradient" (colors taken from the cover).
    pub bg_mode: String,
    pub gradient_from: String,
    pub gradient_to: String,
    pub gradient_angle: f32,
    /// Text size / weight / spacing / alignment, remembered separately for each window mode.
    pub modes: ModeStyles,
    /// Opacity of lyric lines that are not the current one (lists in Lyrics / Full mode).
    pub inactive_opacity: f32,
    /// Blur (px) of those lines; 0 = sharp. Costs a little GPU when above 0.
    pub inactive_blur: f32,
    /// How strongly the current line stands out (glow and size), 0..1.
    pub highlight: f32,
    /// Colour of the progress line (Full mode) and of the play/pause buttons.
    pub timeline_color: String,
    pub button_color: String,
    /// Extra look settings of the vinyl (turntable) window mode.
    pub vinyl: VinylLook,
    /// Look and motion of the "Lyric Typography" window mode.
    pub typography: TypoLook,
}

/// Lyric Typography mode (kinetic type, layouts modelled on LyricalStudio, MIT). Every field is one adjustable feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TypoLook {
    // --- layout ---
    /// "auto" (picked per line from its length, speed and repeats) | "stack" | "slide" | "zoom" | "letters" | "scatter" | "flow" | "graph"
    pub layout: String,
    /// Largest random tilt of a line in degrees (0 = never tilted).
    pub tilt: f32,
    /// Overall text size, 0.5..1.4.
    pub size: f32,
    /// Show the song name and artist while the song is only instrumental (the intro, or a song without lyrics).
    pub intro_title: bool,
    /// Reveal each word as it is sung ("words") or show the whole line at once ("line").
    pub reveal: String,
    // --- type ---
    /// "sans" | "rounded" | "serif" | "mono" | "condensed"
    pub font: String,
    pub weight: u16,
    pub uppercase: bool,
    /// Letter spacing in em, -0.06..0.2.
    pub letter_spacing: f32,
    pub text_color: String,
    // --- highlights ---
    pub highlight: bool,
    /// Most words highlighted per line, 1..4.
    pub highlight_count: u8,
    /// "album" | "accent" | "custom" | "rainbow"
    pub highlight_color: String,
    pub highlight_custom: String,
    /// Glow around highlighted words, 0..1.
    pub glow: f32,
    /// Backing vocals are drawn smaller and softer.
    pub dim_backing: bool,
    // --- motion ---
    /// Animation speed factor, 0.5..2 (higher = faster).
    pub speed: f32,
    /// Springiness, 0..1.
    pub bounce: f32,
    /// How far words travel when they enter, 0.3..2.
    pub travel: f32,
    /// Faint trail behind a moving word.
    pub motion_blur: bool,
    /// Slow sway: the lyrics tilt gently left, then right. Largest angle in degrees (0 = off).
    pub sway: f32,
    /// Seconds for one full left-and-right sway.
    pub sway_seconds: f32,
    /// Delay between letters in the Letters layout, ms.
    pub letter_delay: u16,
    /// How the old line leaves: "fade" | "up" | "shrink" | "none".
    pub exit: String,
    // --- background ---
    /// "aurora" (drifting colour clouds) | "waves" (flowing light bands) | "album_blur" | "solid"
    pub bg_style: String,
    /// "album" | "accent" | "custom"
    pub bg_color: String,
    pub bg_custom: String,
    pub bg_speed: f32,
    pub bg_intensity: f32,
    /// A soft ring spreads from the middle each time a word is sung.
    pub ripples: bool,
    pub ripple_strength: f32,
    pub grain: f32,
    pub vignette: f32,
    /// Background animation frame rate (15, 24, 30 or 60). Lower = less CPU.
    pub bg_fps: u8,
}

impl Default for TypoLook {
    fn default() -> Self {
        Self {
            layout: "auto".into(),
            tilt: 3.5,
            size: 1.0,
            reveal: "words".into(),
            intro_title: true,
            font: "sans".into(),
            weight: 800,
            uppercase: true,
            letter_spacing: -0.02,
            text_color: "#ffffff".into(),
            highlight: true,
            highlight_count: 2,
            highlight_color: "album".into(),
            highlight_custom: "#ff5a8a".into(),
            glow: 0.5,
            dim_backing: true,
            speed: 1.0,
            bounce: 0.35,
            travel: 1.0,
            motion_blur: true,
            sway: 2.5,
            sway_seconds: 9.0,
            letter_delay: 30,
            exit: "fade".into(),
            bg_style: "aurora".into(),
            bg_color: "album".into(),
            bg_custom: "#3a2a7a".into(),
            bg_speed: 1.0,
            bg_intensity: 0.75,
            ripples: true,
            ripple_strength: 0.6,
            grain: 0.12,
            vignette: 0.5,
            bg_fps: 30,
        }
    }
}

impl TypoLook {
    fn sanitize(&mut self, d: &TypoLook) {
        self.layout = one_of(&self.layout, &["auto", "stack", "slide", "zoom", "letters", "scatter", "flow", "graph"], &d.layout);
        self.tilt = clamp(self.tilt, 0.0, 12.0, d.tilt);
        self.size = clamp(self.size, 0.5, 1.4, d.size);
        self.reveal = one_of(&self.reveal, &["words", "line"], &d.reveal);
        self.font = one_of(&self.font, &["sans", "rounded", "serif", "mono", "condensed"], &d.font);
        self.weight = self.weight.clamp(400, 900);
        self.letter_spacing = clamp(self.letter_spacing, -0.06, 0.2, d.letter_spacing);
        self.text_color = safe_color(&self.text_color, &d.text_color);
        self.highlight_count = self.highlight_count.clamp(1, 4);
        self.highlight_color = one_of(&self.highlight_color, &["album", "accent", "custom", "rainbow"], &d.highlight_color);
        self.highlight_custom = safe_color(&self.highlight_custom, &d.highlight_custom);
        self.glow = clamp(self.glow, 0.0, 1.0, d.glow);
        self.speed = clamp(self.speed, 0.5, 2.0, d.speed);
        self.bounce = clamp(self.bounce, 0.0, 1.0, d.bounce);
        self.travel = clamp(self.travel, 0.3, 2.0, d.travel);
        self.sway = clamp(self.sway, 0.0, 8.0, d.sway);
        self.sway_seconds = clamp(self.sway_seconds, 2.0, 24.0, d.sway_seconds);
        self.letter_delay = self.letter_delay.clamp(10, 80);
        self.exit = one_of(&self.exit, &["fade", "up", "shrink", "none"], &d.exit);
        self.bg_style = one_of(&self.bg_style, &["aurora", "waves", "album_blur", "solid"], &d.bg_style);
        self.bg_color = one_of(&self.bg_color, &["album", "accent", "custom"], &d.bg_color);
        self.bg_custom = safe_color(&self.bg_custom, &d.bg_custom);
        self.bg_speed = clamp(self.bg_speed, 0.2, 3.0, d.bg_speed);
        self.bg_intensity = clamp(self.bg_intensity, 0.0, 1.0, d.bg_intensity);
        self.ripple_strength = clamp(self.ripple_strength, 0.0, 1.0, d.ripple_strength);
        self.grain = clamp(self.grain, 0.0, 0.5, d.grain);
        self.vignette = clamp(self.vignette, 0.0, 1.0, d.vignette);
        self.bg_fps = if matches!(self.bg_fps, 15 | 24 | 30 | 60) { self.bg_fps } else { d.bg_fps };
    }
}

/// Vinyl mode: background and record options (text style is in `modes.vinyl`; colours and fonts are shared).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VinylLook {
    /// "album" (tinted by the cover) | "follow" (the floating player's own background settings) | "cover_blur" | "black"
    pub background: String,
    /// How strongly the cover colour tints the "album" background, 0..1.
    pub tint_strength: f32,
    /// Seconds per turn of the record (3..40). Higher = slower.
    pub spin_seconds: f32,
    /// Visibility of the groove lines and rim over the cover, 0..1.
    pub groove_strength: f32,
    /// Size of the record relative to the window, 0.7..1.3.
    pub disc_size: f32,
    /// Light reflection on the record.
    pub sheen: bool,
    /// Turntable arm (it still moves with the song when shown).
    pub show_needle: bool,
}

impl Default for VinylLook {
    fn default() -> Self {
        Self { background: "album".into(), tint_strength: 0.38, spin_seconds: 9.0, groove_strength: 1.0, disc_size: 1.0, sheen: true, show_needle: true }
    }
}

impl VinylLook {
    fn sanitize(&mut self, d: &VinylLook) {
        self.background = one_of(&self.background, &["album", "follow", "cover_blur", "black"], &d.background);
        self.tint_strength = clamp(self.tint_strength, 0.0, 1.0, d.tint_strength);
        self.spin_seconds = clamp(self.spin_seconds, 3.0, 40.0, d.spin_seconds);
        self.groove_strength = clamp(self.groove_strength, 0.0, 1.0, d.groove_strength);
        self.disc_size = clamp(self.disc_size, 0.7, 1.3, d.disc_size);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeStyle {
    pub font_size: f32,
    pub font_weight: u16,
    pub line_spacing: f32,
    pub align: String,
}

impl ModeStyle {
    fn new(font_size: f32) -> Self {
        Self { font_size, font_weight: 700, line_spacing: 1.5, align: "center".into() }
    }
    fn sanitize(&mut self, d: &ModeStyle) {
        self.font_size = clamp(self.font_size, 10.0, 72.0, d.font_size);
        self.font_weight = self.font_weight.clamp(100, 900);
        self.line_spacing = clamp(self.line_spacing, 1.0, 3.0, d.line_spacing);
        self.align = one_of(&self.align, &["left", "center", "right"], &d.align);
    }
}

impl Default for ModeStyle {
    fn default() -> Self {
        Self::new(24.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeStyles {
    pub compact: ModeStyle,
    pub lyrics: ModeStyle,
    pub full: ModeStyle,
    pub vinyl: ModeStyle,
}

impl Default for ModeStyles {
    fn default() -> Self {
        Self { compact: ModeStyle::new(15.0), lyrics: ModeStyle::new(24.0), full: ModeStyle::new(20.0), vinyl: ModeStyle { align: "left".into(), ..ModeStyle::new(26.0) } }
    }
}

impl ModeStyles {
    /// Build per-mode styles from the single set of values older versions stored.
    fn from_legacy(a: &Appearance) -> Self {
        let mk = |k: f32| ModeStyle { font_size: (a.font_size * k).clamp(10.0, 72.0), font_weight: a.font_weight, line_spacing: a.line_spacing, align: a.align.clone() };
        Self { compact: mk(0.6), lyrics: mk(1.0), full: mk(0.8), vinyl: ModeStyle { align: "left".into(), ..mk(1.1) } }
    }
}

/// Look of the main menu window. Independent from the floating player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MainAppearance {
    /// "dark" | "amoled" (pure black) | "light"
    pub theme: String,
    pub accent: String,
    /// Second highlight colour: selected items and buttons fade from `accent` to this.
    pub accent_2: String,
    /// Use the gradient below instead of the theme's own background.
    pub custom_gradient: bool,
    pub gradient_from: String,
    pub gradient_to: String,
    pub gradient_angle: f32,
    /// Blur strength of the glass panels (px).
    pub blur: f32,
}

impl Default for MainAppearance {
    fn default() -> Self {
        Self { theme: "dark".into(), accent: "#7c8cff".into(), accent_2: "#b08cff".into(), custom_gradient: false, gradient_from: "#1b1f3a".into(), gradient_to: "#3a1f4a".into(), gradient_angle: 135.0, blur: 24.0 }
    }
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
            bg_mode: "solid".into(),
            gradient_from: "#1b1f3a".into(),
            gradient_to: "#3a1f4a".into(),
            gradient_angle: 135.0,
            modes: ModeStyles::default(),
            inactive_opacity: 0.4,
            inactive_blur: 0.0,
            highlight: 0.7,
            timeline_color: "#7c8cff".into(),
            button_color: "#7c8cff".into(),
            vinyl: VinylLook::default(),
            typography: TypoLook::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    pub always_on_top: bool,
    /// Show the floating player as its own window in the taskbar and Alt+Tab.
    pub show_in_taskbar: bool,
    pub click_through: bool,
    pub opacity: f32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub mode: String,     // "compact" | "lyrics" | "full" | "vinyl" | "typo"
    pub backdrop: String, // "css" | "acrylic" | "mica"
    pub visible: bool,
    /// Last size (logical px) the player had in each mode; `None` = use the mode's default size.
    pub sizes: ModeSizes,
    /// Last screen position (physical px) the player had in each mode.
    pub positions: ModePositions,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModePositions {
    pub compact: Option<(i32, i32)>,
    pub lyrics: Option<(i32, i32)>,
    pub full: Option<(i32, i32)>,
    pub vinyl: Option<(i32, i32)>,
    pub typo: Option<(i32, i32)>,
}

impl ModePositions {
    pub fn get(&self, mode: &str) -> Option<(i32, i32)> {
        match mode {
            "compact" => self.compact,
            "full" => self.full,
            "vinyl" => self.vinyl,
            "typo" => self.typo,
            _ => self.lyrics,
        }
    }
    pub fn set(&mut self, mode: &str, pos: (i32, i32)) {
        match mode {
            "compact" => self.compact = Some(pos),
            "full" => self.full = Some(pos),
            "vinyl" => self.vinyl = Some(pos),
            "typo" => self.typo = Some(pos),
            _ => self.lyrics = Some(pos),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeSizes {
    pub compact: Option<(u32, u32)>,
    pub lyrics: Option<(u32, u32)>,
    pub full: Option<(u32, u32)>,
    pub vinyl: Option<(u32, u32)>,
    pub typo: Option<(u32, u32)>,
}

impl ModeSizes {
    pub fn get(&self, mode: &str) -> Option<(u32, u32)> {
        match mode {
            "compact" => self.compact,
            "full" => self.full,
            "vinyl" => self.vinyl,
            "typo" => self.typo,
            _ => self.lyrics,
        }
    }
    pub fn set(&mut self, mode: &str, size: (u32, u32)) {
        match mode {
            "compact" => self.compact = Some(size),
            "full" => self.full = Some(size),
            "vinyl" => self.vinyl = Some(size),
            "typo" => self.typo = Some(size),
            _ => self.lyrics = Some(size),
        }
    }
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self { always_on_top: true, show_in_taskbar: true, click_through: false, opacity: 1.0, x: None, y: None, width: 460, height: 260, mode: "lyrics".into(), backdrop: "css".into(), visible: false, sizes: ModeSizes::default(), positions: ModePositions::default() }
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
    /// Cycles the floating player through compact / lyrics / full.
    pub shortcut_cycle_mode: String,
    /// "local" (own player) or "system" (follow the Windows now-playing session, e.g. Spotify).
    pub source: String,
    /// Look for a new version a few seconds after start (you still choose when to install).
    pub check_updates: bool,
}

impl Default for General {
    fn default() -> Self {
        Self { start_with_windows: false, minimize_to_tray: true, launch_minimized: false, shortcut_toggle: "Ctrl+Alt+L".into(), shortcut_play_pause: "Ctrl+Alt+P".into(), shortcut_cycle_mode: "Ctrl+Alt+M".into(), source: "local".into(), check_updates: true }
    }
}

/// Lyrics behaviour, independent of the visual style (which lives in `appearance`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsSettings {
    /// Highlight word by word when the lyrics carry word timing (enhanced LRC / TTML).
    pub word_by_word: bool,
    /// Lines without word timing get estimated word times (spread by word length) so word-by-word styles work everywhere.
    pub estimate_words: bool,
    /// Click a line to jump to it.
    pub click_to_seek: bool,
    /// Show backing vocals "(ooh)" small under their line.
    pub background_vocals: bool,
    /// Put second singers of a duet on the opposite side (only when the source tells who sings).
    pub duet_alignment: bool,
    /// Show animated dots during instrumental gaps (4 s or longer).
    pub instrumental_dots: bool,
    /// Lines further from the current one get progressively blurrier and fainter.
    pub distance_falloff: bool,
    /// Extra blur per step of distance, in px (0..4).
    pub falloff_blur: f32,
    /// Turn off line gliding, lift and glow animations (highlighting still follows the song).
    pub reduce_motion: bool,
    /// Never blur lyric lines (cheaper on weak GPUs).
    pub reduce_blur: bool,
}

impl Default for LyricsSettings {
    fn default() -> Self {
        Self { word_by_word: true, estimate_words: true, click_to_seek: true, background_vocals: true, duet_alignment: true, instrumental_dots: true, distance_falloff: true, falloff_blur: 1.0, reduce_motion: false, reduce_blur: false }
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
    /// Floating player look (the key is `appearance` for compatibility with older settings files).
    pub appearance: Appearance,
    /// Main menu window look.
    pub main: MainAppearance,
    pub window: WindowSettings,
    pub general: General,
    pub providers: ProviderSettings,
    pub library: LibrarySettings,
    /// How lyrics behave (separate from how they look).
    pub lyrics: LyricsSettings,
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
        self.lyrics.falloff_blur = clamp(self.lyrics.falloff_blur, 0.0, 4.0, 1.0);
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
        a.lyric_style = one_of(&a.lyric_style, &["rise_glow", "shimmer", "word_lift", "plain_sweep", "rise_word", "bubbly"], &d.lyric_style);

        a.bg_mode = one_of(&a.bg_mode, &["solid", "custom_gradient", "album_gradient"], &d.bg_mode);
        a.gradient_from = safe_color(&a.gradient_from, &d.gradient_from);
        a.gradient_to = safe_color(&a.gradient_to, &d.gradient_to);
        a.gradient_angle = clamp(a.gradient_angle, 0.0, 360.0, d.gradient_angle);
        a.inactive_opacity = clamp(a.inactive_opacity, 0.1, 1.0, d.inactive_opacity);
        a.inactive_blur = clamp(a.inactive_blur, 0.0, 8.0, d.inactive_blur);
        a.highlight = clamp(a.highlight, 0.0, 1.0, d.highlight);
        a.timeline_color = safe_color(&a.timeline_color, &d.timeline_color);
        a.button_color = safe_color(&a.button_color, &d.button_color);
        let dm = ModeStyles::default();
        a.modes.compact.sanitize(&dm.compact);
        a.modes.lyrics.sanitize(&dm.lyrics);
        a.modes.full.sanitize(&dm.full);
        a.modes.vinyl.sanitize(&dm.vinyl);
        a.vinyl.sanitize(&VinylLook::default());
        a.typography.sanitize(&TypoLook::default());

        let md = MainAppearance::default();
        let m = &mut self.main;
        m.theme = one_of(&m.theme, &["dark", "amoled", "light"], &md.theme);
        m.accent = safe_color(&m.accent, &md.accent);
        m.accent_2 = safe_color(&m.accent_2, &md.accent_2);
        m.gradient_from = safe_color(&m.gradient_from, &md.gradient_from);
        m.gradient_to = safe_color(&m.gradient_to, &md.gradient_to);
        m.gradient_angle = clamp(m.gradient_angle, 0.0, 360.0, md.gradient_angle);
        m.blur = clamp(m.blur, 0.0, 60.0, md.blur);

        let w = &mut self.window;
        let fix = |o: &mut Option<(u32, u32)>| {
            if let Some((a, b)) = o {
                *o = Some(((*a).clamp(240, 4000), (*b).clamp(100, 3000)));
            }
        };
        fix(&mut w.sizes.compact);
        fix(&mut w.sizes.lyrics);
        fix(&mut w.sizes.full);
        fix(&mut w.sizes.vinyl);
        fix(&mut w.sizes.typo);
        w.opacity = clamp(w.opacity, 0.2, 1.0, 1.0);
        w.width = w.width.clamp(240, 4000);
        w.height = w.height.clamp(120, 3000);
        w.mode = one_of(&w.mode, &["compact", "lyrics", "full", "vinyl", "typo"], "lyrics");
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
        // Files from before 0.4.0 have no per-mode text styles / separate main-menu look: derive them from the old values.
        if let Ok(raw) = fs::read_to_string(path).map(|t| serde_json::from_str::<serde_json::Value>(&t).unwrap_or_default()) {
            s.migrate_legacy(&raw);
        }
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

    fn migrate_legacy(&mut self, raw: &serde_json::Value) {
        let ap = raw.get("appearance");
        if ap.is_some_and(|a| a.is_object() && a.get("modes").is_none()) {
            self.appearance.modes = ModeStyles::from_legacy(&self.appearance);
        }
        if ap.is_some_and(|a| a.is_object()) && raw.get("main").is_none() {
            self.main.theme = if self.appearance.theme == "light" { "light".into() } else { "dark".into() };
            self.main.accent = self.appearance.accent.clone();
            self.main.blur = self.appearance.blur;
        }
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
    fn vinyl_look_defaults_and_clamps() {
        let mut s: Settings = serde_json::from_str(r#"{"appearance":{"modes":{},"vinyl":{"background":"evil","spin_seconds":0.1,"disc_size":9,"sheen":false}}}"#).unwrap();
        s.sanitize();
        assert_eq!(s.appearance.vinyl.background, "album");
        assert_eq!(s.appearance.vinyl.spin_seconds, 3.0);
        assert_eq!(s.appearance.vinyl.disc_size, 1.3);
        assert!(!s.appearance.vinyl.sheen && s.appearance.vinyl.show_needle);
        assert_eq!(s.appearance.modes.vinyl.align, "left");
    }

    #[test]
    fn typography_defaults_and_clamps() {
        let mut s: Settings = serde_json::from_str(r#"{"appearance":{"modes":{},"typography":{"layout":"evil","tilt":99,"size":0,"weight":1,"highlight_count":9,"bg_fps":17,"bg_custom":"javascript:x","speed":-5,"sway":50,"sway_seconds":0,"exit":"up"}}}"#).unwrap();
        s.sanitize();
        let t = &s.appearance.typography;
        assert_eq!(t.layout, "auto");
        assert_eq!(t.tilt, 12.0);
        assert_eq!(t.size, 0.5);
        assert_eq!(t.weight, 400);
        assert_eq!(t.highlight_count, 4);
        assert_eq!(t.bg_fps, 30);
        assert_eq!(t.bg_custom, TypoLook::default().bg_custom);
        assert_eq!(t.speed, 0.5);
        assert_eq!(t.exit, "up");
        assert_eq!(t.sway, 8.0);
        assert_eq!(t.sway_seconds, 2.0);
        assert!(t.intro_title);
        assert!(t.ripples && t.motion_blur);
    }

    #[test]
    fn typo_mode_is_valid_and_remembers_size() {
        let mut s: Settings = serde_json::from_str(r#"{"window":{"mode":"typo"}}"#).unwrap();
        s.window.sizes.set("typo", (1, 99999));
        s.window.positions.set("typo", (7, 8));
        s.sanitize();
        assert_eq!(s.window.mode, "typo");
        assert_eq!(s.window.sizes.get("typo"), Some((240, 3000)));
        assert_eq!(s.window.positions.get("typo"), Some((7, 8)));
    }

    #[test]
    fn vinyl_mode_is_valid_and_remembers_size() {
        let mut s: Settings = serde_json::from_str(r#"{"window":{"mode":"vinyl"}}"#).unwrap();
        s.window.sizes.set("vinyl", (1, 99999));
        s.window.positions.set("vinyl", (5, 6));
        s.sanitize();
        assert_eq!(s.window.mode, "vinyl");
        assert_eq!(s.window.sizes.get("vinyl"), Some((240, 3000)));
        assert_eq!(s.window.positions.get("vinyl"), Some((5, 6)));
        assert_eq!(s.window.sizes.get("lyrics"), None);
    }

    #[test]
    fn lyrics_settings_default_and_clamp() {
        let mut s: Settings = serde_json::from_str(r#"{"lyrics":{"click_to_seek":false,"falloff_blur":99}}"#).unwrap();
        assert!(!s.lyrics.click_to_seek && s.lyrics.word_by_word);
        s.sanitize();
        assert_eq!(s.lyrics.falloff_blur, 4.0);
        s.lyrics.falloff_blur = f32::NAN;
        s.sanitize();
        assert_eq!(s.lyrics.falloff_blur, 1.0);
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

    #[test]
    fn old_file_gets_per_mode_styles_and_separate_main_look() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        fs::write(&p, r##"{"appearance":{"theme":"light","accent":"#112233","font_size":30.0,"font_weight":500,"align":"left","line_spacing":2.0}}"##).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.appearance.modes.lyrics.font_size, 30.0);
        assert_eq!(l.appearance.modes.compact.font_size, 18.0);
        assert_eq!(l.appearance.modes.full.font_size, 24.0);
        assert_eq!(l.appearance.modes.compact.font_weight, 500);
        assert_eq!(l.appearance.modes.full.align, "left");
        assert_eq!((l.main.theme.as_str(), l.main.accent.as_str()), ("light", "#112233"));
        // Once saved in the new format, nothing is re-derived.
        let mut n = l.clone();
        n.appearance.modes.compact.font_size = 12.0;
        n.main.theme = "amoled".into();
        n.save(&p).unwrap();
        let again = Settings::load(&p);
        assert_eq!(again.appearance.modes.compact.font_size, 12.0);
        assert_eq!(again.main.theme, "amoled");
    }

    #[test]
    fn new_fields_are_sanitized_and_sizes_roundtrip() {
        let mut s = Settings::default();
        s.appearance.bg_mode = "rainbow".into();
        s.appearance.gradient_from = "url(x)".into();
        s.appearance.modes.compact.font_size = 500.0;
        s.main.theme = "neon".into();
        s.main.gradient_to = "red".into();
        s.window.sizes.set("compact", (1, 99999));
        s.window.sizes.set("full", (600, 700));
        s.sanitize();
        assert_eq!(s.appearance.bg_mode, "solid");
        assert_eq!(s.appearance.gradient_from, "#1b1f3a");
        assert_eq!(s.appearance.modes.compact.font_size, 72.0);
        assert_eq!(s.main.theme, "dark");
        assert_eq!(s.main.gradient_to, "#3a1f4a");
        assert_eq!(s.window.sizes.get("compact"), Some((240, 3000)));
        assert_eq!(s.window.sizes.get("full"), Some((600, 700)));
        assert_eq!(s.window.sizes.get("lyrics"), None);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p).window.sizes.get("full"), Some((600, 700)));
    }

    #[test]
    fn highlight_settings_clamped_and_positions_roundtrip() {
        let mut s = Settings::default();
        s.appearance.inactive_opacity = 0.0;
        s.appearance.inactive_blur = 99.0;
        s.appearance.highlight = f32::NAN;
        s.main.accent_2 = "pink".into();
        s.window.positions.set("full", (-20, 40));
        s.sanitize();
        assert_eq!(s.appearance.inactive_opacity, 0.1);
        assert_eq!(s.appearance.inactive_blur, 8.0);
        assert_eq!(s.appearance.highlight, 0.7);
        assert_eq!(s.main.accent_2, "#b08cff");
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        s.save(&p).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.window.positions.get("full"), Some((-20, 40)));
        assert_eq!(l.window.positions.get("compact"), None);
    }

    #[test]
    fn control_colors_are_validated() {
        let mut s = Settings::default();
        s.appearance.timeline_color = "#ff0066".into();
        s.appearance.button_color = "red; x:y".into();
        s.sanitize();
        assert_eq!(s.appearance.timeline_color, "#ff0066");
        assert_eq!(s.appearance.button_color, "#7c8cff");
    }
}
