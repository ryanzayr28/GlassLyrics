//! Confidence scoring so we never silently show lyrics for the wrong recording.

use crate::model::{TrackMeta, TrackQuery};

/// At or above this the engine accepts a result automatically.
pub const AUTO_ACCEPT: f32 = 0.85;
/// Below this a result is not even offered to the user.
pub const MIN_CANDIDATE: f32 = 0.45;

const VERSION_WORDS: &[&str] = &[
    "live", "remix", "instrumental", "karaoke", "acoustic", "demo", "cover", "remaster", "remastered",
    "radio edit", "extended", "sped up", "slowed", "reverb", "nightcore", "acapella", "version", "edit",
];

fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_alphanumeric() {
            out.push(c);
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn version_flags(s: &str) -> Vec<&'static str> {
    let n = format!(" {} ", normalize(s));
    VERSION_WORDS.iter().copied().filter(|w| n.contains(&format!(" {w} "))).collect()
}

/// Strip bracketed suffixes: "Song (feat. X)" -> "Song".
fn core_title(s: &str) -> String {
    let mut depth = 0i32;
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let base = out.split(" - ").next().unwrap_or("").to_string();
    normalize(&base)
}

fn dice(a: &str, b: &str) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let bigrams = |s: &str| -> Vec<(char, char)> {
        let cs: Vec<char> = s.chars().collect();
        cs.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (x, mut y) = (bigrams(a), bigrams(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    let total = (x.len() + y.len()) as f32;
    let mut hits = 0;
    for g in &x {
        if let Some(pos) = y.iter().position(|h| h == g) {
            y.swap_remove(pos);
            hits += 1;
        }
    }
    2.0 * hits as f32 / total
}

fn artist_score(q: &str, c: &str) -> f32 {
    let (q, c) = (normalize(q), normalize(c));
    if q == c {
        return 1.0;
    }
    // Credit lists ("A, B feat. C"): accept if one contains the other as whole words.
    let qp = format!(" {q} ");
    let cp = format!(" {c} ");
    if !q.is_empty() && !c.is_empty() && (cp.contains(&qp) || qp.contains(&cp)) {
        return 0.9;
    }
    dice(&q, &c)
}

/// Returns confidence in 0.0..=1.0.
pub fn confidence(q: &TrackQuery, c: &TrackMeta) -> f32 {
    let title = {
        let exact = normalize(&q.title) == normalize(&c.title);
        if exact { 1.0 } else { dice(&core_title(&q.title), &core_title(&c.title)) * 0.95 }
    };
    let artist = artist_score(&q.artist, &c.artist);

    let album = match (&q.album, &c.album) {
        (Some(a), Some(b)) if !a.trim().is_empty() && !b.trim().is_empty() => Some(dice(&normalize(a), &normalize(b))),
        _ => None,
    };
    let duration = match (q.duration_secs, c.duration_secs) {
        (Some(a), Some(b)) => {
            let d = (a - b).abs();
            Some(if d <= 2.0 { 1.0 } else if d <= 5.0 { 0.7 } else if d <= 10.0 { 0.3 } else { 0.0 })
        }
        _ => None,
    };

    // Weighted average over the signals we actually have.
    let mut sum = title * 0.40 + artist * 0.30;
    let mut weight = 0.70;
    if let Some(a) = album {
        sum += a * 0.05;
        weight += 0.05;
    }
    if let Some(d) = duration {
        sum += d * 0.25;
        weight += 0.25;
    }
    let mut score = sum / weight;

    // Version mismatch (live / remix / instrumental ...) is penalised.
    let qf = version_flags(&q.title);
    let cf = version_flags(&c.title);
    let mismatches = cf.iter().filter(|f| !qf.contains(f)).count() + qf.iter().filter(|f| !cf.contains(f)).count();
    score -= 0.2 * mismatches.min(2) as f32;

    // A title or artist that clearly differs caps the score.
    if title < 0.6 || artist < 0.5 {
        score = score.min(0.4);
    }
    // A clearly different duration caps it below auto-accept.
    if duration == Some(0.0) {
        score = score.min(0.6);
    }
    score.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q() -> TrackQuery {
        TrackQuery { title: "Blinding Lights".into(), artist: "The Weeknd".into(), album: Some("After Hours".into()), duration_secs: Some(200.0), isrc: None }
    }
    fn m(t: &str, a: &str, d: f64) -> TrackMeta {
        TrackMeta { title: t.into(), artist: a.into(), album: Some("After Hours".into()), duration_secs: Some(d) }
    }

    #[test]
    fn exact_match_is_auto_accepted() {
        assert!(confidence(&q(), &m("Blinding Lights", "The Weeknd", 200.5)) >= AUTO_ACCEPT);
    }

    #[test]
    fn wrong_artist_rejected() {
        assert!(confidence(&q(), &m("Blinding Lights", "Some Cover Band", 200.0)) < MIN_CANDIDATE);
    }

    #[test]
    fn live_and_remix_not_auto_accepted() {
        assert!(confidence(&q(), &m("Blinding Lights (Live)", "The Weeknd", 200.0)) < AUTO_ACCEPT);
        assert!(confidence(&q(), &m("Blinding Lights - Remix", "The Weeknd", 200.0)) < AUTO_ACCEPT);
    }

    #[test]
    fn wrong_duration_not_auto_accepted() {
        assert!(confidence(&q(), &m("Blinding Lights", "The Weeknd", 260.0)) < AUTO_ACCEPT);
    }

    #[test]
    fn missing_duration_still_works() {
        let mut query = q();
        query.duration_secs = None;
        assert!(confidence(&query, &m("Blinding Lights", "The Weeknd", 200.0)) >= AUTO_ACCEPT);
    }

    #[test]
    fn featured_artist_credit_ok() {
        assert!(confidence(&q(), &m("Blinding Lights", "The Weeknd, Someone", 200.0)) >= AUTO_ACCEPT);
    }
}
