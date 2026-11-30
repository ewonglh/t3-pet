// How often the pet's loop wakes (#154). The loop used to run on requestAnimationFrame whenever the
// pet moved, so its rate was the display's refresh rate: 241 loops a second on a 240 Hz screen, for a
// float that is a 3.2 s bob. These helpers choose the rate from what the pet is doing. They are pure,
// so they run in the tests without Electron. Only how often the loop wakes changes here: the sprite
// row's own fps (sheet-timing.js) and the animation pause are decided elsewhere and are not touched.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3LoopRate = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const FLOAT_FPS = 30; // floating: a slow bob and drift, no step is bigger than a fraction of a pixel
  const ACTIVE_FPS = 60; // dragged, falling, chasing, walking, or a smooth animation (hop, squash)

  // Loops a second the pet needs right now, or 0 when it can rest on the slow timer (the sprite's
  // own frame rate). s: { mode, chasing, vx, smooth } where smooth is the current animation's flag.
  function loopFps(s) {
    if (s.mode !== 'ground' && s.mode !== 'float') return ACTIVE_FPS; // drag, fall
    if (s.chasing || Math.abs(s.vx || 0) > 0.5) return ACTIVE_FPS;
    if (s.smooth) return ACTIVE_FPS;
    return s.mode === 'float' ? FLOAT_FPS : 0;
  }

  // Milliseconds to wait before the next loop so loops start `1000 / fps` apart, counting the time
  // the last one took. `sinceLast` is the time since the last loop started. Never negative.
  function frameDelay(fps, sinceLast) {
    return Math.max(0, 1000 / fps - Math.max(0, sinceLast));
  }

  return { FLOAT_FPS, ACTIVE_FPS, loopFps, frameDelay };
});
