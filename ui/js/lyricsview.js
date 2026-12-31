import { el, LyricSync, invoke, lyricsCfg } from './common.js';

const CJK = /[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]/;
/** Blur steps per distance (in units of the falloff-blur setting), as in Brio: 0, 1, 1, 1.7, 2.4. */
const FALL = [0, 1, 1, 1.7, 2.4];
/** Styles that animate word by word. */
/** Words become spans; the space after a word is a plain text node beside it, so long lines can wrap between words. */
function appendWords(parent, words, cls, exact) {
  words.forEach((w, i) => {
    const m = /^(.*?)(\s*)$/s.exec(w.text);
    parent.append(el('span', { class: cls, text: m[1] }));
    if (m[2]) parent.append(document.createTextNode(' '));
    else if (!exact && i < words.length - 1) parent.append(document.createTextNode(' '));
  });
}
const WORDY = new Set(['word_lift', 'plain_sweep', 'rise_word', 'bubbly']);
const currentStyle = () => document.documentElement.dataset.lstyle || 'rise_glow';

/** Spread words over a time span in proportion to their length (ESTIMATED timing; real word timing is used when a source has it). */
function spread(text, start, end) {
  let tokens = (text || '').match(/\S+\s*/g) || [];
  if (tokens.length === 1 && CJK.test(text) && text.length > 1) tokens = [...text];
  if (!tokens.length || start == null || end == null) return [];
  const total = tokens.reduce((n, t) => n + (t.trim().length || 1), 0);
  // Leave a short tail so the last word ends just before the next line, and do not stretch a line over a long instrumental
  // break (singing is rarely slower than about 170 ms per character).
  const span = Math.max(200, Math.min((end - start) * 0.92, total * 170 + 400));
  let t = start;
  return tokens.map((tok) => {
    const d = (span * (tok.trim().length || 1)) / total;
    const w = { start_ms: Math.round(t), end_ms: Math.round(t + d), text: tok };
    t += d;
    return w;
  });
}

/** Add ESTIMATED word timings to synced lines that lack them, and to backing vocals without timing. */
function withEstimatedWords(lyrics) {
  if (!lyrics || !(lyrics.sync === 'line' || lyrics.sync === 'word')) return lyrics;
  return {
    ...lyrics,
    lines: lyrics.lines.map((l) => {
      if (l.start_ms == null) return l;
      const o = { ...l };
      if (!(l.words && l.words.length)) o.words = spread(l.text, l.start_ms, l.end_ms);
      if (l.background && !(l.background_words && l.background_words.length)) {
        const ws = o.words.length ? o.words : [];
        // Backing vocals are usually sung over the second half of the line.
        const from = ws.length ? ws[Math.floor(ws.length / 2)].start_ms : l.start_ms;
        o.background_words = spread(l.background, from, ws.length ? ws[ws.length - 1].end_ms + 400 : l.end_ms);
      }
      return o;
    }),
  };
}

/** Attribution shown with lyrics whose provider requires it ("Lyrics: Spicy Lyrics · Uploaded by …"). Built with
 *  textContent only; links open in the default browser through the backend (https only). */
export function creditNode(credit, cls = 'lv-credit') {
  const root = el('div', { class: cls });
  root.append(`Lyrics: ${credit.provider}`);
  for (const p of credit.parts || []) {
    root.append(' · ', `${p.label} `);
    if (p.url) root.append(el('a', { class: 'lv-link', href: '#', title: p.url, onclick: (e) => { e.preventDefault(); invoke('open_external', { url: p.url }).catch(() => {}); } }, p.name));
    else root.append(p.name);
  }
  return root;
}

/**
 * Renders lyrics into a container. DOM is rebuilt only when the lyrics or style change; afterwards only the
 * active line/word classes change, and only when the active index changes.
 * layout: 'single' (one current line) or 'list' (scrolling list with active line centred).
 */
export class LyricsView {
  /** opts.scrollable: let the user scroll with the mouse wheel / touchpad (auto-follow pauses until `resume()`).
   *  opts.onManual(bool): called when manual scrolling starts or ends (to show/hide a "back to live" button). */
  constructor(root, layout = 'list', opts = {}) {
    this.root = root;
    this.layout = layout;
    this.opts = opts;
    this.manual = false;
    this.curY = 0;
    this.sync = new LyricSync(null);
    this.active = -2;
    this.rows = [];
    this.inner = el('div', { class: 'lv-inner' });
    this.root.replaceChildren(this.inner);
    this.update = null;
    this.style = currentStyle();
    this.cfgKey = lyricsCfg.domKey;
    if (opts.scrollable) root.addEventListener('wheel', (e) => this.onWheel(e), { passive: false });
  }

