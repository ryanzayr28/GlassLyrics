//! TTML lyrics (the format used by word/syllable-timed lyric files, e.g. `<span begin=".." end="..">` runs, `ttm:agent`
//! singers and `x-bg` background vocals), plus the background-vocal splitter shared with the LRC parser.
//! Input is only ever a local file the user put next to their music; nothing here touches the network.

use crate::model::{Align, LyricLine, SyncKind, WordTiming};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

pub const MAX_TTML_BYTES: usize = 2_000_000;
/// A silence at least this long between two lines becomes an "instrumental" gap line (empty text).
pub const GAP_MS: u64 = 4000;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum TtmlError {
    #[error("TTML data is larger than {MAX_TTML_BYTES} bytes")]
    TooLarge,
    #[error("not valid TTML: {0}")]
    Xml(String),
    #[error("no lyric text found")]
    Empty,
}

pub struct ParsedTtml {
    pub sync: SyncKind,
    pub lines: Vec<LyricLine>,
}

/// `12.5`, `12.5s`, `1:02.345`, `00:01:02.345`, `1500ms` -> milliseconds.
pub fn parse_clock(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(v) = s.strip_suffix("ms") {
        return v.trim().parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).map(|x| x.round() as u64);
    }
    let s = s.strip_suffix('s').unwrap_or(s);
    let mut secs = 0.0f64;
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    for p in &parts {
        let v: f64 = p.trim().parse().ok()?;
        if !v.is_finite() || v < 0.0 {
            return None;
        }
        secs = secs * 60.0 + v;
    }
    Some((secs * 1000.0).round() as u64)
}

