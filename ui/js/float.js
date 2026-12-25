import { invoke, invokeWhenReady, listen, applyAppearance, PlayerClock, startClockSync, fmtTime, createDriver } from './common.js';
import { LyricsView, creditNode, fitSingleLine } from './lyricsview.js';
import { TopoBackground, paletteOf } from './topo.js';
import { setIcon } from './icons.js';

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
  if (mode === 'vinyl') { layoutVinyl(); syncVinylTint(); } else if (isFs) invoke('float_fullscreen', { on: false }).then((v) => { isFs = v; }).catch(() => {});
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
  $('v-cover').style.backgroundImage = artwork ? `url("${artwork}")` : '';
  syncTopo();
  syncPalette();
  syncVinylTint();
  fitTitle();
}

/** Compact mode has no lyric list, so the required credit goes on its own line under the artist. */
function paintCredit(u) {
  const c = u && u.status === 'found' && u.lyrics && u.lyrics.credit;
  $('creditline').replaceChildren(...(c ? [creditNode(c, 'lv-credit inline')] : []));
}

// ---- vinyl mode: picture-disc turntable. The disc turns while playing; the needle follows the song position. ----
let isFs = false;
let vTint = null, vTintSrc;
async function syncVinylTint() {
  if (!document.body.classList.contains('mode-vinyl')) return;
  const src = lastArtwork;
  if (src === vTintSrc) return;
  vTintSrc = src;
  const p = src ? await paletteOf(src) : null;
  if (vTintSrc !== src) return;
  vTint = p && p[0] ? `rgb(${p[0].map(Math.round).join(',')})` : null;
  if (vTint) document.body.style.setProperty('--vtint', vTint); else document.body.style.removeProperty('--vtint');
}
const V = { R: 1, d: 1, L: 1, sign: 1, phi: 0, rOut: 0.95, rIn: 0.38, rRest: 1.22, ready: false };
/** Places the disc, the arm and the text panel for the current window size (a wide window puts the disc on the left, a narrow one on top). */
function layoutVinyl() {
  if (!document.body.classList.contains('mode-vinyl')) return;
  const W = $('frame').clientWidth, H = $('frame').clientHeight;
  if (!W || !H) return;
  const b = document.body.style, set = (k, v) => b.setProperty(k, typeof v === 'number' ? `${v.toFixed(1)}px` : v);
  let D, cx, cy, px, py;
  const wide = W / H >= 1.15;
  if (wide) {
    D = Math.min(1.18 * H, 0.78 * W);
    cx = 0.12 * D; cy = H / 2;
  } else {
    D = Math.min(0.9 * W, 0.55 * H);
    cx = W / 2; cy = 0.04 * H + D / 2;
  }
  const R = D / 2;
  px = cx + 1.0 * R; py = cy - 0.62 * R;
  const L = 1.0 * R;
  Object.assign(V, { R, L, d: Math.hypot(cx - px, cy - py), phi: Math.atan2(cy - py, cx - px), ready: true });
  // Of the two ways the arm can reach the record, use the one whose needle lies lower on the disc.
  V.sign = Math.sin(V.phi + 0.5) > Math.sin(V.phi - 0.5) ? 1 : -1;
  set('--D', D); set('--R', R); set('--cx', cx); set('--cy', cy); set('--px', px); set('--py', py); set('--L', L);
  if (wide) {
    const left = Math.max(cx + R, px + 0.2 * R) + 0.04 * W;
    set('--vpl', left); set('--vpt', '0px'); set('--vpr', `${Math.round(0.05 * W)}px`); set('--vpb', '0px');
  } else {
    set('--vpl', `${Math.round(0.07 * W)}px`); set('--vpt', cy + R + 0.025 * H); set('--vpr', `${Math.round(0.07 * W)}px`); set('--vpb', `${Math.round(0.03 * H)}px`);
  }
  set('--vz', String(Math.min(2.2, Math.max(1, Math.min(W, H * 1.3) / 640))));
  lastArm = NaN;
  paintVinyl();
}
let lastArm = NaN;
/** Arm angle for a needle radius (as a fraction of the disc radius), from the law of cosines in the pivot–centre–needle triangle. */
function armAngle(rn) {
  const L = 1, d = V.d / V.R;
  const c = Math.min(1, Math.max(-1, (L * L + d * d - rn * rn) / (2 * L * d)));
  return ((V.phi + V.sign * Math.acos(c)) * 180) / Math.PI;
}
function paintVinyl() {
  if (!V.ready || !document.body.classList.contains('mode-vinyl')) return;
  $('v-disc').classList.toggle('playing', clock.playing);
  const onRecord = clock.loaded && clock.duration > 0;
  const p = onRecord ? Math.min(1, Math.max(0, clock.now() / clock.duration)) : 0;
  const ang = armAngle(onRecord ? V.rOut - p * (V.rOut - V.rIn) : V.rRest);
  if (Math.abs(ang - lastArm) < 0.03) return;
  const jump = !(Math.abs(ang - lastArm) < 4); // lifting onto the record, a seek, or the first paint: glide
  lastArm = ang;
  const arm = $('v-arm');
  arm.classList.toggle('moving', jump);
  arm.style.setProperty('--ang', `${ang.toFixed(2)}deg`);
}
new ResizeObserver(() => layoutVinyl()).observe($('frame'));
$('btn-fs').onclick = () => invoke('float_fullscreen', {}).then((v) => { isFs = v; }).catch(() => {});
document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && isFs) invoke('float_fullscreen', { on: false }).then((v) => { isFs = v; }).catch(() => {}); });

function paintProgress() {
  paintVinyl();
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
$('play').onclick = () => invoke('player_toggle');
// Small hover controls (lyrics and compact modes). They drive whatever is playing: the built-in player, or Spotify
// and other apps when the source is "Follow another app".
$('mini-play').onclick = () => invoke('player_toggle');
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
  invoke('player_seek', { ms: Math.floor(barFrac(e) * clock.duration) }).catch(() => {});
});

init();
