//! Lyrics lookup for the current track: local LRC -> cache -> providers.

use crate::state::{AppState, LyricsUpdate};
use glasslyrics_core::lrc::parse_lrc;
use glasslyrics_core::model::{Lyrics, SyncKind, TrackMeta, TrackQuery};
use glasslyrics_core::engine::FindOutcome;
use glasslyrics_library as library;
use std::path::Path;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};

/// Versions found for the current track by the "wrong lyrics" button: (track key, versions, index shown).
static ALT: std::sync::Mutex<Option<(String, Vec<Lyrics>)>> = std::sync::Mutex::new(None);

fn same_version(a: &Lyrics, b: &Lyrics) -> bool {
    if a.source_url.is_some() && a.source_url == b.source_url {
        return true;
    }
    a.provider == b.provider && a.lines.len() == b.lines.len() && a.lines.first().map(|l| &l.text) == b.lines.first().map(|l| &l.text)
}

/// "Wrong lyrics": show the next version the providers returned for this track (wraps around). Returns a short message.
pub async fn next_version(app: &AppHandle) -> Result<String, String> {
    let st = app.state::<AppState>();
    let track = st.track.lock().unwrap().clone().ok_or("Open a track first.")?;
    let key = format!("{}|{}|{:?}", track.title, track.artist, track.duration_secs);
    let cached = ALT.lock().unwrap().as_ref().filter(|(k, _)| *k == key).map(|(_, v)| v.clone());
    let versions = match cached {
        Some(v) => v,
        None => {
            let (cands, errors) = st.engine.read().await.search_all(&query_for(&track)).await;
            let mut v: Vec<Lyrics> = Vec::new();
            for c in cands {
                if !v.iter().any(|x| same_version(x, &c.lyrics)) {
                    v.push(c.lyrics);
                }
            }
            if v.is_empty() {
                return Err(if errors.is_empty() { "No other version found.".into() } else { "Lyrics providers could not be reached.".into() });
            }
            *ALT.lock().unwrap() = Some((key, v.clone()));
            v
        }
    };
    let current = st.lyrics.lock().unwrap().lyrics.clone();
    let shown = current.as_ref().and_then(|c| versions.iter().position(|v| same_version(v, c)));
    if versions.len() == 1 && shown == Some(0) {
        return Err("No other version found.".into());
    }
    let next = match shown {
        Some(i) => (i + 1) % versions.len(),
        None => 0,
    };
    let chosen = versions[next].clone();
    apply_choice(app, chosen);
    Ok(format!("Version {} of {}", next + 1, versions.len()))
}

pub fn query_for(track: &library::TrackInfo) -> TrackQuery {
    TrackQuery { title: track.title.clone(), artist: track.artist.clone(), album: track.album.clone(), duration_secs: track.duration_secs, isrc: None }
}

pub fn set_update(app: &AppHandle, update: LyricsUpdate) {
    let st = app.state::<AppState>();
    *st.lyrics.lock().unwrap() = update.clone();
    let _ = app.emit("lyrics-update", update);
}

/// Build normalized lyrics from LRC text for a local track.
pub fn lyrics_from_lrc(text: &str, track: &library::TrackInfo, provider: &str, source: Option<String>) -> Result<Lyrics, String> {
    let parsed = parse_lrc(text).map_err(|e| e.to_string())?;
    Ok(Lyrics {
        meta: TrackMeta { title: track.title.clone(), artist: track.artist.clone(), album: track.album.clone(), duration_secs: track.duration_secs },
        provider: provider.into(),
        source_url: source,
        language: None,
        sync: parsed.sync,
        instrumental: false,
        lines: parsed.lines,
        credit: None,
    })
}

pub fn lyrics_from_ttml(text: &str, track: &library::TrackInfo, source: Option<String>) -> Result<Lyrics, String> {
    let parsed = glasslyrics_core::ttml::parse_ttml(text).map_err(|e| e.to_string())?;
    Ok(Lyrics {
        meta: TrackMeta { title: track.title.clone(), artist: track.artist.clone(), album: track.album.clone(), duration_secs: track.duration_secs },
        provider: "local-ttml".into(),
        source_url: source,
        language: None,
        sync: parsed.sync,
        instrumental: false,
        lines: parsed.lines,
        credit: None,
    })
}

