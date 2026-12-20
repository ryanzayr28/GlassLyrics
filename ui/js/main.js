import { invoke, invokeWhenReady, listen, dialog, el, fmtTime, applyAppearance, PlayerClock, startClockSync, createDriver, AUDIO_EXT } from './common.js';
import { LyricsView } from './lyricsview.js';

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
  applyAppearance(settings);
  if (settings.appearance.lyric_style !== before && pageCtl && pageCtl.restyle) pageCtl.restyle();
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
  el('button', { class: `btn icon ${big ? 'big' : ''} primary`, id: 'play-btn', title: 'Play / pause', text: clock.playing ? '⏸' : '▶', onclick: () => invoke('player_toggle') }),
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
    invoke('player_seek', { ms: Math.floor(((e.clientX - r.left) / r.width) * clock.duration) }).catch((er) => toast(String(er)));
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
    const p = await dialog.open({ multiple: false, filters: [{ name: 'LRC lyrics', extensions: ['lrc'] }] });
    if (p) try { await invoke('lyrics_import', { path: p }); } catch (e) { toast(String(e)); }
  };
  return [el('h1', { text: 'Lyrics' }),
    card('Manual search', el('div', { class: 'row' }, title, artist, el('button', { class: 'btn primary', text: 'Search', onclick: search }), el('button', { class: 'btn', text: 'Import LRC…', onclick: importLrc })), status, list),
    card('Current lyrics', info)];
}

/** API-key box for providers that need the user's own key. The key goes to the Windows Credential Manager through the
 *  backend; it is never shown again, never stored in settings, and never read back into the page. */
function spicyKeyBox(p, reload) {
  const input = el('input', { type: 'password', placeholder: 'Paste your secret key (sl_sk_…)', autocomplete: 'off', spellcheck: 'false', style: 'flex:1;min-width:200px' });
  const status = el('div', { class: 'muted' });
  const refresh = async () => { try { status.textContent = (await invoke('spicy_key_status')) ? 'A key is stored in Windows Credential Manager.' : 'No key stored yet.'; } catch { status.textContent = ''; } };
  refresh();
  const save = async () => {
    try {
      await invoke('spicy_set_key', { key: input.value });
      input.value = '';
      await refresh();
      try { await invoke('provider_test', { id: p.info.id }); } catch (e) { toast(String(e)); }
      reload();
    } catch (e) { toast(String(e)); }
  };
  const remove = async () => { try { await invoke('spicy_clear_key'); await refresh(); reload(); } catch (e) { toast(String(e)); } };
  return el('div', { style: 'margin-top:10px' },
    el('div', { class: 'row' }, input, el('button', { class: 'btn primary', text: 'Save key', onclick: save }), el('button', { class: 'btn', text: 'Remove key', onclick: remove })),
    status);
}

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
        p.info.id === 'spicy_lyrics' ? spicyKeyBox(p, () => load()) : null,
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
    el('p', { class: 'muted', text: 'A provider is shown as Connected only after a real request to it has succeeded. Services without a documented, permitted API are listed as unsupported with the reason; GlassLyrics does not scrape websites.' }), wrap];
}

