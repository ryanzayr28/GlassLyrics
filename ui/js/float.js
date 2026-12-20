import { invoke, listen, applyAppearance, PlayerClock, startClockSync, fmtTime } from './common.js';
import { LyricsView } from './lyricsview.js';

const $ = (id) => document.getElementById(id);
const MODES = ['compact', 'lyrics', 'full'];
let settings = null;
const clock = new PlayerClock();
const view = new LyricsView($('lv'), 'list', { scrollable: true, onManual: (m) => { $('to-live').hidden = !m; } });
let raf = 0;

function setMode(mode) {
  document.body.className = `float mode-${mode}`;
  // Compact shows the current line under the title; the other modes use the full-width list.
  if (mode === 'compact') { $('info').append($('lv')); view.setLayout('single'); }
  else { $('head').after($('lv')); view.setLayout('list'); }
  view.tick(clock.now(), true);
}

function paintTrack(track, artwork) {
  $('t').textContent = track ? track.title : 'Nothing playing';
  $('a').textContent = track ? [track.artist, track.album].filter(Boolean).join(' — ') : '';
  const art = $('art');
  art.style.backgroundImage = artwork ? `url("${artwork}")` : '';
  art.textContent = artwork ? '' : '♪';
  $('artbg').style.backgroundImage = artwork ? `url("${artwork}")` : '';
  $('artbg').classList.toggle('on', !!artwork);
}

function paintProgress() {
  const pos = clock.now();
  const dur = clock.duration;
  $('cur').textContent = fmtTime(pos);
  $('dur').textContent = fmtTime(dur);
  $('fill').style.width = dur ? `${Math.min(100, (pos / dur) * 100)}%` : '0%';
  $('play').textContent = clock.playing ? '⏸' : '▶';
}

/** Animation frames run only while playing and visible, and only when the window is actually shown. */
function frame() {
  raf = 0;
  if (!clock.playing || document.hidden) return;
  const pos = clock.now();
  view.tick(pos);
  if (document.body.classList.contains('mode-full')) paintProgress();
  raf = requestAnimationFrame(frame);
}
function refresh() {
  view.tick(clock.now());
  paintProgress();
  if (clock.playing && !document.hidden && !raf) raf = requestAnimationFrame(frame);
}
document.addEventListener('visibilitychange', () => { if (!document.hidden) refresh(); });

async function init() {
  settings = await invoke('get_settings');
  applyAppearance(settings);
  setMode(settings.window.mode);

  const cur = await invoke('get_current_track');
  paintTrack(cur.track, cur.artwork);
  view.setUpdate(await invoke('get_lyrics_state'));

  startClockSync(clock, refresh);

  listen('track-changed', (p) => paintTrack(p.track, p.artwork));
  listen('lyrics-update', (u) => { view.setUpdate(u); view.tick(clock.now(), true); });
  listen('settings-changed', (s) => {
    const modeChanged = !settings || s.window.mode !== settings.window.mode;
    const styleChanged = !settings || s.appearance.lyric_style !== settings.appearance.lyric_style;
    settings = s;
    applyAppearance(s);
    if (styleChanged) { view.restyle(); view.tick(clock.now(), true); }
    if (modeChanged) setMode(s.window.mode);
  });
}

$('to-live').onclick = () => view.resume();
$('btn-mode').onclick = async () => {
  const next = MODES[(MODES.indexOf(settings.window.mode) + 1) % MODES.length];
  settings.window.mode = next;
  await invoke('save_settings', { settings });
};
$('btn-main').onclick = () => invoke('window_action', { action: 'show-main' });
$('btn-hide').onclick = () => invoke('window_action', { action: 'hide-float' });
$('play').onclick = () => invoke('player_toggle');
$('prev').onclick = () => invoke('player_prev');
$('next').onclick = () => invoke('player_next');
$('bar').onclick = (e) => {
  if (!clock.duration) return;
  const r = e.currentTarget.getBoundingClientRect();
  invoke('player_seek', { ms: Math.floor(((e.clientX - r.left) / r.width) * clock.duration) }).catch(() => {});
};

init();
