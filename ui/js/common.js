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

const rgbOf = (hex) => {
  let h = String(hex).replace('#', '');
  if (h.length === 3) h = [...h].map((c) => c + c).join('');
  const n = parseInt(h.slice(0, 6), 16);
  return Number.isFinite(n) ? [(n >> 16) & 255, (n >> 8) & 255, n & 255] : [32, 34, 54];
};
export const rgba = (c, a) => `rgba(${Math.round(c[0])},${Math.round(c[1])},${Math.round(c[2])},${a})`;
/** Move a colour towards black (t > 0) or white (t < 0). */
export const shade = (c, t) => (t >= 0 ? c.map((v) => v * (1 - t)) : c.map((v) => v + (255 - v) * -t));

/** Window size the text sizes in Appearance refer to (logical px). */
const FIT_REF = { lyrics: [460, 260], full: [520, 580], vinyl: [980, 600] };
/** Lyric text scales with the window so lines are not cut when it is small and use the room when it is big. */
export function windowFit(mode, W, H) {
  const r = FIT_REF[mode];
  if (!r || !W || !H) return 1;
  return Math.min(3, Math.max(0.55, Math.min(W / r[0], (H / r[1]) * 1.25)));
}

/** Everything the floating player's look is made of, as CSS variables + data attributes. Used for the real player
 *  window and for the scaled-down preview in the main window, so the two can never disagree.
 *  `palette` = up to 3 [r,g,b] colours taken from the album cover (used by the "album" gradient). */
export function floatLook(s, mode, palette) {
  const a = s.appearance;
  const m = (a.modes && a.modes[mode]) || a;
  const light = a.theme === 'light';
  let g1 = rgbOf(a.gradient_from), g2 = rgbOf(a.gradient_to);
  if (a.bg_mode === 'album_gradient') {
    const p = palette && palette.length ? palette : [rgbOf(a.gradient_from), rgbOf(a.gradient_to)];
    g1 = shade(p[0], light ? -0.55 : 0.5);
    g2 = shade(p[1] || p[0], light ? -0.45 : 0.68);
  }
  return {
    vars: {
      '--accent': a.accent, '--font': a.font_family,
      '--jc': { left: 'flex-start', right: 'flex-end' }[m.align] || 'center', '--fs': `${m.font_size}px`, '--fw': String(m.font_weight), '--lh': String(m.line_spacing), '--align': m.align,
      '--text': a.text_color, '--active': a.active_color,
      '--bg-alpha': String(a.bg_opacity), '--blur': `${a.blur}px`, '--border-alpha': String(a.border_opacity), '--radius': `${a.corner_radius}px`,
      '--win-opacity': String(s.window.opacity),
      '--tl': a.timeline_color || '#7c8cff', '--btn': a.button_color || '#7c8cff', '--dim': String(a.inactive_opacity ?? 0.4), '--dblur': `${a.inactive_blur ?? 0}px`, '--hl': String(a.highlight ?? 0.7),
      '--spin': `${(a.vinyl || {}).spin_seconds || 9}s`, '--gs': String((a.vinyl || {}).groove_strength ?? 1), '--vts': String((a.vinyl || {}).tint_strength ?? 0.38),
      '--g1': rgba(g1, a.bg_opacity), '--g2': rgba(g2, a.bg_opacity), '--g-angle': `${a.gradient_angle}deg`,
    },
    attrs: { theme: a.theme, anim: a.animation, lstyle: a.lyric_style, artbg: a.artwork_background ? '1' : '0', artstyle: a.artwork_style || 'blur', bg: a.bg_mode || 'solid', bd: s.window.backdrop || 'css', vbg: (a.vinyl || {}).background || 'album', vsheen: (a.vinyl || {}).sheen === false ? '0' : '1', vneedle: (a.vinyl || {}).show_needle === false ? '0' : '1' },
  };
}

export function paintLook(node, look) {
  for (const [k, v] of Object.entries(look.vars)) node.style.setProperty(k, v);
  for (const [k, v] of Object.entries(look.attrs)) node.dataset[k] = v;
}

/** The main menu window's own look. It never reads the floating player's colours, sizes or theme. */
export function mainLook(s) {
  const m = s.main;
  return {
    vars: {
      '--accent': m.accent, '--accent-2': m.accent_2 || '#b08cff', '--blur': `${m.blur}px`,
      '--m1': m.gradient_from, '--m2': m.gradient_to, '--m-angle': `${m.gradient_angle}deg`,
      '--fs': '22px', '--fw': '700', '--lh': '1.5', '--align': 'center',
    },
    attrs: { theme: m.theme, anim: s.appearance.animation, lstyle: s.appearance.lyric_style, mainbg: m.custom_gradient ? 'grad' : 'theme' },
  };
}

