//! Every provider the project investigated, with an honest status.
//! Only providers with a documented, permitted access method get an implementation.
//! Findings are from public documentation/search as of 2026-12-18; "could not verify"
//! means no official API or usage terms were found, NOT that the site forbids use.

use crate::model::SyncKind;
use crate::provider::ProviderInfo;

fn unsupported(id: &str, name: &str, website: &str, note: &str) -> ProviderInfo {
    ProviderInfo {
        id: id.into(),
        name: name.into(),
        website: website.into(),
        best_sync: SyncKind::Plain,
        requires_key: false,
        supported: false,
        note: note.into(),
        fallback: false,
    }
}

const NO_API: &str = "No documented public API or third-party usage permission found. Getting lyrics would require scraping HTML, which GlassLyrics does not do.";

/// Providers that have no implementation in this build (the LRCLIB provider reports its own info).
pub fn unsupported_providers() -> Vec<ProviderInfo> {
    vec![
        ProviderInfo {
            id: "lyricsplus".into(),
            name: "YouLyPlus / LyricsPlus".into(),
            website: "https://github.com/ibratabian17/lyricsplus".into(),
            best_sync: SyncKind::Word,
            requires_key: false,
            supported: false,
            note: "Word-level sync exists, but the public instances aggregate scraped commercial sources and no usage permission was found. YouLyPlus itself is a browser extension, not an API. A self-hosted LyricsPlus (Apache-2.0) is the only clean route and is planned as an opt-in with a user-supplied URL.".into(),
            fallback: false,
        },
        ProviderInfo {
            id: "genius".into(),
            name: "Genius".into(),
            website: "https://docs.genius.com".into(),
            best_sync: SyncKind::None,
            requires_key: true,
            supported: false,
            note: "Official API returns song metadata and a link to the lyrics page, not lyric text. Metadata-only use (needs the user's own client token) is planned; lyrics are not fetched.".into(),
            fallback: false,
        },
        unsupported("oldielyrics", "Oldie Lyrics", "https://oldielyrics.com", NO_API),
        unsupported("lyricsmania", "Lyrics Mania", "https://www.lyricsmania.com", NO_API),
        unsupported("lyricsfreak", "Lyrics Freak", "https://www.lyricsfreak.com", NO_API),
        unsupported("songlyrics", "Song Lyrics", "https://www.songlyrics.com", NO_API),
        unsupported("lyricsmode", "Lyrics Mode", "https://www.lyricsmode.com", NO_API),
        unsupported("lyricscom", "Lyrics.com", "https://www.lyrics.com", "Owned by STANDS4, which may offer a paid API; its terms could not be verified, so it is not integrated."),
        unsupported("rclyricsband", "RC Lyrics Band", "https://rclyricsband.com", NO_API),
        ProviderInfo {
            best_sync: SyncKind::Line,
            ..unsupported("lyricsify", "Lyricsify", "https://www.lyricsify.com", NO_API)
        },
    ]
}