  setManual(v) {
    if (this.manual === v) return;
    this.manual = v;
    this.inner.classList.toggle('manual', v); // no easing while the user is scrolling
    if (this.opts.onManual) this.opts.onManual(v);
  }

  /** Jump back to the line that is playing now and resume auto-follow. */
  resume() { this.setManual(false); this.scrollToActive(); }

  onWheel(e) {
    if (this.layout !== 'list' || !this.sync.synced || !this.rows.length) return; // plain lyrics scroll natively
    e.preventDefault();
    const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    this.setManual(true);
    // Scrolling stops with the first line, or the last line, centred (same limits the auto-follow uses).
    const minY = this.centerY(this.rows[this.rows.length - 1]);
    const maxY = this.centerY(this.rows[0]);
    this.curY = Math.max(Math.min(minY, maxY), Math.min(maxY, this.curY - dy));
    this.inner.style.transform = `translateY(${this.curY}px)`;
  }

  setLayout(layout) { this.layout = layout; this.active = -2; this.setManual(false); this.render(); }

  /** Rebuild for the current lyric style (call when the style setting changes). */
  restyle() { this.setUpdate(this.update); }

  /** `update` is a lyrics-update payload from the backend. */
  setUpdate(update) {
    this.update = update;
    this.style = currentStyle();
    let lyrics = update && update.status === 'found' ? update.lyrics : null;
    this.cfgKey = lyricsCfg.domKey;
    if (lyricsCfg.word_by_word && lyricsCfg.estimate_words && WORDY.has(this.style)) lyrics = withEstimatedWords(lyrics);
    this.sync = new LyricSync(lyrics);
    this.shown = lyrics;
    this.active = -2;
    this.setManual(false);
    this.render();
  }

  message(text) { this.inner.replaceChildren(el('div', { class: 'lv-msg', text })); this.rows = []; this.credit = null; }

  render() {
    const u = this.update;
    if (!u || u.status === 'idle') return this.message('Open a track to see lyrics.');
    if (u.status === 'searching') return this.message('Searching for lyrics…');
    if (u.status === 'choose') {
      // Not sure which recording this is, so nothing is shown until you pick (a wrong song's lyrics would be worse).
      this.message(u.message || 'Choose the correct version.');
      this.inner.append(el('button', { class: 'btn lv-pick', text: 'Pick the version…', onclick: () => invoke('window_action', { action: 'show-main' }).catch(() => {}) }));
      return;
    }
    if (u.status === 'none' || u.status === 'error') return this.message(u.message || 'No lyrics found.');
    const l = this.shown;
    if (!l || l.instrumental) return this.message('Instrumental');
    if (!l.lines.length) return this.message('No lyrics found.');

    // Word spans are only needed by the two word-aware styles (and only for lines that have word timing).
    const wantWords = lyricsCfg.word_by_word && WORDY.has(this.style);
    this.rows = l.lines.filter((ln) => this.sync.synced ? ln.start_ms != null : true).map((ln) => {
      const row = el('div', { class: 'lv-line' });
      const blank = !(ln.text || '').trim() && !(ln.words && ln.words.length);
      if (blank && this.sync.synced && lyricsCfg.instrumental_dots && (ln.end_ms == null || ln.end_ms - ln.start_ms >= 4000)) {
        // Long instrumental gap: three dots instead of a lone note.
        row.classList.add('lv-gap');
        row.append(el('i'), el('i'), el('i'));
      } else if (wantWords && ln.words && ln.words.length) {
        row.classList.add('has-words');
        // TTML carries its own spaces (syllables of one word must stay glued); other sources get a space between words.
        const exact = l.provider === 'local-ttml';
        appendWords(row, ln.words, 'lv-word', exact);
      } else {
        row.append(ln.text || '♪');
      }
      if (lyricsCfg.background_vocals && ln.background) {
        const bg = el('span', { class: 'lv-bg' });
        if (wantWords && ln.background_words && ln.background_words.length) {
          bg.classList.add('has-words');
          const exact = l.provider === 'local-ttml';
          appendWords(bg, ln.background_words, 'lv-bgw', exact);
        } else bg.textContent = ln.background;
        row.append(bg);
      }
      if (lyricsCfg.duet_alignment && ln.align === 'end') row.classList.add('end');
      if (this.sync.synced && !this.opts.preview) row.addEventListener('click', () => this.seekTo(ln));
      return row;
    });
    this.inner.classList.toggle('plain', !this.sync.synced);
    this.credit = l.credit ? creditNode(l.credit) : null;
    this.inner.replaceChildren(...this.rows, ...(this.credit ? [this.credit] : []));
    this.root.classList.toggle('scrollable', !this.sync.synced);
    this.tick(0, true);
  }