/** Push settings into CSS custom properties (clamped again server-side).
 *  kind 'main' = the main menu window, otherwise the floating player (`mode` = its current window mode). */
/** Lyrics behaviour settings (separate from the look). Read by LyricsView; `domKey` changes when a rebuild is needed. */
export const lyricsCfg = { word_by_word: true, click_to_seek: true, background_vocals: true, duet_alignment: true, instrumental_dots: true, estimate_words: true, distance_falloff: true, falloff_blur: 1, reduce_motion: false, reduce_blur: false, offsetMs: 0, domKey: '' };
export function applyLyricsSettings(s) {
  Object.assign(lyricsCfg, (s && s.lyrics) || {});
  lyricsCfg.domKey = [lyricsCfg.estimate_words, lyricsCfg.word_by_word, lyricsCfg.background_vocals, lyricsCfg.duet_alignment, lyricsCfg.instrumental_dots].join();
  const r = document.documentElement;
  r.dataset.rmotion = lyricsCfg.reduce_motion ? '1' : '0';
  r.dataset.rblur = lyricsCfg.reduce_blur ? '1' : '0';
  r.dataset.cseek = lyricsCfg.click_to_seek ? '1' : '0';
  r.dataset.fall = lyricsCfg.distance_falloff ? '1' : '0';
  r.style.setProperty('--fstep', `${lyricsCfg.falloff_blur}px`);
}

// Per-song timing offset: one listener for the whole page; drivers re-tick when it changes.
const refreshOffset = () => invoke('lyrics_offset_get').then((ms) => { setOffset(Number(ms) || 0); }).catch(() => {});
export function setOffset(ms) { if (lyricsCfg.offsetMs === ms) return; lyricsCfg.offsetMs = ms; window.dispatchEvent(new Event('lyrics-offset')); }
listen('lyrics-offset', (ms) => setOffset(Number(ms) || 0));
listen('lyrics-update', (u) => { if (u && u.status === 'found') refreshOffset(); else setOffset(0); });
listen('track-changed', () => setOffset(0));

export function applyAppearance(s, kind = 'float', palette) {
  applyLyricsSettings(s);
  if (kind === 'main') return paintLook(document.documentElement, mainLook(s));
  const look = floatLook(s, s.window.mode, palette);
  paintLook(document.documentElement, look);
  paintLook(document.body, look); // the player's own rules read the attributes from the .float element (body)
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
  // After a click-seek the clock jumps at once. Player states that still show the old position (another app answers
  // up to a second or two late) are ignored until one agrees with the target or the guard expires.
  let guard = null;
  // After a play/pause click the button and lyrics follow at once; readings that still show the old state are ignored
  // until the player agrees (it usually does within a fraction of a second) or 1.5 s pass.
  let pg = null;
  const apply = (s) => {
    const now = performance.now();
    if (pg) {
      if (now > pg.until || s.playing === pg.playing) pg = null;
      else return;
    }
    if (guard) {
      // A play/pause change always counts; only a stale *position* is ignored.
      if (s.playing !== clock.playing) guard = null;
      else {
        const expect = guard.ms + (s.playing ? now - guard.t : 0);
        if (now > guard.until || Math.abs(s.position_ms - expect) < 1500) guard = null;
        else return;
      }
    }
    clock.set(s); onChange(); reschedule();
  };
  window.addEventListener('lyrics-seek', (e) => {
    const ms = e.detail;
    clock.pos = ms; clock.t = performance.now();
    guard = { ms, t: clock.t, until: clock.t + 2500 };
    onChange(); reschedule();
  });
  window.addEventListener('player-toggle', () => {
    if (!clock.loaded) return;
    clock.pos = clock.now(); clock.t = performance.now(); clock.playing = !clock.playing;
    pg = { playing: clock.playing, until: clock.t + 1500 };
    onChange(); reschedule();
    // Check back with the player, so a toggle that did not take effect is corrected.
    setTimeout(() => poll(), 600); setTimeout(() => poll(), 1700);
  });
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
    const raw = clock.now();
    const pos = raw - lyricsCfg.offsetMs; // lyrics timing for this song
    view.playing = clock.playing;
    view.tick(pos);
    if (extra) extra(raw);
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
  const destroy = () => { alive = false; stop(); document.removeEventListener('visibilitychange', onVisible); window.removeEventListener('lyrics-offset', kick); };
  document.addEventListener('visibilitychange', onVisible);
  window.addEventListener('lyrics-offset', kick);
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
