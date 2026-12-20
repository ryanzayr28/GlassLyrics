// Topography background: a seamless contour-map tile drawn ONCE per song from the album cover's own colours.
// Nothing runs per frame: the drift is a CSS transform animation on the finished tile (see glass.css), so the
// cost while playing is a few compositor updates per second and the tile is freed when the style is switched off.

const TILE = 512; // px; the CSS tile size must match (--tile)
const GRID = 128; // field resolution (cells per tile side); 4 px per cell
const LEVELS = 14;
const FALLBACK = [[124, 131, 255], [178, 124, 255], [90, 200, 255]];

/** Up to three distinct, vivid colours from the cover (24x24 sample, weighted towards saturated pixels). */
export async function paletteOf(src) {
  try {
    const img = new Image();
    img.src = src;
    await img.decode();
    const c = document.createElement('canvas');
    c.width = c.height = 24;
    const ctx = c.getContext('2d', { willReadFrequently: true });
    ctx.drawImage(img, 0, 0, 24, 24);
    const px = ctx.getImageData(0, 0, 24, 24).data;
    c.width = c.height = 0; // release the pixel buffer
    const buckets = new Map();
    for (let i = 0; i < px.length; i += 4) {
      const r = px[i], g = px[i + 1], b = px[i + 2];
      const mx = Math.max(r, g, b), mn = Math.min(r, g, b);
      const sat = mx ? (mn === mx ? 0 : (mx - mn) / mx) : 0;
      const lum = mx / 255;
      if (lum < 0.1 || (lum > 0.96 && sat < 0.1)) continue; // ignore near-black and near-white
      const w = 0.15 + sat * sat * 1.6 + lum * 0.2;
      const key = ((r >> 5) << 6) | ((g >> 5) << 3) | (b >> 5);
      const e = buckets.get(key) || [0, 0, 0, 0];
      e[0] += r * w; e[1] += g * w; e[2] += b * w; e[3] += w;
      buckets.set(key, e);
    }
    const ranked = [...buckets.values()].sort((a, b) => b[3] - a[3]).map((e) => [e[0] / e[3], e[1] / e[3], e[2] / e[3]]);
    const out = [];
    for (const col of ranked) {
      if (out.every((o) => Math.hypot(o[0] - col[0], o[1] - col[1], o[2] - col[2]) > 70)) out.push(col);
      if (out.length === 3) break;
    }
    if (!out.length) return FALLBACK;
    while (out.length < 3) { const l = out[out.length - 1]; out.push([l[2], l[0], l[1]]); } // rotate channels for variety
    return out;
  } catch {
    return FALLBACK;
  }
}

