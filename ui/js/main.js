import { lyricsCfg, invoke, invokeWhenReady, listen, dialog, el, fmtTime, applyAppearance, floatLook, paintLook, PlayerClock, startClockSync, createDriver, AUDIO_EXT } from './common.js';
import { LyricsView, fitSingleLine } from './lyricsview.js';
import { paletteOf } from './topo.js';
import { setIcon } from './icons.js';
import { Vinyl, vinylNode } from './vinyl.js';
import { Typo } from './typography.js';

const PAGES = ['Home', 'Lyrics', 'Providers', 'Appearance', 'Window', 'Library', 'General'];
const page = document.getElementById('page');
const nav = document.getElementById('nav');

let settings = null;
let track = null, artwork = null;
let lyricsState = { status: 'idle', candidates: [], errors: [] };
const clock = new PlayerClock();
let current = 'Home';
let pageCtl = null; // per-page live-update hooks

// ---------- settings ----------
let saveTimer = 0;
function change(mutator) {
  const before = settings.appearance.lyric_style;
  mutator(settings);
  applyAppearance(settings, 'main');
  if (settings.appearance.lyric_style !== before && pageCtl && pageCtl.restyle) pageCtl.restyle();
  if (pageCtl && pageCtl.look) pageCtl.look();
  window.dispatchEvent(new Event('lyrics-offset')); // wakes idle lyric drivers so behaviour changes show at once
  clearTimeout(saveTimer);
  saveTimer = setTimeout(async () => { try { settings = await invoke('save_settings', { settings }); } catch (e) { toast(String(e)); } }, 250);
}
function toast(msg) {
  const t = el('div', { class: 'badge warn', text: msg, style: 'position:fixed;bottom:16px;right:20px;background:#000a;padding:8px 14px;z-index:9' });
  document.body.append(t);
  setTimeout(() => t.remove(), 4000);
}

// ---------- form builders ----------
const toggle = (label, hint, get, set) => {
  const input = el('input', { type: 'checkbox' });
  input.checked = get();
  input.onchange = () => set(input.checked);
  return el('div', { class: 'row' }, el('div', { class: 'grow' }, label, hint ? el('div', { class: 'muted', text: hint }) : null), el('label', { class: 'switch' }, input, el('span')));
};
const slider = (label, min, max, step, get, set, unit = '') => {
  const out = el('span', { class: 'muted', text: `${get()}${unit}`, style: 'width:56px;text-align:right' });
  const input = el('input', { type: 'range', min, max, step });
  input.value = get();
  input.oninput = () => { const v = Number(input.value); out.textContent = `${v}${unit}`; set(v); };
  return el('div', { class: 'row' }, el('div', { class: 'grow', text: label }), input, out);
};
const select = (label, options, get, set) => {
  const s = el('select');
  options.forEach(([v, t]) => s.append(el('option', { value: v, text: t })));
  s.value = get();
  s.onchange = () => set(s.value);
  return el('div', { class: 'row' }, el('div', { class: 'grow', text: label }), s);
};
const color = (label, get, set) => {
  const full = get();
  const i = el('input', { type: 'color' });
  i.value = full.slice(0, 7);
  i.oninput = () => set(i.value);
  return el('div', { class: 'row' }, el('div', { class: 'grow', text: label }), i);
};
const textRow = (label, get, set, hint) => {
  const i = el('input', { type: 'text' });
  i.value = get();
  i.onchange = () => set(i.value.trim());
  return el('div', { class: 'row' }, el('div', { class: 'grow' }, label, hint ? el('div', { class: 'muted', text: hint }) : null), i);
};
const card = (title, ...kids) => el('div', { class: 'card' }, title ? el('h2', { text: title }) : null, ...kids);

// ---------- updates ----------
let updateInfo = null, updateBusy = '';
const fmtMB = (n) => `${(n / 1048576).toFixed(1)} MB`;
async function installUpdate(setStatus) {
  updateBusy = 'Downloading…'; setStatus(updateBusy); renderBanner();
  try { await invoke('install_update'); } catch (e) { updateBusy = ''; setStatus(`Update failed: ${e}`); renderBanner(); }
}
function renderBanner() {
  const b = document.getElementById('banner');
  if (!updateInfo) { b.replaceChildren(); return; }
  b.replaceChildren(el('div', { class: 'banner' },
    el('div', { class: 'grow', text: updateBusy || `Version ${updateInfo.version} is available (you have ${updateInfo.current}).` }),
    updateBusy ? null : el('button', { class: 'btn primary', text: 'Install and restart', onclick: () => installUpdate(() => {}) }),
    updateBusy ? null : el('button', { class: 'btn', text: 'Later', onclick: () => { updateInfo = null; renderBanner(); } })));
}

// ---------- player actions ----------
async function openFiles() {
  const picked = await dialog.open({ multiple: true, filters: [{ name: 'Audio', extensions: AUDIO_EXT }] });
  if (!picked) return;
  const paths = Array.isArray(picked) ? picked : [picked];
  try { await invoke('player_open', { paths, autoplay: true }); } catch (e) { toast(String(e)); }
}
const transport = (big) => el('div', { class: 'controls' },
  el('button', { class: 'btn icon', title: 'Previous', text: '⏮', onclick: () => invoke('player_prev') }),
  el('button', { class: `btn icon ${big ? 'big' : ''} primary`, id: 'play-btn', title: 'Play / pause', text: clock.playing ? '⏸' : '▶', onclick: () => { window.dispatchEvent(new Event('player-toggle')); invoke('player_toggle'); } }),
  el('button', { class: 'btn icon', title: 'Next', text: '⏭', onclick: () => invoke('player_next') }));

const sourceRow = () => select('Music source',
  [['local', 'Local files (built-in player)'], ['system', 'Follow another app (Spotify, browser…)']],
  () => settings.general.source, (v) => change((s) => { s.general.source = v; }));
const SOURCE_HINT = 'Follow another app shows synced lyrics for whatever Windows reports as playing, e.g. the Spotify desktop app. Playback is controlled in that app; seeking and word-level sync are not available, and sync can be off by a fraction of a second.';

