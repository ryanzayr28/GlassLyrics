# GlassLyrics

A lightweight Windows desktop lyrics player with a Liquid Glass interface, built with **Rust + Tauri 2** (no Electron, no Python backend).

> **Project status: early build (v0.1).** The core logic is unit-tested. The Windows shell (floating window, tray, shortcuts, audio device) has been written but **has not yet been run on Windows** — see [Verification status](#verification-status). Please report anything that does not behave as described.

Transport icons are from [Lucide](https://lucide.dev) (ISC licence), embedded as inline SVG.

The lyrics behaviour (word-by-word highlighting, backing vocals, duet sides, instrumental gaps, distance falloff, click-a-line-to-seek, per-song offset) is modelled on how [Brio](https://github.com/Dodzminic/Brio) (a fork of BitChord, GPL-3.0) presents lyrics. It is an independent reimplementation of those behaviours in Rust/JavaScript; no Brio code is included. Brio's lyric *providers* are not ported (see below).

## Features

- Local playback of MP3, FLAC, WAV, M4A and OGG with embedded tags and artwork
- Lyrics from **LRCLIB** (official API), your own `.lrc` / `.ttml` files (same name next to the song) and manual import. `.ttml` and enhanced `.lrc` give **word-by-word** highlighting, duet sides and backing vocals.
- **Lyrics behaviour** settings (Lyrics page): word-by-word (with optional *estimated* word timing for line-timed lyrics), click a line to jump there, backing vocals, duet alignment, instrumental dots, distance blur/fade, reduce motion/blur, and a **per-song timing offset**
- **Follow another app** (Spotify desktop, YouTube Music in a browser, other players): shows synced lyrics for whatever Windows reports as playing. Play/pause/next/previous are forwarded to that app. No Spotify API or login is used; only the title, artist, album, position and length that Windows publishes are read.
- Confidence-scored matching: a wrong recording (live, remix, different length, different artist) is never shown silently; you are asked to choose
- Synchronization driven by the audio player's position (line and word level when the lyrics contain word timing)
- Floating always-on-top, frameless, resizable, transparent player with compact / lyrics / full modes, optional click-through, global show/hide and window-mode shortcuts (Ctrl+Alt+L, Ctrl+Alt+M)
- **Vinyl mode** (fourth window mode; own Appearance section: background, tint, record size, spin speed, grooves, reflection, tonearm, text style, Ctrl+Alt+M cycles modes): a turntable whose record is the album cover as a picture disc with grooves. The disc turns while playing and the tonearm moves across the record with the song position. Lyrics, timeline and buttons sit beside it; the ⤢ button goes full screen (Esc leaves). The turntable is drawn from scratch in CSS, inspired by Brio's layout.
- **Lyric Typography mode** (fifth window mode, listed in the window mode list and the Ctrl+Alt+M cycle): kinetic type with six layouts (Stack, Slide, Zoom, Letters, Scatter, Flow, or Auto per line), highlighted words, spring-timed motion and a moving background (aurora, waves or a drifting album cover, with ripples on sung words). Every feature has its own control in Appearance. Layout and motion ideas are modelled on [LyricalStudio](https://github.com/arijit-debug/LyricalStudio) by arijit-debug (MIT); the code here is an independent reimplementation.
- Five lyric styles (Rise & glow, Shimmer, Word lift, Plain sweep, Rise & word glow) (Appearance → Lyric style): **Rise & glow**, **Shimmer sweep**, **Word lift**, **Plain sweep**. Word lift and Plain sweep use real word timing when a song has it and estimate it from the line otherwise.
- Cover art is read from the audio file's tags, or from the other app when following Spotify/browsers, and feeds the artwork background.
- Lyric text size follows the window size in Lyrics, Full and Vinyl modes (so lines are not cut in a small window)
- Appearance customisation with live preview: font, size, weight, colours, opacity, blur, border, corner radius, spacing, alignment, animation, artwork background, dark/light themes
- System tray, minimize to tray, start with Windows, launch minimized, single instance
- Scroll the floating lyrics with the mouse wheel or touchpad; a small "Now playing" button jumps back to the current line
- **Automatic updates**: GlassLyrics checks GitHub releases at startup (switchable) and installs a newer, signature-verified version over the old one with one click. No manual uninstall.
- SQLite lyrics cache (hits kept 90 days, "not found" remembered 6 hours)

## Lyrics providers

| Provider | Status | Why |
|---|---|---|
| LRCLIB | **Integrated** | Official public API, no key. Line-synced + plain lyrics. |
| Lastwave Lyrics (clashgram.org) | **Integrated, untested live** | Open API, no key. Native `/v1/lyrics` (word-by-word, line-synced, plain; ISRC lookup when known) with the LRCLIB-compatible `/api/get` as fallback. Response parsing is unit-tested against the documented format; no live request was made because the build sandbox cannot reach the host. Credit: Lastwave Lyrics (GPL-3.0 server by Clash Projects). |
| LRCMux (lrcmux.dev) | **Integrated, untested live** | Open aggregator API, no key (`GET api.lrcmux.dev/get`, word/line/plain). Parsing is unit-tested against the schema shown in its docs; the time unit is auto-detected from the track duration because the docs page does not state it. No live request was made (sandbox cannot reach the host). The real upstream source is shown in the lyric credit. |
| YouLyPlus / LyricsPlus | Not integrated | Word-level sync exists, but the public instances are built on scraped commercial sources and no usage permission was found. YouLyPlus itself is a browser extension. A self-hosted LyricsPlus (Apache-2.0) opt-in is planned. |
| Genius | Not integrated | The official API returns metadata and a link, not lyric text. Metadata-only support is planned. |
| Oldie Lyrics, Lyrics Mania, Lyrics Freak, Song Lyrics, Lyrics Mode, Lyrics.com, RC Lyrics Band, Lyricsify | Not integrated | No documented public API or third-party permission found (research date: 2026-12-18). Using them would mean scraping, which GlassLyrics does not do. "Not found" here means nothing was found, not that the site forbids use. |

**Brio's providers (lrc.red, BiniLyrics, BetterLyrics, LyricsPlus mirrors, Unison, YouTube captions, Megalobiz, KuGou, Deezer, NetEase, QQ Music, Genius, SimpMusic and others) are deliberately not ported.** They rely on undocumented or private endpoints, scraping, or mirrors of licensed lyrics (Apple Music, Musixmatch, NetEase/QQ catalogues), which conflicts with this project's rule of no scraping and no unauthorised lyric sources. SimpMusic has a documented REST API but is keyed by YouTube video id (which Windows media controls do not provide), its response format is undocumented and no usage terms were found, so it was not added untested. Word-by-word lyrics therefore come from your own `.ttml`/enhanced `.lrc` files.

The Providers page shows a provider as **Connected** only after a real request to it has succeeded.

**Spotify:** there is no Spotify API integration. Spotify's Developer Policy (section III.5) appears to prohibit combining Spotify content with lyrics when using their API, so that route is not used. Instead, *Follow another app* reads Windows' own now-playing information, which Spotify's desktop app publishes like any media player. That avoids Spotify's API, but this is not legal advice: read Spotify's terms if you plan to distribute the app. Limits: no seeking from GlassLyrics, no word-level sync, no artwork yet, and sync can be off by a fraction of a second because Windows reports position only about once a second.

## Install (end users)

1. Open the **Actions** tab on GitHub, open the latest successful *Build Windows installer* run and download the **GlassLyrics-windows-installer** artifact (or a release asset once a `v*` tag has been pushed).
2. Run the `.exe`. It installs for the current user (no admin rights needed). Windows 11 already includes the WebView2 runtime; the installer fetches it if it is missing.
3. You do not need Rust, Node.js or any development tools to run the installed app.

## Publishing a release (for updates)

One-time setup: add the repository secret `TAURI_SIGNING_PRIVATE_KEY` (GitHub → Settings → Secrets and variables → Actions). Keep a copy of that key somewhere safe; if it is lost, installed copies cannot update and users must reinstall once. The matching public key is already in `src-tauri/tauri.conf.json`.

To release: put the new number in `RELEASE_VERSION` (for example `0.2.1`) and push to `main` (or run the *Publish release* workflow by hand). It builds, signs and publishes the installer plus `latest.json`; installed copies pick it up from there. The app version comes from that file.

## Build it yourself

### Option A — GitHub Actions (nothing to install)
Push to `main` (or run the workflow manually). The workflow runs the tests and builds the NSIS installer on a Windows runner.

### Option B — on your PC
Prerequisites (PowerShell):

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install Rustlang.Rustup
winget install OpenJS.NodeJS.LTS
rustup default stable-msvc
```

Then, in the project folder:

```powershell
npm install
cargo test                 # unit tests (pure-Rust crates)
npm run tauri dev          # run the app
npm run tauri build -- --bundles nsis   # installer: target\release\bundle\nsis\*.exe
```

## Project layout

```
crates/core      lyrics model, LRC parser, matching, sync engine, providers, SQLite cache, settings
crates/library   folder scan, tags/artwork (lofty), sidecar LRC discovery
crates/audio     playback engine (rodio) on one dedicated thread
crates/sysmedia  Windows now-playing session reader (Spotify desktop, browsers, ...)
src-tauri        Tauri shell: windows, tray, shortcuts, autostart, commands
ui               HTML/CSS/JS frontend (no bundler): main window + floating player
```

Adding a provider = implement `LyricsProvider` in `crates/core/src/providers/` and register it in `src-tauri/src/main.rs`.

## Font

Lyrics default to **SF Pro Display** (the Apple Music lyrics font) when it is installed. Apple does not permit redistributing SF Pro, so GlassLyrics cannot ship it; it falls back to the bundled **Inter** (SIL Open Font License, see `ui/fonts/`), which looks very similar. To use the real SF Pro, install it from Apple's developer site (https://developer.apple.com/fonts/) on your PC; it is picked up automatically. Chinese, Japanese and Korean lyrics use the Windows system fonts.

## Where data is stored

`%APPDATA%\dev.ryanzayr28.glasslyrics\` — `settings.json` and `cache.sqlite`. Uninstalling does not delete them. (Older versions stored a Spicy Lyrics key in Windows Credential Manager, entry `GlassLyrics`; that provider was removed and the entry is no longer used, so you can delete it there.) Updates do not touch this folder; on the first start after an update the previous settings are also copied to `settings.backup-<old version>.json`, and a settings file with one unreadable value keeps all its other values.

## Verification status

**Automated (run in CI on Windows and on Linux during development):** LRC parsing (offsets, multiple tags, word tags, size limits), match scoring, sync lookup/seek, provider fallback and status logic, SQLite cache TTLs, settings validation, folder scanning and tag reading, WAV decoding. The UI was rendered in Chromium against a mocked backend.

**Not yet verified on a real Windows machine — please test and report:**

- [ ] App starts; installer installs and uninstalls cleanly
- [ ] Opening MP3 / FLAC / WAV / M4A / OGG plays audio; seeking works for each format (MP3/M4A seeking is the likeliest to need a fix)
- [ ] Live LRCLIB lookup (Providers → Test connection, then play a tagged song)
- [ ] Floating window: transparent, always on top, drags, resizes, remembers position/size after restart
- [ ] Backdrop options (CSS / Acrylic / Mica) on Windows 11; rounded corners with Acrylic/Mica
- [ ] Click-through on, then off again from the tray menu
- [ ] Global shortcuts (Ctrl+Alt+L show/hide, Ctrl+Alt+P play/pause)
- [ ] Music source → *Follow another app*: start Spotify, check title/artist appear, lyrics match, pause/next buttons control Spotify, and lyrics stay in sync after you seek inside Spotify
- [ ] Following Spotify: the album cover appears and the artwork background follows it
- [ ] Lyric styles: each of the four looks right in the floating window
- [ ] Volume slider (right edge of the floating window, on hover): with the built-in player it changes the player volume; with *Follow another app* it changes the Windows volume (Windows does not let us change Spotify's own volume)
- [ ] Leave GlassLyrics running for hours (try the shimmer style); Task Manager CPU should stay flat. Before 0.3.3 repeated page visits left background timers running
- [ ] Appearance → Artwork background style → Topography: contour lines in the cover's colours drift slowly; *Still* does not move; pausing the song stops the drift; compare Task Manager (CPU and GPU) against *Blurred cover* before keeping it on
- [ ] Floating window: hover shows ⏮ ⏯ ⏭ (top-left in Lyrics mode, bottom-right in Compact) and they control Spotify when following another app
- [ ] Click-through on: the small prev/play/next buttons stay visible and clickable, everything else passes clicks through
- [ ] Switch modes: each mode comes back at the size you last gave it
- [ ] Appearance: floating player and main menu change independently; per-mode text sizes; gradients; AMOLED/light main menu
- [ ] Change appearance settings, update to the next release, and confirm they are still set
- [ ] Lyrics: click a line in the floating player to jump to it (built-in player); following Spotify, check whether Spotify obeys the jump request; put a `.ttml` next to a song and check word-by-word, backing vocals, duet side and instrumental dots; per-song offset buttons on the Lyrics page
- [ ] Vinyl mode: disc turns only while playing, needle follows the timeline, full screen button and Esc, size/position remembered, leaving vinyl leaves full screen, CPU stays low while it spins (compare Task Manager)
- [ ] Following Spotify: pause button and timeline reflect Spotify within about a quarter of a second; the refresh button on the player (wrong lyrics) cycles through LRCLIB versions
- [ ] Tray icon, minimize to tray, start with Windows, launch minimized, second launch focuses the first
- [ ] Idle CPU/RAM in Task Manager (nothing has been measured yet; no figures are claimed)

## Troubleshooting

- **No sound / "no audio output device"** — check the default Windows output device, then reopen the track.
- **Floating window is opaque or has a rectangular glow** — set Window → Desktop backdrop to *CSS only*.
- **Click-through is on and the player will not respond** — tray icon → *Toggle click-through*.
- **Global shortcut does nothing** — another app may own it; change it under General → Keyboard shortcuts.
- **No lyrics for a track** — check the file has title and artist tags, use Lyrics → Manual search, or import an `.lrc` file.
- **Build error about MSVC/link.exe** — install the Visual Studio Build Tools C++ workload (see above).
- **Corrupt settings** — the bad file is kept as `settings.json.bad` and defaults are used.

## Legal

Lyrics are copyrighted by their owners. GlassLyrics fetches them only from services with a public API intended for this use, and from files you provide. It does not scrape websites or bypass access controls.
