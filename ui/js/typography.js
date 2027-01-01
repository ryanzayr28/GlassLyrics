// Lyric Typography window mode: kinetic type, one layout per line, with a moving background.
// The layouts (Stack, Slide, Zoom, Letters, Scatter, Flow), the spring-timed word motion with a faint trail, and the
// "white text plus a few vivid highlight words" colouring are modelled on LyricalStudio by arijit-debug (MIT).
// This is an independent reimplementation in plain DOM + Web Animations (compositor-driven transform/opacity only).
import { lyricsCfg } from './common.js';
import { paletteOf } from './topo.js';

// ---------- small helpers ----------
const rng = (seed) => {
  let a = (seed >>> 0) || 1;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
};
const hash = (s) => { let h = 2166136261; for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619); } return h >>> 0; };
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const hexRgb = (h, d = [255, 255, 255]) => { const n = parseInt(String(h || '').replace('#', '').slice(0, 6), 16); return Number.isFinite(n) ? [(n >> 16) & 255, (n >> 8) & 255, n & 255] : d; };

function hsl2rgb(h, s, l) {
  const k = (n) => (n + h / 30) % 12, a = s * Math.min(l, 1 - l);
  const f = (n) => l - a * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1));
  return [f(0) * 255, f(8) * 255, f(4) * 255];
}
function rgb2hsl([r, g, b]) {
  r /= 255; g /= 255; b /= 255;
  const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn, l = (mx + mn) / 2;
  let h = 0;
  if (d) h = mx === r ? ((g - b) / d + (g < b ? 6 : 0)) * 60 : mx === g ? ((b - r) / d + 2) * 60 : ((r - g) / d + 4) * 60;
  return [h, d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1)), l];
}
/** Same hue, rich saturation, bright enough to read on a dark background. */
const vivid = (c, l = 0.7) => hsl2rgb(rgb2hsl(c)[0], 0.95, l);
const css = (c, a = 1) => `rgba(${Math.round(c[0])},${Math.round(c[1])},${Math.round(c[2])},${a})`;

