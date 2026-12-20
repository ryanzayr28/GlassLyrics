//! Position -> active line/word. Pure function of the player's reported position,
//! so seeking, pausing and track changes are correct by construction.

use crate::model::{LyricLine, Lyrics, SyncKind};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SyncState {
    pub line: Option<usize>,
    pub word: Option<usize>,
    /// 0.0..=1.0 progress through the active word (or line when no words).
    pub progress: f32,
}

pub struct SyncEngine {
    starts: Vec<u64>,
    lines: Vec<LyricLine>,
    kind: SyncKind,
}

impl SyncEngine {
    pub fn new(lyrics: &Lyrics) -> Self {
        let synced = matches!(lyrics.sync, SyncKind::Line | SyncKind::Word);
        let lines: Vec<LyricLine> = if synced {
            lyrics.lines.iter().filter(|l| l.start_ms.is_some()).cloned().collect()
        } else {
            lyrics.lines.clone()
        };
        let starts = if synced { lines.iter().map(|l| l.start_ms.unwrap_or(0)).collect() } else { vec![] };
        Self { starts, lines, kind: if synced { lyrics.sync } else { SyncKind::Plain } }
    }

    pub fn is_synced(&self) -> bool {
        !self.starts.is_empty()
    }

    pub fn lines(&self) -> &[LyricLine] {
        &self.lines
    }

    /// `position_ms` must come from the audio player, not from a timer.
    pub fn state_at(&self, position_ms: u64) -> SyncState {
        if !self.is_synced() {
            return SyncState::default();
        }
        let idx = self.starts.partition_point(|&s| s <= position_ms);
        if idx == 0 {
            return SyncState::default();
        }
        let li = idx - 1;
        let line = &self.lines[li];
        let mut st = SyncState { line: Some(li), word: None, progress: 0.0 };
        if self.kind == SyncKind::Word && !line.words.is_empty() {
            let wi = line.words.partition_point(|w| w.start_ms <= position_ms).saturating_sub(1);
            let w = &line.words[wi];
            if position_ms >= w.start_ms {
                st.word = Some(wi);
                let span = w.end_ms.saturating_sub(w.start_ms).max(1);
                st.progress = ((position_ms - w.start_ms) as f32 / span as f32).clamp(0.0, 1.0);
            }
        } else if let (Some(s), Some(e)) = (line.start_ms, line.end_ms) {
            let span = e.saturating_sub(s).max(1);
            st.progress = ((position_ms.saturating_sub(s)) as f32 / span as f32).clamp(0.0, 1.0);
        }
        st
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lrc::parse_lrc;
    use crate::model::TrackMeta;

    fn lyrics(src: &str) -> Lyrics {
        let p = parse_lrc(src).unwrap();
        Lyrics { meta: TrackMeta::default(), provider: "t".into(), source_url: None, language: None, sync: p.sync, instrumental: false, lines: p.lines, credit: None }
    }

    #[test]
    fn line_lookup_and_seek() {
        let e = SyncEngine::new(&lyrics("[00:01.00]a\n[00:03.00]b\n[00:05.00]c\n"));
        assert_eq!(e.state_at(0).line, None);
        assert_eq!(e.state_at(999).line, None);
        assert_eq!(e.state_at(1000).line, Some(0));
        assert_eq!(e.state_at(4999).line, Some(1));
        assert_eq!(e.state_at(99_999).line, Some(2));
        // seeking backwards is just another lookup
        assert_eq!(e.state_at(3000).line, Some(1));
        assert!((e.state_at(2000).progress - 0.5).abs() < 0.01);
    }

    #[test]
    fn word_lookup() {
        let e = SyncEngine::new(&lyrics("[00:01.00]<00:01.00>Hel <00:02.00>lo <00:03.00>x\n"));
        let s = e.state_at(2500);
        assert_eq!((s.line, s.word), (Some(0), Some(1)));
        assert!((s.progress - 0.5).abs() < 0.01);
    }

    #[test]
    fn plain_has_no_active_line() {
        let e = SyncEngine::new(&lyrics("just\ntext\n"));
        assert!(!e.is_synced());
        assert_eq!(e.state_at(5000), SyncState::default());
        assert_eq!(e.lines().len(), 2);
    }
}