fn is_current(app: &AppHandle, generation: u64) -> bool {
    app.state::<AppState>().generation.load(Ordering::SeqCst) == generation
}

pub async fn lookup_for_current(app: AppHandle, generation: u64) {
    let st = app.state::<AppState>();
    let Some(track) = st.track.lock().unwrap().clone() else { return };
    set_update(&app, LyricsUpdate::status("searching"));

    // 1. Sidecar files next to the audio always win: they are the user's own. A .ttml (word timing) is tried first.
    if track.has_lrc {
        if let Some(ttml) = library::sidecar_ttml(Path::new(&track.path)) {
            match library::read_lrc_file(&ttml).and_then(|t| lyrics_from_ttml(&t, &track, Some(ttml.to_string_lossy().into()))) {
                Ok(l) => {
                    if is_current(&app, generation) {
                        set_update(&app, LyricsUpdate { status: "found".into(), lyrics: Some(l), ..Default::default() });
                    }
                    return;
                }
                Err(e) => eprintln!("ignoring unusable sidecar TTML: {e}"),
            }
        }
        if let Some(lrc) = library::sidecar_lrc(Path::new(&track.path)) {
            match library::read_lrc_file(&lrc).and_then(|t| lyrics_from_lrc(&t, &track, "local-lrc", Some(lrc.to_string_lossy().into()))) {
                Ok(l) => {
                    if is_current(&app, generation) {
                        set_update(&app, LyricsUpdate { status: "found".into(), lyrics: Some(l), ..Default::default() });
                    }
                    return;
                }
                Err(e) => eprintln!("ignoring unusable sidecar LRC: {e}"),
            }
        }
    }

    if track.artist.trim().is_empty() {
        if is_current(&app, generation) {
            set_update(&app, LyricsUpdate { status: "none".into(), message: Some("This file has no artist tag. Use manual search.".into()), ..Default::default() });
        }
        return;
    }

    let q = query_for(&track);

    // 2. Cache (hits and recent misses).
    match st.cache.get(&q) {
        Some(glasslyrics_core::cache::CacheEntry::Hit(l)) => {
            if is_current(&app, generation) {
                set_update(&app, LyricsUpdate { status: "found".into(), lyrics: Some(*l), ..Default::default() });
            }
            return;
        }
        Some(glasslyrics_core::cache::CacheEntry::Miss) => {
            if is_current(&app, generation) {
                set_update(&app, LyricsUpdate { status: "none".into(), message: Some("No lyrics found recently. Use manual search to try again.".into()), ..Default::default() });
            }
            return;
        }
        None => {}
    }

    // 3. Providers.
    let result = st.engine.read().await.find(&q).await;
    if !is_current(&app, generation) {
        return;
    }
    let update = match result.outcome {
        FindOutcome::Auto(c) => {
            st.cache.put_hit(&q, &c.lyrics);
            LyricsUpdate { status: "found".into(), lyrics: Some(c.lyrics), errors: result.errors, ..Default::default() }
        }
        FindOutcome::NeedsChoice(cands) => LyricsUpdate {
            status: "choose".into(),
            candidates: cands,
            errors: result.errors,
            message: Some("No confident match. Pick the correct version.".into()),
            ..Default::default()
        },
        FindOutcome::NotFound => {
            // Only remember "not found" when every provider actually answered.
            if result.errors.is_empty() {
                st.cache.put_miss(&q);
            }
            let (status, message) = if result.errors.is_empty() { ("none", "No lyrics found.") } else { ("error", "Lyrics providers could not be reached.") };
            LyricsUpdate { status: status.into(), errors: result.errors, message: Some(message.into()), ..Default::default() }
        }
    };
    set_update(&app, update);
}

/// Called when the user picks a version or imports a file: remember it for this track.
pub fn apply_choice(app: &AppHandle, lyrics: Lyrics) {
    let st = app.state::<AppState>();
    if let Some(track) = st.track.lock().unwrap().clone() {
        st.cache.put_hit(&query_for(&track), &lyrics);
    }
    set_update(app, LyricsUpdate { status: "found".into(), lyrics: Some(lyrics), ..Default::default() });
}

#[allow(dead_code)]
pub fn sync_label(k: SyncKind) -> &'static str {
    match k {
        SyncKind::Word => "word",
        SyncKind::Line => "line",
        SyncKind::Plain => "plain",
        SyncKind::None => "none",
    }
}
