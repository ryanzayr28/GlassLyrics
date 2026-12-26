import { invoke, invokeWhenReady, listen, applyAppearance, PlayerClock, startClockSync, fmtTime, createDriver, windowFit } from './common.js';
import { LyricsView, creditNode, fitSingleLine } from './lyricsview.js';
import { TopoBackground, paletteOf } from './topo.js';
import { setIcon } from './icons.js';
import { Vinyl, vinylNode } from './vinyl.js';

const $ = (id) => document.getElementById(id);
const MODES = ['compact', 'lyrics', 'full', 'vinyl'];
let settings = null;
const clock = new PlayerClock();
const topo = new TopoBackground($('topo'), $('topo-layer'));
let lastArtwork = null;
const wantTopo = () => !!settings && settings.appearance.artwork_background && String(settings.appearance.artwork_style).startsWith('topography');
const syncTopo = () => topo.set(lastArtwork, wantTopo(), settings ? settings.appearance.theme : 'dark');
const view = new LyricsView($('lv'), 'list', { scrollable: true, onManual: (m) => { $('to-live').hidden = !m; } });

view.onLine = () => fitSingleLine(view);
const MODE_NAMES = { compact: 'Compact', lyrics: 'Lyrics', full: 'Full player', vinyl: 'Vinyl' };
let toastTimer = 0;
/** Say which mode is now active (and what the next click does), so a mode change is never a surprise. */
function announceMode(mode) {
  const next = MODES[(MODES.indexOf(mode) + 1) % MODES.length];
  $('btn-mode').title = `Mode: ${MODE_NAMES[mode]} — click for ${MODE_NAMES[next]}`;
  const t = $('mode-toast');
  t.textContent = `${MODE_NAMES[mode]} mode`;
  t.classList.add('on');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove('on'), 1600);
}

// ---- album-colour gradient: palette of the current cover, computed once per song and only while that background is chosen ----
let palette = null, paletteSrc;
const restyle = () => { if (settings) applyAppearance(settings, 'float', palette); };
async function syncPalette() {
  if (!settings || settings.appearance.bg_mode !== 'album_gradient') { palette = null; paletteSrc = undefined; return; }
  const src = lastArtwork;
  if (src === paletteSrc) return;
  paletteSrc = src;
  const p = src ? await paletteOf(src) : null;
  if (paletteSrc === src) { palette = p; restyle(); }
}

// ---- title between the buttons: slides only when it does not fit ----
function fitTitle() {
  const box = $('mini-info'), run = $('mi-run');
  box.classList.remove('slides');
  if (!box.clientWidth) return; // not shown in this mode
  const ov = Math.ceil(run.offsetWidth - box.clientWidth) + 10;
  if (ov > 12) {
    box.style.setProperty('--ov', `${ov}px`);
    box.style.setProperty('--mi-dur', `${Math.max(8, 4 + ov / 22).toFixed(1)}s`); // ~22 px/s plus pauses at both ends
    box.classList.add('slides');
  }
}
new ResizeObserver(() => fitTitle()).observe($('mini-info'));

// ---- click-through: tell the backend which areas must keep taking mouse clicks (the small buttons) ----
let hitKey = '';
function reportHitRegions() {
  const on = !!settings && settings.window.click_through;
  document.body.classList.toggle('ct', on);
  let rects = [];
  if (on) {
    const m = document.body.classList.contains('mode-full') || document.body.classList.contains('mode-vinyl') ? $('controls') : $('mini');
    const r = m.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) rects = [[r.left, r.top, r.width, r.height]];
  }
  const key = JSON.stringify(rects);
  if (key === hitKey) return;
  hitKey = key;
  invoke('set_hit_regions', { rects }).catch(() => {});
}
window.addEventListener('resize', () => requestAnimationFrame(() => { reportHitRegions(); fitSingleLine(view); }));

function setMode(mode) {
  document.body.className = `float mode-${mode}`;
  document.body.classList.toggle('ct', !!settings && settings.window.click_through);
  // Compact shows the current line under the title; the other modes use the full-width list.
  if (mode === 'compact') { $('info').append($('lv')); view.setLayout('single'); }
  else { $('head').after($('lv')); view.setLayout('list'); }
  view.tick(clock.now(), true);
  driver.kick();
  if (mode === 'vinyl') { vinyl.layout(); vinyl.syncTint(lastArtwork); } else if (isFs) leaveFs();
  lastFit = 0; applyFit();
  requestAnimationFrame(() => { fitTitle(); reportHitRegions(); fitSingleLine(view); });
}

