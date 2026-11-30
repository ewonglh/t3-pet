// Drives data-phase on an element that fades in and out (#150): 'gone' (display: none), 'in' and
// 'out' (still painted while it fades, but taking no pointer). The rule lives in
// src/shared/presence.js; this only applies it to the DOM. CSS does the animation, with transform
// and opacity transitions keyed on data-phase, so reversing mid-fade retargets from where the
// element is.
(function () {
  'use strict';
  const P = window.T3Presence;
  const MARGIN_MS = 40; // past the fade, so 'gone' never lands a frame early

  // onGone: called once the element has finished fading and left the layout, so the owner can place
  // what is left (the layout just shrank, and a shell above the pet is placed by its height).
  class Presenter {
    constructor(el, onGone) {
      this.el = el;
      this.onGone = onGone || null;
      this.phase = 'gone';
      this.timer = 0;
      el.dataset.phase = 'gone';
      el.inert = true;
    }

    get takesPointer() { return P.takesPointer(this.phase); }
    get rendered() { return P.rendered(this.phase); }

    // Want the element shown (true) or hidden (false). Returns whether the phase changed.
    set(want) {
      const prev = this.phase;
      const to = P.next(prev, { want: !!want });
      if (to === prev) return false;
      clearTimeout(this.timer); this.timer = 0;
      if (P.needsStartFrame(prev, to)) {
        this.el.dataset.phase = 'out'; // draw the start state once, so the transition has somewhere to run from
        void this.el.offsetWidth;
      }
      this.apply(to);
      if (to === 'out') this.timer = setTimeout(() => { this.timer = 0; this.apply(P.next(this.phase, { settled: true })); if (this.phase === 'gone' && this.onGone) this.onGone(); }, this.fadeMs() + MARGIN_MS);
      return true;
    }

    apply(phase) {
      this.phase = phase;
      this.el.dataset.phase = phase;
      this.el.inert = phase !== 'in'; // a hiding element cannot be focused or clicked either
    }

    // How long the fade takes: --dur-fade, 160ms, or 120ms with reduced motion.
    fadeMs() {
      const ms = parseFloat(getComputedStyle(this.el).getPropertyValue('--dur-fade'));
      return Number.isFinite(ms) && ms > 0 ? ms : 160;
    }
  }

  window.T3Presenter = Presenter;
})();
