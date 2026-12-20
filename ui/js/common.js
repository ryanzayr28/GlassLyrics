// Shared helpers for both windows. No external data is ever inserted with innerHTML.
const T = window.__TAURI__;
export const invoke = (cmd, args) => T.core.invoke(cmd, args);
export const listen = (name, cb) => T.event.listen(name, (e) => cb(e.payload));
export const dialog = T.dialog;

/** The window can load before the backend has finished starting (slow first launch after an install), in which case
 *  the first calls fail with "state not managed". Retry for up to ~20 s instead of giving up. */
export async function invokeWhenReady(cmd, args, tries = 80) {
  let last;
  for (let i = 0; i < tries; i++) {
    try { return await T.core.invoke(cmd, args); } catch (e) { last = e; await new Promise((r) => setTimeout(r, 250)); }
  }
  throw last;
}

export const AUDIO_EXT = ['mp3', 'flac', 'wav', 'm4a', 'ogg'];

export function el(tag, props = {}, ...children) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === 'class') n.className = v;
    else if (k === 'text') n.textContent = v;
    else if (k.startsWith('on')) n.addEventListener(k.slice(2), v);
    else if (v !== false && v != null) n.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children) if (c != null) n.append(c.nodeType ? c : document.createTextNode(String(c)));
  return n;
}

export function fmtTime(ms) {
  if (ms == null || !isFinite(ms)) return '–:––';
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** Push appearance settings into CSS custom properties (clamped again server-side). */
export function applyAppearance(s) {
  const a = s.appearance;
  const r = document.documentElement;
  r.dataset.theme = a.theme;
  r.dataset.anim = a.animation;
  r.dataset.lstyle = a.lyric_style;
  const set = (k, v) => r.style.setProperty(k, v);
  set('--accent', a.accent);
  set('--font', a.font_family);
  set('--fs', `${a.font_size}px`);
  set('--fw', String(a.font_weight));
  set('--text', a.text_color);
  set('--active', a.active_color);
  set('--bg-alpha', String(a.bg_opacity));
  set('--blur', `${a.blur}px`);
  set('--border-alpha', String(a.border_opacity));
  set('--radius', `${a.corner_radius}px`);
  set('--lh', String(a.line_spacing));
  set('--align', a.align);
  set('--win-opacity', String(s.window.opacity));
  r.dataset.artbg = a.artwork_background ? '1' : '0';
  r.dataset.artstyle = a.artwork_style || 'blur';
}

/** Player position clock. The player is the reference; we only interpolate between its samples. */
export class PlayerClock {
  constructor() { this.pos = 0; this.playing = false; this.t = performance.now(); this.duration = null; this.loaded = false; }
  set(s) { this.pos = s.position_ms; this.playing = s.playing; this.duration = s.duration_ms; this.loaded = s.loaded; this.t = performance.now(); }
  now() { return this.playing ? this.pos + (performance.now() - this.t) : this.pos; }
}

/**
 * Keeps the clock aligned with the audio player: re-anchors on every backend event, and polls
 * (every second) only while playing and visible. When paused or hidden there is no timer at all.
 */
export function startClockSync(clock, onChange) {
  let timer = null;
  const apply = (s) => { clock.set(s); onChange(); reschedule(); };
  const poll = async () => { try { apply(await invoke('player_state')); } catch { /* backend busy */ } };
  function reschedule() {
    const want = clock.playing && !document.hidden;
    if (want && !timer) timer = setInterval(poll, 1000);
    if (!want && timer) { clearInterval(timer); timer = null; }
  }
  listen('player-state', apply);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) poll(); reschedule(); });
  poll();
  return poll;
}

/**
 * Drives a LyricsView without a 60 fps loop. After each tick it sleeps until something visible can change:
 *  - ~30 fps only for styles that animate inside a line (Shimmer / Plain sweep),
 *  - otherwise until the next line (or next word for Word lift),
 *  - never longer than `maxMs` / shorter than 30 ms, and not at all while paused or hidden.
 * `extra(pos)` runs on every wake-up (progress bar, clock text); `extraMs` caps the sleep for it (e.g. 250 ms).
 */
export function createDriver(view, clock, { extra = null, extraMs = 0 } = {}) {
  let timer = 0;
  let alive = true;
  const run = () => {
    timer = 0;
    if (!alive || document.hidden) return;
    const pos = clock.now();
    view.tick(pos);
    if (extra) extra(pos);
    if (!clock.playing) return;
    let wait = view.needsFrames() && view.sync.starts.length ? 33 : Math.min(1000, view.msToNext(pos) + 5);
    const cap = typeof extraMs === 'function' ? extraMs() : extraMs;
    if (cap) wait = Math.min(wait, cap);
    timer = setTimeout(() => {
      // Safety net: if the page that owned this view has been replaced, shut down instead of running forever.
      if (!view.root.isConnected) destroy(); else run();
    }, Math.max(30, wait));
  };
  const onVisible = () => { if (!document.hidden) kick(); else stop(); };
  const kick = () => { if (!alive) return; if (timer) clearTimeout(timer); timer = 0; run(); };
  const stop = () => { if (timer) clearTimeout(timer); timer = 0; };
  /** Permanently stop: no timer and no document listener is left behind. Call when the page/view is discarded. */
  const destroy = () => { alive = false; stop(); document.removeEventListener('visibilitychange', onVisible); };
  document.addEventListener('visibilitychange', onVisible);
  return { kick, stop, destroy };
}

/** Line/word lookup by playback position. Same algorithm as the tested Rust SyncEngine. */
export class LyricSync {
  constructor(lyrics) {
    this.lyrics = lyrics;
    this.synced = !!lyrics && (lyrics.sync === 'line' || lyrics.sync === 'word') && lyrics.lines.some((l) => l.start_ms != null);
    this.lines = this.synced ? lyrics.lines.filter((l) => l.start_ms != null) : (lyrics ? lyrics.lines : []);
    this.starts = this.synced ? this.lines.map((l) => l.start_ms) : [];
  }
  static upper(arr, v) { let lo = 0, hi = arr.length; while (lo < hi) { const m = (lo + hi) >> 1; if (arr[m] <= v) lo = m + 1; else hi = m; } return lo; }
  stateAt(ms) {
    if (!this.synced) return { line: -1, word: -1, progress: 0, lineProgress: 0 };
    const idx = LyricSync.upper(this.starts, ms);
    if (idx === 0) return { line: -1, word: -1, progress: 0, lineProgress: 0 };
    const li = idx - 1, line = this.lines[li];
    let word = -1, progress = 0;
    const lineProgress = line.end_ms != null ? Math.min(1, Math.max(0, (ms - line.start_ms) / Math.max(1, line.end_ms - line.start_ms))) : 0;
    if (line.words && line.words.length) {
      const ws = line._ws || (line._ws = line.words.map((w) => w.start_ms)); // computed once per line, not per frame
      const wi = Math.max(0, LyricSync.upper(ws, ms) - 1);
      const w = line.words[wi];
      if (ms >= w.start_ms) { word = wi; progress = Math.min(1, Math.max(0, (ms - w.start_ms) / Math.max(1, w.end_ms - w.start_ms))); }
    } else if (line.end_ms != null) {
      progress = Math.min(1, Math.max(0, (ms - line.start_ms) / Math.max(1, line.end_ms - line.start_ms)));
    }
    return { line: li, word, progress, lineProgress };
  }
}
