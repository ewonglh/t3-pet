// How a press on the pet is read (#106): a tap, a hold, or a drag. The overlay feeds it the
// pointer's travel since the press and the time since the press; the pet decides from the result
// which animation to play. A tap is a click and release: short, and the pointer has not moved
// further than the drag threshold in either axis. A drag has passed that threshold. A hold has
// stayed down long enough to count as picking the pet up, even without moving. The thresholds live
// here, in one place, so pet.js and the tests agree.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Press = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const TAP_MS = 500; // a press released sooner than this, without a drag, is a tap
  const DRAG_PX = 5; // travel in either axis beyond this is a drag (the threshold pet.js used before)

  // Which reads the press as a drag: true once either axis has moved further than DRAG_PX.
  function isDrag(dx, dy) {
    return Math.abs(dx) > DRAG_PX || Math.abs(dy) > DRAG_PX;
  }

  // kind: 'tap' | 'hold' | 'drag'. A drag wins over a hold (moving the pet is the stronger signal);
  // otherwise the press is a tap while it is short, and a hold from TAP_MS on.
  function classify({ ms = 0, dx = 0, dy = 0 } = {}) {
    if (isDrag(dx, dy)) return 'drag';
    return ms < TAP_MS ? 'tap' : 'hold';
  }

  return { TAP_MS, DRAG_PX, isDrag, classify };
});
