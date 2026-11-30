// Showing and hiding with a fade (#150), as a plain state machine, so the rule that matters is
// testable without Electron: an element that is hiding takes no pointer from the moment it starts
// to hide, so click-through is never blocked by something that is only fading out.
//
// An element is in one of three phases:
//   'gone'  not rendered (display: none); it takes no layout and no pointer.
//   'in'    wanted: shown, or on its way in. The only phase that takes the pointer.
//   'out'   no longer wanted but still painted while it fades. It takes no pointer, and it is
//           still laid out, so it can fade where it is rather than vanish.
// Showing an element that is mid-fade-out goes straight back to 'in' (nothing resets), and CSS
// transitions retarget from wherever the element is, so reversing never jumps.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Presence = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const PHASES = ['gone', 'out', 'in'];

  // The phase after the element is wanted (`want`) or not. `settled` says the fade has finished
  // (the caller's timer fired); only then does 'out' become 'gone'.
  function next(phase, { want = false, settled = false } = {}) {
    if (want) return 'in';
    if (phase === 'in') return 'out';
    if (phase === 'out') return settled ? 'gone' : 'out';
    return 'gone';
  }

  // Whether the element takes the pointer (clicks, hover, and the window's own click-through).
  function takesPointer(phase) { return phase === 'in'; }

  // Whether the element is painted and laid out (a fading one still is).
  function rendered(phase) { return phase !== 'gone'; }

  // A transition needs a start state to run from, which an element that was `display: none` does
  // not have: the caller draws it once in its 'out' look, flushes, then moves it to 'in'.
  function needsStartFrame(prev, to) { return prev === 'gone' && to === 'in'; }

  // The box that counts as "over the shell" for the window's click-through, in client pixels.
  // `shell` is the shell's box and `rest` the box of what stays once a hiding element is gone
  // (the cards' box). A hiding follow-up bar sits on the shell's outer edge and is still laid out
  // while it fades, so the shell's box is trimmed back to `rest` on that edge, and the strip the
  // bar leaves behind does not take the pointer. `edge` is the side the bar is on: 'below' trims
  // the bottom, 'above' the top. Rects are { left, right, top, bottom }.
  function hitRect({ shell, rest, edge, hiding }) {
    const box = { left: shell.left, right: shell.right, top: shell.top, bottom: shell.bottom };
    if (!hiding || !rest || !(rest.bottom > rest.top)) return box;
    if (edge === 'above') box.top = Math.min(box.bottom, Math.max(box.top, rest.top));
    else box.bottom = Math.max(box.top, Math.min(box.bottom, rest.bottom));
    return box;
  }

  // The box that counts as "over the shell" (#102), given every fading part. While the deck is
  // hiding only the pill is left to take the pointer, so the box is the pill's own; otherwise it is
  // the shell's box with a hiding bar trimmed off (hitRect). `pill` and `stack` are the pill's and
  // the cards' boxes, `deckPhase` and `barPhase` the phases of the deck and the bar.
  function hitBox({ shell, pill, stack, deckPhase, barPhase, edge }) {
    if (deckPhase === 'out' && pill && pill.bottom > pill.top) return { left: pill.left, right: pill.right, top: pill.top, bottom: pill.bottom };
    return hitRect({ shell, rest: stack, edge, hiding: barPhase === 'out' });
  }

  return { PHASES, next, takesPointer, rendered, needsStartFrame, hitRect, hitBox };
});
