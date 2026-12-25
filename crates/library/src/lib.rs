//! Local library: scan folders, read tags + artwork, find sidecar `.lrc` files.

use glasslyrics_core::lrc::MAX_LRC_BYTES;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::Accessor;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "wav", "m4a", "ogg"];
/// Safety valve so a huge/odd folder can't exhaust memory.
pub const MAX_SCAN_FILES: usize = 50_000;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TrackInfo {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<f64>,
    pub has_artwork: bool,
    pub has_lrc: bool,
}

pub fn is_audio(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

/// `song.flac` -> `song.lrc` next to it (case-insensitive extension).
pub fn sidecar_lrc(audio: &Path) -> Option<PathBuf> {
    sidecar(audio, "lrc")
}

/// `song.flac` -> `song.ttml` (word/syllable-timed lyrics) next to it.
pub fn sidecar_ttml(audio: &Path) -> Option<PathBuf> {
    sidecar(audio, "ttml")
}

fn sidecar(audio: &Path, ext: &str) -> Option<PathBuf> {
    let dir = audio.parent()?;
    let stem = audio.file_stem()?.to_string_lossy().to_lowercase();
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.extension().map(|e| e.eq_ignore_ascii_case(ext)).unwrap_or(false)
            && p.file_stem().map(|s| s.to_string_lossy().to_lowercase() == stem).unwrap_or(false)
    })
}

/// Read an LRC file as text with size validation (never executes or follows content).
pub fn read_lrc_file(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    if meta.len() as usize > MAX_LRC_BYTES {
        return Err("file too large for an LRC".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn read_track(path: &Path) -> Result<TrackInfo, String> {
    if !is_audio(path) {
        return Err("unsupported file type".into());
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let has_lrc = sidecar_lrc(path).is_some() || sidecar_ttml(path).is_some();
    let path_s = path.to_string_lossy().into_owned();

    // Unreadable tags must not make the track unplayable: fall back to the file name.
    match lofty::read_from_path(path) {
        Ok(tagged) => {
            let duration = tagged.properties().duration().as_secs_f64();
            let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
            let clean = |s: Option<std::borrow::Cow<'_, str>>| s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            Ok(TrackInfo {
                title: tag.and_then(|t| clean(t.title())).unwrap_or(stem),
                artist: tag.and_then(|t| clean(t.artist())).unwrap_or_default(),
                album: tag.and_then(|t| clean(t.album())),
                duration_secs: (duration > 0.0).then_some(duration),
                has_artwork: tag.map(|t| !t.pictures().is_empty()).unwrap_or(false),
                has_lrc,
                path: path_s,
            })
        }
        Err(_) => Ok(TrackInfo { path: path_s, title: stem, artist: String::new(), album: None, duration_secs: None, has_artwork: false, has_lrc }),
    }
}

/// Embedded artwork bytes + mime type, if any.
pub fn read_artwork(path: &Path) -> Option<(String, Vec<u8>)> {
    let tagged = lofty::read_from_path(path).ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let pic = tag.pictures().first()?;
    let mime = pic.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| "image/jpeg".into());
    Some((mime, pic.data().to_vec()))
}

/// Recursively list audio files (sorted by path). Symlinks are not followed.
pub fn scan_folders(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for f in folders {
        for entry in WalkDir::new(f).follow_links(false).into_iter().filter_map(Result::ok) {
            if entry.file_type().is_file() && is_audio(entry.path()) {
                out.push(entry.into_path());
                if out.len() >= MAX_SCAN_FILES {
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal valid 1-second 8kHz mono 8-bit WAV.
    fn wav() -> Vec<u8> {
        let data = vec![128u8; 8000];
        let mut v = Vec::new();
        v.extend(b"RIFF");
        v.extend((36 + data.len() as u32).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(8000u32.to_le_bytes());
        v.extend(8000u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(8u16.to_le_bytes());
        v.extend(b"data");
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    #[test]
    fn scan_filters_extensions_and_finds_sidecar() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("A Song.WAV"), wav()).unwrap();
        fs::write(d.path().join("a song.lrc"), "[00:01.00]hi").unwrap();
        fs::write(d.path().join("notes.txt"), "x").unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        fs::write(d.path().join("sub").join("b.mp3"), b"not really mp3").unwrap();
        let found = scan_folders(&[d.path().to_path_buf()]);
        assert_eq!(found.len(), 2);
        let wav_path = found.iter().find(|p| p.extension().unwrap().eq_ignore_ascii_case("wav")).unwrap();
        assert!(sidecar_lrc(wav_path).is_some());
    }

    #[test]
    fn reads_wav_duration_and_falls_back_to_filename() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("Untagged Track.wav");
        fs::write(&p, wav()).unwrap();
        let t = read_track(&p).unwrap();
        assert_eq!(t.title, "Untagged Track");
        assert!((t.duration_secs.unwrap() - 1.0).abs() < 0.05);
        assert!(!t.has_artwork);
        // Corrupt file with a valid extension is still listed, by file name.
        let bad = d.path().join("broken.mp3");
        fs::write(&bad, b"garbage").unwrap();
        let t = read_track(&bad).unwrap();
        assert_eq!(t.title, "broken");
        assert_eq!(t.duration_secs, None);
        assert!(read_track(&d.path().join("x.txt")).is_err());
    }

    #[test]
    fn lrc_size_limit() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("big.lrc");
        fs::write(&p, vec![b'a'; MAX_LRC_BYTES + 1]).unwrap();
        assert!(read_lrc_file(&p).is_err());
        let ok = d.path().join("ok.lrc");
        fs::write(&ok, "[00:01.00]x").unwrap();
        assert_eq!(read_lrc_file(&ok).unwrap(), "[00:01.00]x");
        fs::write(d.path().join("a.TTML"), "<tt/>").unwrap();
        assert!(sidecar_ttml(&d.path().join("a.mp3")).is_some());
    }
}
