//! Audio engine. One dedicated thread owns the output device and the player
//! (audio handles are not `Send` on every platform). While nothing is playing the
//! thread blocks on its command channel and uses no CPU; while playing it wakes a
//! few times per second only to notice the end of the track.

use rodio::{Decoder, Player, Source};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

const END_POLL: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Snapshot {
    pub loaded: bool,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub volume: f32,
}

enum Cmd {
    Load { path: PathBuf, autoplay: bool, reply: Sender<Result<Option<u64>, String>> },
    Play,
    Pause,
    Stop,
    Seek { ms: u64, reply: Sender<Result<(), String>> },
    Volume(f32),
    Query(Sender<Snapshot>),
}

/// Cheap handle; clone freely.
#[derive(Clone)]
pub struct AudioEngine {
    tx: Sender<Cmd>,
}

/// Open and probe a file. Seeking needs a known byte length, which `TryFrom<File>` sets.
pub fn open_decoder(path: &Path) -> Result<Decoder<std::io::BufReader<File>>, String> {
    let file = File::open(path).map_err(|e| format!("cannot open file: {e}"))?;
    Decoder::try_from(file).map_err(|e| format!("unsupported or corrupt audio: {e}"))
}

struct Output {
    #[cfg(feature = "playback")]
    sink: rodio::MixerDeviceSink,
}

impl Output {
    fn open() -> Result<Self, String> {
        #[cfg(feature = "playback")]
        {
            let sink = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| format!("no audio output device: {e}"))?;
            Ok(Self { sink })
        }
        #[cfg(not(feature = "playback"))]
        {
            Err("built without audio playback support".into())
        }
    }

    fn player(&self) -> Player {
        #[cfg(feature = "playback")]
        {
            Player::connect_new(self.sink.mixer())
        }
        #[cfg(not(feature = "playback"))]
        {
            unreachable!("Output::open fails without the playback feature")
        }
    }
}

struct State {
    out: Option<Output>,
    player: Option<Player>,
    duration_ms: Option<u64>,
    volume: f32,
    /// True once the user asked to play and the track has not finished.
    playing: bool,
}

impl State {
    fn snapshot(&self) -> Snapshot {
        match &self.player {
            Some(p) => Snapshot {
                loaded: true,
                playing: self.playing && !p.is_paused(),
                position_ms: p.get_pos().as_millis() as u64,
                duration_ms: self.duration_ms,
                volume: self.volume,
            },
            None => Snapshot { volume: self.volume, ..Default::default() },
        }
    }
}

