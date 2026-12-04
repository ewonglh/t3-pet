// The pill and card stack that hang off the pet: which state they are in, and where they go.
// States: idle (pet alone, or the pill at rest), hovered (pill), expanded (pill plus stack). The
// shell sits under the pet when there is room and above it otherwise (with gravity on, the pet
// stands on the bottom edge, so that means above). The side is decided on the expanded height, so
// expanding never makes it jump to the other side.
//
// The pill sits next to the pet and the stack grows beyond it, so the pill does not move when the
// stack opens. At rest the pill is hidden (#141); when something is running, waiting or unread, a
// small status dot near the pet says so instead (restDot), and the bell shows the state once the
// pill is up.
//
// Open or closed is the user's choice (#101). The bell toggles it, and that choice survives the
// pointer leaving and coming back: a closed stack never opens on a hover, and an open one stays
// open. The one exception is an important update (see newCardId and liveStartedWaiting): a thread
// that newly completes, fails or starts waiting on you opens it, with that thread's card at the
// front. A working thread never does.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3OverlayShell = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const STATES = ['idle', 'hovered', 'expanded'];
  const GAP = 8; // between the pet and the pill
  const MARGIN = 8; // from the screen edges
  const LEAVE_MS = 350; // grace period, so the pointer can cross the gap between pet and pill
  const CHIP = 28; // the room a single chip needs beyond the deck: a 24px chip (--round-btn-size) and its 4px gap
  const GAP_CHIP = 4; // between the deck and the chips

  // event: 'enter' (pointer over the pet or the shell), 'leave' (the pointer left both),
  // 'toggle' (bell or chevron clicked), 'wake' (an important update: see newCardId and
  // liveStartedWaiting). Open stays open and closed stays closed as the pointer comes and goes:
  // 'leave' only folds a hovered pill away, and 'enter' never opens the stack. Only the bell
  // toggles it, and only a wake opens it.
  function nextState(state, event) {
    switch (event) {
      case 'enter': return state === 'idle' ? 'hovered' : state;
      case 'toggle': return state === 'hovered' ? 'expanded' : state === 'expanded' ? 'hovered' : state;
      case 'wake': return 'expanded';
      case 'leave': return state === 'hovered' ? 'idle' : state;
      default: return state;
    }
  }

  // #101: which new card opens the stack. `list` is the cards from the main process, newest first;
  // `prevIds` are the ids the shell already had; `since` is when it started watching. A card that
  // was not there before and finished after `since` is a new event: a run that has just completed
  // or failed. The replay at start-up (the last 24 hours) finished before `since`, so it never
  // opens anything. A woken card is dated by its wake (#111), so a wake that happens while the pet
  // runs opens the stack like a finished run, and one restored at start-up does not.
  function newCardId(prevIds, list, since) {
    for (const c of list) {
      if (!c || c.live || prevIds.has(c.id)) continue;
      const at = typeof c.wokeAt === 'number' && c.wokeAt > c.completedAt ? c.wokeAt : c.completedAt;
      if (typeof at === 'number' && at > since) return c.id;
    }
    return null;
  }

  // #101: whether a status change means a thread newly started waiting on you. `prev` and `next`
  // are the live card ({ state, thread }) or null. A thread that is working, and a thread that
  // was already waiting, never open the stack; the switch to waiting does.
  function liveStartedWaiting(prev, next) {
    if (!next || next.state !== 'waiting') return false;
    if (!prev) return true;
    return prev.state !== 'waiting' || prev.thread !== next.thread;
  }

  // #138: whether the pet stands still for the shell. The stack now stays open until the bell closes
  // it (#101), so "the stack is open" cannot hold the pet: with Follow cursor on it would never walk
  // again once a thread finished. It is held only while the user is on it: the pointer over the pet,
  // or over a shown pill or stack, or a card being swiped (the pointer can leave the shell mid-swipe).
  // Idle has nothing to protect, so it never holds.
  // The follow-up bar (#137) holds it too (`replying`): the user is typing, possibly with the pointer
  // elsewhere, and the bar would otherwise walk off with the shell.
  function holdsPet({ state, overPet = false, overShell = false, swiping = false, replying = false } = {}) {
    if (swiping || replying) return true;
    return state !== 'idle' && !!(overPet || overShell);
  }

  // What to draw: 'none' (pet alone), 'pill', or 'deck' (pill plus stack). At rest the pill is
  // hidden whatever is running or unread (#141): the status dot (restDot) says so instead, and the
  // pill comes up with the pointer. The deck shows only while expanded (the bell, or a wake).
  // While the pet is carried (#60) only the pill shows, and it follows the pet; the cards stay
  // hidden, so a carried pet is never covered by them.
  function view(state, { drag = false } = {}) {
    if (drag) return 'pill';
    if (state === 'expanded') return 'deck';
    if (state === 'hovered') return 'pill';
    return 'none';
  }

  // #141: the small dot shown near the pet at rest, in place of the pill. `live` is the live card's
  // state ('working', 'waiting' or ''), `unread` the number of unread cards. Returns null when there
  // is nothing to show, else { kind, pulse, label }: kind picks the colour ('waiting' amber, 'unread'
  // and 'working' the accent), pulse is whether it breathes (a working thread; reduced motion turns
  // it off in CSS), and label is the plain-words meaning for the
  // stage's aria-label, such as "2 unread" or "Working, 1 unread". A thread waiting on you keeps a
  // signal, as the pill's amber bell used to give it at rest.
  function restDot({ live = '', unread = 0 } = {}) {
    const n = Math.max(0, unread | 0);
    const waiting = live === 'waiting', working = live === 'working';
    if (!waiting && !working && !n) return null;
    const parts = [];
    if (waiting) parts.push('Needs your input');
    else if (working) parts.push('Working');
    if (n) parts.push(`${n > 99 ? '99+' : n} unread`);
    return { kind: waiting ? 'waiting' : n ? 'unread' : 'working', pulse: working, label: parts.join(', ') };
  }

  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

  // box: the pet's hit box { l, r, t, b } in window pixels. w, h: window size.
  // width, height: the shell's current size. reserve: its height when expanded.
  // Returns { side: 'below' | 'above', left, top }.
  function place({ box, w, h, width, height, reserve = height, gap = GAP, margin = MARGIN }) {
    const below = box.b + gap + Math.max(reserve, height) + margin <= h;
    const cx = (box.l + box.r) / 2;
    const left = clamp(cx - width / 2, margin, Math.max(margin, w - width - margin));
    const top = below ? box.b + gap : box.t - gap - height;
    return { side: below ? 'below' : 'above', left, top: clamp(top, margin, Math.max(margin, h - height - margin)) };
  }

  // How far the pill has to shift sideways inside the shell so that it lands where its own
  // placement puts it. The shell is as wide as its widest row (the deck), and near a screen edge
  // the shell is clamped, so a pill merely centred in it would slide when the stack opens (#61).
  // Instead the pill is placed on its own, centred on the pet and clamped to the screen, exactly
  // as when it is closed, and this is the difference from where centring would put it. Closed, the
  // shell is the pill's own width and the shift is 0. The shift may be negative and the pill still
  // stays inside the shell's box: both are clamped to the same margin, so the narrower pill sits
  // inside the wider deck's box. That keeps the shell's own hit test covering the pill.
  function pillShift({ box, w, left, width, pillWidth, margin = MARGIN }) {
    const cx = (box.l + box.r) / 2;
    const own = clamp(cx - pillWidth / 2, margin, Math.max(margin, w - pillWidth - margin));
    return own - (left + (width - pillWidth) / 2);
  }

  // Which edge the chips hang off (#61). They sit just outside the deck, and need `chip` px beyond
  // it (the chip and its gap). They take the right edge when the screen has the room, as the mockup
  // draws them; otherwise they flip to the left. `left` and `width` are the placed shell's (the
  // deck's, since it is the widest row). When neither edge has room, the roomier one wins, so a
  // chip is never more cut off than it has to be.
  function chipSide({ left, width, w, chip = CHIP, margin = MARGIN }) {
    if (left + width + chip <= w - margin) return 'right';
    if (left - chip >= margin) return 'left';
    return w - (left + width) >= left ? 'right' : 'left';
  }

  function contains(rect, x, y, pad = 0) {
    return !!rect && x >= rect.left - pad && x <= rect.right + pad && y >= rect.top - pad && y <= rect.bottom + pad;
  }

  // The shell's height when the stack is open, used to pick a side before it opens so it never
  // flips mid-way: the pill, one gap, and the deck (front card plus the peeking edges behind it).
  // The chips sit beside the front card, inside its height, so they add nothing here (#61).
  // The follow-up bar (#137) hangs off the front card on its outer side and overlaps the peeking
  // edges behind it, so it needs `bar + gap` below the card where the peek needs `behind * step`:
  // the deck is as tall as the larger. It is always reserved, open or not, so opening the bar never
  // changes the side the shell picked and the pill and pet do not jump.
  function reserveHeight({ pill = 38, gap = 4, card = 64, step = 7, behind = 3, bar = 0 } = {}) {
    return pill + gap + card + Math.max(behind * step, bar ? gap + bar : 0);
  }

  // The follow-up bar sits directly beyond the front card, on the side the cards behind peek away
  // to: below the card when the shell is below the pet, above it when the shell is above.
  function replyBarEdge(side) {
    return side === 'above' ? 'above' : 'below';
  }

  return { STATES, GAP, MARGIN, LEAVE_MS, CHIP, GAP_CHIP, nextState, newCardId, liveStartedWaiting, holdsPet, view, restDot, place, pillShift, chipSide, contains, reserveHeight, replyBarEdge };
});