// ---------- pages ----------
function pageHome() {
  const art = el('div', { class: 'art' }, '♪');
  const t = el('div', { class: 't' }), a = el('div', { class: 'a' });
  const fill = el('i'), cur = el('span'), dur = el('span');
  const bar = el('div', { class: 'bar', onclick: (e) => {
    if (!clock.duration) return;
    const r = bar.getBoundingClientRect();
    const ms = Math.floor(((e.clientX - r.left) / r.width) * clock.duration);
    window.dispatchEvent(new CustomEvent('lyrics-seek', { detail: ms }));
    invoke('player_seek', { ms }).catch((er) => toast(String(er)));
  } }, fill);
  const lv = el('div', { class: 'lv mask', style: 'height:150px' });
  const view = new LyricsView(lv, 'list');
  view.setUpdate(lyricsState);

  const paintTrack = () => {
    t.textContent = track ? track.title : 'Nothing playing';
    a.textContent = track ? [track.artist, track.album].filter(Boolean).join(' — ') : (settings.general.source === 'system' ? 'Waiting for another app to play something…' : 'Open an audio file to start.');
    art.style.backgroundImage = artwork ? `url("${artwork}")` : '';
    art.textContent = artwork ? '' : '♪';
  };
  const paintProgress = (pos) => {
    cur.textContent = fmtTime(pos); dur.textContent = fmtTime(clock.duration);
    fill.style.width = clock.duration ? `${Math.min(100, (pos / clock.duration) * 100)}%` : '0%';
    const pb = document.getElementById('play-btn'); if (pb) pb.textContent = clock.playing ? '⏸' : '▶';
  };
  // Timer-driven (line changes + 4 Hz progress) instead of a 60 fps animation loop.
  const driver = createDriver(view, clock, { extra: paintProgress, extraMs: 250 });
  const paint = () => { paintProgress(clock.now()); driver.kick(); };
  pageCtl = { paint, track: paintTrack, dispose: () => driver.destroy(), lyrics: (u) => { view.setUpdate(u); view.tick(clock.now(), true); driver.kick(); } };
  paintTrack(); paint();
  return [
    el('h1', { text: 'Home' }),
    card(null, el('div', { class: 'np' }, art, el('div', { class: 'meta' }, t, a, bar, el('div', { class: 'times' }, cur, dur), transport(true),
      el('div', { class: 'controls' }, el('button', { class: 'btn', text: 'Open files…', onclick: openFiles }),
        el('button', { class: 'btn primary', text: 'Floating player', onclick: () => invoke('window_action', { action: 'toggle-float' }) }))))),
    card('Music source', sourceRow(), el('div', { class: 'muted', text: SOURCE_HINT })),
    card('Lyrics', lv),
  ];
}

function pageLyrics() {
  const L = (k, label, hint) => toggle(label, hint, () => settings.lyrics[k], (v) => change((s) => { s.lyrics[k] = v; }));
  const status = el('div', { class: 'muted' });
  const list = el('div');
  const info = el('div', { class: 'muted' });
  const title = el('input', { type: 'text', placeholder: 'Title' }), artist = el('input', { type: 'text', placeholder: 'Artist' });
  title.value = track ? track.title : ''; artist.value = track ? track.artist : '';
  const paint = () => {
    const u = lyricsState;
    status.textContent = u.message || ({ idle: 'No track loaded.', searching: 'Searching…', found: 'Lyrics loaded.', choose: 'Pick the correct version.', none: 'No lyrics found.', error: 'Providers could not be reached.' }[u.status] || '');
    list.replaceChildren();
    (u.candidates || []).forEach((c) => {
      const m = c.lyrics.meta;
      list.append(el('div', { class: 'row' },
        el('div', { class: 'grow' }, `${m.title} — ${m.artist}`, el('div', { class: 'muted', text: `${m.album || 'Unknown album'} · ${m.duration_secs ? fmtTime(m.duration_secs * 1000) : '?'} · ${c.lyrics.provider} · ${c.lyrics.sync} sync` })),
        el('span', { class: `badge ${c.confidence >= 0.85 ? 'ok' : 'warn'}`, text: `${Math.round(c.confidence * 100)}% match` }),
        el('button', { class: 'btn', text: 'Use', onclick: () => invoke('lyrics_select', { lyrics: c.lyrics }) })));
    });
    const l = u.lyrics;
    info.textContent = l ? `Source: ${l.provider}${l.source_url ? ` (${l.source_url})` : ''} · sync: ${l.sync} · ${l.lines.length} lines` : '';
    if (u.errors && u.errors.length) info.textContent += `  Provider errors: ${u.errors.map(([id, e]) => `${id}: ${e}`).join('; ')}`;
  };
  pageCtl = { lyrics: paint };
  paint();
  const search = async () => { try { status.textContent = 'Searching…'; await invoke('lyrics_search', { title: title.value, artist: artist.value }); } catch (e) { status.textContent = String(e); } };
  const importLrc = async () => {
    const p = await dialog.open({ multiple: false, filters: [{ name: 'LRC / TTML lyrics', extensions: ['lrc', 'ttml'] }] });
    if (p) try { await invoke('lyrics_import', { path: p }); } catch (e) { toast(String(e)); }
  };
  return [el('h1', { text: 'Lyrics' }),
    card('Manual search', el('div', { class: 'row' }, title, artist, el('button', { class: 'btn primary', text: 'Search', onclick: search }), el('button', { class: 'btn', text: 'Import file…', onclick: importLrc })), status, list),
    card('Current lyrics', info, el('div', { class: 'controls' }, el('button', { class: 'btn', text: 'Wrong lyrics? Try the next version', onclick: async (e) => { e.target.disabled = true; try { toast(await invoke('lyrics_next_version')); } catch (err) { toast(String(err)); } e.target.disabled = false; } }))),
    card('Lyrics behaviour',
      el('div', { class: 'muted', text: 'How lyrics behave. The look (style, colours, glow) is under Appearance.' }),
      L('word_by_word', 'Word-by-word highlighting', 'When the lyrics carry word timing (.ttml or enhanced .lrc). Word lift and Plain sweep use it.'),
      L('click_to_seek', 'Click a line to jump there', 'Not available while click-through is on in the floating player. When following another app, Windows decides whether that app obeys.'),
      L('estimate_words', 'Estimate word timing', 'When a song only has line timing (most LRCLIB lyrics), spread the words across the line so word-by-word styles still work. This is a guess from word length, not real timing; songs with real word timing (.ttml / enhanced .lrc) always use that.'),
      L('background_vocals', 'Backing vocals', 'Show "(ooh)" parts small under their line.'),
      L('duet_alignment', 'Duet alignment', 'Second singer on the other side, when the lyrics file says who sings.'),
      L('instrumental_dots', 'Instrumental dots', 'Three dots during gaps of 4 seconds or more.'),
      L('distance_falloff', 'Distance falloff', 'Lines further from the current one get blurrier and fainter.'),
      slider('Falloff blur per step', 0, 4, 0.25, () => settings.lyrics.falloff_blur, (v) => change((s) => { s.lyrics.falloff_blur = v; }), ' px'),
      L('reduce_motion', 'Reduce motion', 'No gliding, lifting or scaling; the highlight still follows the song.'),
      L('reduce_blur', 'Reduce blur', 'Never blur inactive lines (lighter on weak graphics cards).')),
    timingCard()];
}

