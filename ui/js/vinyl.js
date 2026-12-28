// Vinyl (turntable) window mode: a picture-disc record that turns while playing, and a tonearm that follows the song position.
// Used by the floating player and by the live preview on the Appearance page, so both draw exactly the same thing.
import { paletteOf } from './topo.js';

/** Enlarge a cover to disc size with high-quality resampling and a gentle unsharp mask. Returns a data URL, or null on failure. */
async function crisp(url, size = 1000) {
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    const n = Math.min(img.naturalWidth, img.naturalHeight);
    if (!n || n >= size) return null; // already large enough
    const cv = document.createElement('canvas');
    cv.width = cv.height = size;
    const cx = cv.getContext('2d', { willReadFrequently: true });
    cx.imageSmoothingQuality = 'high';
    const sx = (img.naturalWidth - n) / 2, sy = (img.naturalHeight - n) / 2;
    cx.drawImage(img, sx, sy, n, n, 0, 0, size, size);
    const d = cx.getImageData(0, 0, size, size), a = d.data, src = new Uint8ClampedArray(a);
    const k = Math.min(0.9, 0.35 + (size / n - 1) * 0.12); // more enlargement -> a little more sharpening
    const w = size * 4;
    for (let y = 1; y < size - 1; y++) {
      for (let x = 1; x < size - 1; x++) {
        const i = y * w + x * 4;
        for (let c = 0; c < 3; c++) {
          const j = i + c;
          const blur = (src[j - 4] + src[j + 4] + src[j - w] + src[j + w] + 4 * src[j]) / 8;
          a[j] = src[j] + k * (src[j] - blur) * 2;
        }
      }
    }
    cx.putImageData(d, 0, 0);
    return cv.toDataURL('image/jpeg', 0.93);
  } catch { return null; }
}

/** The turntable markup (disc, plinth, arm). The geometry is set from script as px custom properties on the host. */
export function vinylNode() {
  const d = document.createElement('div');
  d.className = 'vinyl';
  d.setAttribute('aria-hidden', 'true');
  d.innerHTML = '<div class="v-disc"><div class="v-spin"><div class="v-cover"></div><div class="v-grooves"></div></div><div class="v-sheen"></div><div class="v-hole"></div></div>' +
    '<div class="v-plinth"></div><div class="v-arm"><div class="v-bar"></div><div class="v-cw"></div><div class="v-head"><i class="v-cart"></i><i class="v-lift"></i><i class="v-stylus"></i></div></div><div class="v-pivot"></div>';
  return d;
}

export class Vinyl {
  /** host: element that carries the mode class and receives the CSS variables; frame: its sizing box;
   *  clock: { playing, loaded, duration, now() }; look(): the vinyl look settings. */
  constructor(host, frame, clock, look) {
    this.host = host; this.frame = frame; this.clock = clock; this.look = look;
    this.q = (c) => frame.querySelector(c);
    this.g = { R: 1, d: 1, phi: 0, sign: 1, ready: false };
    this.rOut = 0.95; this.rIn = 0.38; this.rRest = 1.22;
    this.lastArm = NaN; this.tintSrc = undefined;
    new ResizeObserver(() => this.layout()).observe(frame);
  }
  get active() { return this.host.classList.contains('mode-vinyl'); }

  setCover(url) {
    const el = this.q('.v-cover');
    this.coverSrc = url;
    el.style.backgroundImage = url ? `url("${url}")` : '';
    this.syncTint(url);
    // Players hand over small thumbnails; draw a smoothly enlarged, lightly sharpened copy once per cover (not per frame).
    if (url) crisp(url).then((c) => { if (c && this.coverSrc === url) el.style.backgroundImage = `url("${c}")`; });
  }

  async syncTint(url) {
    if (!this.active) return;
    if (url === this.tintSrc) return;
    this.tintSrc = url;
    const p = url ? await paletteOf(url) : null;
    if (this.tintSrc !== url) return;
    if (p && p[0]) this.host.style.setProperty('--vtint', `rgb(${p[0].map(Math.round).join(',')})`); else this.host.style.removeProperty('--vtint');
  }

  /** Places disc, arm and the text panel for the current frame size: wide = disc on the left, narrow = disc on top. */
  layout() {
    if (!this.active) return;
    const W = this.frame.clientWidth, H = this.frame.clientHeight;
    if (!W || !H) return;
    const set = (k, v) => this.host.style.setProperty(k, typeof v === 'number' ? `${v.toFixed(1)}px` : v);
    const scale = (this.look() || {}).disc_size || 1;
    const wide = W / H >= 1.15;
    let D, cx, cy;
    if (wide) { D = Math.min(1.18 * H, 0.78 * W) * scale; cx = 0.12 * D; cy = H / 2; }
    else { D = Math.min(0.9 * W, 0.55 * H) * scale; cx = W / 2; cy = 0.04 * H + D / 2; if (cy + D / 2 > H * 0.62) { cy = Math.max(D / 2, H * 0.62 - D / 2); } }
    const R = D / 2, px = cx + R, py = cy - 0.62 * R, L = R;
    const phi = Math.atan2(cy - py, cx - px);
    // Of the two ways the arm can reach the record, use the one whose needle lies lower on the disc.
    Object.assign(this.g, { R, d: Math.hypot(cx - px, cy - py), phi, sign: Math.sin(phi + 0.5) > Math.sin(phi - 0.5) ? 1 : -1, ready: true });
    set('--D', D); set('--R', R); set('--cx', cx); set('--cy', cy); set('--px', px); set('--py', py); set('--L', L);
    if (wide) {
      const left = Math.max(cx + R, px + 0.2 * R) + 0.04 * W;
      set('--vpl', left); set('--vpt', '0px'); set('--vpr', `${Math.round(0.05 * W)}px`); set('--vpb', '0px');
    } else {
      set('--vpl', `${Math.round(0.07 * W)}px`); set('--vpt', cy + R + 0.025 * H); set('--vpr', `${Math.round(0.07 * W)}px`); set('--vpb', `${Math.round(0.03 * H)}px`);
    }
    set('--vz', String(Math.min(2.2, Math.max(1, Math.min(W, H * 1.3) / 640))));
    this.lastArm = NaN;
    this.paint();
  }

  /** Arm angle (deg) for a needle radius given as a fraction of the disc radius (law of cosines in pivot–centre–needle). */
  angle(rn) {
    const d = this.g.d / this.g.R;
    const c = Math.min(1, Math.max(-1, (1 + d * d - rn * rn) / (2 * d)));
    return ((this.g.phi + this.g.sign * Math.acos(c)) * 180) / Math.PI;
  }

  /** Cheap: toggles the spin, and moves the arm only when its angle changed. */
  paint() {
    if (!this.g.ready || !this.active) return;
    const c = this.clock;
    this.q('.v-disc').classList.toggle('playing', !!c.playing);
    const onRecord = c.loaded && c.duration > 0;
    const p = onRecord ? Math.min(1, Math.max(0, c.now() / c.duration)) : 0;
    const ang = this.angle(onRecord ? this.rOut - p * (this.rOut - this.rIn) : this.rRest);
    if (Math.abs(ang - this.lastArm) < 0.03) return;
    const glide = !(Math.abs(ang - this.lastArm) < 4); // lifting onto the record, a seek or the first paint
    this.lastArm = ang;
    const arm = this.q('.v-arm');
    arm.classList.toggle('moving', glide);
    arm.style.setProperty('--ang', `${ang.toFixed(2)}deg`);
  }
}