/** Approximate width of a string in em for bold type. */
function visualLength(s, upper) {
  let n = 0;
  for (const ch of (upper ? s.toUpperCase() : s)) {
    if (/[　-ヿ一-鿿가-힯＀-￯]/.test(ch)) n += 1;
    else if (/[MW@]/i.test(ch) && upper) n += 0.98;
    else if (/[I.,'!|:;]/.test(ch)) n += 0.3;
    else if (ch === ' ') n += 0.26;
    else if (/[0-9]/.test(ch)) n += 0.66;
    else n += upper ? 0.72 : 0.6;
  }
  return Math.max(n, 0.5);
}

const FONTS = {
  sans: '"SF Pro Display","Inter","Segoe UI Variable Display","Segoe UI",system-ui,sans-serif',
  rounded: '"SF Pro Rounded","Nunito","Segoe UI Variable Display","Arial Rounded MT Bold",system-ui,sans-serif',
  serif: '"Playfair Display","Georgia","Cambria","Times New Roman",serif',
  mono: '"JetBrains Mono","Cascadia Mono","Consolas","Courier New",monospace',
  condensed: '"Bahnschrift SemiCondensed","Oswald","Arial Narrow","Segoe UI",sans-serif',
};

// ---------- spring timing baked into a CSS linear() easing ----------
const springCache = new Map();
function springTiming(stiffness, damping) {
  const key = `${stiffness.toFixed(1)}/${damping.toFixed(2)}`;
  const hit = springCache.get(key);
  if (hit) return hit;
  const dt = 1 / 600;
  let x = 0, v = 0, t = 0;
  const xs = [0];
  while (t < 3) {
    v += (-stiffness * (x - 1) - damping * v) * dt;
    x += v * dt; t += dt; xs.push(x);
    if (Math.abs(1 - x) < 0.0008 && Math.abs(v) < 0.0008) break;
  }
  const n = 48, pts = Array.from({ length: n + 1 }, (_, i) => xs[Math.round((i / n) * (xs.length - 1))]);
  pts[n] = 1;
  const ok = typeof CSS !== 'undefined' && CSS.supports && CSS.supports('animation-timing-function', 'linear(0, 1)');
  const out = { easing: ok ? `linear(${pts.map((p) => +p.toFixed(4)).join(', ')})` : 'cubic-bezier(0.22, 1, 0.36, 1)', duration: Math.max(120, Math.round(t * 1000)) };
  springCache.set(key, out);
  return out;
}
const REST = { x: 0, y: 0, scale: 1, scaleX: 1, scaleY: 1, skewX: 0, rotate: 0, rotateX: 0, opacity: 1 };
const poseCss = (p) => `translate(${p.x}em, ${p.y}em) rotate(${p.rotate}deg)${p.rotateX ? ` rotateX(${p.rotateX}deg)` : ''} skewX(${p.skewX}deg) scale(${p.scale * p.scaleX}, ${p.scale * p.scaleY})`;

/** Glide an element between poses, starting wherever it is now. `trail` elements follow a few ms behind. */
function glide(el, to, timing, extra = {}) {
  const cs = getComputedStyle(el);
  const tr = poseCss(to);
  const from = { transform: cs.transform === 'none' ? tr : cs.transform, opacity: cs.opacity };
  el.getAnimations().forEach((a) => a.cancel());
  el.style.transform = tr; el.style.opacity = String(to.opacity);
  if (timing.duration <= 0) return;
  el.animate([from, { transform: tr, opacity: String(to.opacity) }], { duration: timing.duration, delay: timing.delay || 0, easing: timing.easing, fill: 'backwards', ...extra });
}

// ---------- word colouring ----------
const TINY = /^(a|an|the|to|of|in|on|at|by|for|and|or|but|so|is|am|are|be|i|i'm|me|my|we|it|oh|ooh|ah|yeah)$/i;

function highlightSet(words, seed, max) {
  const r = rng(seed ^ 0x51ed27);
  const usable = words.map((w, i) => ({ w, i })).filter(({ w }) => !w.backing);
  let pool = usable.filter(({ w }) => !TINY.test(w.text.trim().replace(/[^\p{L}']/gu, '')));
  if (!pool.length) pool = usable;
  for (let i = pool.length - 1; i > 0; i--) { const j = Math.floor(r() * (i + 1)); [pool[i], pool[j]] = [pool[j], pool[i]]; }
  const n = Math.max(1, Math.min(max, pool.length, Math.round(words.length * (0.18 + r() * 0.17))));
  return new Set(pool.slice(0, n).map(({ i }) => i));
}

/** Break words into at most `maxRows` rows of similar visual width. */
function groupRows(words, maxRows, upper) {
  if (words.length <= maxRows) return words.map((w) => [w]);
  const total = words.reduce((a, w) => a + visualLength(w.text, upper) + 0.3, 0);
  const target = total / maxRows;
  const rows = [[]];
  let width = 0;
  for (const w of words) {
    const len = visualLength(w.text, upper) + 0.3;
    if (width > 0 && width + len / 2 > target && rows.length < maxRows) { rows.push([]); width = 0; }
    rows[rows.length - 1].push(w);
    width += len;
  }
  return rows;
}

/** Font size so `rows` rows whose widest is `longest` em fit the stage (container-query units of the stage). */
function fit(longest, rows, { widthVw = 82, heightVh = 62, maxVw = 16 } = {}) {
  const vw = Math.min(maxVw, widthVw / Math.max(0.5, longest));
  const vh = heightVh / Math.max(1, rows) / 1.05;
  return `calc(min(${vw.toFixed(2)}cqw, ${vh.toFixed(2)}cqh) * var(--tsize))`;
}

const splitLetters = (word) => {
  if (typeof Intl !== 'undefined' && Intl.Segmenter) return Array.from(new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(word), (s) => s.segment);
  return word.match(/\P{M}\p{M}*/gu) || [word];
};


// ---------- the Graph layout: meaningful words form a trunk, small words hang off them as leaves ----------
const SMALL = new Set(['a', 'an', 'the', 'to', 'of', 'in', 'on', 'at', 'by', 'for', 'from', 'with', 'into', 'onto', 'my', 'your', 'his', 'her', 'our', 'their', 'its', 'and', 'or', 'but', 'so', 'as', 'if', 'is', 'am', 'are', 'was', 'be', 'been', 'i', "i'm", 'it', "it's", 'me', 'we', "you're", 'that', 'this', 'just', 'all', 'up', 'out']);
const plain = (t) => t.toLowerCase().replace(/[^\p{L}']/gu, '');

function graphLayout(words, W, H, seed, rowWidth, upper) {
  const wl = (t, f) => visualLength(t, upper) * f;
  const trunkFont = Math.min(H * 0.13, W * 0.075), leafFont = trunkFont * 0.42, gap = W * 0.05, amp = trunkFont * 0.75;
  const phase = (seed % 628) / 100;
  const rowStep = amp * 2 + trunkFont * 0.75 + leafFont * 2.6 + trunkFont * 1.25 + 14;
  let leaf = words.map((w, i) => { if (i === words.length - 1) return false; const t = plain(w.text); return SMALL.has(t) || (t.length <= 2 && /^[a-z']+$/.test(t)); });
  if (!leaf.some((l) => !l)) leaf = words.map(() => false);
  const parent = words.map((_, i) => {
    if (!leaf[i]) return i;
    for (let j = i + 1; j < words.length; j++) if (!leaf[j]) return j;
    for (let j = i - 1; j >= 0; j--) if (!leaf[j]) return j;
    return i;
  });
  const nodes = words.map((w, i) => ({ x: 0, y: 0, font: leaf[i] ? leafFont : trunkFont, leaf: leaf[i], parent: parent[i] }));
  const leavesW = (i) => words.reduce((a, w, j) => (leaf[j] && parent[j] === i ? a + wl(w.text, leafFont) + leafFont * 1.6 : a), 0);
  let x = 0, row = 0, k = 0, inRow = 0, prev = -1;
  for (let i = 0; i < words.length; i++) {
    if (leaf[i]) continue;
    const lw = leavesW(i);
    if (prev < 0) x = lw;
    else {
      const next = x + Math.max(wl(words[prev].text, nodes[prev].font) + 10 + gap, lw + gap);
      if (inRow > 0 && next + wl(words[i].text, nodes[i].font) + 10 > rowWidth) { row++; inRow = 0; x = lw; } else x = next;
    }
    nodes[i].x = x; nodes[i].y = row * rowStep + amp * Math.sin(k * 1.25 + phase);
    prev = i; k++; inRow++;
  }
  for (let i = 0; i < words.length; i++) {
    if (!leaf[i]) continue;
    const p = nodes[parent[i]];
    const sib = words.map((_, j) => j).filter((j) => leaf[j] && parent[j] === parent[i]);
    const order = sib.indexOf(i);
    let dx = 0;
    for (let q = sib.length - 1; q >= order; q--) dx += wl(words[sib[q]].text, leafFont) + leafFont * 1.6;
    nodes[i].x = p.x - dx; nodes[i].y = p.y + trunkFont * 0.75 + (order % 2) * leafFont * 1.3;
  }
  const box = { l: Infinity, t: Infinity, r: -Infinity, b: -Infinity };
  const add = (l, t, r, b) => { box.l = Math.min(box.l, l); box.t = Math.min(box.t, t); box.r = Math.max(box.r, r); box.b = Math.max(box.b, b); };
  nodes.forEach((n, i) => {
    const w = wl(words[i].text, n.font);
    add(n.x - 8, n.y - 8, n.x + 8, n.y + 8);
    if (n.leaf) add(n.x + 8, n.y + 4, n.x + 8 + w, n.y + 4 + n.font * 1.05); else add(n.x + 10, n.y - 10 - n.font * 1.05, n.x + 10 + w, n.y - 10);
  });
  return { nodes, box, rows: row + 1 };
}
/** Try one row, then more and more wrapping, and keep the layout that allows the biggest type. */
function fitGraph(words, W, H, seed, upper) {
  const availW = W * 0.9, availH = H * 0.84;
  let best = null;
  for (const f of [Infinity, 2.2, 1.7, 1.35, 1.05, 0.8]) {
    const l = graphLayout(words, W, H, seed, availW * f, upper);
    const sc = Math.min(1, availW / (l.box.r - l.box.l), availH / (l.box.b - l.box.t));
    if (!best || sc > best.s + 0.02 || (Math.abs(sc - best.s) <= 0.02 && l.rows < best.rows)) best = { ...l, s: sc };
  }
  return best;
}
const trunkPath = (a, b) => {
  if (b.y - a.y > Math.abs(b.x - a.x) * 0.2 && b.x < a.x) { const m = (a.y + b.y) / 2; return `M ${a.x} ${a.y} C ${a.x + 120} ${m}, ${b.x - 120} ${m}, ${b.x} ${b.y}`; }
  const dx = (b.x - a.x) / 2;
  return `M ${a.x} ${a.y} C ${a.x + dx} ${a.y}, ${b.x - dx} ${b.y}, ${b.x} ${b.y}`;
};
const SVGNS = 'http://www.w3.org/2000/svg';
const svgEl = (tag, attrs) => { const e = document.createElementNS(SVGNS, tag); for (const k in attrs) e.setAttribute(k, attrs[k]); return e; };

// ---------- converting a lyrics update into lines the stage can play ----------
function buildLines(update) {
  const L = update && update.status === 'found' ? update.lyrics : null;
  if (!L || !(L.sync === 'line' || L.sync === 'word')) return [];
  const counts = new Map();
  for (const l of L.lines) { const k = (l.text || '').trim().toLowerCase(); if (k) counts.set(k, (counts.get(k) || 0) + 1); }
  const out = [];
  L.lines.forEach((l, idx) => {
    if (l.start_ms == null) return;
    const text = (l.text || '').trim();
    const end = l.end_ms != null ? l.end_ms : l.start_ms + 3000;
    let words = (l.words || []).filter((w) => w.text && w.text.trim());
    let real = words.length > 0 && words.some((w) => w.end_ms > w.start_ms);
    if (!real) {
      // Line timing only: spread the words over the line in proportion to their length (sung part = ~92% of the line).
      const parts = text.split(/\s+/).filter(Boolean);
      const total = parts.reduce((a, p) => a + p.length + 1, 0) || 1;
      const span = Math.max(300, (end - l.start_ms) * 0.92);
      let t = l.start_ms;
      words = parts.map((p) => { const d = (span * (p.length + 1)) / total; const w = { text: p, start_ms: t, end_ms: t + d }; t += d; return w; });
    } else {
      // A syllable without trailing space belongs to the same word as the next one: merge so a word is never split on screen.
      const merged = [];
      for (const w of words) {
        const prev = merged[merged.length - 1];
        if (prev && !/\s$/.test(prev.text) && !/^\s/.test(w.text)) { prev.text += w.text; prev.end_ms = w.end_ms; }
        else merged.push({ text: w.text, start_ms: w.start_ms, end_ms: w.end_ms });
      }
      words = merged;
    }
    words = words.map((w) => ({ ...w, text: w.text.trim() })).filter((w) => w.text);
    if (!text || !words.length) { out.push({ start: l.start_ms, end, empty: true, idx }); return; }
    out.push({ start: l.start_ms, end, text, words, repeats: counts.get(text.toLowerCase()) || 1, idx, lang: /[　-ヿ一-鿿]/.test(text) ? 'cjk' : '' });
  });
  return out;
}

/** Pick a layout for a line from its length, singing speed and repeats (our stand-in for mood analysis). */
function chooseLayout(line, songSeed, forced, tiltMax) {
  const r = rng(songSeed ^ hash(line.text));
  const n = line.words.length;
  const wps = n / Math.max(0.5, (line.end - line.start) / 1000);
  const energetic = wps > 2.5, calm = wps < 1.4, chorus = line.repeats >= 3;
  const pick = (w) => { let x = r() * w.reduce((a, [, v]) => a + v, 0); for (const [k, v] of w) { x -= v; if (x <= 0) return k; } return w[0][0]; };
  let layout = forced;
  if (!layout || layout === 'auto') {
    if (n <= 2) layout = pick([['zoom', 3], ['letters', 2], ['stack', 1]]);
    else if (n > 11 || wps > 3.8) layout = pick([['flow', 3], ['slide', 2]]);
    else if (chorus && n <= 7) layout = energetic ? pick([['zoom', 2], ['slide', 2], ['letters', 1]]) : pick([['stack', 2], ['letters', 1], ['zoom', 1]]);
    else layout = pick([['stack', calm ? 3 : 2], ['slide', energetic ? 3 : 2], ['scatter', energetic ? 2 : 1], ['zoom', energetic ? 2 : 1], ['letters', 1.5], ['flow', calm ? 2 : 0.5], ['graph', n >= 5 ? 2 : 0]]);
  }
  const tilt = tiltMax > 0 && r() > 0.6 ? (r() - 0.5) * 2 * tiltMax : 0;
  return { layout, tilt };
}

// ---------- the stage ----------
export class Typo {
  /**
   * @param root   element the stage is built in (position: absolute; inset: 0)
   * @param clock  PlayerClock-like ({ now(), playing })
   * @param ctx    () => ({ look, accent: [r,g,b] })  current typography settings and the player accent
   */
  constructor(root, clock, ctx) {
    this.root = root; this.clock = clock; this.ctx = ctx;
    this.active = false;
    this.lines = []; this.cur = -1; this.revealed = 0; this.node = null; this.seed = hash('x');
    this.timer = 0; this.palette = null; this.art = null;
    this.ripples = []; this.bgTimer = 0; this.t0 = performance.now();
    root.innerHTML = '';
    root.classList.add('typo-root');
    this.bgImg = Object.assign(document.createElement('div'), { className: 'typo-bgimg' });
    this.canvas = Object.assign(document.createElement('canvas'), { className: 'typo-canvas', width: 240, height: 150 });
    this.grain = Object.assign(document.createElement('div'), { className: 'typo-grain' });
    this.vig = Object.assign(document.createElement('div'), { className: 'typo-vig' });
    this.stage = Object.assign(document.createElement('div'), { className: 'typo-stage' });
    root.append(this.bgImg, this.canvas, this.grain, this.vig, this.stage);
    this.g = this.canvas.getContext('2d');
    this.onVis = () => { if (document.hidden) this.stopTimers(); else this.kick(); };
    document.addEventListener('visibilitychange', this.onVis);
    this.onOff = () => this.kick();
    window.addEventListener('lyrics-offset', this.onOff);
    this.words = [];
    // The Graph layout and the title card are measured in pixels, so redraw them after a resize (e.g. entering full screen).
    let rt = 0, last = '';
    this.ro = new ResizeObserver(() => {
      const k = `${this.stage.clientWidth}x${this.stage.clientHeight}`;
      if (k === last) return;
      const first = !last; last = k;
      if (first) return;
      clearTimeout(rt);
      rt = setTimeout(() => { if (this.active && this.node && this.node.classList.contains('typo-graph')) this.rebuild(); }, 180);
    });
    this.ro.observe(this.stage);
  }

  get look() { return this.ctx().look; }
  get playSeed() { return this.seed; }

  setTrack(track) {
    const next = track && (track.title || track.artist) ? { title: track.title || '', artist: track.artist || '' } : null;
    const same = (this.track && this.track.title) === (next && next.title) && (this.track && this.track.artist) === (next && next.artist);
    this.track = next;
    if (!same && this.active) this.kick();
  }

  /** Song name and artist, shown while nothing is being sung yet (an instrumental intro, or a song with no lyrics). */
  showTitle(on) {
    const want = on && this.track && this.look.intro_title;
    const key = want ? `${this.track.title}|${this.track.artist}|${this.look.font}` : '';
    if (key === this.titleKey) return;
    const old = this.titleNode;
    this.titleKey = key; this.titleNode = null;
    if (old) { const a = old.animate([{ opacity: 1 }, { opacity: 0, transform: 'translateY(-3%)' }], { duration: 450 / this.look.speed, easing: 'ease-in', fill: 'forwards' }); a.onfinish = () => old.remove(); setTimeout(() => old.remove(), 900); }
    if (!want) return;
    const L = this.look, ctx = this.ctx();
    const wrap = el('div', 'typo-line typo-titlecard');
    const inner = el('div', 'typo-inner al-center');
    if (L.sway > 0) { inner.classList.add('sway'); inner.style.animationDelay = `${-((performance.now() - this.t0) / 1000) % L.sway_seconds}s`; }
    const len = Math.max(visualLength(this.track.title, L.uppercase), 2);
    inner.style.fontSize = `calc(min(${Math.min(11, 82 / len).toFixed(2)}cqw, 14cqh) * var(--tsize))`;
    const hlc = L.highlight_color === 'custom' ? L.highlight_custom : css(vivid(L.highlight_color === 'accent' || !(this.palette && this.palette.length) ? ctx.accent : this.palette[0]));
    const t = el('div', 'tt-title'); t.textContent = this.track.title; t.style.textShadow = this.glowOf(hlc, false);
    inner.append(t);
    if (this.track.artist) { const a = el('div', 'tt-artist'); a.textContent = this.track.artist; a.style.color = hlc; a.style.textShadow = this.glowOf(hlc, true); inner.append(a); }
    wrap.append(inner);
    this.stage.append(wrap);
    this.titleNode = wrap;
    if (!lyricsCfg.reduce_motion) {
      const tm = this.timing(120, 1);
      t.animate([{ opacity: 0, transform: 'translateY(.35em) scale(.94)' }, { opacity: 1, transform: 'none' }], { duration: tm.duration, easing: tm.easing, fill: 'backwards' });
      const a = inner.querySelector('.tt-artist');
      if (a) a.animate([{ opacity: 0, transform: 'translateY(.5em)' }, { opacity: 1, transform: 'none' }], { duration: tm.duration, delay: 180 / L.speed, easing: tm.easing, fill: 'backwards' });
    }
  }

  setActive(on) {
    this.active = on;
    if (on) { this.applyLook(); this.kick(); this.startBg(true); } else { this.stopTimers(); this.clearStage(); }
  }
  destroy() { this.ro.disconnect(); this.setActive(false); document.removeEventListener('visibilitychange', this.onVis); window.removeEventListener('lyrics-offset', this.onOff); }
  stopTimers() { clearTimeout(this.timer); this.timer = 0; clearTimeout(this.bgTimer); this.bgTimer = 0; }

  setUpdate(update) {
    this.lines = buildLines(update);
    this.seed = (hash(String(update && update.lyrics ? update.lyrics.provider + (update.lyrics.lines || []).length : 'none')) ^ ((Math.random() * 0xffffff) | 0)) >>> 0;
    this.clearStage();
    this.cur = -1; this.revealed = 0;
    if (this.active) this.kick();
  }

  async setArtwork(url) {
    this.art = url || null;
    this.bgImg.style.backgroundImage = url ? `url("${url}")` : '';
    this.palette = url ? await paletteOf(url) : null;
    if (this.art === (url || null)) this.applyLook();
  }

  // ----- look -----
  baseColor() {
    const L = this.look, ctx = this.ctx();
    if (L.bg_color === 'custom') return hexRgb(L.bg_custom, [58, 42, 122]);
    if (L.bg_color === 'accent') return ctx.accent;
    return (this.palette && this.palette[0]) || ctx.accent;
  }
  bgColors() {
    const L = this.look, ctx = this.ctx();
    if (L.bg_color === 'album' && this.palette && this.palette.length) {
      const p = this.palette; return [p[0], p[1] || p[0], p[2] || p[1] || p[0]];
    }
    const b = this.baseColor(); const [h, s, l] = rgb2hsl(b);
    return [b, hsl2rgb((h + 40) % 360, Math.max(0.5, s), clamp(l, 0.35, 0.6)), hsl2rgb((h + 320) % 360, Math.max(0.5, s), clamp(l, 0.35, 0.6))].map((c) => c || ctx.accent);
  }
  applyLook() {
    const L = this.look, r = this.root, st = r.style;
    st.setProperty('--tsize', String(L.size));
    st.setProperty('--tfont', FONTS[L.font] || FONTS.sans);
    st.setProperty('--tweight', String(L.weight));
    st.setProperty('--ttrack', `${L.letter_spacing}em`);
    st.setProperty('--ttext', L.text_color || '#fff');
    st.setProperty('--ttransform', L.uppercase ? 'uppercase' : 'none');
    st.setProperty('--tsw', `${L.sway}deg`);
    st.setProperty('--tswt', `${L.sway_seconds}s`);
    st.setProperty('--tswon', L.sway > 0 ? 'running' : 'paused');
    st.setProperty('--tgrain', String(L.grain));
    st.setProperty('--tvig', String(L.vignette));
    const base = this.baseColor();
    st.setProperty('--tbase', css(hsl2rgb(rgb2hsl(base)[0], Math.min(0.6, rgb2hsl(base)[1]), 0.07 + 0.05 * L.bg_intensity)));
    r.dataset.tbg = L.bg_style;
    st.setProperty('--tbgspeed', `${60 / L.bg_speed}s`);
    st.setProperty('--tbgop', String(0.35 + 0.65 * L.bg_intensity));
    if (this.node) this.node.style.setProperty('--thl', this.hlGlow());
    const key = JSON.stringify(L);
    const changed = key !== this.lookKey;
    this.lookKey = key;
    if (this.active) {
      if (changed && (this.node || this.titleNode)) this.rebuild();
      this.startBg(true);
    }
  }
  /** Draw the current line again with the new settings. */
  rebuild() {
    if (!this.active) return;
    this.clearStage(); this.cur = -1; this.revealed = 0; this.animatedOnce = false;
    this.kick();
  }
  hlGlow() { return String(this.look.glow); }

  // ----- timeline -----
  pos() { return this.clock.now() - lyricsCfg.offsetMs; }

  kick() {
    if (!this.active) return;
    clearTimeout(this.timer); this.timer = 0;
    this.run();
  }
  run() {
    this.timer = 0;
    if (!this.active || document.hidden) return;
    const p = this.pos();
    this.update(p);
    this.startBg();
    if (!this.clock.playing) return;
    this.timer = setTimeout(() => this.run(), clamp(this.msToNext(p), 30, 1000));
  }
  lineAt(p) {
    let lo = 0, hi = this.lines.length;
    while (lo < hi) { const m = (lo + hi) >> 1; if (this.lines[m].start <= p) lo = m + 1; else hi = m; }
    return lo - 1;
  }
  msToNext(p) {
    const i = this.lineAt(p);
    const nextLine = this.lines[i + 1] ? this.lines[i + 1].start - p : 1000;
    const l = this.lines[i];
    if (!l || l.empty) return nextLine + 5;
    let best = nextLine;
    for (const w of l.words) if (w.start_ms > p) { best = Math.min(best, w.start_ms - p); break; }
    if (l.end > p) best = Math.min(best, l.end - p);
    return best + 5;
  }
  update(p) {
    const first = this.lines.find((l) => !l.empty);
    this.showTitle(!first || p < first.start - 150);
    const i = this.lineAt(p);
    const l = this.lines[i];
    // a line stays on screen until the next one starts, but is gone after a long break (an instrumental gap)
    const gone = !l || l.empty || p > l.end + 2500;
    if (gone) { if (this.cur !== -1) { this.exitNode(); this.cur = -1; this.revealed = 0; } return; }
    if (i !== this.cur) {
      const jump = this.cur === -1 || Math.abs(i - this.cur) > 1 || !this.clock.playing;
      this.exitNode(jump);
      this.cur = i; this.revealed = 0;
      this.buildLine(l, i);
      this.lineStart = performance.now();
      this.firstShow = jump && p - l.start > 400;
    }
    let n = 0;
    if (this.look.reveal === 'line') n = l.words.length;
    else for (const w of l.words) { if (w.start_ms <= p + 20) n++; else break; }
    if (n > this.revealed) {
      const from = this.revealed;
      this.revealed = n;
      const instant = this.firstShow && from === 0 && !this.animatedOnce;
      for (let k = from; k < n; k++) {
        const w = this.words[k];
        if (!w) continue;
        // words already sung when we arrive mid-line (seek, resume) appear at once
        const late = p - l.words[k].start_ms > 450 && this.look.reveal !== 'line';
        w.show(late || instant, this.look.reveal === 'line' ? (k - from) * 70 : 0);
        if (!late && !instant) this.ripple();
      }
      this.animatedOnce = true;
      this.firstShow = false;
    } else if (n < this.revealed) {
      // seeking backwards inside the line: hide the words that have not been sung yet
      for (let k = n; k < this.revealed; k++) if (this.words[k]) this.words[k].hide();
      this.revealed = n;
    }
  }

  clearStage() { this.stage.innerHTML = ''; this.node = null; this.words = []; this.titleNode = null; this.titleKey = ''; }

  exitNode(instant) {
    const old = this.node;
    this.node = null; this.words = []; this.animatedOnce = false;
    if (!old) return;
    const L = this.look;
    if (instant || L.exit === 'none') { old.remove(); return; }
    const d = 380 / L.speed;
    const a = { fade: [{ opacity: 1 }, { opacity: 0 }], up: [{ opacity: 1, transform: 'translateY(0)' }, { opacity: 0, transform: 'translateY(-9%)' }], shrink: [{ opacity: 1, transform: 'scale(1)' }, { opacity: 0, transform: 'scale(.9)' }] }[L.exit] || [{ opacity: 1 }, { opacity: 0 }];
    old.style.pointerEvents = 'none';
    const anim = old.animate(a, { duration: d, easing: 'ease-in', fill: 'forwards' });
    anim.onfinish = () => old.remove();
    setTimeout(() => old.remove(), d + 200);
  }

  // ----- building a line -----
  timing(stiff = 150, zeta = 1) {
    const L = this.look;
    const k = stiff * L.speed * L.speed;
    const z = zeta * (1 - 0.62 * L.bounce);
    return springTiming(k, z * 2 * Math.sqrt(k));
  }

  buildLine(line, idx) {
    const L = this.look;
    const seed = (hash(line.text) ^ this.seed) >>> 0;
    const { layout, tilt } = chooseLayout(line, this.seed, L.layout, L.tilt);
    const hl = L.highlight ? highlightSet(line.words, seed, L.highlight_count) : new Set();
    const ctx = { line, seed, hl, L, upper: L.uppercase, words: [] };
    const wrap = document.createElement('div');
    wrap.className = `typo-line typo-${layout}`;
    wrap.style.setProperty('--thl', this.hlGlow());
    if (tilt) wrap.style.transform = `rotate(${tilt.toFixed(2)}deg)`;
    const inner = document.createElement('div');
    inner.className = 'typo-inner';
    // Sway: every line follows the same slow left-right swing, so the motion carries on smoothly from one line to the next.
    if (L.sway > 0) inner.style.animationDelay = `${-((performance.now() - this.t0) / 1000) % L.sway_seconds}s`;
    inner.classList.toggle('sway', L.sway > 0);
    wrap.append(inner);
    const build = { stack: this.lStack, slide: this.lSlide, zoom: this.lZoom, letters: this.lLetters, scatter: this.lScatter, flow: this.lFlow, graph: this.lGraph }[layout] || this.lStack;
    build.call(this, inner, ctx);
    this.stage.append(wrap);
    this.node = wrap;
    this.words = ctx.words;
  }

  colorOf(ctx, i) {
    const L = ctx.L, w = ctx.line.words[i];
    if (w.backing && L.dim_backing) return css([235, 235, 245], 0.55);
    if (!ctx.hl.has(i)) return L.text_color || '#fff';
    if (L.highlight_color === 'custom') return L.highlight_custom;
    if (L.highlight_color === 'rainbow') return css(hsl2rgb((hash(w.text) + (ctx.seed >>> 4)) % 360, 0.95, 0.68));
    const base = L.highlight_color === 'accent' ? this.ctx().accent : (this.palette && this.palette.length ? this.palette[(ctx.seed >>> 3) % this.palette.length] : this.ctx().accent);
    return css(vivid(base));
  }
  glowOf(color, hl) {
    // depth shadow always; a glow in the word's own colour when it is highlighted
    const g = this.look.glow;
    const depth = '0 0.035em 0.22em rgba(0,0,0,.5)';
    if (!hl || g <= 0) return depth;
    return `${depth}, 0 0 ${(0.35 + 0.5 * g).toFixed(2)}em ${color.replace(/rgba?\(([^)]+)\)/, (_, v) => { const p = v.split(',').slice(0, 3).join(','); return `rgba(${p},${(0.18 + 0.5 * g).toFixed(2)})`; })}`;
  }

  /** A word that glides from a hidden pose to rest, with an optional two-step trail. */
  word(text, ctx, i, pose, { timing, cls = '', style = {} } = {}) {
    const L = ctx.L;
    const color = this.colorOf(ctx, i);
    const hl = ctx.hl.has(i);
    const outer = document.createElement('span');
    outer.className = `tw ${cls}`;
    outer.style.color = color;
    outer.style.textShadow = this.glowOf(color, hl);
    Object.assign(outer.style, style);
    const trail = [];
    if (L.motion_blur) {
      for (const peak of [0.3, 0.16]) {
        const g = document.createElement('span');
        g.className = 'tw-ghost'; g.setAttribute('aria-hidden', 'true'); g.textContent = text; g.style.opacity = '0';
        outer.append(g); trail.push({ g, peak });
      }
    }
    const main = document.createElement('span');
    main.className = 'tw-main';
    main.textContent = text;
    outer.append(main);
    const hidden = { ...REST, ...pose, opacity: 0 };
    const tr0 = poseCss(hidden);
    main.style.transform = tr0; main.style.opacity = '0';
    const tm = timing || this.timing();
    const rec = {
      el: outer, shown: false,
      show: (instant, delay = 0) => {
        if (rec.shown) return; rec.shown = true;
        if (instant || lyricsCfg.reduce_motion) { main.getAnimations().forEach((a) => a.cancel()); main.style.transform = poseCss(REST); main.style.opacity = '1'; return; }
        const start = getComputedStyle(main).transform;
        glide(main, REST, { ...tm, delay });
        trail.forEach(({ g, peak }, k) => {
          g.getAnimations().forEach((a) => a.cancel());
          g.style.transform = start === 'none' ? poseCss(REST) : start;
          const target = poseCss(REST);
          g.style.transform = target;
          g.animate([{ transform: start === 'none' ? target : start, opacity: 0, offset: 0 }, { opacity: peak, offset: 0.12 }, { transform: target, opacity: 0, offset: 1 }], { duration: tm.duration, delay: delay + (k ? 46 : 22), easing: tm.easing, fill: 'backwards' });
        });
      },
      hide: () => { rec.shown = false; main.getAnimations().forEach((a) => a.cancel()); main.style.transform = tr0; main.style.opacity = '0'; },
    };
    ctx.words[i] = rec;
    return outer;
  }

  rowsOf(ctx, maxRows) { return groupRows(ctx.line.words, maxRows, ctx.upper); }
  fontFor(rows, ctx, opts) { return fit(Math.max(...rows.map((r) => visualLength(r.map((w) => w.text).join(' '), ctx.upper))), rows.length, opts); }
  idx(ctx, w) { return ctx.line.words.indexOf(w); }

  lStack(box, ctx) {
    const r = rng(ctx.seed), end = r() < 0.5;
    const rows = this.rowsOf(ctx, Math.min(5, Math.max(2, Math.ceil(ctx.line.words.length / 2))));
    box.style.fontSize = this.fontFor(rows, ctx, { widthVw: 90, maxVw: 15 });
    box.classList.add(end ? 'al-end' : 'al-start');
    const D = ctx.L.travel;
    const tm = this.timing(150, 1);
    rows.forEach((row) => {
      const rowEl = el('div', 'tr');
      row.forEach((w) => { const i = this.idx(ctx, w); rowEl.append(this.word(w.text, ctx, i, { y: 0.7 * D, scaleY: 1.3, scaleX: 0.9 }, { timing: tm })); });
      box.append(rowEl);
    });
  }

  lSlide(box, ctx) {
    const r = rng(ctx.seed + 5);
    const rows = this.rowsOf(ctx, Math.min(3, Math.max(1, Math.ceil(ctx.line.words.length / 2))));
    box.style.fontSize = this.fontFor(rows, ctx, { widthVw: 88, maxVw: 17, heightVh: 70 });
    const step = 3 + r() * 4, reverse = r() < 0.5, D = ctx.L.travel;
    const tm = this.timing(120, 1.1);
    rows.forEach((row, ri) => {
      const fromLeft = (ri % 2 === 0) !== reverse;
      const rowEl = el('div', 'tr nowrap');
      rowEl.style.marginLeft = `${(reverse ? rows.length - 1 - ri : ri) * step}cqw`;
      row.forEach((w) => {
        const i = this.idx(ctx, w);
        rowEl.append(this.word(w.text, ctx, i, fromLeft ? { x: -1.1 * D, scaleX: 1.2, scaleY: 0.85, skewX: -10 } : { x: 5 * D, scaleX: 1.45, scaleY: 0.85, skewX: 16 }, { timing: tm }));
      });
      box.append(rowEl);
    });
  }

  lZoom(box, ctx) {
    const rows = this.rowsOf(ctx, Math.min(4, Math.max(1, Math.ceil(ctx.line.words.length / 2))));
    box.style.fontSize = this.fontFor(rows, ctx, { widthVw: 90, maxVw: 17 });
    box.classList.add('al-center');
    const tm = this.timing(80, 0.9), D = ctx.L.travel;
    rows.forEach((row) => {
      const rowEl = el('div', 'tr');
      row.forEach((w) => { const i = this.idx(ctx, w); rowEl.append(this.word(w.text, ctx, i, { scale: 1 + 1.6 * D, scaleY: 0.75, skewX: -10 }, { timing: tm })); });
      box.append(rowEl);
    });
  }

  lLetters(box, ctx) {
    const r = rng(ctx.seed + 9), top = r() < 0.5, L = ctx.L;
    const rows = this.rowsOf(ctx, Math.min(4, Math.max(1, Math.ceil(ctx.line.words.length / 2))));
    box.style.fontSize = this.fontFor(rows, ctx, { widthVw: 90, maxVw: 16 });
    box.classList.add('al-center', 'persp');
    const tm = this.timing(160, 1);
    rows.forEach((row) => {
      const rowEl = el('div', 'tr');
      row.forEach((w) => {
        const i = this.idx(ctx, w);
        const color = this.colorOf(ctx, i), hl = ctx.hl.has(i);
        const wordEl = el('span', 'tw letters');
        wordEl.style.color = color; wordEl.style.textShadow = this.glowOf(color, hl);
        const letters = splitLetters(w.text).map((ch) => {
          const s = el('span', 'tl'); s.textContent = ch;
          s.style.transform = `translateY(${(top ? -0.4 : 0.4) * L.travel}em) rotateX(${top ? 90 : -90}deg)`; s.style.opacity = '0';
          wordEl.append(s); return s;
        });
        const rec = {
          el: wordEl, shown: false,
          show: (instant, delay = 0) => {
            if (rec.shown) return; rec.shown = true;
            letters.forEach((s, j) => {
              if (instant || lyricsCfg.reduce_motion) { s.getAnimations().forEach((a) => a.cancel()); s.style.transform = 'none'; s.style.opacity = '1'; return; }
              glide(s, REST, { ...tm, delay: delay + (j * L.letter_delay) / L.speed });
            });
          },
          hide: () => { rec.shown = false; letters.forEach((s) => { s.getAnimations().forEach((a) => a.cancel()); s.style.transform = `translateY(${(top ? -0.4 : 0.4)}em) rotateX(${top ? 90 : -90}deg)`; s.style.opacity = '0'; }); },
        };
        ctx.words[i] = rec;
        rowEl.append(wordEl);
      });
      box.append(rowEl);
    });
  }

  lScatter(box, ctx) {
    const r = rng(ctx.seed), L = ctx.L;
    const total = ctx.line.words.reduce((a, w) => a + visualLength(w.text, ctx.upper), 0);
    box.style.fontSize = fit(total / 3 + 1.5, 3, { widthVw: 76, maxVw: 12, heightVh: 54 });
    box.classList.add('scatter');
    const tm = this.timing(150, 1);
    ctx.line.words.forEach((w, i) => {
      const scale = 0.65 + r() * 0.6, rot = w.text.length <= 6 && r() < 0.22, off = (r() - 0.5) * 0.5, fx = (r() - 0.5) * 3 * L.travel, fy = (r() - 0.5) * 2 * L.travel;
      const e = this.word(w.text, ctx, i, { x: fx, y: fy, scale: 0.7, skewX: fx * 6, rotate: fy * 8 }, { timing: tm, cls: 'tw-s', style: { fontSize: `${scale}em`, top: `${off}em`, writingMode: rot ? 'vertical-rl' : '' } });
      box.append(e);
    });
  }

  lFlow(box, ctx) {
    const total = visualLength(ctx.line.text, ctx.upper);
    const rows = Math.min(4, Math.max(1, Math.ceil(total / 14)));
    box.style.fontSize = fit(total / rows + 1.5, rows + 0.5, { widthVw: 84, maxVw: 11, heightVh: Math.min(66, 24 * rows) });
    box.classList.add('al-center', 'flow');
    const p = el('p', 'flowp');
    ctx.line.words.forEach((w, i) => {
      const color = this.colorOf(ctx, i), hl = ctx.hl.has(i);
      const s = el('span', 'tw flowword'); s.textContent = w.text;
      s.style.opacity = '0.32'; s.style.color = ctx.L.text_color || '#fff';
      const rec = {
        el: s, shown: false,
        show: (instant) => { rec.shown = true; s.style.transition = instant ? 'none' : `opacity ${0.3 / ctx.L.speed}s, transform ${0.3 / ctx.L.speed}s, color ${0.3 / ctx.L.speed}s`; s.style.opacity = '1'; s.style.color = color; s.style.textShadow = this.glowOf(color, hl); s.style.transform = instant ? 'none' : 'scale(1.04)'; if (!instant) setTimeout(() => { s.style.transform = 'none'; }, 260 / ctx.L.speed); },
        hide: () => { rec.shown = false; s.style.opacity = '0.32'; s.style.color = ctx.L.text_color || '#fff'; s.style.textShadow = ''; s.style.transform = 'none'; },
      };
      ctx.words[i] = rec;
      p.append(s, document.createTextNode(' '));
    });
    box.append(p);
    box.animate([{ opacity: 0, transform: 'translateY(30px)' }, { opacity: 1, transform: 'none' }], { duration: 420 / ctx.L.speed, easing: 'cubic-bezier(.16,1,.3,1)' });
  }

  lGraph(box, ctx) {
    const W = this.stage.clientWidth || 600, H = this.stage.clientHeight || 400, L = ctx.L;
    const words = ctx.line.words;
    const g = fitGraph(words, W, H, ctx.seed, ctx.upper);
    const { nodes, box: bb, s } = g;
    const bw = (bb.r - bb.l) * s, bh = (bb.b - bb.t) * s;
    const baseX = (W - bw) / 2 - bb.l * s, baseY = (H - bh) / 2 - bb.t * s;
    box.classList.add('graph');
    const cam = el('div', 'gcam');
    cam.style.transform = `translate(${baseX}px, ${baseY}px) scale(${s})`;
    const svg = svgEl('svg', { width: 1, height: 1, class: 'gsvg' });
    cam.append(svg);
    const base = L.highlight_color === 'accent' || !(this.palette && this.palette.length) ? this.ctx().accent : this.palette[(ctx.seed >>> 0) % this.palette.length];
    const edgeColor = L.highlight_color === 'custom' ? L.highlight_custom : css(vivid(base, 0.66));
    const sec = 0.55 / L.speed;
    const slackX = Math.max(0, (W * 0.9 - bw) / 2), slackY = Math.max(0, (H * 0.84 - bh) / 2);
    const drift = (n) => {
      // glide gently toward the newest word, never past the safe area
      const dx = clamp((W / 2 - (baseX + n.x * s)) * 0.3, -slackX, slackX), dy = clamp((H / 2 - (baseY + n.y * s)) * 0.3, -slackY, slackY);
      cam.style.transition = `transform ${1.4 / L.speed}s cubic-bezier(.16,1,.3,1)`;
      cam.style.transform = `translate(${baseX + dx}px, ${baseY + dy}px) scale(${s})`;
    };
    nodes.forEach((n, i) => {
      let edge = null;
      if (n.leaf) edge = svgEl('line', { x1: n.x, y1: n.y, x2: nodes[n.parent].x, y2: nodes[n.parent].y, stroke: 'rgba(255,255,255,.6)', 'stroke-width': 1.5, pathLength: 1 });
      else {
        let prev = -1;
        for (let j = i - 1; j >= 0; j--) if (!nodes[j].leaf) { prev = j; break; }
        if (prev >= 0) edge = svgEl('path', { d: trunkPath(nodes[prev], n), fill: 'none', stroke: edgeColor, 'stroke-width': 3, 'stroke-linecap': 'round', pathLength: 1 });
      }
      if (edge) { edge.style.strokeDasharray = '1'; edge.style.strokeDashoffset = '1'; svg.append(edge); }
      const dot = svgEl('circle', { cx: n.x, cy: n.y, r: n.leaf ? 4 : 7, fill: n.leaf ? 'rgba(255,255,255,.85)' : edgeColor });
      dot.style.transformBox = 'fill-box'; dot.style.transformOrigin = 'center'; dot.style.transform = 'scale(.4)'; dot.style.opacity = '0';
      svg.append(dot);
      const color = this.colorOf(ctx, i), hl = ctx.hl.has(i);
      const w = el('span', 'gword');
      w.textContent = words[i].text;
      Object.assign(w.style, { left: `${n.x + (n.leaf ? 8 : 10)}px`, top: `${n.y + (n.leaf ? 4 : -10)}px`, fontSize: `${n.font}px`, translate: n.leaf ? '0 0' : '0 -100%', color, textShadow: this.glowOf(color, hl), opacity: '0', transform: 'translateY(6px) scale(.85)' });
      cam.append(w);
      const rec = {
        el: w, shown: false,
        show: (instant) => {
          if (rec.shown) return; rec.shown = true;
          const t = instant || lyricsCfg.reduce_motion ? 'none' : '';
          w.style.transition = t || `opacity ${0.5 / L.speed}s cubic-bezier(.16,1,.3,1), transform ${0.5 / L.speed}s cubic-bezier(.16,1,.3,1)`;
          w.style.opacity = '1'; w.style.transform = 'none';
          if (edge) { edge.style.transition = t || `stroke-dashoffset ${sec}s cubic-bezier(.16,1,.3,1)`; edge.style.strokeDashoffset = '0'; }
          dot.style.transition = t || `transform ${0.4 / L.speed}s cubic-bezier(.34,1.7,.5,1), opacity ${0.2 / L.speed}s`;
          dot.style.opacity = '1'; dot.style.transform = 'scale(1)';
          if (!instant) drift(n);
        },
        hide: () => {
          rec.shown = false;
          w.style.opacity = '0'; w.style.transform = 'translateY(6px) scale(.85)';
          if (edge) edge.style.strokeDashoffset = '1';
          dot.style.opacity = '0'; dot.style.transform = 'scale(.4)';
        },
      };
      ctx.words[i] = rec;
    });
    box.append(cam);
  }

  // ----- background -----
  ripple() {
    const L = this.look;
    if (!L.ripples || L.ripple_strength <= 0 || lyricsCfg.reduce_motion) return;
    const now = performance.now();
    this.ripples.push({ t0: now, x: 0.5 + (Math.random() - 0.5) * 0.3, y: 0.5 + (Math.random() - 0.5) * 0.3 });
    if (this.ripples.length > 6) this.ripples.shift();
    this.startBg(true);
  }
  startBg(force) {
    if (!this.active || document.hidden || this.bgTimer) return;
    const L = this.look;
    const moving = (L.bg_style === 'aurora' || L.bg_style === 'waves') && this.clock.playing;
    if (!moving && !this.ripples.length && !force) return;
    const tick = () => {
      this.bgTimer = 0;
      if (!this.active || document.hidden) return;
      this.drawBg();
      const live = this.ripples.some((r) => performance.now() - r.t0 < 2200);
      const mv = (this.look.bg_style === 'aurora' || this.look.bg_style === 'waves') && this.clock.playing;
      if (mv || live) this.bgTimer = setTimeout(tick, 1000 / this.look.bg_fps);
    };
    tick();
  }
  drawBg() {
    const L = this.look, g = this.g, W = this.canvas.width, H = this.canvas.height;
    g.globalCompositeOperation = 'source-over';
    g.clearRect(0, 0, W, H);
    const t = ((performance.now() - this.t0) / 1000) * L.bg_speed * (lyricsCfg.reduce_motion ? 0 : 1);
    const cols = this.bgColors();
    const I = L.bg_intensity;
    if (L.bg_style === 'aurora') {
      g.globalCompositeOperation = 'lighter';
      const blobs = [[0.28, 0.32, 0.55, 0], [0.72, 0.28, 0.5, 1], [0.5, 0.75, 0.6, 2], [0.2, 0.8, 0.42, 1], [0.82, 0.74, 0.45, 0]];
      blobs.forEach(([bx, by, br, ci], k) => {
        const x = (bx + 0.2 * Math.sin(t * 0.21 + k * 1.7) + 0.08 * Math.sin(t * 0.47 + k)) * W;
        const y = (by + 0.2 * Math.cos(t * 0.17 + k * 2.3) + 0.08 * Math.cos(t * 0.39 + k * 0.6)) * H;
        const r = br * Math.max(W, H) * (0.8 + 0.15 * Math.sin(t * 0.3 + k));
        const c = cols[ci % cols.length];
        const gr = g.createRadialGradient(x, y, 0, x, y, r);
        gr.addColorStop(0, css(c, 0.55 * I)); gr.addColorStop(0.5, css(c, 0.2 * I)); gr.addColorStop(1, css(c, 0));
        g.fillStyle = gr; g.fillRect(0, 0, W, H);
      });
    } else if (L.bg_style === 'waves') {
      g.globalCompositeOperation = 'lighter';
      for (let k = 0; k < 4; k++) {
        const c = cols[k % cols.length];
        const gr = g.createLinearGradient(0, 0, 0, H);
        gr.addColorStop(0, css(c, 0)); gr.addColorStop(0.5, css(c, 0.32 * I)); gr.addColorStop(1, css(c, 0));
        g.fillStyle = gr;
        g.beginPath();
        const base = H * (0.25 + k * 0.17), amp = H * (0.08 + 0.03 * k);
        g.moveTo(0, base);
        for (let x = 0; x <= W; x += 8) g.lineTo(x, base + amp * Math.sin(x / W * (3 + k) + t * (0.35 + 0.1 * k) + k * 2) + amp * 0.5 * Math.sin(x / W * 7 - t * 0.5 + k));
        g.lineTo(W, base + H * 0.5); g.lineTo(0, base + H * 0.5); g.closePath();
        g.fill();
      }
    }
    // a soft ring leaves the middle with every sung word
    if (this.ripples.length) {
      const now = performance.now();
      this.ripples = this.ripples.filter((r) => now - r.t0 < 2200);
      g.globalCompositeOperation = 'lighter';
      const c = cols[0];
      for (const r of this.ripples) {
        const k = (now - r.t0) / 2200, e = 1 - Math.pow(1 - k, 3);
        const rad = e * Math.max(W, H) * 0.7 + 4, a = (1 - k) * 0.5 * L.ripple_strength;
        const gr = g.createRadialGradient(r.x * W, r.y * H, Math.max(0, rad - 22), r.x * W, r.y * H, rad + 22);
        gr.addColorStop(0, css(c, 0)); gr.addColorStop(0.5, css([255, 255, 255], a * 0.55)); gr.addColorStop(1, css(c, 0));
        g.fillStyle = gr; g.fillRect(0, 0, W, H);
      }
    }
  }
}

function el(tag, cls) { const e = document.createElement(tag); e.className = cls; return e; }

/** Static markup the stage is built into. */
export function typoNode() {
  const d = document.createElement('div');
  d.className = 'typo';
  return d;
}