/** Per-song timing: shifts this song's lyrics earlier/later; remembered by title + artist. */
function timingCard() {
  const out = el('b', { text: '0 ms' });
  const show = () => { out.textContent = `${lyricsCfg.offsetMs > 0 ? '+' : ''}${lyricsCfg.offsetMs} ms`; };
  const set = (ms) => invoke('lyrics_offset_set', { ms }).catch((e) => toast(String(e)));
  const bump = (d) => () => set(lyricsCfg.offsetMs + d);
  show();
  window.addEventListener('lyrics-offset', show);
  const stop = new MutationObserver(() => { if (!out.isConnected) { window.removeEventListener('lyrics-offset', show); stop.disconnect(); } });
  stop.observe(document.body, { childList: true, subtree: true });
  return card('This song’s timing',
    el('div', { class: 'muted', text: 'If the lyrics come too early or too late, shift them. Remembered for this song only. Positive = lyrics later.' }),
    el('div', { class: 'row' }, el('div', { class: 'grow' }, 'Offset ', out),
      el('button', { class: 'btn', text: '−500', onclick: bump(-500) }), el('button', { class: 'btn', text: '−100', onclick: bump(-100) }),
      el('button', { class: 'btn', text: '+100', onclick: bump(100) }), el('button', { class: 'btn', text: '+500', onclick: bump(500) }),
      el('button', { class: 'btn', text: 'Reset', onclick: () => set(0) })));
}

/** API-key box for providers that need the user's own key. The key goes to the Windows Credential Manager through the
 *  backend; it is never shown again, never stored in settings, and never read back into the page. */
function pageProviders() {
  const wrap = el('div');
  const draw = (list) => {
    wrap.replaceChildren();
    const impl = list.filter((p) => p.info.supported);
    const label = { available: ['Available (not tested)', 'off'], connected: ['Connected', 'ok'], disabled: ['Disabled', 'off'], unsupported: ['Unsupported', 'off'], auth_required: ['Authentication required', 'warn'], rate_limited: ['Rate limited', 'warn'], temporarily_unavailable: ['Temporarily unavailable', 'err'] };
    list.forEach((p) => {
      const [txt, cls] = label[p.state] || [p.state, 'off'];
      const idx = impl.findIndex((x) => x.info.id === p.info.id);
      const dis = settings.providers.disabled.includes(p.info.id);
      const sw = el('input', { type: 'checkbox', disabled: !p.info.supported });
      sw.checked = p.info.supported && !dis;
      sw.onchange = () => { change((s) => { const d = new Set(s.providers.disabled); sw.checked ? d.delete(p.info.id) : d.add(p.info.id); s.providers.disabled = [...d]; }); setTimeout(load, 500); };
      const move = (dir) => { const order = impl.map((x) => x.info.id); const j = idx + dir; if (j < 0 || j >= order.length) return; [order[idx], order[j]] = [order[j], order[idx]]; change((s) => { s.providers.order = order; }); setTimeout(load, 500); };
      wrap.append(card(null,
        el('div', { class: 'row' }, el('div', { class: 'grow' }, el('b', { text: p.info.name }), el('div', { class: 'muted', text: p.info.website })),
          el('span', { class: `badge ${cls}`, text: txt }),
          p.info.supported ? el('label', { class: 'switch' }, sw, el('span')) : null),
        el('div', { class: 'muted', text: `Sync: ${p.info.best_sync}${p.info.fallback ? ' · used only when earlier providers find nothing' : ''} · API key: ${p.info.requires_key ? 'required' : 'not required'}${p.last_success_unix ? ` · last success: ${new Date(p.last_success_unix * 1000).toLocaleString()}` : ''}` }),
        el('div', { class: 'muted', text: p.info.note, style: 'margin-top:6px' }),
        p.last_error ? el('div', { class: 'badge err', text: p.last_error, style: 'margin-top:6px;display:inline-block' }) : null,
        p.info.supported ? el('div', { class: 'controls', style: 'margin-top:8px' },
          el('button', { class: 'btn', text: 'Test connection', onclick: async (e) => { e.target.disabled = true; try { draw(await invoke('provider_test', { id: p.info.id })); } catch (er) { toast(String(er)); } } }),
          el('button', { class: 'btn icon', text: '↑', title: 'Higher priority', onclick: () => move(-1) }),
          el('button', { class: 'btn icon', text: '↓', title: 'Lower priority', onclick: () => move(1) })) : null));
    });
  };
  const load = async () => draw(await invoke('providers_status'));
  load();
  return [el('h1', { text: 'Providers' }),
    el('p', { class: 'muted', text: 'A provider is shown as Connected only after a real request to it has succeeded. Only providers that are really built in are listed here; GlassLyrics does not scrape websites.' }), wrap];
}

// ---------- Appearance ----------
const PV = { compact: [420, 120, 1], lyrics: [460, 260, 1], full: [520, 580, 0.72], vinyl: [980, 600, 0.5], typo: [900, 560, 0.55] }; // window size (logical px) and preview scale
const MODE_LABEL = { compact: 'Compact', lyrics: 'Lyrics', full: 'Full player', vinyl: 'Vinyl', typo: 'Lyric Typography' };
let ppMode = null;      // which player mode the Appearance page edits and previews (null = the one the player is in)
let appTab = 'player';  // 'player' | 'main'

const DEMO = ['Previous lyric line', 'The current line is highlighted', 'And the next one fades in', 'Then the song carries on'];
function demoLyrics() {
  const line = (text, i) => {
    const a = i * 2400, b = a + 2400, ws = text.split(' ');
    const words = ws.map((w, k) => ({ start_ms: Math.round(a + (k * 2200) / ws.length), end_ms: Math.round(a + ((k + 1) * 2200) / ws.length), text: k < ws.length - 1 ? `${w} ` : w }));
    return { start_ms: a, end_ms: b, text, words };
  };
  return { status: 'found', lyrics: { sync: 'word', instrumental: false, lines: DEMO.map(line) } };
}

