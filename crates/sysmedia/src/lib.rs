//! "System media" source: follows whatever app Windows reports as currently playing
//! (Spotify desktop, browsers, other players) through the system media transport controls.
//! It reads only title/artist/album/position/duration; it never touches the other app's audio or API.
//!
//! The thread is idle (blocked, zero CPU) unless the source is enabled; when enabled it polls once per second.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(feature = "winrt")]
mod win;

/// Cover image as published by the playing app (usually JPEG or PNG).
#[derive(Debug, PartialEq)]
pub struct Artwork {
    pub mime: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaSnapshot {
    pub app_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// Position at the moment `captured` was taken (already corrected for the session's update age).
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub captured: Instant,
    /// Fetched once per song (and retried a few times if the app publishes it late).
    pub artwork: Option<Arc<Artwork>>,
}

impl MediaSnapshot {
    /// Current position, extrapolated while playing and clamped to the duration.
    pub fn position_at(&self, now: Instant) -> u64 {
        let mut p = self.position_ms;
        if self.playing {
            p += now.saturating_duration_since(self.captured).as_millis() as u64;
        }
        match self.duration_ms {
            Some(d) if d > 0 => p.min(d),
            _ => p,
        }
    }
}

#[cfg(feature = "winrt")]
fn fetch_artwork() -> Option<Arc<Artwork>> {
    win::thumbnail().ok().flatten().map(Arc::new)
}
#[cfg(not(feature = "winrt"))]
fn fetch_artwork() -> Option<Arc<Artwork>> {
    None
}

/// Windows master volume (0..1) of the default playback device; `None` if unavailable (or not on Windows).
pub fn system_volume() -> Option<f32> {
    #[cfg(feature = "winrt")]
    {
        win::master_volume().ok()
    }
    #[cfg(not(feature = "winrt"))]
    {
        None
    }
}

/// Set the Windows master volume (0..1). Returns whether it was applied.
pub fn set_system_volume(level: f32) -> bool {
    #[cfg(feature = "winrt")]
    {
        win::set_master_volume(level).is_ok()
    }
    #[cfg(not(feature = "winrt"))]
    {
        let _ = level;
        false
    }
}

/// Same song? (Position/status changes do not count.)
pub fn same_track(a: &MediaSnapshot, b: &MediaSnapshot) -> bool {
    a.app_id == b.app_id && a.title == b.title && a.artist == b.artist
}

/// How long after a song change a duration equal to the previous song's is treated as stale.
pub const SETTLE_SECS: u64 = 4;

/// Windows publishes a new song's title before its timeline, so for a moment the duration can still be the previous
/// song's. Searching lyrics with that wrong length makes every candidate look like the wrong recording, so a duration
/// identical to the old one is hidden (`None`) until it changes or `SETTLE_SECS` have passed.
pub fn settle_duration(fresh: Option<u64>, old: Option<u64>, since_change: Duration) -> Option<u64> {
    if since_change < Duration::from_secs(SETTLE_SECS) && fresh.is_some() && fresh == old { None } else { fresh }
}

/// Windows reports the position as of `LastUpdatedTime`; bring it up to date while playing.
pub fn adjust_for_age(position_ms: i64, age_ms: i64, playing: bool, duration_ms: Option<u64>) -> u64 {
    let mut p = position_ms.max(0);
    if playing {
        // Ignore absurd ages (apps that never refresh the timestamp report 0 or very old values).
        if (0..=6 * 3600 * 1000).contains(&age_ms) {
            p += age_ms;
        }
    }
    let p = p as u64;
    match duration_ms {
        Some(d) if d > 0 => p.min(d),
        _ => p,
    }
}

/// A new reading that differs this much from where the last one predicted the song to be is sent on to the UI.
const DRIFT_RESYNC_MS: i64 = 450;

#[derive(Debug, Clone, Copy)]
pub enum Control {
    TogglePlay,
    Next,
    Previous,
    /// Ask the other app to jump to this position (best effort: the app may refuse).
    Seek(u64),
}

enum Msg {
    Enable(bool),
    Control(Control),
    Stop,
}

/// Cheap handle; clone freely.
#[derive(Clone)]
pub struct SysMedia {
    tx: Sender<Msg>,
    latest: Arc<Mutex<Option<MediaSnapshot>>>,
}

impl SysMedia {
    /// `on_change(snapshot, track_changed)` runs on the polling thread when the song changes
    /// (`true`), or when playing/paused changes or the position jumps, e.g. after a seek (`false`).
    /// It is also called with `None` when the session disappears.
    pub fn spawn(on_change: impl Fn(Option<MediaSnapshot>, bool) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<Msg>();
        let latest: Arc<Mutex<Option<MediaSnapshot>>> = Arc::new(Mutex::new(None));
        let shared = latest.clone();
        std::thread::Builder::new()
            .name("glasslyrics-sysmedia".into())
            .spawn(move || {
                #[cfg(feature = "winrt")]
                win::init();
                let mut enabled = false;
                let mut poll_now = false;
                // After pause/seek/skip the other app takes a moment to report the new state: poll fast for a short while.
                let mut fast_until: Option<Instant> = None;
                let mut art_tries = 0u8;
                let mut change_at: Option<(Instant, Option<u64>)> = None;
                loop {
                    let msg = if enabled && !poll_now {
                        let wait = if fast_until.is_some_and(|t| Instant::now() < t) { 120 } else { 1000 };
                        match rx.recv_timeout(Duration::from_millis(wait)) {
                            Ok(m) => Some(m),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        poll_now = false;
                        if enabled { None } else { rx.recv().ok().or_else(|| Some(Msg::Stop)) }
                    };
                    match msg {
                        Some(Msg::Stop) => break,
                        Some(Msg::Enable(e)) => {
                            enabled = e;
                            if e {
                                *shared.lock().unwrap() = None;
                                poll_now = true;
                            } else {
                                *shared.lock().unwrap() = None;
                            }
                            continue;
                        }
                        Some(Msg::Control(c)) => {
                            #[cfg(feature = "winrt")]
                            let _ = win::control(c);
                            #[cfg(not(feature = "winrt"))]
                            let _ = c;
                            poll_now = true; // show the effect quickly
                            fast_until = Some(Instant::now() + Duration::from_millis(1800));
                            continue;
                        }
                        None => {}
                    }
                    if !enabled {
                        continue;
                    }
                    #[cfg(feature = "winrt")]
                    let mut fresh = win::poll().unwrap_or(None);
                    #[cfg(not(feature = "winrt"))]
                    let mut fresh: Option<MediaSnapshot> = None;

                    let prev = shared.lock().unwrap().clone();
                    // Cover art: reuse it for the same song; otherwise fetch (a few retries, as some apps publish it late).
                    if let Some(f) = fresh.as_mut() {
                        match &prev {
                            Some(p) if same_track(p, f) => {
                                f.artwork = p.artwork.clone();
                                if f.artwork.is_none() && art_tries < 5 {
                                    art_tries += 1;
                                    f.artwork = fetch_artwork();
                                }
                            }
                            _ => {
                                art_tries = 1;
                                f.artwork = fetch_artwork();
                                // New song: remember when, and the old song's length, to spot a stale duration.
                                change_at = prev.as_ref().map(|p| (Instant::now(), p.duration_ms));
                            }
                        }
                        if let Some((t0, old)) = change_at {
                            if t0.elapsed() >= Duration::from_secs(SETTLE_SECS) {
                                change_at = None;
                            } else {
                                f.duration_ms = settle_duration(f.duration_ms, old, t0.elapsed());
                            }
                        }
                    }
                    let (changed, track_changed) = match (&prev, &fresh) {
                        (None, None) => (false, false),
                        (None, Some(_)) | (Some(_), None) => (true, true),
                        (Some(a), Some(b)) => {
                            let same = same_track(a, b);
                            let jumped = (a.position_at(b.captured) as i64 - b.position_ms as i64).abs() > DRIFT_RESYNC_MS;
                            let art_arrived = a.artwork.is_none() && b.artwork.is_some();
                            (!same || a.playing != b.playing || jumped || art_arrived || a.duration_ms != b.duration_ms, !same)
                        }
                    };
                    *shared.lock().unwrap() = fresh.clone();
                    if changed {
                        on_change(fresh, track_changed);
                    }
                }
            })
            .expect("spawn sysmedia thread");
        Self { tx, latest }
    }

    /// Turn polling on or off. Off means the thread sleeps and uses no CPU.
    pub fn set_enabled(&self, enabled: bool) {
        let _ = self.tx.send(Msg::Enable(enabled));
    }

    pub fn latest(&self) -> Option<MediaSnapshot> {
        self.latest.lock().unwrap().clone()
    }

    pub fn control(&self, c: Control) {
        let _ = self.tx.send(Msg::Control(c));
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(title: &str, playing: bool, pos: u64, dur: Option<u64>) -> MediaSnapshot {
        MediaSnapshot { app_id: "Spotify.exe".into(), title: title.into(), artist: "A".into(), album: String::new(), playing, position_ms: pos, duration_ms: dur, captured: Instant::now(), artwork: None }
    }

    #[test]
    fn extrapolates_only_while_playing_and_clamps() {
        let s = snap("t", true, 10_000, Some(12_000));
        assert_eq!(s.position_at(s.captured + Duration::from_millis(1000)), 11_000);
        assert_eq!(s.position_at(s.captured + Duration::from_secs(60)), 12_000);
        let p = snap("t", false, 10_000, Some(200_000));
        assert_eq!(p.position_at(p.captured + Duration::from_secs(5)), 10_000);
    }

    #[test]
    fn stale_duration_after_a_song_change_is_hidden_until_it_changes() {
        let old = Some(200_000);
        // Just after the change the timeline still reports the previous song's length -> hidden.
        assert_eq!(settle_duration(Some(200_000), old, Duration::from_secs(1)), None);
        // The new song's real length arrives -> used immediately.
        assert_eq!(settle_duration(Some(183_000), old, Duration::from_secs(1)), Some(183_000));
        // Unknown stays unknown.
        assert_eq!(settle_duration(None, old, Duration::from_secs(1)), None);
        // Two songs that really have the same length: accepted once the settle window has passed.
        assert_eq!(settle_duration(Some(200_000), old, Duration::from_secs(SETTLE_SECS + 1)), Some(200_000));
        // No previous song (first track): nothing to compare with.
        assert_eq!(settle_duration(Some(200_000), None, Duration::from_secs(1)), Some(200_000));
    }

    #[test]
    fn age_adjustment() {
        assert_eq!(adjust_for_age(5_000, 1_500, true, Some(100_000)), 6_500);
        assert_eq!(adjust_for_age(5_000, 1_500, false, Some(100_000)), 5_000);
        assert_eq!(adjust_for_age(5_000, -10, true, None), 5_000); // clock skew ignored
        assert_eq!(adjust_for_age(5_000, 99 * 3600 * 1000, true, None), 5_000); // stale timestamp ignored
        assert_eq!(adjust_for_age(99_000, 5_000, true, Some(100_000)), 100_000);
        assert_eq!(adjust_for_age(-5, 0, true, None), 0);
    }

    #[test]
    fn track_identity_ignores_position_and_status() {
        assert!(same_track(&snap("x", true, 1, None), &snap("x", false, 99, Some(5))));
        assert!(!same_track(&snap("x", true, 1, None), &snap("y", true, 1, None)));
    }

    #[test]
    fn thread_is_idle_and_shuts_down_without_a_windows_session() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let m = SysMedia::spawn(move |_, _| {
            c.fetch_add(1, Ordering::SeqCst);
        });
        m.set_enabled(true);
        std::thread::sleep(Duration::from_millis(1300));
        assert!(m.latest().is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 0); // nothing playing -> no callbacks
        m.set_enabled(false);
        m.shutdown();
    }
}
