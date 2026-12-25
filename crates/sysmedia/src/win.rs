//! Windows implementation (Windows.Media.Control). Runs on the polling thread only.

use crate::{adjust_for_age, Artwork, Control, MediaSnapshot};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

const TICKS_PER_MS: i64 = 10_000;
/// 100-ns ticks between 1601-01-01 (Windows epoch) and 1970-01-01.
const EPOCH_DIFF_TICKS: i64 = 116_444_736_000_000_000;

pub fn init() {
    // Multithreaded apartment so blocking on async operations is safe on this dedicated thread.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

thread_local! {
    /// The session manager is requested once per polling thread and reused: it keeps itself up to date, and
    /// asking Windows for a new one every second (as earlier versions did) is wasted cross-process work.
    static MANAGER: std::cell::RefCell<Option<GlobalSystemMediaTransportControlsSessionManager>> = const { std::cell::RefCell::new(None) };
}

fn current_session() -> windows::core::Result<Option<GlobalSystemMediaTransportControlsSession>> {
    let cached = MANAGER.with(|m| m.borrow().clone());
    let manager = match cached {
        Some(m) => m,
        None => {
            let m = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
            MANAGER.with(|c| *c.borrow_mut() = Some(m.clone()));
            m
        }
    };
    match manager.GetCurrentSession() {
        Ok(s) => Ok(Some(s)),
        Err(_) => {
            // No session, or the cached manager went stale: drop it so the next poll asks Windows again.
            MANAGER.with(|c| *c.borrow_mut() = None);
            Ok(None)
        }
    }
}

// ---- Windows master volume (the volume of the default playback device) ----
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};

fn with_endpoint<T>(f: impl FnOnce(&IAudioEndpointVolume) -> windows::core::Result<T>) -> windows::core::Result<T> {
    unsafe {
        // On a thread that already has COM (e.g. the UI thread) this reports "changed mode"; COM still works.
        let owned = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let vol: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            f(&vol)
        })();
        if owned {
            CoUninitialize();
        }
        res
    }
}

pub fn master_volume() -> windows::core::Result<f32> {
    with_endpoint(|v| unsafe { v.GetMasterVolumeLevelScalar() })
}

pub fn set_master_volume(level: f32) -> windows::core::Result<()> {
    with_endpoint(|v| unsafe { v.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null()) })
}

fn now_ticks() -> i64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (d.as_nanos() / 100) as i64 + EPOCH_DIFF_TICKS
}

/// `Ok(None)` = no media session (or nothing with a title) right now.
pub fn poll() -> windows::core::Result<Option<MediaSnapshot>> {
    let Some(session) = current_session()? else { return Ok(None) };
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = props.Title()?.to_string();
    if title.trim().is_empty() {
        return Ok(None);
    }
    let artist = props.Artist()?.to_string();
    let album = props.AlbumTitle().map(|a| a.to_string()).unwrap_or_default();
    let app_id = session.SourceAppUserModelId().map(|a| a.to_string()).unwrap_or_default();

    let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;

    let tl = session.GetTimelineProperties()?;
    let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
    let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
    let position = tl.Position().map(|t| t.Duration).unwrap_or(0);
    let last_updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);

    let duration_ms = ((end - start) > 0).then(|| ((end - start) / TICKS_PER_MS) as u64);
    let age_ms = if last_updated > 0 { (now_ticks() - last_updated) / TICKS_PER_MS } else { 0 };
    let position_ms = adjust_for_age((position - start) / TICKS_PER_MS, age_ms, playing, duration_ms);

    Ok(Some(MediaSnapshot { app_id, title, artist, album, playing, position_ms, duration_ms, captured: Instant::now(), artwork: None }))
}

pub fn control(c: Control) -> windows::core::Result<()> {
    let Some(session) = current_session()? else { return Ok(()) };
    let op = match c {
        Control::TogglePlay => session.TryTogglePlayPauseAsync()?,
        Control::Next => session.TrySkipNextAsync()?,
        Control::Previous => session.TrySkipPreviousAsync()?,
        Control::Seek(ms) => session.TryChangePlaybackPositionAsync((ms as i64).saturating_mul(TICKS_PER_MS))?,
    };
    let _ = op.join()?;
    Ok(())
}

/// Cover image of the current session. Capped at 8 MB so a broken app cannot make us allocate a lot.
pub fn thumbnail() -> windows::core::Result<Option<Artwork>> {
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    let Some(session) = current_session()? else { return Ok(None) };
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let Ok(thumb) = props.Thumbnail() else { return Ok(None) };
    let stream = thumb.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > MAX_BYTES {
        return Ok(None);
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size as u32)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    let mime = stream.ContentType().map(|c| c.to_string()).unwrap_or_default();
    Ok(Some(Artwork { mime, bytes }))
}