/** The floating player at real size, scaled down, drawn with the same CSS and the same variables as the real window. */
function floatPreview(mode, onLook) {
  const [w, h, k] = PV[mode];
  const lv = el('div', { class: 'lv' });
  const view = new LyricsView(lv, mode === 'compact' ? 'single' : 'list', { preview: true });
  view.setUpdate(demoLyrics());
  view.onLine = () => fitSingleLine(view);
  const t0 = performance.now();
  let vin = null;
  const driver = createDriver(view, { playing: true, now: () => 2000 + ((performance.now() - t0) % 9000) }, { extra: () => vin && vin.paint(), extraMs: mode === 'vinyl' ? 250 : 0 });
  driver.kick();
  const art = el('div', { class: 'art', text: artwork ? '' : '♪' });
  if (artwork) art.style.backgroundImage = `url("${artwork}")`;
  const artbg = el('div', { class: `float-art-bg${artwork ? ' on' : ''}` });
  if (artwork) artbg.style.backgroundImage = `url("${artwork}")`;
  const info = el('div', { class: 'info' }, el('div', { class: 't', text: track ? track.title : 'Song title' }), el('div', { class: 'a', text: track ? track.artist || '' : 'Artist' }));
  const head = el('div', { class: 'head' }, art, info);
  const body = el('div', { class: 'body' }, head);
  if (mode === 'compact') info.append(lv); else body.append(lv);
  if (mode === 'full' || mode === 'vinyl') {
    body.append(el('div', { class: 'controls-row' },
      el('div', { class: 'bar' }, el('i', { style: 'width:38%' })),
      el('div', { class: 'times' }, el('span', { text: '1:12' }), el('span', { text: '3:08' })),
      el('div', { class: 'controls' }, ...[['btn icon', 'skip-back'], ['btn icon big primary', 'pause'], ['btn icon', 'skip-forward']].map(([c, i]) => { const b = el('button', { class: c }); setIcon(b, i); return b; }))));
  }
  const typoEl = el('div', { class: 'typo' });
  const mini = el('div', { class: 'mini' }, ...[['tool', 'skip-back'], ['tool play', 'pause'], ['tool', 'skip-forward']].map(([c, i]) => { const b = el('button', { class: c }); setIcon(b, i); return b; }));
  const miInfo = el('div', { class: 'mini-info' }, el('span', { class: 'mi-run' }, el('b', { text: track ? track.title : 'Song title' }), el('span', { text: ` · ${track ? track.artist || 'Artist' : 'Artist'}` })));
  const pv = el('div', { class: `float pv mode-${mode}`, style: `width:${w}px;height:${h}px;transform:scale(${k})` },
    el('div', { class: 'frame' }, artbg, ...(mode === 'vinyl' ? [vinylNode()] : []), ...(mode === 'typo' ? [typoEl] : []), mini, miInfo, body));
  const holder = el('div', { class: 'pv-holder', style: `width:${Math.round(w * k)}px;height:${Math.round(h * k)}px` }, pv);
  let palette = null, ty = null;
  const look = () => { paintLook(pv, floatLook(settings, mode, palette)); if (vin) vin.layout(); if (ty) ty.applyLook(); };
  if (mode === 'vinyl') {
    const vclock = { playing: true, loaded: true, duration: 200000, now: () => 20000 + ((performance.now() - t0) * 4) % 160000 }; // the needle visibly travels
    vin = new Vinyl(pv, pv.querySelector('.frame'), vclock, () => settings.appearance.vinyl);
    vin.setCover(artwork || null);
  }
  if (mode === 'typo') {
    const hx = (h) => { const n = parseInt(String(h).replace('#', '').slice(0, 6), 16); return [(n >> 16) & 255, (n >> 8) & 255, n & 255]; };
    const tclock = { playing: true, loaded: true, duration: 200000, now: () => 2000 + ((performance.now() - t0) % 9600) };
    ty = new Typo(typoEl, tclock, () => ({ look: settings.appearance.typography, accent: hx(settings.appearance.accent) }));
    ty.setUpdate(demoLyrics());
    ty.setActive(true);
    if (artwork) ty.setArtwork(artwork);
  }
  look();
  if (artwork) paletteOf(artwork).then((p) => { palette = p; look(); });
  return { node: el('div', { class: 'pv-stage' }, holder), look, dispose: () => { driver.destroy(); if (ty) ty.destroy(); }, restyle: () => { view.restyle(); driver.kick(); } };
}

const segmented = (options, get, set) => {
  const box = el('div', { class: 'seg' });
  options.forEach(([v, t]) => box.append(el('button', { class: `seg-b${get() === v ? ' on' : ''}`, text: t, onclick: () => set(v) })));
  return box;
};

const gradientRows = (get, setKey) => [
  color('Gradient start', () => get('from'), (v) => setKey('from', v)),
  color('Gradient end', () => get('to'), (v) => setKey('to', v)),
  slider('Gradient angle', 0, 360, 5, () => get('angle'), (v) => setKey('angle', v), '°'),
];

function pageAppearance() {
  const head = [el('h1', { text: 'Appearance' }),
    segmented([['player', 'Floating player'], ['main', 'Main menu']], () => appTab, (v) => { appTab = v; show('Appearance'); }),
    el('div', { class: 'muted', style: 'margin:8px 0 14px', text: appTab === 'player' ? 'These settings only change the floating player. The main menu has its own settings.' : 'These settings only change this window. The floating player has its own settings.' })];
  return appTab === 'main' ? [...head, ...mainAppearance()] : [...head, ...playerAppearance()];
}

function mainAppearance() {
  const m = settings.main;
  const M = (k) => () => m[k];
  const SM = (k) => (v) => change((s) => { s.main[k] = v; });
  return [
    card('Theme',
      select('Theme', [['dark', 'Dark glass'], ['amoled', 'AMOLED dark (pure black)'], ['light', 'Light glass']], M('theme'), (v) => { SM('theme')(v); }),
      color('Highlight color (start)', M('accent'), SM('accent')),
      color('Highlight color (end)', M('accent_2'), SM('accent_2')),
      el('div', { class: 'muted', text: 'Selected tabs, buttons and switches fade from the start to the end color.' })),
    card('Background',
      toggle('Custom background gradient', 'Replaces the theme background of this window with your own gradient.', M('custom_gradient'), (v) => { SM('custom_gradient')(v); show('Appearance'); }),
      ...(m.custom_gradient ? gradientRows((k) => ({ from: m.gradient_from, to: m.gradient_to, angle: m.gradient_angle })[k], (k, v) => SM({ from: 'gradient_from', to: 'gradient_to', angle: 'gradient_angle' }[k])(v)) : []),
      el('div', { class: 'muted', text: m.theme === 'amoled' ? 'AMOLED is flat black; a custom gradient replaces it while it is turned on.' : 'The window is translucent (Windows acrylic) unless a theme or gradient covers it.' })),
    card('Glass',
      slider('Glass blur', 0, 60, 1, M('blur'), SM('blur'), 'px'),
      el('div', { class: 'muted', text: 'Blur behind the cards of this window. (The desktop behind the window is blurred by Windows itself and has a fixed strength.)' })),
  ];
}

