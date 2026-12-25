//! LRC parsing with input validation. Supports line timestamps, multiple
//! timestamps per line, the `[offset:]` tag and enhanced `<mm:ss.xx>` word tags.

use crate::model::{LyricLine, SyncKind, WordTiming};

pub const MAX_LRC_BYTES: usize = 1_000_000;
pub const MAX_LRC_LINES: usize = 20_000;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum LrcError {
    #[error("LRC data is larger than {MAX_LRC_BYTES} bytes")]
    TooLarge,
    #[error("LRC data contains more than {MAX_LRC_LINES} lines")]
    TooManyLines,
    #[error("no lyric text found")]
    Empty,
}

pub struct ParsedLrc {
    pub sync: SyncKind,
    pub lines: Vec<LyricLine>,
}

/// Parse `mm:ss`, `mm:ss.x`, `mm:ss.xx` or `mm:ss.xxx` into milliseconds.
fn parse_timestamp(s: &str) -> Option<u64> {
    let (min, rest) = s.split_once(':')?;
    let (sec, frac) = match rest.split_once(['.', ':']) {
        Some((s, f)) => (s, f),
        None => (rest, ""),
    };
    let min: u64 = min.trim().parse().ok()?;
    let sec: u64 = sec.trim().parse().ok()?;
    if sec >= 60 || min > 9999 {
        return None;
    }
    let frac = frac.trim();
    let ms = if frac.is_empty() {
        0
    } else if frac.len() <= 3 && frac.bytes().all(|b| b.is_ascii_digit()) {
        let v: u64 = frac.parse().ok()?;
        v * 10u64.pow(3 - frac.len() as u32)
    } else {
        return None;
    };
    Some(min * 60_000 + sec * 1000 + ms)
}

/// Parse the leading `[..]` tags of a line. Returns timestamps and the remainder.
fn take_time_tags(mut line: &str) -> (Vec<u64>, &str) {
    let mut times = Vec::new();
    loop {
        let t = line.trim_start();
        let Some(inner) = t.strip_prefix('[') else { break };
        let Some(end) = inner.find(']') else { break };
        match parse_timestamp(&inner[..end]) {
            Some(ms) => {
                times.push(ms);
                line = &inner[end + 1..];
            }
            None => break,
        }
    }
    (times, line)
}

/// Split enhanced-LRC text on `<mm:ss.xx>` tags. Returns `None` if there are none.
fn parse_words(text: &str, line_start: u64) -> Option<Vec<WordTiming>> {
    if !text.contains('<') {
        return None;
    }
    let mut starts: Vec<(u64, String)> = Vec::new();
    let mut cur_time: Option<u64> = None;
    let mut buf = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let (before, after) = rest.split_at(open);
        buf.push_str(before);
        match after.find('>') {
            Some(close) => match parse_timestamp(&after[1..close]) {
                Some(ms) => {
                    if let Some(t) = cur_time.take() {
                        starts.push((t, std::mem::take(&mut buf)));
                    } else if !buf.trim().is_empty() {
                        starts.push((line_start, std::mem::take(&mut buf)));
                    } else {
                        buf.clear();
                    }
                    cur_time = Some(ms);
                    rest = &after[close + 1..];
                }
                None => {
                    buf.push('<');
                    rest = &after[1..];
                }
            },
            None => {
                buf.push_str(after);
                rest = "";
            }
        }
    }
    buf.push_str(rest);
    if let Some(t) = cur_time {
        starts.push((t, buf));
    }
    let starts: Vec<_> = starts.into_iter().filter(|(_, w)| !w.trim().is_empty()).collect();
    if starts.is_empty() {
        return None;
    }
    let mut words = Vec::with_capacity(starts.len());
    for i in 0..starts.len() {
        let end = starts.get(i + 1).map(|n| n.0).unwrap_or(starts[i].0 + 500);
        words.push(WordTiming { start_ms: starts[i].0, end_ms: end.max(starts[i].0), text: starts[i].1.clone() });
    }
    Some(words)
}

