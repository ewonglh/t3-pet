// A virtualised list (#163, Browse in Settings). It keeps only the rows that are on screen, plus a
// small overscan, in a pool of reused elements, so a 5,400-pet catalogue costs the same as twenty
// rows. The parent gives it a scroll element, a row height and a way to fill one row; it never sees
// the whole list. No timers: it does nothing until the scroll position or the data changes.
//
// It runs without Electron and is used by src/settings/settings.js.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3VList = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // opts: { viewport, height (px per row), overscan, count(), create(), update(el, index),
  //         onIndex(index) }
  function create(opts) {
    const viewport = opts.viewport;
    const height = Math.max(8, opts.height || 32);
    const overscan = opts.overscan == null ? 4 : opts.overscan;
    const pool = [];               // row elements, all in `sizer`
    let sizer = null;
    let start = -1, end = -1;      // indexes the pool currently shows
    let renderAll = false;         // true for a short list: build every row, no scrolling maths

    function ensure() {
      if (sizer) return;
      sizer = document.createElement('div');
      sizer.className = 'vlist';
      // The sizer is only a height spacer; the rows inside carry the listbox's options.
      sizer.setAttribute('role', 'presentation');
      viewport.appendChild(sizer);
    }

    function paint(force) {
      ensure();
      const n = opts.count();
      // The sizer gets its height first: a viewport sized by max-height is only as tall as its rows,
      // so its height is known only once the rows' total is.
      sizer.style.height = (n * height) + 'px';
      const viewH = viewport.clientHeight || 0;
      // A short list (or no scrollbar at all) is simpler and cheaper to build whole.
      renderAll = n * height <= viewH && viewH > 0;
      const top = renderAll ? 0 : viewport.scrollTop;
      let s = renderAll ? 0 : Math.max(0, Math.floor(top / height) - overscan);
      let e = renderAll ? n : Math.min(n, Math.ceil((top + viewH) / height) + overscan);
      if (e < s) e = s;
      if (!force && s === start && e === end) return;
      start = s; end = e;
      const want = e - s;
      while (pool.length < want) {
        const el = opts.create();
        el.style.position = 'absolute';
        el.style.left = '0'; el.style.right = '0';
        el.style.height = height + 'px';
        sizer.appendChild(el);
        pool.push(el);
      }
      for (let i = 0; i < pool.length; i++) {
        const el = pool[i];
        // A spare row is hidden twice over: `hidden` for assistive tech, and an inline display:none,
        // because a row class with its own `display` (.brow, .btiles) beats the [hidden] rule and
        // left stale rows on screen under a shorter result list (#163).
        if (i >= want) { el.hidden = true; el.style.display = 'none'; continue; }
        const index = s + i;
        el.hidden = false;
        el.style.display = '';
        el.style.transform = 'translateY(' + (index * height) + 'px)';
        el.dataset.index = String(index);
        opts.update(el, index);
      }
    }

    let raf = 0;
    function onScroll() {
      if (raf) return; // one pass per frame at most; a flick costs one layout, not fifty
      raf = requestAnimationFrame(() => { raf = 0; paint(false); });
    }
    viewport.addEventListener('scroll', onScroll, { passive: true });

    return {
      refresh(force) { if (raf) { cancelAnimationFrame(raf); raf = 0; } paint(force); },
      // Which row is nearest the top of the viewport — for keyboard and for focus.
      indexAt(y) { return Math.max(0, Math.min(Math.max(0, opts.count() - 1), Math.floor(y / height))); },
      rowFor(index) { return pool.find((el) => !el.hidden && el.dataset.index === String(index)) || null; },
      scrollTo(index) {
        const n = opts.count();
        if (!n) return;
        const i = Math.max(0, Math.min(n - 1, index));
        viewport.scrollTop = Math.max(0, i * height - (viewport.clientHeight - height) / 2);
        paint(false);
      },
      // Stop listening; the renderer calls this when Browse is closed or hidden, so no work is left.
      destroy() {
        if (raf) cancelAnimationFrame(raf);
        raf = 0;
        viewport.removeEventListener('scroll', onScroll);
        if (sizer && sizer.parentNode) sizer.parentNode.removeChild(sizer);
        sizer = null; pool.length = 0; start = end = -1;
      },
      // The rows on screen plus the overscan, as [start, end) — what a caller should treat as
      // "visible" when it prunes work for off-screen rows (#177). Empty until the first paint.
      range() { return { start: Math.max(0, start), end: Math.max(0, end) }; },
      _range: () => ({ start, end, pool: pool.length }),
    };
  }

  return { create };
});
