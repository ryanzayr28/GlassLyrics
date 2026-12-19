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

fn current_session() -> windows::core::Result<Option<GlobalSystemMediaTransportControlsSession>> {
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
    Ok(manager.GetCurrentSession().ok())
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
