import { el, LyricSync } from './common.js';

/**
 * Renders lyrics into a container. DOM is rebuilt only when the lyrics change; afterwards only the
 * active line/word classes change, and only when the active index changes.
 * layout: 'single' (one current line) or 'list' (scrolling list with active line centred).
 */
export class LyricsView {
  constructor(root, layout = 'list') {
    this.root = root;
    this.layout = layout;
    this.sync = new LyricSync(null);
    this.active = -2;
    this.activeWord = -2;
    this.rows = [];
    this.inner = el('div', { class: 'lv-inner' });
    this.root.replaceChildren(this.inner);
    this.update = null;
  }

  setLayout(layout) { this.layout = layout; this.active = -2; this.render(); }

  /** `update` is a lyrics-update payload from the backend. */
  setUpdate(update) {
    this.update = update;
    this.sync = new LyricSync(update && update.status === 'found' ? update.lyrics : null);
    this.active = -2;
    this.activeWord = -2;
    this.render();
  }

  message(text) { this.inner.replaceChildren(el('div', { class: 'lv-msg', text })); this.rows = []; }

  render() {
    const u = this.update;
    if (!u || u.status === 'idle') return this.message('Open a track to see lyrics.');
    if (u.status === 'searching') return this.message('Searching for lyrics…');
    if (u.status === 'choose') return this.message(u.message || 'Choose the correct version in the main window.');
    if (u.status === 'none' || u.status === 'error') return this.message(u.message || 'No lyrics found.');
    const l = u.lyrics;
    if (!l || l.instrumental) return this.message('Instrumental');
    if (!l.lines.length) return this.message('No lyrics found.');

    this.rows = l.lines.filter((ln) => this.sync.synced ? ln.start_ms != null : true).map((ln) => {
      const row = el('div', { class: 'lv-line' });
      if (ln.words && ln.words.length) {
        row.classList.add('has-words');
        ln.words.forEach((w, i) => row.append(el('span', { class: 'lv-word', text: w.text + (i < ln.words.length - 1 && !w.text.endsWith(' ') ? ' ' : '') })));
      } else {
        row.textContent = ln.text || '♪';
      }
      return row;
    });
    this.inner.classList.toggle('plain', !this.sync.synced);
    this.inner.replaceChildren(...this.rows);
    if (!this.sync.synced) this.root.classList.add('scrollable'); else this.root.classList.remove('scrollable');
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
        if (r.classList.contains('has-words') && i !== st.line) r.querySelectorAll('.lv-word').forEach((w) => w.style.setProperty('--p', i < st.line ? '1' : '0'));
      });
      this.active = st.line;
      this.activeWord = -2;
      this.scrollToActive();
    }
    if (st.line >= 0) {
      const row = this.rows[st.line];
      if (row && row.classList.contains('has-words')) {
        const words = row.querySelectorAll('.lv-word');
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