function mulberry32(a) {
  return () => {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Periodic fractal value noise: wraps at the tile edge, so the tile repeats without a seam. */
function makeField(seed) {
  const rnd = mulberry32(seed);
  const octaves = [[3, 1], [6, 0.5], [12, 0.25]].map(([n, amp]) => ({ n, amp, v: Float32Array.from({ length: n * n }, rnd) }));
  const smooth = (t) => t * t * (3 - 2 * t);
  const sample = (x, y) => {
    let s = 0;
    for (const { n, amp, v } of octaves) {
      const gx = x * n, gy = y * n;
      const x0 = Math.floor(gx), y0 = Math.floor(gy);
      const fx = smooth(gx - x0), fy = smooth(gy - y0);
      const i0 = x0 % n, i1 = (x0 + 1) % n, j0 = (y0 % n) * n, j1 = ((y0 + 1) % n) * n;
      const top = v[j0 + i0] + (v[j0 + i1] - v[j0 + i0]) * fx;
      const bot = v[j1 + i0] + (v[j1 + i1] - v[j1 + i0]) * fx;
      s += (top + (bot - top) * fy) * amp;
    }
    return s;
  };
  const g = new Float32Array(GRID * GRID);
  let lo = Infinity, hi = -Infinity;
  for (let j = 0; j < GRID; j++) for (let i = 0; i < GRID; i++) {
    const val = sample(i / GRID, j / GRID);
    g[j * GRID + i] = val;
    if (val < lo) lo = val;
    if (val > hi) hi = val;
  }
  return { g, lo, hi };
}

// Marching squares: for each case, the pairs of cell edges (0 top, 1 right, 2 bottom, 3 left) a contour joins.
const CASES = [[], [[3, 2]], [[2, 1]], [[3, 1]], [[0, 1]], null, [[0, 2]], [[0, 3]], [[0, 3]], [[0, 2]], null, [[0, 1]], [[3, 1]], [[2, 1]], [[3, 2]], []];

function contourPath(g, t) {
  const p = new Path2D();
  const S = TILE / GRID;
  const at = (i, j) => g[(j % GRID) * GRID + (i % GRID)];
  for (let j = 0; j < GRID; j++) {
    for (let i = 0; i < GRID; i++) {
      const a = at(i, j), b = at(i + 1, j), c = at(i + 1, j + 1), d = at(i, j + 1);
      const idx = (a > t ? 8 : 0) | (b > t ? 4 : 0) | (c > t ? 2 : 0) | (d > t ? 1 : 0);
      if (idx === 0 || idx === 15) continue;
      let segs = CASES[idx];
      if (!segs) { // saddle: decide by the centre value
        const centreHigh = (a + b + c + d) / 4 > t;
        if (idx === 5) segs = centreHigh ? [[0, 3], [2, 1]] : [[0, 1], [3, 2]];
        else segs = centreHigh ? [[0, 1], [3, 2]] : [[0, 3], [2, 1]];
      }
      const edge = (e) => {
        const f = (v1, v2) => (v2 === v1 ? 0.5 : (t - v1) / (v2 - v1));
        if (e === 0) return [i + f(a, b), j];
        if (e === 1) return [i + 1, j + f(b, c)];
        if (e === 2) return [i + f(d, c), j + 1];
        return [i, j + f(a, d)];
      };
      for (const [e1, e2] of segs) {
        const [x1, y1] = edge(e1), [x2, y2] = edge(e2);
        p.moveTo(x1 * S, y1 * S);
        p.lineTo(x2 * S, y2 * S);
      }
    }
  }
  return p;
}

const mix = (c, to, k) => c.map((v, i) => v + (to[i] - v) * k);
const lerpColor = (pal, t) => { // t in 0..1 across the three palette colours
  const x = t * (pal.length - 1), i = Math.min(pal.length - 2, Math.floor(x));
  return mix(pal[i], pal[i + 1], x - i);
};

/** Draw the tile and hand back a blob URL for it. `light` darkens the lines for light themes. */
export async function renderTile(seed, palette, light) {
  const { g, lo, hi } = makeField(seed);
  const cv = document.createElement('canvas');
  cv.width = cv.height = TILE;
  const ctx = cv.getContext('2d');
  ctx.lineJoin = 'round';
  for (let k = 0; k < LEVELS; k++) {
    const t = lo + ((k + 0.5) / LEVELS) * (hi - lo);
    const base = lerpColor(palette, k / (LEVELS - 1));
    const col = light ? mix(base, [0, 0, 0], 0.3) : mix(base, [255, 255, 255], 0.3);
    const index = k % 4 === 0; // every fourth line is an "index contour", like on a real map
    ctx.strokeStyle = `rgba(${col.map(Math.round).join(',')},${index ? 0.6 : 0.3})`;
    ctx.lineWidth = index ? 1.8 : 1.1;
    const path = contourPath(g, t);
    for (let dx = -1; dx <= 1; dx++) for (let dy = -1; dy <= 1; dy++) { // draw neighbours too so lines cross tile edges cleanly
      ctx.save();
      ctx.translate(dx * TILE, dy * TILE);
      ctx.stroke(path);
      ctx.restore();
    }
  }
  const blob = await new Promise((res) => cv.toBlob(res, 'image/png'));
  cv.width = cv.height = 0; // free the canvas; only the encoded image is kept
  return URL.createObjectURL(blob);
}

function hashOf(s) { // cheap, stable seed from a sample of the artwork string
  let h = 2166136261;
  const step = Math.max(1, Math.floor(s.length / 400));
  for (let i = 0; i < s.length; i += step) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

/** Owns the topography layer in a window. Rebuilds only when the artwork, theme or on/off state changes. */
export class TopoBackground {
  constructor(wrap, layer) {
    this.wrap = wrap;
    this.layer = layer;
    this.key = '';
    this.url = null;
    this.token = 0;
  }

  clear() {
    this.token++;
    this.key = '';
    this.layer.style.backgroundImage = '';
    this.wrap.classList.remove('on');
    if (this.url) { URL.revokeObjectURL(this.url); this.url = null; } // give the memory back
  }

  /** enabled: the style is a topography one; artwork: data URL of the cover (or null). */
  async set(artwork, enabled, theme) {
    if (!enabled || !artwork) return this.clear();
    const key = `${hashOf(artwork)}|${theme}`;
    if (key === this.key) return;
    this.key = key;
    const token = ++this.token;
    try {
      const palette = await paletteOf(artwork);
      if (token !== this.token) return;
      const url = await renderTile(hashOf(artwork), palette, theme === 'light');
      if (token !== this.token) { URL.revokeObjectURL(url); return; }
      const old = this.url;
      this.url = url;
      this.layer.style.backgroundImage = `url("${url}")`;
      const [c0, c1] = palette.map((c) => `rgb(${c.map(Math.round).join(',')})`);
      this.wrap.style.setProperty('--topo-c0', c0);
      this.wrap.style.setProperty('--topo-c1', c1);
      this.wrap.classList.add('on');
      if (old) URL.revokeObjectURL(old);
    } catch {
      if (token === this.token) this.clear();
    }
  }
}
