//! SQLite lyrics cache: hits kept for a long time, misses only briefly,
//! so a failed search is retried later instead of being remembered forever.

use crate::model::{Lyrics, TrackQuery};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const HIT_TTL_SECS: u64 = 60 * 60 * 24 * 90;
pub const MISS_TTL_SECS: u64 = 60 * 60 * 6;

#[derive(Debug, Clone, PartialEq)]
pub enum CacheEntry {
    Hit(Box<Lyrics>),
    /// A recent search found nothing; don't hit the network again yet.
    Miss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub bytes: u64,
}

pub struct Cache {
    conn: Mutex<Connection>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).flat_map(|c| c.to_lowercase()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Stable key: normalized title + artist + duration rounded to 3s buckets
/// (so the same song with slightly different reported lengths still hits).
pub fn key(q: &TrackQuery) -> String {
    let bucket = q.duration_secs.map(|d| (d / 3.0).round() as i64).unwrap_or(-1);
    format!("{}|{}|{}", norm(&q.title), norm(&q.artist), bucket)
}

/// Key for per-song settings: title + artist only (the offset belongs to the recording you hear, not a provider's copy).
pub fn song_key(title: &str, artist: &str) -> String {
    format!("{}|{}", norm(title), norm(artist))
}

pub const MAX_OFFSET_MS: i64 = 30_000;

impl Cache {
    /// Per-song lyrics timing offset in ms (positive = lyrics later). 0 when none is stored.
    pub fn offset_get(&self, title: &str, artist: &str) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row("SELECT ms FROM offsets WHERE key=?1", params![song_key(title, artist)], |r| r.get::<_, i64>(0)).optional().ok().flatten().unwrap_or(0)
    }

    pub fn offset_set(&self, title: &str, artist: &str, ms: i64) -> i64 {
        let ms = ms.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
        if let Ok(conn) = self.conn.lock() {
            let k = song_key(title, artist);
            let _ = if ms == 0 { conn.execute("DELETE FROM offsets WHERE key=?1", params![k]) } else { conn.execute("INSERT OR REPLACE INTO offsets (key, ms) VALUES (?1,?2)", params![k, ms]) };
        }
        ms
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS lyrics (
                key TEXT PRIMARY KEY, json TEXT, miss INTEGER NOT NULL,
                expires INTEGER NOT NULL, created INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS offsets (key TEXT PRIMARY KEY, ms INTEGER NOT NULL);",
        )?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    /// Forget everything a provider that no longer exists in the app once returned.
    pub fn purge_provider(&self, provider: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute("DELETE FROM lyrics WHERE json LIKE ?1", params![format!("%\"provider\":\"{provider}\"%")]);
        }
    }

    pub fn get(&self, q: &TrackQuery) -> Option<CacheEntry> {
        let conn = self.conn.lock().ok()?;
        let row: Option<(Option<String>, i64, i64)> = conn
            .query_row("SELECT json, miss, expires FROM lyrics WHERE key=?1", params![key(q)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()
            .ok()?;
        let (json, miss, expires) = row?;
        if (expires as u64) < now() {
            return None;
        }
        if miss == 1 {
            return Some(CacheEntry::Miss);
        }
        serde_json::from_str::<Lyrics>(&json?).ok().map(|l| CacheEntry::Hit(Box::new(l)))
    }

    pub fn put_hit(&self, q: &TrackQuery, l: &Lyrics) {
        self.put(q, serde_json::to_string(l).ok(), false, HIT_TTL_SECS);
    }

    pub fn put_miss(&self, q: &TrackQuery) {
        self.put(q, None, true, MISS_TTL_SECS);
    }

    fn put(&self, q: &TrackQuery, json: Option<String>, miss: bool, ttl: u64) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO lyrics (key, json, miss, expires, created) VALUES (?1,?2,?3,?4,?5)",
                params![key(q), json, miss as i64, (now() + ttl) as i64, now() as i64],
            );
        }
    }

    pub fn purge_expired(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute("DELETE FROM lyrics WHERE expires < ?1", params![now() as i64]);
        }
    }

    pub fn clear(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute("DELETE FROM lyrics", []);
            let _ = conn.execute_batch("VACUUM;");
        }
    }

    pub fn stats(&self) -> CacheStats {
        let Ok(conn) = self.conn.lock() else { return CacheStats { hits: 0, misses: 0, bytes: 0 } };
        let q = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0) as u64;
        CacheStats {
            hits: q("SELECT COUNT(*) FROM lyrics WHERE miss=0"),
            misses: q("SELECT COUNT(*) FROM lyrics WHERE miss=1"),
            bytes: q("SELECT COALESCE(SUM(LENGTH(json)),0) FROM lyrics"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LyricLine, SyncKind, TrackMeta};

    fn q(t: &str) -> TrackQuery {
        TrackQuery { title: t.into(), artist: "A".into(), album: None, duration_secs: Some(200.0), isrc: None }
    }
    fn l() -> Lyrics {
        Lyrics {
            meta: TrackMeta { title: "S".into(), artist: "A".into(), album: None, duration_secs: Some(200.0) },
            provider: "t".into(),
            source_url: None,
            language: None,
            sync: SyncKind::Line,
            instrumental: false,
            lines: vec![LyricLine::new(Some(1), None, "x".into(), vec![])],
            credit: None,
        }
    }

    #[test]
    fn hit_miss_and_key_normalization() {
        let c = Cache::open_memory().unwrap();
        assert_eq!(c.get(&q("Song")), None);
        c.put_hit(&q("Song"), &l());
        assert_eq!(c.get(&q("  SONG!! ")), Some(CacheEntry::Hit(Box::new(l()))));
        c.put_miss(&q("Other"));
        assert_eq!(c.get(&q("Other")), Some(CacheEntry::Miss));
        let s = c.stats();
        assert_eq!((s.hits, s.misses), (1, 1));
        c.clear();
        assert_eq!(c.get(&q("Song")), None);
    }

    #[test]
    fn offsets_roundtrip_and_clamp() {
        let c = Cache::open_memory().unwrap();
        assert_eq!(c.offset_get("Song!", "Art"), 0);
        assert_eq!(c.offset_set("Song!", "Art", 250), 250);
        assert_eq!(c.offset_get("song", "ART"), 250);
        assert_eq!(c.offset_set("song", "art", 999_999), MAX_OFFSET_MS);
        c.offset_set("song", "art", 0);
        assert_eq!(c.offset_get("song", "art"), 0);
    }

    #[test]
    fn expired_entries_are_ignored() {
        let c = Cache::open_memory().unwrap();
        c.put(&q("Old"), None, true, 0);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert_eq!(c.get(&q("Old")), None);
        c.purge_expired();
        assert_eq!(c.stats().misses, 0);
    }
}