function pageAppearance() {
  const a = settings.appearance;
  const lv = el('div', { class: 'lv', style: 'width:100%' });
  const view = new LyricsView(lv, 'list');
  const demo = { status: 'found', lyrics: { sync: 'line', instrumental: false, lines: ['Previous lyric line', 'The current line is highlighted', 'And the next one fades in', 'Then the song carries on'].map((text, i) => ({ start_ms: i * 2400, end_ms: (i + 1) * 2400, text, words: [] })) } };
  view.setUpdate(demo);
  // The preview plays a short loop so every lyric style can be seen in motion; it stops when you leave this page.
  const t0 = performance.now();
  const fake = { playing: true, now: () => (performance.now() - t0) % 9600 };
  const driver = createDriver(view, fake);
  driver.kick();
  pageCtl = { restyle: () => { view.restyle(); driver.kick(); }, dispose: () => driver.destroy() };
  const A = (k) => () => a[k];
  const S = (k) => (v) => change((s) => { s.appearance[k] = v; });
  return [el('h1', { text: 'Appearance' }),
    card('Live preview', el('div', { class: 'preview' }, lv)),
    el('div', { class: 'grid2' },
      card('Theme',
        select('Theme', [['dark', 'Dark Liquid Glass'], ['light', 'Light Liquid Glass']], A('theme'), S('theme')),
        select('Lyric style', [['rise_glow', 'Rise & glow'], ['shimmer', 'Shimmer sweep'], ['word_lift', 'Word lift'], ['plain_sweep', 'Plain sweep']], A('lyric_style'), S('lyric_style')),
        el('div', { class: 'muted', text: 'Word lift and Plain sweep use word timing when a song has it; otherwise word timing is estimated from the line.' }),
        color('Accent color', A('accent'), S('accent')),
        color('Lyric color', A('text_color'), S('text_color')),
        color('Active lyric color', A('active_color'), S('active_color')),
        toggle('Album artwork background', 'Artwork-based background behind the floating player', A('artwork_background'), S('artwork_background')),
        select('Artwork background style', [['blur', 'Blurred cover'], ['topography', 'Topography (slowly moving contour map)'], ['topography_still', 'Topography (still, lowest cost)']], A('artwork_style'), S('artwork_style'))),
      card('Glass',
        slider('Background opacity', 0, 1, 0.01, A('bg_opacity'), S('bg_opacity')),
        slider('Glass blur', 0, 60, 1, A('blur'), S('blur'), 'px'),
        slider('Border opacity', 0, 1, 0.01, A('border_opacity'), S('border_opacity')),
        slider('Corner radius', 0, 48, 1, A('corner_radius'), S('corner_radius'), 'px'))),
    card('Typography',
      select('Font preset', FONT_PRESETS.map(([id, label]) => [id, label]), () => (FONT_PRESETS.find(([, , v]) => v === a.font_family) || ['custom'])[0], (id) => { const f = FONT_PRESETS.find(([k]) => k === id); if (f && f[2]) { change((s) => { s.appearance.font_family = f[2]; }); show('Appearance'); } }),
      textRow('Font family', A('font_family'), S('font_family'), 'SF Pro Display is used when installed (Apple does not allow bundling it); otherwise the bundled Inter, which looks very similar.'),
      slider('Font size', 12, 72, 1, A('font_size'), S('font_size'), 'px'),
      slider('Font weight', 100, 900, 100, A('font_weight'), S('font_weight')),
      slider('Line spacing', 1, 3, 0.05, A('line_spacing'), S('line_spacing')),
      select('Alignment', [['left', 'Left'], ['center', 'Center'], ['right', 'Right']], A('align'), S('align')),
      select('Lyric animation', [['smooth', 'Smooth scroll'], ['fade', 'Fade only'], ['none', 'None']], A('animation'), S('animation')))];
}

function pageWindow() {
  const w = settings.window;
  const W = (k) => () => w[k];
  const Sw = (k) => (v) => change((s) => { s.window[k] = v; });
  return [el('h1', { text: 'Window' }),
    card('Floating player',
      el('div', { class: 'row' }, el('div', { class: 'grow', text: 'Show floating player' }), el('button', { class: 'btn primary', text: 'Show / hide', onclick: () => invoke('window_action', { action: 'toggle-float' }) })),
      select('Mode', [['compact', 'Compact'], ['lyrics', 'Lyrics'], ['full', 'Full player']], W('mode'), Sw('mode')),
      toggle('Always on top', null, W('always_on_top'), Sw('always_on_top')),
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
      textRow('Play / pause', G('shortcut_play_pause'), Sg('shortcut_play_pause'), 'e.g. Ctrl+Alt+P')),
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
  applyAppearance(settings);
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
    settings = s; applyAppearance(s);
    if (styleChanged && pageCtl && pageCtl.restyle) pageCtl.restyle();
    if (pageCtl && pageCtl.settings) pageCtl.settings();
    // Switches like click-through can change from the tray; refresh the Window page if open.
    if (current === 'Window') show('Window');
  });
}
init().catch((e) => showFatal('Startup', e));
