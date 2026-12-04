// Whether the overlay window takes clicks (#196), as plain state, so the rule can be tested without
// Electron. The window is click-through (`setIgnoreMouseEvents(true)`) unless what is under the
// pointer is ours: the pet, or the shell while its current phase takes the pointer (a shell that is
// fading out takes none, #150).
//
// The main process also puts the window back to click-through on its own, when the right-click menu
// closes and when the follow-up bar goes (#137). Nothing in the renderer changes at that moment, so
// a pointer resting on a pill button used to leave the window click-through until it moved: the
// hover and the tooltips worked, but the click fell through to whatever was behind (#196).
// `tracker().reset()` marks the value main holds as unknown, so the next answer is sent even when
// it is the same as the one before.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3ClickState = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // The value the main process should hold: the pet is under the pointer, or the shell is and it
  // takes the pointer right now.
  function wanted({ overPet = false, overShell = false, takesPointer = false } = {}) {
    return !!overPet || (!!takesPointer && !!overShell);
  }

  // What the main process was last told, so a value that has not changed is not sent again. `known`
  // is null until something is sent; reset() makes it null again after main has reset the window on
  // its own, so the next call must reach it whatever it says.
  function tracker() {
    let known = null;
    return {
      reset() { known = null; },
      // The value to send, or undefined when there is nothing to send.
      next(want) {
        want = !!want;
        if (known === want) return undefined;
        known = want;
        return want;
      },
      get known() { return known; },
    };
  }

  // Where the shell was last placed, and whether it has moved since. `place()` runs every frame it
  // is painted and must stay cheap, so the shell only asks again (recheck - a full hit test with a
  // layout read) when this says the rectangle moved under a pointer that stands still (#196).
  function placement() {
    let last = null;
    return {
      // The placed box in work-area coordinates; true when it differs from the one before.
      moved(at) {
        const was = last;
        last = at ? { left: at.left, top: at.top, width: at.width, height: at.height } : null;
        if (!at) return false;
        if (!was) return true; // the first placement after none: the pointer has never been tested here
        return at.left !== was.left || at.top !== was.top || at.width !== was.width || at.height !== was.height;
      },
      get last() { return last; },
    };
  }

  return { wanted, tracker, placement };
});