function paintTrack(track, artwork) {
  $('t').textContent = track ? track.title : 'Nothing playing';
  $('mi-t').textContent = track ? track.title : '';
  $('mi-a').textContent = track && track.artist ? ` · ${track.artist}` : '';
  $('a').textContent = track ? [track.artist, track.album].filter(Boolean).join(' — ') : '';
  const art = $('art');
  art.style.backgroundImage = artwork ? `url("${artwork}")` : '';
  art.textContent = artwork ? '' : '♪';
  $('artbg').style.backgroundImage = artwork ? `url("${artwork}")` : '';
  $('artbg').classList.toggle('on', !!artwork);
  lastArtwork = artwork || null;
  syncTopo();
  syncPalette();
  vinyl.setCover(artwork || null);
  fitTitle();
}

/** Compact mode has no lyric list, so the required credit goes on its own line under the artist. */
function paintCredit(u) {
  const c = u && u.status === 'found' && u.lyrics && u.lyrics.credit;
  $('creditline').replaceChildren(...(c ? [creditNode(c, 'lv-credit inline')] : []));
}

// ---- vinyl mode (see vinyl.js) ----
let isFs = false;
$('frame').querySelector('.drag').after(vinylNode());
const vinyl = new Vinyl(document.body, $('frame'), clock, () => (settings ? settings.appearance.vinyl : null));
const leaveFs = () => invoke('float_fullscreen', { on: false }).then((v) => { isFs = v; }).catch(() => {});
setIcon($('btn-wrong'), 'refresh-cw');
let flashT = 0;
function flash(msg) { const f = $('flash'); f.textContent = msg; f.classList.add('on'); clearTimeout(flashT); flashT = setTimeout(() => f.classList.remove('on'), 2200); }
$('btn-wrong').onclick = async () => {
  const b = $('btn-wrong');
  if (b.classList.contains('busy')) return;
  b.classList.add('busy');
  try { flash(await invoke('lyrics_next_version')); } catch (e) { flash(String(e)); }
  b.classList.remove('busy');
};
$('btn-fs').onclick = () => invoke('float_fullscreen', {}).then((v) => { isFs = v; }).catch(() => {});
document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && isFs) leaveFs(); });

// ---- lyric size follows the window size (Lyrics, Full and Vinyl modes), so lines are not cut when the window is small ----
let lastFit = 0;
function applyFit() {
  const mode = settings ? settings.window.mode : 'lyrics';
  const f = windowFit(mode, $('frame').clientWidth, $('frame').clientHeight);
  if (Math.abs(f - lastFit) < 0.01) return;
  lastFit = f;
  document.body.style.setProperty('--wfit', f.toFixed(3));
  view.tick(clock.now(), true);
}
new ResizeObserver(() => requestAnimationFrame(applyFit)).observe($('frame'));

function paintProgress() {
  vinyl.paint();
  document.documentElement.dataset.playing = clock.playing ? '1' : '0'; // pauses the topography drift while paused
  const pos = clock.now();
  const dur = clock.duration;
  if (barDrag) return; // the thumb follows the pointer while dragging
  $('cur').textContent = fmtTime(pos);
  $('dur').textContent = fmtTime(dur);
  $('fill').style.width = dur ? `${Math.min(100, (pos / dur) * 100)}%` : '0%';
  const pi = clock.playing ? 'pause' : 'play';
  setIcon($('play'), pi);
  setIcon($('mini-play'), pi);
}

/** No animation-frame loop: the driver wakes only when a line/word changes (or ~30 fps for sweep styles),
 *  and the progress bar in Full mode refreshes 4 times a second. Nothing runs while paused or hidden. */
const driver = createDriver(view, clock, {
  extra: () => { if (document.body.classList.contains('mode-full') || document.body.classList.contains('mode-vinyl')) paintProgress(); },
  extraMs: () => (document.body.classList.contains('mode-full') || document.body.classList.contains('mode-vinyl') ? 250 : 0),
});
function refresh() { paintProgress(); driver.kick(); }

setIcon($('mini-prev'), 'skip-back'); setIcon($('mini-next'), 'skip-forward'); setIcon($('prev'), 'skip-back'); setIcon($('next'), 'skip-forward');
setIcon($('mini-play'), 'play'); setIcon($('play'), 'play');

