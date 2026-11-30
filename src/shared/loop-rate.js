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

  // A floating pet rests (#155) when it is asleep, held (the pill or cards are open) or hovered: it
  // goes on the slow timer and its bob freezes, as a gravity-on pet standing still does. A press on
  // it does not rest: a hold turns into a pick-up on the loop's clock (see press.js).
  // s: { asleep, hold, hover, press }.
  function floatRests(s) {
    return !!(s.asleep || s.hold || s.hover) && !s.press;
  }

  // Whether the pet is moving, so the loop has to keep a steady rate. s: { mode, chasing, vx } plus
  // the fields floatRests reads.
  function isMoving(s) {
    if (s.mode === 'float') return !floatRests(s);
    return s.mode !== 'ground' || !!s.chasing || Math.abs(s.vx || 0) > 0.5;
  }

  // Loops a second the pet needs right now, or 0 when it can rest on the slow timer (the sprite's
  // own frame rate). s: { mode, chasing, vx, smooth } plus the fields floatRests reads; smooth is
  // the current animation's flag (a hop or squash is drawn at 60 even when the pet is at rest).
  function loopFps(s) {
    if (s.mode !== 'ground' && s.mode !== 'float') return ACTIVE_FPS; // drag, fall
    if (s.chasing || Math.abs(s.vx || 0) > 0.5) return ACTIVE_FPS;
    if (s.smooth) return ACTIVE_FPS;
    return s.mode === 'float' && !floatRests(s) ? FLOAT_FPS : 0;
  }

  // The clock the bob reads. It runs with real time while the pet is awake and floating and stands
  // still while it rests, so the bob freezes where it was and, on waking, carries on from there
  // instead of jumping to wherever real time has got to. at(now, resting) returns the time to give to
  // float.js's bob().
  function bobClock() {
    let shift = 0; // total time spent resting
    let since = null; // when the current rest began
    return {
      at(now, resting) {
        if (resting) { if (since === null) since = now; return since - shift; }
        if (since !== null) { shift += now - since; since = null; }
        return now - shift;
      },
    };
  }

  // Milliseconds to wait before the next loop so loops start `1000 / fps` apart, counting the time
  // the last one took. `sinceLast` is the time since the last loop started. Never negative.
  function frameDelay(fps, sinceLast) {
    return Math.max(0, 1000 / fps - Math.max(0, sinceLast));
  }

  return { FLOAT_FPS, ACTIVE_FPS, floatRests, isMoving, loopFps, frameDelay, bobClock };
});
