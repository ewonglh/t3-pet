// The working spinner's phase (#197). A live card is rebuilt on every update: cards.js fill() makes
// a fresh status icon and calls li.replaceChildren(main), so the new icon starts its CSS animation
// at 0° again. A thread that updates often then shows a spinner that barely turns, and the card
// looks static.
//
// Starting the icon mid-turn with a negative animation-delay fixes it: the delay is the clock's
// position in the turn, so the rebuilt icon picks up where the old one was. The period is the one
// in design/pet.css (`animation: card-spin 1s linear infinite`); a test reads the stylesheet and
// fails if the two drift apart, so the constant is never a guess.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3SpinPhase = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const SPIN_MS = 1000; // design/pet.css: `card-spin 1s linear infinite`
  // One turn. The spin is the only animation the icon has, with reduced motion too (#197). A live
  // card is rebuilt each time its thought changes (#195), so this keeps it turning smoothly.
  const PHASE_MS = SPIN_MS;

  // The negative delay for an icon built now, in whole milliseconds inside one turn. The clock is
  // performance.now(), which never runs backwards, but a negative or fractional one still lands
  // inside the turn rather than producing a second minus sign.
  function delay(now = 0) {
    const at = Number(now);
    const ms = Number.isFinite(at) ? Math.floor(((at % PHASE_MS) + PHASE_MS) % PHASE_MS) : 0;
    return `-${ms}ms`;
  }

  return { SPIN_MS, PHASE_MS, delay };
});
