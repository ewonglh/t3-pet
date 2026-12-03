// Small display rules for the card stack: relative times and each card's place in the deck.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3CardView = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const BEHIND = 3; // cards drawn behind the front one (four layers in all)

  // "now", "5m", "3h", "2d". Times in the future (clock skew) read as "now".
  function relTime(at, now) {
    const s = Math.max(0, (now - at) / 1000);
    if (s < 60) return 'now';
    if (s < 3600) return `${Math.floor(s / 60)}m`;
    if (s < 86400) return `${Math.floor(s / 3600)}h`;
    return `${Math.floor(s / 86400)}d`;
  }

  // i: card index (0 = newest). cur: the card at the front. Matches data-d in design/pet.css.
  function depth(i, cur) {
    const rel = i - cur;
    if (rel < 0) return 'passed';
    if (rel > BEHIND) return 'far';
    return String(rel);
  }

  // After the list changes, keep the same card at the front if it is still there; otherwise stay
  // at the same position, clamped to the list.
  function keepFront(oldIds, newIds, cur) {
    const id = oldIds[cur];
    const at = id === undefined ? -1 : newIds.indexOf(id);
    if (at >= 0) return at;
    return Math.max(0, Math.min(cur, newIds.length - 1));
  }

  // Where one step (d = -1 back to newer, +1 on to older) from `cur` lands in a list of `n`
  // cards. The ends do not wrap: with #13 the Up and Down keys (like the arrows and the wheel)
  // stop at the newest and the oldest card, so a held key never jumps from one end to the other.
  function stepIndex(cur, d, n) {
    if (!n) return 0;
    return Math.max(0, Math.min(n - 1, cur + (d < 0 ? -1 : 1)));
  }

  // What the open and settle keys do to the front card, decided from the card alone so it is
  // testable without the deck. The keys match what clicking does (#59): `open` opens the front
  // card's thread, `settle` is its x. A live card has no x and goes away by itself, so settle
  // does nothing to it with the keys just as the x button is absent. A forced (tray) card has no
  // thread, so open does nothing. `front` is the card data (see withLive) or null.
  // Returns 'live' (open the live thread), 'open' (open a completed card), 'settle', or null.
  function keyEffect(action, front) {
    if (!front) return null;
    if (action === 'open') return front.live ? (front.thread ? 'live' : null) : 'open';
    if (action === 'settle') return front.live ? null : 'settle';
    return null;
  }

  // Turns wheel events into one-card steps. A mouse notch (about 100px) is one step; a trackpad's
  // stream of small deltas adds up until it passes the threshold. After a step, further steps wait
  // `gap` ms so one fling does not race through the deck. A pause of `idle` ms clears a partial
  // scroll. Returns a function (deltaY, deltaMode, now) => -1 (back to newer), 0 or 1 (older).
  const LINE_PX = 40;
  const PAGE_PX = 400;
  function wheelStepper({ threshold = 50, gap = 150, idle = 250 } = {}) {
    let acc = 0;
    let lastEvent = -Infinity;
    let lastStep = -Infinity;
    return function step(deltaY, deltaMode, now) {
      const px = deltaY * (deltaMode === 1 ? LINE_PX : deltaMode === 2 ? PAGE_PX : 1);
      if (!px) return 0; // sideways scroll
      if (now - lastEvent > idle || Math.sign(px) !== Math.sign(acc)) acc = 0;
      lastEvent = now;
      acc += px;
      if (Math.abs(acc) < threshold || now - lastStep < gap) return 0;
      const dir = Math.sign(acc);
      acc = 0;
      lastStep = now;
      return dir;
    };
  }

  // A swipe's outcome from its final distance and velocity (#58). `x` is the horizontal travel in
  // px (signed), `vx` the smoothed velocity in px/ms. Dismisses when the drag went at least
  // `distance` px, or when it was a flick of at least `flick` px/ms the same way it travelled and
  // the card still moved at least `minFlickTravel` px (so a twitch cannot dismiss). Otherwise it
  // snaps back. The card's own dismiss (the x) is the non-gesture path.
  const SWIPE_DISMISS_PX = 96;
  const SWIPE_FLICK_PX_PER_MS = 0.6;
  const SWIPE_FLICK_MIN_PX = 48;
  function swipeOutcome({ x = 0, vx = 0, distance = SWIPE_DISMISS_PX, flick = SWIPE_FLICK_PX_PER_MS, minFlickTravel = SWIPE_FLICK_MIN_PX } = {}) {
    if (Math.abs(x) >= distance) return 'dismiss';
    if (Math.abs(x) >= minFlickTravel && Math.abs(vx) >= flick && Math.sign(vx) === Math.sign(x)) return 'dismiss';
    return 'snap';
  }

  // The deck: the live card (if any) at the front, then the completed cards. A thread that is
  // running or waiting hides its older card: the live one, and every other active thread in
  // live.threads (the ones counted in "+N more"). held: ids of cards to keep hidden for now, for a
  // thread that has just finished while its new card is on the way (shell.js).
  // live: { state, title, more, thread, threads } or null; cards carry an opaque `thread` token
  // from the main process.
  const LIVE_ID = 'live';
  function withLive(list, live, held) {
    const busy = new Set(live ? live.threads || [] : []);
    if (live && live.thread) busy.add(live.thread);
    const hide = held || new Set();
    const rest = busy.size || hide.size ? list.filter((c) => !busy.has(c.thread) && !hide.has(c.id)) : list;
    if (!live) return rest;
    const card = { id: LIVE_ID, live: true, state: live.state, title: live.title || '', more: live.more || 0, subagents: live.subagents || 0, thread: live.thread || null };
    // The agent's latest thought (#195): one short line shown in place of "Working…". Absent when
    // the setting is off or the run has no fresh reasoning step, so the card keeps its status word.
    if (typeof live.thought === 'string' && live.thought) card.thought = live.thought;
    return [card, ...rest];
  }

  // The follow-up bar (#137) belongs to the front card and exists only while every one of these
  // holds. Each way out of it is one of them turning false: the card is no longer in front, the stack
  // folded (`shown`), the live socket dropped (`canCommand`), or the user closed it (`open`). The
  // renderer asks this after every change, and the main process is told to take the window's focus
  // back whenever the answer goes from yes to no, so no close path can leave the window focusable.
  // `front` is the front card's data, `open` is whether that card's id is in the open set.
  // The live card's message button opens the same bar (#125), with Queue and Steer in place of Send.
  // A thread waiting on you (an approval or a question) has no such button, so no bar either.
  function replyBarWanted({ front, open, shown, canCommand }) {
    return !!(front && front.thread && followable(front) && open && shown && canCommand);
  }

  // Whether a card can take a follow-up at all: a completed card (Reply), or a live one that is
  // working. A live card that waits on you cannot (#125).
  function followable(card) {
    return !!(card && card.thread && (!card.live || card.state !== 'waiting'));
  }

  // Which bar a card gets: 'live' (input, Queue, Steer, close) or 'reply' (input, Send, close).
  function barKind(card) {
    return card && card.live ? 'live' : 'reply';
  }

  return { BEHIND, LIVE_ID, SWIPE_DISMISS_PX, SWIPE_FLICK_PX_PER_MS, SWIPE_FLICK_MIN_PX, relTime, depth, keepFront, stepIndex, keyEffect, swipeOutcome, wheelStepper, withLive, replyBarWanted, followable, barKind };
});