function playerAppearance() {
  const a = settings.appearance;
  if (!ppMode) ppMode = settings.window.mode;
  const mode = ppMode;
  const pv = floatPreview(mode);
  pageCtl = { look: pv.look, restyle: pv.restyle, dispose: pv.dispose };
  const A = (k) => () => a[k];
  const S = (k) => (v) => change((s) => { s.appearance[k] = v; });
  if (mode === 'typo') return typographyAppearance(pv, a);
  const ms = a.modes[mode];
  const MS = (k) => () => ms[k];
  const SMs = (k) => (v) => change((s) => { s.appearance.modes[mode][k] = v; });
  const av = a.vinyl;
  const SV = (k) => (v) => change((s) => { s.appearance.vinyl[k] = v; });
  const grad = { from: a.gradient_from, to: a.gradient_to, angle: a.gradient_angle };
  const keyOf = { from: 'gradient_from', to: 'gradient_to', angle: 'gradient_angle' };
  return [
    card('Live preview',
      segmented(Object.entries(MODE_LABEL), () => mode, (v) => { ppMode = v; show('Appearance'); }),
      pv.node,
      el('div', { class: 'muted', style: 'margin-top:8px', text: `Showing ${MODE_LABEL[mode]} mode${mode === settings.window.mode ? ' (the mode the player is in now)' : ''}. Hover the preview to see the small buttons and title.` })),
    el('div', { class: 'grid2' },
      card(`Text — ${MODE_LABEL[mode]} mode`,
        slider('Text size', 10, 72, 1, MS('font_size'), SMs('font_size'), 'px'),
        slider('Font weight', 100, 900, 100, MS('font_weight'), SMs('font_weight')),
        slider('Line spacing', 1, 3, 0.05, MS('line_spacing'), SMs('line_spacing')),
        select('Alignment', [['left', 'Left'], ['center', 'Center'], ['right', 'Right']], MS('align'), SMs('align')),
        el('div', { class: 'muted', text: 'Each mode remembers its own text settings.' })),
      card('Colors',
        select('Theme', [['dark', 'Dark glass'], ['light', 'Light glass']], A('theme'), S('theme')),
        color('Accent color', A('accent'), S('accent')),
        color('Lyric color', A('text_color'), S('text_color')),
        color('Active lyric color', A('active_color'), S('active_color')),
        color('Timeline color', A('timeline_color'), S('timeline_color')),
        color('Play / pause button color', A('button_color'), S('button_color')))),
    ...(mode === 'vinyl' ? [card('Vinyl record and background',
      select('Background', [['album', 'Tinted by the album colors'], ['follow', 'Same as the other modes (Background card below)'], ['cover_blur', 'Blurred album cover'], ['black', 'Black']], () => av.background, (v) => { SV('background')(v); show('Appearance'); }),
      ...(av.background === 'album' ? [slider('Album tint strength', 0, 1, 0.02, () => av.tint_strength, SV('tint_strength'))] : []),
      slider('Record size', 0.7, 1.3, 0.05, () => av.disc_size, SV('disc_size')),
      slider('Seconds per turn', 3, 40, 1, () => av.spin_seconds, SV('spin_seconds'), ' s'),
      slider('Groove lines', 0, 1, 0.05, () => av.groove_strength, SV('groove_strength')),
      toggle('Light reflection on the record', null, () => av.sheen, SV('sheen')),
      toggle('Tonearm', 'The needle still follows the song when shown.', () => av.show_needle, SV('show_needle')),
      el('div', { class: 'muted', text: 'Font, colors, lyric style, highlight and timeline colors are shared with the other modes; text size, weight and spacing for this mode are in the Text card. Text also grows and shrinks with the window.' }))] : []),
    card('Background',
      select('Background', [['solid', 'Solid glass'], ['custom_gradient', 'Custom gradient'], ['album_gradient', 'Gradient from the album colors']], A('bg_mode'), (v) => { S('bg_mode')(v); show('Appearance'); }),
      ...(a.bg_mode === 'custom_gradient' ? gradientRows((k) => grad[k], (k, v) => S(keyOf[k])(v)) : []),
      ...(a.bg_mode === 'album_gradient' ? [slider('Gradient angle', 0, 360, 5, () => a.gradient_angle, S('gradient_angle'), '°'), el('div', { class: 'muted', text: 'Colors are taken from the cover of the song that is playing (computed once per song). Without a cover the custom gradient colors are used.' })] : []),
      toggle('Album artwork background', 'Cover-based layer behind the lyrics', A('artwork_background'), S('artwork_background')),
      select('Artwork background style', [['blur', 'Blurred cover'], ['topography', 'Topography (slowly moving contour map)'], ['topography_still', 'Topography (still, lowest cost)']], A('artwork_style'), S('artwork_style')),
      slider('Background opacity', 0, 1, 0.01, A('bg_opacity'), S('bg_opacity')),
      slider('Glass blur', 0, 60, 1, A('blur'), S('blur'), 'px'),
      el('div', { class: 'muted', text: 'Glass blur softens the blurred-cover background (0 = sharp cover). Blurring the desktop behind the window is not possible from inside a transparent window; use Windows acrylic / Mica on the Window page for that.' }),
      slider('Border opacity', 0, 1, 0.01, A('border_opacity'), S('border_opacity')),
      slider('Corner radius', 0, 48, 1, A('corner_radius'), S('corner_radius'), 'px'),
      el('div', { class: 'muted', text: 'While Windows acrylic or Mica is on (Window page) the corners are fixed at 8 px, the rounding Windows itself applies to the backdrop.' })),
    card('Lyrics',
      slider('Current line highlight', 0, 1, 0.05, A('highlight'), S('highlight')),
      slider('Other lines: opacity', 0.1, 1, 0.05, A('inactive_opacity'), S('inactive_opacity')),
      slider('Other lines: blur', 0, 8, 0.5, A('inactive_blur'), S('inactive_blur'), 'px'),
      el('div', { class: 'muted', text: 'Highlight makes the current line glow and grow more. Lower opacity and a little blur on the other lines make the current one easier to follow (blur uses a bit of GPU). Applies to the Lyrics and Full modes.' }),
      select('Lyric style', [['rise_glow', 'Rise & glow'], ['shimmer', 'Shimmer sweep'], ['word_lift', 'Word lift'], ['plain_sweep', 'Plain sweep'], ['rise_word', 'Rise & word glow (smooth, word by word)'], ['bubbly', 'Bubbly pop (bouncy, with little bubbles, word by word)']], A('lyric_style'), S('lyric_style')),
      el('div', { class: 'muted', text: 'Word lift and Plain sweep use word timing when a song has it; otherwise word timing is estimated from the line.' }),
      select('Lyric animation', [['smooth', 'Smooth scroll'], ['fade', 'Fade only'], ['none', 'None']], A('animation'), S('animation')),
      select('Font preset', FONT_PRESETS.map(([id, label]) => [id, label]), () => (FONT_PRESETS.find(([, , v]) => v === a.font_family) || ['custom'])[0], (id) => { const f = FONT_PRESETS.find(([k]) => k === id); if (f && f[2]) { change((s) => { s.appearance.font_family = f[2]; }); show('Appearance'); } }),
      textRow('Font family', A('font_family'), S('font_family'), 'SF Pro Display is used when installed (Apple does not allow bundling it); otherwise the bundled Inter, which looks very similar.')),
  ];
}