async function init() {
  settings = await invokeWhenReady('get_settings');
  applyAppearance(settings, 'float');
  setMode(settings.window.mode);
  $('btn-mode').title = `Mode: ${MODE_NAMES[settings.window.mode]} — click for ${MODE_NAMES[MODES[(MODES.indexOf(settings.window.mode) + 1) % MODES.length]]}`;

  const cur = await invoke('get_current_track');
  paintTrack(cur.track, cur.artwork);
  const ls = await invoke('get_lyrics_state');
  view.setUpdate(ls);
  paintCredit(ls);

  startClockSync(clock, refresh);

  listen('track-changed', (p) => paintTrack(p.track, p.artwork));
  listen('lyrics-update', (u) => { view.setUpdate(u); paintCredit(u); view.tick(clock.now(), true); fitSingleLine(view); });
  listen('settings-changed', (s) => {
    const modeChanged = !settings || s.window.mode !== settings.window.mode;
    const styleChanged = !settings || s.appearance.lyric_style !== settings.appearance.lyric_style;
    settings = s;
    applyAppearance(s, 'float', palette);
    vinyl.layout();
    syncTopo();
    syncPalette();
    if (styleChanged) { view.restyle(); view.tick(clock.now(), true); }
    if (modeChanged) { setMode(s.window.mode); announceMode(s.window.mode); }
    requestAnimationFrame(() => { fitTitle(); reportHitRegions(); fitSingleLine(view); });
  });
}

$('to-live').onclick = () => view.resume();
const cycleMode = async () => {
  const next = MODES[(MODES.indexOf(settings.window.mode) + 1) % MODES.length];
  settings.window.mode = next;
  await invoke('save_settings', { settings });
};
$('btn-mode').onclick = cycleMode;
listen('cycle-mode', () => { if (settings) cycleMode(); }); // global shortcut
$('btn-main').onclick = () => invoke('window_action', { action: 'show-main' });
$('btn-hide').onclick = () => invoke('window_action', { action: 'hide-float' });
$('play').onclick = () => { window.dispatchEvent(new Event('player-toggle')); invoke('player_toggle'); };
// Small hover controls (lyrics and compact modes). They drive whatever is playing: the built-in player, or Spotify
// and other apps when the source is "Follow another app".
$('mini-play').onclick = () => { window.dispatchEvent(new Event('player-toggle')); invoke('player_toggle'); };
// ---- volume slider (built-in player volume, or Windows volume when following another app) ----
let vol = 1, volBeforeMute = 0.7, volTimer = 0, volBusy = false;
const paintVol = () => { $('vol-fill').style.height = `${Math.round(vol * 100)}%`; $('vol').classList.toggle('muted', vol <= 0.001); };
const sendVol = () => { volTimer = 0; invoke('volume_set', { volume: vol }).catch(() => {}); };
function setVol(v, now = false) {
  vol = Math.min(1, Math.max(0, v));
  paintVol();
  if (now) { clearTimeout(volTimer); sendVol(); } else if (!volTimer) volTimer = setTimeout(sendVol, 60); // at most ~16 updates/s while dragging
}
async function loadVol() { if (volBusy) return; volBusy = true; try { vol = await invoke('volume_get'); paintVol(); } catch { /* backend busy */ } volBusy = false; }
const volFromEvent = (e) => { const r = $('vol-track').getBoundingClientRect(); return 1 - (e.clientY - r.top) / r.height; };
$('vol-track').addEventListener('pointerdown', (e) => { e.currentTarget.setPointerCapture(e.pointerId); setVol(volFromEvent(e)); });
$('vol-track').addEventListener('pointermove', (e) => { if (e.currentTarget.hasPointerCapture(e.pointerId)) setVol(volFromEvent(e)); });
$('vol-track').addEventListener('pointerup', (e) => { setVol(volFromEvent(e), true); });
$('vol').addEventListener('wheel', (e) => { e.preventDefault(); e.stopPropagation(); setVol(vol + (e.deltaY < 0 ? 0.05 : -0.05)); }, { passive: false });
$('vol-ico').onclick = () => { if (vol > 0.001) { volBeforeMute = vol; setVol(0, true); } else setVol(volBeforeMute || 0.7, true); };
$('vol').addEventListener('mouseenter', loadVol); // pick up changes made elsewhere (Windows mixer, another window)
loadVol();

$('mini-prev').onclick = () => invoke('player_prev');
$('mini-next').onclick = () => invoke('player_next');
$('prev').onclick = () => invoke('player_prev');
$('next').onclick = () => invoke('player_next');
// Timeline: click or drag to seek (the position is sent when you let go).
const barFrac = (e) => { const r = $('bar').getBoundingClientRect(); return Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)); };
let barDrag = false;
$('bar').addEventListener('pointerdown', (e) => { if (!clock.duration) return; barDrag = true; $('bar').setPointerCapture(e.pointerId); $('fill').style.width = `${barFrac(e) * 100}%`; });
$('bar').addEventListener('pointermove', (e) => { if (barDrag) $('fill').style.width = `${barFrac(e) * 100}%`; });
$('bar').addEventListener('pointerup', (e) => {
  if (!barDrag) return;
  barDrag = false;
  const ms = Math.floor(barFrac(e) * clock.duration);
  window.dispatchEvent(new CustomEvent('lyrics-seek', { detail: ms })); // jump the clock now; ignore stale player readings
  invoke('player_seek', { ms }).catch(() => {});
});

init();