  /** Click on a line: jump there (the other app decides whether it honours it when following another app). */
  seekTo(ln) {
    if (!lyricsCfg.click_to_seek || this.layout === 'single' || ln.start_ms == null) return;
    this.setManual(false);
    const ms = Math.max(0, Math.round(ln.start_ms + lyricsCfg.offsetMs));
    window.dispatchEvent(new CustomEvent('lyrics-seek', { detail: ms })); // move the clock now; do not wait for the player
    invoke('player_seek', { ms }).catch(() => {});
  }

  /** Call from an animation frame or on state change. Cheap when nothing changed. */
  tick(posMs, force = false) {
    if (this.cfgKey !== lyricsCfg.domKey && this.update) { this.setUpdate(this.update); force = true; }
    if (!this.sync.synced) return;
    const st = this.sync.stateAt(posMs);
    if (st.line !== this.active || force) {
      const prevRow = this.rows[this.active];
      if (prevRow) { prevRow.style.animation = ''; prevRow.querySelectorAll('.lv-word').forEach((w) => { w.style.animation = ''; }); }
      this.armed = null;
      this.rows.forEach((r, i) => {
        r.classList.toggle('active', i === st.line);
        r.classList.toggle('near', Math.abs(i - st.line) === 1);
        r.classList.toggle('past', i < st.line);
        // Distance falloff: lines further from the current one get blurrier and fainter (--d = steps away, capped).
        const d = st.line < 0 ? 0 : Math.min(4, Math.abs(i - st.line));
        r.style.setProperty('--d', FALL[d]);
        if (this.style === 'shimmer') r.style.setProperty('--lp', '0');
        if (r.classList.contains('has-words')) r.querySelectorAll('.lv-word').forEach((w) => { w.style.setProperty('--p', '0'); w.classList.remove('sung', 'cur'); });
      });
      this.active = st.line;
      this.activeWord = -2;
      this.scrollToActive();
      if (this.onLine) this.onLine();
    }
    const row = st.line >= 0 ? this.rows[st.line] : null;
    if (!row) return;
    // Line-level progress drives Shimmer sweep and the Plain sweep fallback.
    if (this.style === 'shimmer') row.style.setProperty('--lp', st.lineProgress.toFixed(3));
    if (row.classList.contains('lv-gap') || row.querySelector('.lv-bgw') || WORDY.has(this.style)) this.arm(row, st, posMs);
  }

  /** Start (or re-start) the CSS animations of the active line so they match the playback position.
   *  Done once per line, after a seek or a pause/play change; in between the browser animates on its own. */
  arm(row, st, pos) {
    const now = performance.now();
    const playing = this.playing !== false;
    const a = this.armed;
    let need = !a || a.line !== st.line || a.playing !== playing;
    if (!need) need = playing ? Math.abs(pos - (a.pos + now - a.t)) > 220 : Math.abs(pos - a.pos) > 1;
    if (!need) return;
    this.armed = { line: st.line, pos, t: now, playing };
    const state = playing ? 'running' : 'paused';
    const line = this.sync.lines[st.line];
    const words = row.querySelectorAll('.lv-word');
    const bgw = row.querySelectorAll('.lv-bgw');
    if (bgw.length && line && line.background_words) {
      bgw.forEach((w, i) => {
        const t = line.background_words[i];
        if (!t) return;
        w.style.animation = `lv-bgw ${Math.max(220, t.end_ms - t.start_ms)}ms ease-out ${Math.round(t.start_ms - pos)}ms both`;
        w.style.animationPlayState = state;
      });
    }
    if (row.classList.contains('lv-gap') && line && line.end_ms != null) {
      // Instrumental gap: dot k fills during the k-th third of the gap, then the row fades as the next line begins.
      const len = Math.max(900, line.end_ms - line.start_ms), third = len / 3;
      row.querySelectorAll('i').forEach((d, k) => {
        d.style.animation = `lv-dotfill ${Math.round(third)}ms ease-in-out ${Math.round(line.start_ms + k * third - pos)}ms both`;
        d.style.animationPlayState = state;
      });
      row.style.animation = `lv-gapout 450ms ease-in ${Math.round(line.end_ms - 450 - pos)}ms both`;
      row.style.animationPlayState = state;
    } else if (words.length && line && line.words) {
      const rw = this.style === 'rise_word';
      const bub = this.style === 'bubbly';
      const lift = this.style === 'word_lift';
      words.forEach((w, i) => {
        const t = line.words[i];
        if (!t) return;
        if (bub) {
          // Each word pops like a bubble (squash, overshoot, settle) and releases a small bubble that floats up.
          const d = Math.max(620, (t.end_ms - t.start_ms) * 1.2 + 420), at = Math.round(t.start_ms - 90 - pos);
          w.style.animation = `lv-bub ${Math.round(d)}ms linear ${at}ms both`;
          w.style.setProperty('--bdel', `${at + 90}ms`);
          w.style.setProperty('--bdur', `${Math.round(Math.max(900, d * 1.6))}ms`);
          w.style.setProperty('--bps', state);
          w.style.setProperty('--bx', `${(((i * 37) % 7) - 3) * 0.07}em`);
        } else if (rw) {
          // Smooth: each word starts a little early and lasts longer than it is sung, so neighbouring words overlap.
          const d = Math.max(520, (t.end_ms - t.start_ms) * 1.25 + 220);
          w.style.animation = `lv-rw ${Math.round(d)}ms cubic-bezier(.33,0,.2,1) ${Math.round(t.start_ms - 140 - pos)}ms both`;
        } else {
          const d = Math.max(lift ? 320 : 60, t.end_ms - t.start_ms);
          w.style.animation = lift ? `lv-wl ${d}ms cubic-bezier(.22,.8,.3,1) ${Math.round(t.start_ms - pos)}ms both` : `lv-p ${d}ms linear ${Math.round(t.start_ms - pos)}ms both`;
        }
        w.style.animationPlayState = state;
      });
    } else if (this.style === 'plain_sweep' && line && line.end_ms != null) {
      row.style.animation = `lv-lp ${Math.max(60, line.end_ms - line.start_ms)}ms linear ${Math.round(line.start_ms - pos)}ms both`;
      row.style.animationPlayState = state;
    }
  }