pub fn parse_lrc(input: &str) -> Result<ParsedLrc, LrcError> {
    if input.len() > MAX_LRC_BYTES {
        return Err(LrcError::TooLarge);
    }
    let input = input.trim_start_matches('\u{feff}');
    let mut offset: i64 = 0;
    let mut synced: Vec<LyricLine> = Vec::new();
    let mut plain: Vec<LyricLine> = Vec::new();
    let mut any_word = false;

    for (n, raw) in input.lines().enumerate() {
        if n >= MAX_LRC_LINES {
            return Err(LrcError::TooManyLines);
        }
        let raw = raw.trim_end();
        let (times, text) = take_time_tags(raw);
        if times.is_empty() {
            let t = raw.trim();
            if let Some(v) = t.strip_prefix("[offset:").and_then(|r| r.strip_suffix(']')) {
                offset = v.trim().parse().unwrap_or(0);
            } else if t.starts_with('[') && t.ends_with(']') && t.contains(':') {
                // metadata tag such as [ti:..], [ar:..]
            } else if !t.is_empty() {
                plain.push(LyricLine::new(None, None, t.to_string(), vec![]));
            }
            continue;
        }
        for &t in &times {
            let words = parse_words(text, t);
            let (line_text, words) = match words {
                Some(w) => {
                    any_word = true;
                    (w.iter().map(|x| x.text.as_str()).collect::<String>().trim().to_string(), w)
                }
                None => (text.trim().to_string(), vec![]),
            };
            let mut line = LyricLine::new(Some(t), None, line_text, words);
            crate::ttml::split_background(&mut line);
            synced.push(line);
        }
    }

    if !synced.is_empty() {
        let shift = |v: u64| -> u64 { (v as i64 - offset).max(0) as u64 };
        for l in &mut synced {
            l.start_ms = l.start_ms.map(shift);
            for w in &mut l.words {
                w.start_ms = shift(w.start_ms);
                w.end_ms = shift(w.end_ms);
            }
        }
        synced.sort_by_key(|l| l.start_ms);
        for i in 0..synced.len() {
            let next = synced.get(i + 1).and_then(|n| n.start_ms);
            synced[i].end_ms = next.or(synced[i].start_ms.map(|s| s + 5000));
        }
        if synced.iter().all(|l| l.text.is_empty()) {
            return Err(LrcError::Empty);
        }
        Ok(ParsedLrc { sync: if any_word { SyncKind::Word } else { SyncKind::Line }, lines: synced })
    } else if !plain.is_empty() {
        Ok(ParsedLrc { sync: SyncKind::Plain, lines: plain })
    } else {
        Err(LrcError::Empty)
    }
}

/// Plain lyrics (one line of text per line, no timestamps).
pub fn plain_lines(text: &str) -> Vec<LyricLine> {
    text.lines()
        .map(|l| l.trim_end())
        .map(|l| LyricLine::new(None, None, l.to_string(), vec![]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps() {
        assert_eq!(parse_timestamp("01:02.50"), Some(62_500));
        assert_eq!(parse_timestamp("00:00.005"), Some(5));
        assert_eq!(parse_timestamp("00:07"), Some(7000));
        assert_eq!(parse_timestamp("00:61.00"), None);
        assert_eq!(parse_timestamp("ti:Song"), None);
    }

    #[test]
    fn line_sync_sorted_with_multiple_tags_and_offset() {
        let src = "[ti:Test]\n[offset:500]\n[00:10.00][00:30.00]Chorus\n[00:05.00]Intro\n";
        let p = parse_lrc(src).unwrap();
        assert_eq!(p.sync, SyncKind::Line);
        let starts: Vec<_> = p.lines.iter().map(|l| l.start_ms.unwrap()).collect();
        assert_eq!(starts, vec![4500, 9500, 29500]);
        assert_eq!(p.lines[0].text, "Intro");
        assert_eq!(p.lines[0].end_ms, Some(9500));
    }

    #[test]
    fn word_sync() {
        let p = parse_lrc("[00:01.00]<00:01.00>Hello <00:01.50>world\n").unwrap();
        assert_eq!(p.sync, SyncKind::Word);
        let l = &p.lines[0];
        assert_eq!(l.text, "Hello world");
        assert_eq!(l.words.len(), 2);
        assert_eq!((l.words[0].start_ms, l.words[0].end_ms), (1000, 1500));
        assert_eq!(l.words[1].start_ms, 1500);
    }

    #[test]
    fn plain_fallback_and_empty() {
        let p = parse_lrc("la la\nlo lo\n").unwrap();
        assert_eq!(p.sync, SyncKind::Plain);
        assert_eq!(p.lines.len(), 2);
        assert_eq!(parse_lrc("[ar:x]\n\n").err(), Some(LrcError::Empty));
    }

    #[test]
    fn size_limits() {
        let big = "a".repeat(MAX_LRC_BYTES + 1);
        assert_eq!(parse_lrc(&big).err(), Some(LrcError::TooLarge));
        let many = "[00:01.00]x\n".repeat(MAX_LRC_LINES + 1);
        assert_eq!(parse_lrc(&many).err(), Some(LrcError::TooManyLines));
    }
}