/** Lyric Typography: one card per group of features, every feature adjustable. Changes show in the preview at once. */
function typographyAppearance(pv, a) {
  const t = a.typography;
  const T = (k) => () => t[k];
  const ST = (k) => (v) => change((s) => { s.appearance.typography[k] = v; });
  const STr = (k) => (v) => { ST(k)(v); show('Appearance'); };
  return [
    card('Live preview',
      segmented(Object.entries(MODE_LABEL), () => 'typo', (v) => { ppMode = v; show('Appearance'); }),
      pv.node,
      el('div', { class: 'muted', style: 'margin-top:8px', text: `Showing Lyric Typography${settings.window.mode === 'typo' ? ' (the mode the player is in now)' : ''}. Words and layouts follow the demo lyrics; the layout of a line is picked when the line starts.` })),
    el('div', { class: 'grid2' },
      card('Layout',
        select('Layout', [['auto', 'Auto (picked per line)'], ['stack', 'Stack'], ['slide', 'Slide'], ['zoom', 'Zoom'], ['letters', 'Letters'], ['scatter', 'Scatter'], ['flow', 'Flow'], ['graph', 'Graph (tree of words)']], T('layout'), ST('layout')),
        el('div', { class: 'muted', text: 'Auto chooses from the length of the line, how fast it is sung and whether it repeats (a chorus). Stack: big rows. Slide: huge staggered rows. Zoom: words fly in. Letters: letters flip in. Scatter: a collage. Flow: the line is shown dim and lights up. Graph: key words on a curving trunk with small words hanging off them.' }),
        slider('Text size', 0.5, 1.4, 0.05, T('size'), ST('size'), '×'),
        slider('Random tilt', 0, 12, 0.5, T('tilt'), ST('tilt'), '°'),
        toggle('Song name and artist during an instrumental intro', 'Shown before the first lyric (and for songs without lyrics), then replaced by the lyrics.', T('intro_title'), ST('intro_title')),
        select('Words appear', [['words', 'As they are sung'], ['line', 'The whole line at once']], T('reveal'), ST('reveal'))),
      card('Type',
        select('Font', [['sans', 'Sans (SF Pro / Inter)'], ['rounded', 'Rounded'], ['serif', 'Serif'], ['mono', 'Monospace'], ['condensed', 'Condensed']], T('font'), ST('font')),
        slider('Weight', 400, 900, 100, T('weight'), ST('weight')),
        toggle('Capital letters', null, T('uppercase'), ST('uppercase')),
        slider('Letter spacing', -0.06, 0.2, 0.01, T('letter_spacing'), ST('letter_spacing'), ' em'),
        color('Text color', T('text_color'), ST('text_color')))),
    el('div', { class: 'grid2' },
      card('Highlight words',
        toggle('Highlight a few words in every line', null, T('highlight'), STr('highlight')),
        ...(t.highlight ? [
          slider('Most words per line', 1, 4, 1, T('highlight_count'), ST('highlight_count')),
          select('Highlight color', [['album', 'From the album cover'], ['accent', 'Accent color'], ['custom', 'Custom'], ['rainbow', 'Rainbow']], T('highlight_color'), STr('highlight_color')),
          ...(t.highlight_color === 'custom' ? [color('Custom highlight color', T('highlight_custom'), ST('highlight_custom'))] : []),
          slider('Glow', 0, 1, 0.05, T('glow'), ST('glow'))] : []),
        toggle('Soften backing vocals', 'Backing words are drawn in a softer grey.', T('dim_backing'), ST('dim_backing'))),
      card('Motion',
        slider('Animation speed', 0.5, 2, 0.05, T('speed'), ST('speed'), '×'),
        slider('Bounce', 0, 1, 0.05, T('bounce'), ST('bounce')),
        slider('Travel distance', 0.3, 2, 0.05, T('travel'), ST('travel'), '×'),
        toggle('Motion trail', 'A faint copy follows each word while it moves.', T('motion_blur'), ST('motion_blur')),
        slider('Sway (tilts left, then right)', 0, 8, 0.5, T('sway'), ST('sway'), '°'),
        slider('Sway: seconds per swing', 2, 24, 1, T('sway_seconds'), ST('sway_seconds'), ' s'),
        slider('Letter delay (Letters layout)', 10, 80, 2, T('letter_delay'), ST('letter_delay'), ' ms'),
        select('Old line leaves by', [['fade', 'Fading'], ['up', 'Rising and fading'], ['shrink', 'Shrinking'], ['none', 'Disappearing at once']], T('exit'), ST('exit')))),
    card('Moving background',
      select('Background', [['aurora', 'Aurora (drifting color clouds)'], ['waves', 'Waves (flowing light bands)'], ['album_blur', 'Blurred album cover, slowly moving'], ['solid', 'Solid color']], T('bg_style'), ST('bg_style')),
      select('Colors from', [['album', 'The album cover'], ['accent', 'Accent color'], ['custom', 'A custom color']], T('bg_color'), STr('bg_color')),
      ...(t.bg_color === 'custom' ? [color('Custom background color', T('bg_custom'), ST('bg_custom'))] : []),
      slider('Background speed', 0.2, 3, 0.1, T('bg_speed'), ST('bg_speed'), '×'),
      slider('Background brightness', 0, 1, 0.05, T('bg_intensity'), ST('bg_intensity')),
      toggle('Ripples with every sung word', 'A soft ring spreads across the background each time a word is sung.', T('ripples'), STr('ripples')),
      ...(t.ripples ? [slider('Ripple strength', 0, 1, 0.05, T('ripple_strength'), ST('ripple_strength'))] : []),
      slider('Film grain', 0, 0.5, 0.02, T('grain'), ST('grain')),
      slider('Dark edges', 0, 1, 0.05, T('vignette'), ST('vignette')),
      select('Background frame rate', [[15, '15 fps (lowest CPU)'], [24, '24 fps'], [30, '30 fps (recommended)'], [60, '60 fps (smoothest)']], T('bg_fps'), (v) => ST('bg_fps')(Number(v))),
      el('div', { class: 'muted', text: 'The background is drawn at a small size and stretched, so even 60 fps is cheap; it pauses while the music is paused or the window is hidden. Layout and motion ideas: LyricalStudio (MIT).' })),
  ];
}