  scrollToActive() {
    if (this.manual) return; // the user is looking elsewhere; the active line still highlights
    const row = this.rows[this.active];
    if (this.credit) this.credit.style.display = this.layout === 'single' ? 'none' : '';
    if (this.layout === 'single') {
      this.curY = 0;
      this.inner.style.transform = 'none';
      this.rows.forEach((r, i) => { r.style.display = i === this.active ? '' : 'none'; });
      if (this.active < 0 && this.rows[0]) this.rows[0].style.display = 'none';
      return;
    }
    this.rows.forEach((r) => { r.style.display = ''; });
    // Before the first line (intro / song about to start) rest on the first line, centred, so the list
    // does not sit pinned to the top of the window and then jump when the first line begins.
    const target = row || this.rows[0];
    if (!target) return;
    this.curY = this.centerY(target);
    this.inner.style.transform = `translateY(${this.curY}px)`;
  }

  /** translateY that puts `row` in the vertical middle of the view (may be positive for the first lines). */
  centerY(row) { return this.root.clientHeight / 2 - (row.offsetTop + row.offsetHeight / 2); }

  /** True when the active style animates continuously inside a line (needs ~30 fps), not just at line changes. */
  needsFrames() {
    if (!this.sync.synced) return false;
    if (this.style === 'shimmer') return true;
    return false;
  }

  /** Milliseconds until something visible next changes (next line, or next word for Word lift). Infinity if never. */
  msToNext(pos) {
    if (!this.sync.synced) return Infinity;
    const starts = this.sync.starts;
    const i = LyricSync.upper(starts, pos);
    const next = i < starts.length ? starts[i] : Infinity;
    return next - pos;
  }
}

/** Compact mode shows the current line in a small box. When the line is wider than the box the text shrinks to fit.
 *  If that would make it smaller than 10 px the line is allowed to wrap onto two rows instead (down to 9 px); anything
 *  still longer is cut with an ellipsis. Measured once per line / resize, never per frame. */
export function fitSingleLine(view) {
  const lv = view.root;
  lv.style.removeProperty('--fit');
  lv.classList.remove('two');
  if (view.layout !== 'single') return;
  const row = view.rows && view.rows[view.active];
  if (!row || row.style.display === 'none') return;
  const avail = lv.clientWidth, need = row.scrollWidth;
  if (!(avail > 0) || need <= avail) return;
  const base = parseFloat(getComputedStyle(row).fontSize) || 15;
  const one = (avail / need) * 0.97;
  if (base * one >= 10) { lv.style.setProperty('--fit', one.toFixed(3)); return; }
  lv.classList.add('two');
  const two = Math.min(1, avail / ((need / 2) * 1.15));
  lv.style.setProperty('--fit', Math.max(9 / base, two).toFixed(3));
}