impl AudioEngine {
    /// `on_end` runs on the audio thread when a track finishes by itself.
    pub fn spawn(on_end: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<Cmd>();
        std::thread::Builder::new()
            .name("glasslyrics-audio".into())
            .spawn(move || {
                let mut st = State { out: None, player: None, duration_ms: None, volume: 1.0, playing: false };
                loop {
                    let cmd = if st.playing {
                        match rx.recv_timeout(END_POLL) {
                            Ok(c) => Some(c),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        match rx.recv() {
                            Ok(c) => Some(c),
                            Err(_) => break,
                        }
                    };

                    let Some(cmd) = cmd else {
                        // Poll tick while playing: detect natural end of track.
                        if st.player.as_ref().map(|p| p.empty()).unwrap_or(false) && st.playing {
                            st.playing = false;
                            on_end();
                        }
                        continue;
                    };

                    match cmd {
                        Cmd::Load { path, autoplay, reply } => {
                            let _ = reply.send(load(&mut st, &path, autoplay));
                        }
                        Cmd::Play => {
                            if let Some(p) = &st.player {
                                if p.empty() {
                                    // Finished track: play requests restart is handled by the app via Load.
                                } else {
                                    p.play();
                                    st.playing = true;
                                }
                            }
                        }
                        Cmd::Pause => {
                            if let Some(p) = &st.player {
                                p.pause();
                            }
                            st.playing = false;
                        }
                        Cmd::Stop => {
                            st.player = None;
                            st.playing = false;
                            st.duration_ms = None;
                        }
                        Cmd::Seek { ms, reply } => {
                            let res = match &st.player {
                                Some(p) => p.try_seek(Duration::from_millis(ms)).map_err(|e| format!("seek failed: {e}")),
                                None => Err("nothing loaded".into()),
                            };
                            let _ = reply.send(res);
                        }
                        Cmd::Volume(v) => {
                            st.volume = v.clamp(0.0, 1.0);
                            if let Some(p) = &st.player {
                                p.set_volume(st.volume);
                            }
                        }
                        Cmd::Query(reply) => {
                            let _ = reply.send(st.snapshot());
                        }
                    }
                }
            })
            .expect("spawn audio thread");
        Self { tx }
    }

    /// Returns the track duration in ms when the decoder knows it.
    pub fn load(&self, path: &Path, autoplay: bool) -> Result<Option<u64>, String> {
        let (reply, rx) = mpsc::channel();
        self.tx.send(Cmd::Load { path: path.to_path_buf(), autoplay, reply }).map_err(|_| "audio thread stopped".to_string())?;
        rx.recv().map_err(|_| "audio thread stopped".to_string())?
    }

    pub fn play(&self) {
        let _ = self.tx.send(Cmd::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Cmd::Pause);
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }

    pub fn set_volume(&self, v: f32) {
        let _ = self.tx.send(Cmd::Volume(v));
    }

    pub fn seek_ms(&self, ms: u64) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.tx.send(Cmd::Seek { ms, reply }).map_err(|_| "audio thread stopped".to_string())?;
        rx.recv().map_err(|_| "audio thread stopped".to_string())?
    }

    /// The playback position reported here is the reference for lyric synchronization.
    pub fn snapshot(&self) -> Snapshot {
        let (reply, rx) = mpsc::channel();
        if self.tx.send(Cmd::Query(reply)).is_err() {
            return Snapshot::default();
        }
        rx.recv().unwrap_or_default()
    }
}

fn load(st: &mut State, path: &Path, autoplay: bool) -> Result<Option<u64>, String> {
    let decoder = open_decoder(path)?;
    let duration_ms = decoder.total_duration().map(|d| d.as_millis() as u64);
    if st.out.is_none() {
        st.out = Some(Output::open()?);
    }
    st.player = None; // stops the previous track
    let player = st.out.as_ref().expect("opened above").player();
    player.set_volume(st.volume);
    if !autoplay {
        player.pause();
    }
    player.append(decoder);
    st.player = Some(player);
    st.duration_ms = duration_ms;
    st.playing = autoplay;
    Ok(duration_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(seconds: u32) -> Vec<u8> {
        let data = vec![128u8; (8000 * seconds) as usize];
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
    fn decodes_wav_and_reports_duration() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.wav");
        std::fs::write(&p, wav_bytes(2)).unwrap();
        let dec = open_decoder(&p).unwrap();
        let ms = dec.total_duration().unwrap().as_millis();
        assert!((1990..=2010).contains(&(ms as i64)), "duration was {ms}");
    }

    #[test]
    fn rejects_garbage_and_missing_files() {
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("bad.mp3");
        std::fs::write(&bad, b"definitely not audio").unwrap();
        assert!(open_decoder(&bad).is_err());
        assert!(open_decoder(&d.path().join("missing.wav")).is_err());
    }

    #[test]
    fn engine_without_device_reports_error_not_panic() {
        // Only meaningful when built without a device (no `playback`); with it, a CI box
        // may or may not have a sound card, so just ensure the engine thread answers.
        let e = AudioEngine::spawn(|| {});
        let s = e.snapshot();
        assert!(!s.loaded && !s.playing);
        assert!(e.seek_ms(1000).is_err());
    }
}