function pageWindow() {
  const w = settings.window;
  const W = (k) => () => w[k];
  const Sw = (k) => (v) => change((s) => { s.window[k] = v; });
  return [el('h1', { text: 'Window' }),
    card('Floating player',
      el('div', { class: 'row' }, el('div', { class: 'grow', text: 'Show floating player' }), el('button', { class: 'btn primary', text: 'Show / hide', onclick: () => invoke('window_action', { action: 'toggle-float' }) })),
      select('Mode', [['compact', 'Compact'], ['lyrics', 'Lyrics'], ['full', 'Full player'], ['vinyl', 'Vinyl (turntable)'], ['typo', 'Lyric Typography (kinetic type)']], W('mode'), Sw('mode')),
      toggle('Always on top', null, W('always_on_top'), Sw('always_on_top')),
      toggle('Show in taskbar and Alt+Tab', 'The floating player is its own window, so you can Alt+Tab to it and click its taskbar button.', W('show_in_taskbar'), Sw('show_in_taskbar')),
      toggle('Click-through', 'Mouse clicks pass through the player. Turn it off again from the tray menu.', W('click_through'), Sw('click_through')),
      slider('Window opacity', 0.2, 1, 0.01, W('opacity'), Sw('opacity')),
      select('Desktop backdrop', [['css', 'CSS only (lightest)'], ['acrylic', 'Windows acrylic blur'], ['mica', 'Windows 11 Mica']], W('backdrop'), Sw('backdrop')),
      el('div', { class: 'muted', text: 'Position and size are remembered automatically: drag and resize the floating window directly. Acrylic and Mica are real desktop blur; they need Windows 10 1809+ / Windows 11 and can cost a little GPU while resizing.' })),
    card('Blur strength', el('div', { class: 'muted', text: 'Glass blur is set on the Appearance page.' }))];
}

function pageLibrary() {
  const list = el('div'), folders = el('div'), recent = el('div');
  const drawFolders = () => {
    folders.replaceChildren(...settings.library.folders.map((f) => el('div', { class: 'row' }, el('div', { class: 'grow', text: f }), el('button', { class: 'btn', text: 'Remove', onclick: async () => { await invoke('library_remove_folder', { path: f }); } }))));
    if (!settings.library.folders.length) folders.append(el('div', { class: 'muted', text: 'No folders yet.' }));
    recent.replaceChildren(...settings.library.recent.slice(0, 10).map((p) => el('div', { class: 'row' }, el('div', { class: 'grow', text: p.split(/[\\/]/).pop() }), el('button', { class: 'btn', text: 'Play', onclick: () => invoke('player_open', { paths: [p], autoplay: true }).catch((e) => toast(String(e))) }))));
    if (!settings.library.recent.length) recent.append(el('div', { class: 'muted', text: 'Nothing played yet.' }));
  };
  pageCtl = { settings: drawFolders };
  drawFolders();
  const add = async () => { const p = await dialog.open({ directory: true, multiple: false }); if (p) try { await invoke('library_add_folder', { path: p }); } catch (e) { toast(String(e)); } };
  const scan = async (btn) => {
    btn.disabled = true; list.replaceChildren(el('div', { class: 'muted', text: 'Scanning…' }));
    try {
      const tracks = await invoke('library_scan');
      list.replaceChildren(el('div', { class: 'muted', text: `${tracks.length} audio files` }), ...tracks.slice(0, 500).map((t, i) => el('div', { class: 'row' },
        el('div', { class: 'grow' }, t.title, el('div', { class: 'muted', text: [t.artist, t.album].filter(Boolean).join(' — ') })),
        t.has_lrc ? el('span', { class: 'badge ok', text: 'LRC' }) : null,
        el('button', { class: 'btn', text: 'Play', onclick: () => invoke('player_open', { paths: tracks.slice(i).map((x) => x.path), autoplay: true }).catch((e) => toast(String(e))) }))));
      if (tracks.length > 500) list.append(el('div', { class: 'muted', text: `Showing the first 500 of ${tracks.length}.` }));
    } catch (e) { list.replaceChildren(el('div', { class: 'badge err', text: String(e) })); }
    btn.disabled = false;
  };
  const scanBtn = el('button', { class: 'btn primary', text: 'Scan folders', onclick: (e) => scan(e.target) });
  return [el('h1', { text: 'Library' }),
    card('Music folders', folders, el('div', { class: 'controls' }, el('button', { class: 'btn', text: 'Add folder…', onclick: add }), scanBtn)),
    card('Scanned files', list), card('Recently played', recent)];
}

function pageGeneral() {
  const g = settings.general;
  const G = (k) => () => g[k];
  const Sg = (k) => (v) => change((s) => { s.general[k] = v; });
  const cacheInfo = el('div', { class: 'muted', text: '…' });
  const load = async () => { const c = await invoke('cache_stats'); cacheInfo.textContent = `${c.hits} cached lyrics, ${c.misses} recent misses, ${(c.bytes / 1024).toFixed(0)} KB`; };
  load();
  const about = el('div', { class: 'muted' });
  invoke('app_info').then((i) => { about.textContent = `${i.name} ${i.version} · data folder: ${i.data_dir}`; });
  return [el('h1', { text: 'General' }),
    card('Windows',
      toggle('Start with Windows', null, G('start_with_windows'), Sg('start_with_windows')),
      toggle('Minimize to tray when closing', 'Closing the window keeps GlassLyrics running in the tray', G('minimize_to_tray'), Sg('minimize_to_tray')),
      toggle('Launch minimized', null, G('launch_minimized'), Sg('launch_minimized'))),
    card('Music source', sourceRow(), el('div', { class: 'muted', text: SOURCE_HINT })),
    card('Keyboard shortcuts',
      textRow('Show / hide floating player', G('shortcut_toggle'), Sg('shortcut_toggle'), 'e.g. Ctrl+Alt+L'),
      textRow('Play / pause', G('shortcut_play_pause'), Sg('shortcut_play_pause'), 'e.g. Ctrl+Alt+P'),
      textRow('Switch window mode (compact → lyrics → full)', G('shortcut_cycle_mode'), Sg('shortcut_cycle_mode'), 'e.g. Ctrl+Alt+M')),
    card('Cache', cacheInfo, el('div', { class: 'controls' }, el('button', { class: 'btn', text: 'Clear lyrics cache', onclick: async () => { await invoke('cache_clear'); load(); } }))),
    updatesCard(),
    card('About', about, el('div', { class: 'muted', text: 'Lyrics from LRCLIB (lrclib.net). Local LRC files and your own imports always take priority.' }))];
}