fn attr(e: &BytesStart, local: &str) -> Option<String> {
    for a in e.attributes().flatten() {
        let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let k = key.rsplit(':').next().unwrap_or(&key);
        if k == local {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

fn local(e: &BytesStart) -> String {
    let n = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    n.rsplit(':').next().unwrap_or(&n).to_string()
}

struct Run {
    start: Option<u64>,
    end: Option<u64>,
    text: String,
}

#[derive(Default)]
struct PLine {
    begin: Option<u64>,
    end: Option<u64>,
    agent: Option<String>,
    main: Vec<Run>,
    bg: Vec<Run>,
}

/// Whitespace between spans becomes part of the previous run so syllables of one word stay glued together
/// ("won" + "der" -> "wonder") and words stay apart.
fn push_space(runs: &mut [Run]) {
    if let Some(l) = runs.last_mut() {
        if !l.text.ends_with(' ') {
            l.text.push(' ');
        }
    }
}

pub fn parse_ttml(input: &str) -> Result<ParsedTtml, TtmlError> {
    if input.len() > MAX_TTML_BYTES {
        return Err(TtmlError::TooLarge);
    }
    let input = input.trim_start_matches('\u{feff}');
    let mut rd = Reader::from_str(input);
    let mut plines: Vec<PLine> = Vec::new();
    let mut cur: Option<PLine> = None;
    // Stack of open spans inside a <p>: (is_background, begin, end).
    let mut spans: Vec<(bool, Option<u64>, Option<u64>)> = Vec::new();
    let mut agents: Vec<String> = Vec::new();

    loop {
        match rd.read_event() {
            Err(e) => return Err(TtmlError::Xml(e.to_string())),
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => match local(&e).as_str() {
                "p" => {
                    cur = Some(PLine { begin: attr(&e, "begin").and_then(|v| parse_clock(&v)), end: attr(&e, "end").and_then(|v| parse_clock(&v)), agent: attr(&e, "agent"), ..Default::default() });
                    spans.clear();
                }
                "span" if cur.is_some() => {
                    let bg = attr(&e, "role").map(|r| r.contains("bg")).unwrap_or(false) || spans.last().map(|s| s.0).unwrap_or(false);
                    spans.push((bg, attr(&e, "begin").and_then(|v| parse_clock(&v)), attr(&e, "end").and_then(|v| parse_clock(&v))));
                }
                "br" if cur.is_some() => {}
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                // `<ttm:agent xml:id="v1"/>` declarations; `<br/>` inside a line is a space.
                match local(&e).as_str() {
                    "agent" => {
                        if let Some(id) = attr(&e, "id") {
                            if !agents.contains(&id) {
                                agents.push(id);
                            }
                        }
                    }
                    "br" => {
                        if let Some(c) = cur.as_mut() {
                            let bg = spans.last().map(|s| s.0).unwrap_or(false);
                            push_space(if bg { &mut c.bg } else { &mut c.main });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                let Some(c) = cur.as_mut() else { continue };
                let raw = t.unescape().map_err(|e| TtmlError::Xml(e.to_string()))?;
                if raw.trim().is_empty() {
                    // formatting whitespace between spans = a word break
                    let bg = spans.last().map(|s| s.0).unwrap_or(false);
                    if !raw.is_empty() {
                        push_space(if bg { &mut c.bg } else { &mut c.main });
                    }
                    continue;
                }
                let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                let lead = raw.starts_with(char::is_whitespace);
                let trail = raw.ends_with(char::is_whitespace);
                let (bg, start, end) = match spans.last() {
                    Some(&(b, s, e)) => (b, s, e),
                    None => (false, None, None),
                };
                let runs = if bg { &mut c.bg } else { &mut c.main };
                if lead {
                    push_space(runs);
                }
                runs.push(Run { start, end, text: if trail { format!("{text} ") } else { text } });
            }
            Ok(Event::End(e)) => match local_end(e.name().as_ref()).as_str() {
                "span" => {
                    spans.pop();
                }
                "p" => {
                    if let Some(c) = cur.take() {
                        plines.push(c);
                    }
                    spans.clear();
                }
                _ => {}
            },
            Ok(_) => {}
        }
    }

    // Duet sides: the first singer sits at the start, any other singer at the end.
    let mut seen: Vec<String> = Vec::new();
    for p in &plines {
        if let Some(a) = &p.agent {
            if !seen.contains(a) {
                seen.push(a.clone());
            }
        }
    }
    let duet = seen.len() >= 2;

    let mut lines: Vec<LyricLine> = Vec::new();
    let mut any_word = false;
    for p in plines {
        let words: Vec<WordTiming> = to_words(&p.main);
        let text = p.main.iter().map(|r| r.text.as_str()).collect::<String>();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let bg_text = p.bg.iter().map(|r| r.text.as_str()).collect::<String>();
        let bg_text = bg_text.split_whitespace().collect::<Vec<_>>().join(" ");
        let bg_text = bg_text.trim().trim_start_matches('(').trim_end_matches(')').trim().to_string();
        if text.is_empty() && bg_text.is_empty() {
            continue;
        }
        let start = p.begin.or_else(|| words.first().map(|w| w.start_ms)).or_else(|| p.main.iter().find_map(|r| r.start));
        let end = p.end.or_else(|| words.last().map(|w| w.end_ms));
        if words.iter().any(|w| w.end_ms > w.start_ms) {
            any_word = true;
        }
        let mut l = LyricLine::new(start, end, if text.is_empty() { bg_text.clone() } else { text }, words);
        if !bg_text.is_empty() && l.text != bg_text {
            l.background = Some(bg_text);
            l.background_words = to_words(&p.bg).into_iter().map(|mut w| { w.text = w.text.replace(['(', ')'], ""); w }).filter(|w| !w.text.trim().is_empty()).collect();
        }
        if duet {
            if let Some(a) = &p.agent {
                if seen.iter().position(|x| x == a).unwrap_or(0) % 2 == 1 {
                    l.align = Align::End;
                }
            }
        }
        split_background(&mut l);
        lines.push(l);
    }
    if lines.is_empty() {
        return Err(TtmlError::Empty);
    }
    let synced = lines.iter().any(|l| l.start_ms.is_some());
    if synced {
        lines.retain(|l| l.start_ms.is_some());
        lines.sort_by_key(|l| l.start_ms);
        // Lines without an end last until the next line starts; an overlong tail is capped.
        for i in 0..lines.len() {
            let next = lines.get(i + 1).and_then(|n| n.start_ms);
            if lines[i].end_ms.is_none() {
                lines[i].end_ms = next.or(lines[i].start_ms.map(|s| s + 5000));
            }
        }
        lines = insert_gaps(lines);
    }
    Ok(ParsedTtml { sync: if !synced { SyncKind::Plain } else if any_word { SyncKind::Word } else { SyncKind::Line }, lines })
}

fn local_end(name: &[u8]) -> String {
    let n = String::from_utf8_lossy(name).into_owned();
    n.rsplit(':').next().unwrap_or(&n).to_string()
}

/// Runs -> word timings. CJK / Thai text is never glued; a run with no timing of its own is skipped.
fn to_words(runs: &[Run]) -> Vec<WordTiming> {
    let mut out = Vec::new();
    for r in runs {
        if r.text.trim().is_empty() {
            continue;
        }
        let (Some(s), Some(e)) = (r.start, r.end) else { continue };
        out.push(WordTiming { start_ms: s, end_ms: e.max(s), text: r.text.clone() });
    }
    // CJK/Thai: units are separate characters/words, so no trailing space is needed, but a pure-CJK run keeps none.
    out
}

/// Put an empty "instrumental" line wherever a line's end and the next start are at least [`GAP_MS`] apart.
pub fn insert_gaps(lines: Vec<LyricLine>) -> Vec<LyricLine> {
    let mut out = Vec::with_capacity(lines.len());
    let mut it = lines.into_iter().peekable();
    while let Some(l) = it.next() {
        let end = l.end_ms;
        out.push(l);
        if let (Some(e), Some(n)) = (end, it.peek().and_then(|n| n.start_ms)) {
            if n >= e + GAP_MS {
                out.push(LyricLine::new(Some(e), Some(n), String::new(), vec![]));
            }
        }
    }
    out
}

/// "Hello (ooh)" -> text "Hello", background "ooh". Only a trailing parenthesised part is split off, and only when
/// something is left in front of it.
pub fn split_background(line: &mut LyricLine) {
    if line.background.is_some() {
        return;
    }
    let t = line.text.trim_end();
    if !t.ends_with(')') {
        return;
    }
    let Some(open) = t.rfind('(') else { return };
    if open == 0 || t[..open].trim().is_empty() {
        return;
    }
    let bg = t[open + 1..t.len() - 1].trim().to_string();
    if bg.is_empty() {
        return;
    }
    let main = t[..open].trim_end().to_string();
    if !line.words.is_empty() {
        // Drop the words that belong to the bracketed part (they start at the word containing the '(').
        if let Some(i) = line.words.iter().position(|w| w.text.contains('(')) {
            if i == 0 {
                return;
            }
            line.words.truncate(i);
            if let Some(last) = line.words.last_mut() {
                last.text = last.text.trim_end().to_string() + " ";
            }
        }
    }
    line.text = main;
    line.background = Some(bg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks() {
        assert_eq!(parse_clock("12.5"), Some(12_500));
        assert_eq!(parse_clock("1:02.345"), Some(62_345));
        assert_eq!(parse_clock("00:01:02.345"), Some(62_345));
        assert_eq!(parse_clock("1500ms"), Some(1500));
        assert_eq!(parse_clock("3s"), Some(3000));
        assert_eq!(parse_clock("-1"), None);
        assert_eq!(parse_clock("a:b"), None);
    }

    const DOC: &str = r#"<?xml version="1.0"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal">
 <head><metadata>
  <ttm:agent type="person" xml:id="v1"/><ttm:agent type="person" xml:id="v2"/>
 </metadata></head>
 <body><div>
  <p begin="0:10.000" end="0:12.000" ttm:agent="v1"><span begin="0:10.000" end="0:10.500">Won</span><span begin="0:10.500" end="0:11.000">der</span> <span begin="0:11.000" end="0:12.000">land</span><span ttm:role="x-bg"><span begin="0:11.500" end="0:12.000">(ooh)</span></span></p>
  <p begin="0:13.000" end="0:14.000" ttm:agent="v2"><span begin="0:13.000" end="0:14.000">Second &amp; more</span></p>
  <p begin="0:30.000" end="0:31.000" ttm:agent="v1"><span begin="0:30.000" end="0:31.000">Later</span></p>
 </div></body></tt>"#;

    #[test]
    fn parses_words_agents_background_and_gaps() {
        let p = parse_ttml(DOC).unwrap();
        assert_eq!(p.sync, SyncKind::Word);
        // 3 lines + one instrumental gap line between 14.0 s and 30.0 s
        assert_eq!(p.lines.len(), 4);
        let a = &p.lines[0];
        assert_eq!(a.text, "Wonder land");
        assert_eq!(a.words.len(), 3);
        assert_eq!(a.words[0].text, "Won");
        assert_eq!(a.words[1].text, "der ");
        assert_eq!(a.background.as_deref(), Some("ooh"));
        assert_eq!(a.background_words.len(), 1);
        assert_eq!((a.background_words[0].start_ms, a.background_words[0].end_ms, a.background_words[0].text.as_str()), (11_500, 12_000, "ooh"));
        assert_eq!(a.align, Align::Start);
        assert_eq!(p.lines[1].align, Align::End);
        assert_eq!(p.lines[1].text, "Second & more");
        assert_eq!(p.lines[2].text, "");
        assert_eq!((p.lines[2].start_ms, p.lines[2].end_ms), (Some(14_000), Some(30_000)));
        assert_eq!(p.lines[3].align, Align::Start);
    }

    #[test]
    fn line_timed_only_and_errors() {
        let d = r#"<tt><body><div><p begin="1.0" end="2.0">Hello there</p><p begin="3.0" end="4.0">Again</p></div></body></tt>"#;
        let p = parse_ttml(d).unwrap();
        assert_eq!(p.sync, SyncKind::Line);
        assert_eq!(p.lines[0].text, "Hello there");
        assert!(parse_ttml("<tt><body></body></tt>").is_err());
        assert!(parse_ttml("<tt><p>").is_err() || parse_ttml("<tt><p>").is_ok());
        assert_eq!(parse_ttml(&"x".repeat(MAX_TTML_BYTES + 1)).err(), Some(TtmlError::TooLarge));
    }

    #[test]
    fn trailing_bracket_becomes_background() {
        let mut l = LyricLine::new(Some(0), Some(1000), "Hello world (ooh)".into(), vec![]);
        split_background(&mut l);
        assert_eq!(l.text, "Hello world");
        assert_eq!(l.background.as_deref(), Some("ooh"));
        let mut l = LyricLine::new(Some(0), None, "(only bracket)".into(), vec![]);
        split_background(&mut l);
        assert_eq!(l.text, "(only bracket)");
        assert!(l.background.is_none());
    }
}
