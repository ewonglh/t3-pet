// A thumbnail queue for the Browse grid (#177). The grid is virtualised, so a fast scroll past
// hundreds of pets asks for every tile it passes. This starts at most `limit` requests at once, and
// only for slugs the grid currently shows: a queued slug whose tile has left the screen is dropped
// when its turn comes — and let go from `pending`, so scrolling back queues it afresh.
//
// It runs without Electron or a DOM (src/settings/browse.js gives it run, visible and canRun), so
// node:test covers the order and the skipping.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3ThumbQueue = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // opts: { limit, run(slug) -> Promise, have?(slug) (already have it), canRun?() -> bool,
  //         visible?() -> Set|null (slugs on screen; null means any) }
  function create(opts) {
    const limit = Math.max(1, opts.limit || 4);
    const run = opts.run;
    const have = opts.have || (() => false);
    const canRun = opts.canRun || (() => true);
    const visible = opts.visible || (() => null);
    const queue = [];           // waiting slugs, oldest first; started newest first (LIFO)
    const pending = new Set();  // queued or running: a slug is never taken on twice
    let running = 0;

    // The next slug to start, or null when none is left. A slug no longer on screen is skipped
    // here, and released from `pending` so its tile can queue it again when it scrolls back.
    function take(onScreen) {
      while (queue.length) {
        const slug = queue.pop();
        if (onScreen === null || onScreen.has(slug)) return slug;
        pending.delete(slug);
      }
      return null;
    }

    function pump() {
      if (!queue.length || !canRun()) return;
      const onScreen = visible();
      while (running < limit && queue.length) {
        const slug = take(onScreen);
        if (slug === null) break;
        running += 1;
        Promise.resolve().then(() => run(slug)).catch(() => {}).then(() => {
          running -= 1;
          pending.delete(slug);
          pump();
        });
      }
    }

    return {
      add(slug) {
        if (!slug || pending.has(slug) || have(slug)) return;
        pending.add(slug);
        queue.push(slug);
        pump();
      },
      pump,
      // Nothing on screen needs a thumbnail any more (Browse closed, or the list view shown).
      // Requests already running finish and paint; the rest are dropped.
      drop() {
        for (const slug of queue) pending.delete(slug);
        queue.length = 0;
      },
      queued: () => queue.length,
      has: (slug) => pending.has(slug),
    };
  }

  return { create };
});