const FONT_PRESETS = [
  ['sf', 'SF Pro Display look (Inter fallback)', '"SF Pro Display", "Inter Variable", Inter, "Segoe UI Variable Display", "Segoe UI", "Microsoft YaHei UI", "Yu Gothic UI", "Malgun Gothic", system-ui, sans-serif'],
  ['segoe', 'Segoe UI Variable', '"Segoe UI Variable Display", "Segoe UI", "Microsoft YaHei UI", "Yu Gothic UI", "Malgun Gothic", system-ui, sans-serif'],
  ['serif', 'Georgia (serif)', 'Georgia, "Times New Roman", serif'],
  ['custom', 'Custom (edit below)', ''],
];
function updatesCard() {
  const status = el('div', { class: 'muted', text: updateInfo ? `Version ${updateInfo.version} is available.` : 'Updates are downloaded from the project’s GitHub releases, verified with a signature, and installed over the current version — no manual uninstall.' });
  const setStatus = (t) => { status.textContent = t; };
  const install = el('button', { class: 'btn primary', text: 'Install and restart', hidden: !updateInfo, onclick: () => installUpdate(setStatus) });
  const check = el('button', { class: 'btn', text: 'Check for updates', onclick: async () => {
    check.disabled = true; setStatus('Checking…');
    try {
      updateInfo = await invoke('check_update');
      setStatus(updateInfo ? `Version ${updateInfo.version} is available.${updateInfo.notes ? ' ' + updateInfo.notes : ''}` : 'You have the latest version.');
      install.hidden = !updateInfo; renderBanner();
    } catch (e) { setStatus(`Could not check for updates: ${e}`); }
    check.disabled = false;
  } });
  pageCtl = { ...(pageCtl || {}), progress: (p) => setStatus(p.total ? `Downloading… ${fmtMB(p.downloaded)} of ${fmtMB(p.total)}` : `Downloading… ${fmtMB(p.downloaded)}`) };
  return card('Updates',
    toggle('Check for updates at startup', 'You always choose when to install', () => settings.general.check_updates, (v) => change((s) => { s.general.check_updates = v; })),
    status, el('div', { class: 'controls' }, check, install));
}

const BUILDERS = { Home: pageHome, Lyrics: pageLyrics, Providers: pageProviders, Appearance: pageAppearance, Window: pageWindow, Library: pageLibrary, General: pageGeneral };

function show(name) {
  if (pageCtl && pageCtl.dispose) pageCtl.dispose();
  current = name; pageCtl = null;
  [...nav.children].forEach((b) => b.classList.toggle('on', b.textContent === name));
  page.replaceChildren(...BUILDERS[name]());
  page.scrollTop = 0;
}

// Repaint Home when the player clock changes (events / 1 s polls); between those the driver wakes itself.
function kick() { if (pageCtl && pageCtl.paint) pageCtl.paint(); }

/** Show a failure on screen instead of leaving the window blank. */
function showFatal(where, e) {
  const msg = `${where}: ${e && (e.stack || e.message) ? (e.message || e) : e}`;
  console.error(msg);
  const box = document.getElementById('fatal') || el('pre', { id: 'fatal', style: 'white-space:pre-wrap;user-select:text;margin:12px 22px;padding:12px;border-radius:12px;background:#0007;color:#ffb4b4;font:12px/1.5 Consolas,monospace' });
  box.textContent += `${msg}\n`;
  if (!box.isConnected) page.prepend(box);
}
window.addEventListener('error', (ev) => showFatal('Script error', ev.error || ev.message));
window.addEventListener('unhandledrejection', (ev) => showFatal('Unhandled error', ev.reason));

async function safe(name, fn, fallback) { try { return await fn(); } catch (e) { showFatal(name, e); return fallback; } }

async function init() {
  // Window buttons and the sidebar come first, so the window is usable even if a backend call fails.
  document.getElementById('w-min').onclick = () => invoke('window_action', { action: 'main-minimize' });
  document.getElementById('w-max').onclick = () => invoke('window_action', { action: 'main-maximize' });
  document.getElementById('w-close').onclick = () => invoke('window_action', { action: 'main-close' });
  PAGES.forEach((p) => nav.append(el('button', { class: 'nav', text: p, onclick: () => show(p) })));

  settings = await invokeWhenReady('get_settings');
  applyAppearance(settings, 'main');
  const cur = await safe('get_current_track', () => invokeWhenReady('get_current_track'), { track: null, artwork: null });
  track = cur.track; artwork = cur.artwork;
  lyricsState = await safe('get_lyrics_state', () => invokeWhenReady('get_lyrics_state'), lyricsState);
  try { show('Home'); } catch (e) { showFatal('Home page', e); }

  updateInfo = await safe('get_update_state', () => invokeWhenReady('get_update_state'), null);
  renderBanner();
  listen('update-available', (u) => { updateInfo = u; renderBanner(); });
  listen('update-progress', (p) => { updateBusy = 'Downloading update…'; renderBanner(); if (pageCtl && pageCtl.progress) pageCtl.progress(p); });

  startClockSync(clock, kick);
  listen('track-changed', (p) => { track = p.track; artwork = p.artwork; if (current === 'Lyrics') show('Lyrics'); if (pageCtl && pageCtl.track) pageCtl.track(); kick(); });
  listen('lyrics-update', (u) => { lyricsState = u; if (pageCtl && pageCtl.lyrics) pageCtl.lyrics(u); });
  listen('settings-changed', (s) => {
    const styleChanged = settings.appearance.lyric_style !== s.appearance.lyric_style;
    const modeChanged = settings.window.mode !== s.window.mode;
    settings = s; applyAppearance(s, 'main');
    if (modeChanged) ppMode = null; // the Appearance page follows the player's mode again
    if (styleChanged && pageCtl && pageCtl.restyle) pageCtl.restyle();
    if (pageCtl && pageCtl.settings) pageCtl.settings();
    // Switches like click-through can change from the tray; refresh the Window page if open.
    if (current === 'Window' || (current === 'Appearance' && modeChanged)) show(current);
  });
}
init().catch((e) => showFatal('Startup', e));
