import { el, LyricSync } from './common.js';

const CJK = /[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]/;
const currentStyle = () => document.documentElement.dataset.lstyle || 'rise_glow';

/** Split a line into estimated word timings (used by "Word lift" when a song only has line timing). */
function synthWords(line) {
  const text = line.text || '';
  let tokens = text.match(/\S+\s*/g) || [];
  if (tokens.length === 1 && CJK.test(text) && text.length > 1) tokens = [...text];
  if (!tokens.length || line.start_ms == null || line.end_ms == null) return [];
  const total = tokens.reduce((n, t) => n + t.trim().length || 1, 0);
  // Leave a short tail so the last word finishes just before the next line starts.
  const span = Math.max(200, (line.end_ms - line.start_ms) * 0.92);
  let t = line.start_ms;
  return tokens.map((tok) => {
    const d = (span * (tok.trim().length || 1)) / total;
    const w = { start_ms: Math.round(t), end_ms: Math.round(t + d), text: tok };
    t += d;
    return w;
  });
}

/** Add estimated word timings to lines that lack them (only for the Word lift style). */
function withEstimatedWords(lyrics) {
  if (!lyrics || !(lyrics.sync === 'line' || lyrics.sync === 'word')) return lyrics;
  return { ...lyrics, lines: lyrics.lines.map((l) => (l.words && l.words.length) || l.start_ms == null ? l : { ...l, words: synthWords(l) }) };
}

/**
 * Renders lyrics into a container. DOM is rebuilt only when the lyrics or style change; afterwards only the
 * active line/word classes change, and only when the active index changes.
 * layout: 'single' (one current line) or 'list' (scrolling list with active line centred).
 */
export class LyricsView {
  constructor(root, layout = 'list') {
    this.root = root;
    this.layout = layout;
    this.sync = new LyricSync(null);
    this.active = -2;
    this.rows = [];
    this.inner = el('div', { class: 'lv-inner' });
    this.root.replaceChildren(this.inner);
    this.update = null;
    this.style = currentStyle();
  }

  setLayout(layout) { this.layout = layout; this.active = -2; this.render(); }

  /** Rebuild for the current lyric style (call when the style setting changes). */
  restyle() { this.setUpdate(this.update); }

  /** `update` is a lyrics-update payload from the backend. */
  setUpdate(update) {
    this.update = update;
    this.style = currentStyle();
    let lyrics = update && update.status === 'found' ? update.lyrics : null;
    if (this.style === 'word_lift') lyrics = withEstimatedWords(lyrics);
    this.sync = new LyricSync(lyrics);
    this.shown = lyrics;
    this.active = -2;
    this.render();
  }

  message(text) { this.inner.replaceChildren(el('div', { class: 'lv-msg', text })); this.rows = []; }

  render() {
    const u = this.update;
    if (!u || u.status === 'idle') return this.message('Open a track to see lyrics.');
    if (u.status === 'searching') return this.message('Searching for lyrics…');
    if (u.status === 'choose') return this.message(u.message || 'Choose the correct version in the main window.');
    if (u.status === 'none' || u.status === 'error') return this.message(u.message || 'No lyrics found.');
    const l = this.shown;
    if (!l || l.instrumental) return this.message('Instrumental');
    if (!l.lines.length) return this.message('No lyrics found.');

    // Word spans are only needed by the two word-aware styles (and only for lines that have word timing).
    const wantWords = this.style === 'word_lift' || this.style === 'plain_sweep';
    this.rows = l.lines.filter((ln) => this.sync.synced ? ln.start_ms != null : true).map((ln) => {
      const row = el('div', { class: 'lv-line' });
      if (wantWords && ln.words && ln.words.length) {
        row.classList.add('has-words');
        ln.words.forEach((w, i) => row.append(el('span', { class: 'lv-word', text: w.text + (i < ln.words.length - 1 && !/\s$/.test(w.text) ? ' ' : '') })));
      } else {
        row.textContent = ln.text || '♪';
      }
      return row;
    });
    this.inner.classList.toggle('plain', !this.sync.synced);
    this.inner.replaceChildren(...this.rows);
    this.root.classList.toggle('scrollable', !this.sync.synced);
    this.tick(0, true);
  }

  /** Call from an animation frame or on state change. Cheap when nothing changed. */
  tick(posMs, force = false) {
    if (!this.sync.synced) return;
    const st = this.sync.stateAt(posMs);
    if (st.line !== this.active || force) {
      this.rows.forEach((r, i) => {
        r.classList.toggle('active', i === st.line);
        r.classList.toggle('near', Math.abs(i - st.line) === 1);
        r.classList.toggle('past', i < st.line);
        r.style.setProperty('--lp', '0');
        if (r.classList.contains('has-words')) r.querySelectorAll('.lv-word').forEach((w) => { w.style.setProperty('--p', '0'); w.classList.remove('sung', 'cur'); });
      });
      this.active = st.line;
      this.activeWord = -2;
      this.scrollToActive();
    }
    const row = st.line >= 0 ? this.rows[st.line] : null;
    if (!row) return;
    // Line-level progress drives Shimmer sweep and the Plain sweep fallback.
    if (this.style === 'shimmer' || this.style === 'plain_sweep') row.style.setProperty('--lp', st.lineProgress.toFixed(3));
    if (row.classList.contains('has-words')) {
      const words = row.querySelectorAll('.lv-word');
      if (this.style === 'word_lift') {
        if (st.word !== this.activeWord || force) {
          words.forEach((w, i) => { w.classList.toggle('sung', i <= st.word); w.classList.toggle('cur', i === st.word); });
          this.activeWord = st.word;
        }
      } else {
        words.forEach((w, i) => { if (i < st.word) w.style.setProperty('--p', '1'); else if (i > st.word) w.style.setProperty('--p', '0'); });
        if (st.word >= 0 && words[st.word]) words[st.word].style.setProperty('--p', st.progress.toFixed(3));
      }
    }
  }

  scrollToActive() {
    const row = this.rows[this.active];
    if (this.layout === 'single') {
      this.inner.style.transform = 'none';
      this.rows.forEach((r, i) => { r.style.display = i === this.active ? '' : 'none'; });
      if (this.active < 0 && this.rows[0]) this.rows[0].style.display = 'none';
      return;
    }
    this.rows.forEach((r) => { r.style.display = ''; });
    if (!row) { this.inner.style.transform = 'translateY(0)'; return; }
    const target = this.root.clientHeight / 2 - (row.offsetTop + row.offsetHeight / 2);
    this.inner.style.transform = `translateY(${Math.min(0, target)}px)`;
  }
}
