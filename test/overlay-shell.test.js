'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { holdsPet, nextState, newCardId, liveStartedWaiting, view, restDot, place, pillShift, chipSide, contains, reserveHeight, replyBarEdge, CHIP, GAP_CHIP } = require('../src/shared/overlay-shell');

// #101: open or closed is the user's choice, and it survives the pointer coming and going. The bell
// toggles it; leaving folds a hovered pill away; an important update (wake) opens it.
test('state: hover shows the pill, the bell expands and collapses, leaving hides it', () => {
  assert.equal(nextState('idle', 'enter'), 'hovered');
  assert.equal(nextState('hovered', 'enter'), 'hovered');
  assert.equal(nextState('expanded', 'enter'), 'expanded');
  assert.equal(nextState('hovered', 'toggle'), 'expanded');
  assert.equal(nextState('expanded', 'toggle'), 'hovered');
  assert.equal(nextState('idle', 'toggle'), 'idle');
  assert.equal(nextState('hovered', 'leave'), 'idle');
  assert.equal(nextState('hovered', 'nonsense'), 'hovered');
});

// #101 acceptance: open, leave and return: still open; closed, hover: stays closed.
test('state: an open stack survives leaving; a closed one never opens on a hover', () => {
  // The user opened it, the pointer leaves (after the grace period) and comes back.
  assert.equal(nextState('expanded', 'leave'), 'expanded');
  assert.equal(nextState('expanded', 'enter'), 'expanded');
  // Closed: the pointer on the pet shows the pill and nothing more, however often it comes and goes.
  assert.equal(nextState('idle', 'enter'), 'hovered');
  assert.equal(nextState('hovered', 'enter'), 'hovered');
  assert.equal(nextState('hovered', 'leave'), 'idle');
  assert.equal(nextState('idle', 'leave'), 'idle');
  // The bell closes it again, and then it is closed for good until the next update.
  assert.equal(nextState('expanded', 'toggle'), 'hovered');
  assert.equal(nextState('hovered', 'leave'), 'idle');
});

test('state: a wake opens the stack from any state', () => {
  assert.equal(nextState('idle', 'wake'), 'expanded');
  assert.equal(nextState('hovered', 'wake'), 'expanded');
  assert.equal(nextState('expanded', 'wake'), 'expanded');
});

// #60: being carried folds it to the pill, and the state is left alone while the pet is in the air
// (view() draws the pill), so an open stack is open again on the release. There is no 'hide' event
// any more: the pointer no longer decides the open/closed choice.
test('state: no event folds the stack to idle from open, so a release restores it', () => {
  assert.equal(nextState('expanded', 'leave'), 'expanded');
  assert.equal(nextState('expanded', 'nonsense'), 'expanded');
  assert.equal(nextState('idle', 'enter'), 'hovered');
});

// #101: what opens the stack. A card that was not there before and finished after the shell
// started watching is news; the replayed start-up list is not.
test('newCardId: a newly completed or failed card is news, an old or already-seen one is not', () => {
  const since = 1_000_000;
  const seen = new Set(['old1']);
  // A run that finished after the shell started watching, not in the previous list.
  assert.equal(newCardId(seen, [{ id: 'new1', status: 'completed', completedAt: since + 5000 }], since), 'new1');
  assert.equal(newCardId(seen, [{ id: 'new2', status: 'failed', completedAt: since + 1 }], since), 'new2');
  // Still there, and already known: not news.
  assert.equal(newCardId(seen, [{ id: 'old1', completedAt: since + 5000 }], since), null);
  // A run finished before the shell started watching (the start-up replay): not news.
  assert.equal(newCardId(seen, [{ id: 'past', completedAt: since - 1 }], since), null);
  // A live card never opens it: it carries no completedAt, and a working thread is not news.
  assert.equal(newCardId(seen, [{ id: 'live', live: true }], since), null);
  // Nothing new at all.
  assert.equal(newCardId(new Set(), [], since), null);
});

test('newCardId: the newest new card wins when more than one arrives at once', () => {
  const since = 0;
  const list = [
    { id: 'a', completedAt: 20 },
    { id: 'b', completedAt: 30 },
    { id: 'c', completedAt: 10 },
  ];
  assert.equal(newCardId(new Set(), list, since), 'a'); // the list is newest first
});

// #101: a thread that starts waiting on you opens the stack; a working one never does, and neither
// does a thread that was already waiting (a poll does not re-open a stack the user closed).
test('liveStartedWaiting: only a fresh switch to waiting counts', () => {
  assert.equal(liveStartedWaiting(null, { state: 'waiting', thread: 't1' }), true);
  assert.equal(liveStartedWaiting({ state: 'working', thread: 't1' }, { state: 'waiting', thread: 't1' }), true);
  assert.equal(liveStartedWaiting({ state: 'waiting', thread: 't1' }, { state: 'waiting', thread: 't2' }), true);
  // A working thread, and a thread that was already waiting for you: not news.
  assert.equal(liveStartedWaiting(null, { state: 'working', thread: 't1' }), false);
  assert.equal(liveStartedWaiting({ state: 'waiting', thread: 't1' }, { state: 'waiting', thread: 't1' }), false);
  assert.equal(liveStartedWaiting({ state: 'waiting', thread: 't1' }, null), false);
});
// #141: at rest the pill is hidden whatever is running or unread; the status dot (restDot) shows
// that instead. The pill shows on hover, the deck while expanded, and the pill while carried.
test('view: at rest nothing shows, even with a thread running or unread (#141)', () => {
  assert.equal(view('idle'), 'none');
  // A caller that still passes `peek` gets no pill: it no longer exists.
  assert.equal(view('idle', { peek: true }), 'none');
});

test('view: hover shows the pill, expanded the deck, and being carried the pill', () => {
  assert.equal(view('hovered'), 'pill');
  assert.equal(view('hovered', { peek: true }), 'pill');
  assert.equal(view('expanded'), 'deck');
  assert.equal(view('expanded', { drag: true }), 'pill');
  assert.equal(view('idle', { drag: true }), 'pill');
  assert.equal(view('hovered', { drag: true }), 'pill');
});

test('view: a wake opens the deck from rest, and the bell closing it leaves the pet bare once the pointer is gone', () => {
  assert.equal(view(nextState('idle', 'wake')), 'deck');
  assert.equal(view(nextState('expanded', 'toggle')), 'pill'); // closed with the pointer still on it
  assert.equal(view(nextState(nextState('expanded', 'toggle'), 'leave')), 'none');
});

// #141: the dot at rest. Nothing to say, no dot; otherwise a kind (colour), whether it pulses, and
// the words for the stage's aria-label.
test('restDot: no dot when nothing is running, waiting or unread', () => {
  assert.equal(restDot(), null);
  assert.equal(restDot({ live: '', unread: 0 }), null);
  assert.equal(restDot({ live: 'idle', unread: -3 }), null);
});

test('restDot: unread shows a still accent dot labelled with the count', () => {
  assert.deepEqual(restDot({ unread: 2 }), { kind: 'unread', pulse: false, label: '2 unread' });
  assert.equal(restDot({ unread: 1 }).label, '1 unread');
  assert.equal(restDot({ unread: 150 }).label, '99+ unread');
});

test('restDot: working pulses, and still says so when there is also something unread', () => {
  assert.deepEqual(restDot({ live: 'working' }), { kind: 'working', pulse: true, label: 'Working' });
  assert.deepEqual(restDot({ live: 'working', unread: 3 }), { kind: 'unread', pulse: true, label: 'Working, 3 unread' });
});

test('restDot: a thread waiting on you keeps an amber dot, still', () => {
  assert.deepEqual(restDot({ live: 'waiting' }), { kind: 'waiting', pulse: false, label: 'Needs your input' });
  assert.deepEqual(restDot({ live: 'waiting', unread: 1 }), { kind: 'waiting', pulse: false, label: 'Needs your input, 1 unread' });
});

const screen = { w: 1920, h: 1040 };

test('place: on the floor the shell goes above the pet, centred on it', () => {
  const box = { l: 900, r: 960, t: 920, b: 1030 };
  const p = place({ box, ...screen, width: 120, height: 38, reserve: 200 });
  assert.equal(p.side, 'above');
  assert.equal(p.left, 870);
  assert.equal(p.top, 920 - 8 - 38);
});

test('place: with room below it goes under the pet', () => {
  const box = { l: 900, r: 960, t: 200, b: 300 };
  const p = place({ box, ...screen, width: 120, height: 38, reserve: 200 });
  assert.equal(p.side, 'below');
  assert.equal(p.top, 308);
});

test('place: the side is chosen on the expanded height, so expanding does not flip it', () => {
  const box = { l: 900, r: 960, t: 700, b: 900 }; // room for the pill (38) below, not for 200
  const hovered = place({ box, ...screen, width: 120, height: 38, reserve: 200 });
  const expanded = place({ box, ...screen, width: 384, height: 200, reserve: 200 });
  assert.equal(hovered.side, 'above');
  assert.equal(expanded.side, 'above');
});

test('place: stays on screen at the edges', () => {
  const left = place({ box: { l: 0, r: 40, t: 920, b: 1030 }, ...screen, width: 384, height: 200 });
  assert.equal(left.left, 8);
  const right = place({ box: { l: 1880, r: 1920, t: 920, b: 1030 }, ...screen, width: 384, height: 200 });
  assert.equal(right.left, 1920 - 384 - 8);
  const top = place({ box: { l: 900, r: 960, t: 0, b: 100 }, w: 1920, h: 250, width: 384, height: 200 });
  assert.ok(top.top >= 8);
});

test('contains: rect hit test with padding', () => {
  const r = { left: 10, top: 10, right: 50, bottom: 30 };
  assert.ok(contains(r, 10, 10));
  assert.ok(!contains(r, 9, 10));
  assert.ok(contains(r, 6, 10, 4));
  assert.ok(!contains(null, 0, 0));
});

// #61: the chips sit beside the front card, inside its height, so they add nothing to the height
// reserved for the pill and the deck (a single card is no taller than two). `behind` still counts
// the peeking edges.
test('reserveHeight: the edge chips add no height; only the pill, gap and deck count', () => {
  const base = reserveHeight({ pill: 38, gap: 4, card: 64, step: 7 });
  assert.equal(base, 38 + 4 + 64 + 21);
  // Defaults match the tokens, so a caller with no measurements still gets the real height.
  assert.equal(reserveHeight(), base);
  // No nav argument any more: a call cannot quietly re-add a second row.
  assert.equal(reserveHeight({ nav: 26 }), base);
});

// #61: the chips hang off the deck's right edge when the screen has the room, and flip to the left
// edge when it does not, so they stay on screen near either edge.
test('chipSide: right when there is room, left near the right edge, back to right near the left', () => {
  // A 384px deck centred mid-screen: room on both sides, so the mockup's right edge wins.
  assert.equal(chipSide({ left: 768, width: 384, w: 1920 }), 'right');
  // The deck clamped to the right margin: no room for a chip on the right, so it flips left.
  assert.equal(chipSide({ left: 1920 - 384 - 8, width: 384, w: 1920 }), 'left');
  // Clamped to the left margin: the left has no room either; the roomier right wins.
  assert.equal(chipSide({ left: 8, width: 384, w: 1920 }), 'right');
});

test('chipSide: the exact fit on the right is still right; one pixel short flips left', () => {
  // left + width + CHIP must be <= w - MARGIN for the right edge to fit.
  const fits = 1920 - 8 - CHIP - 384;
  assert.equal(chipSide({ left: fits, width: 384, w: 1920 }), 'right');
  assert.equal(chipSide({ left: fits + 1, width: 384, w: 1920 }), 'left');
});

test('chipSide: the chips never need to widen the shell, so the deck placement is unchanged', () => {
  // Whatever the side, the shell is still placed for the deck's width: the chips are outside its
  // box, in the window margin the placement already leaves. A chip on the right of a clamped deck
  // sits in that 8px margin only when the deck is not clamped; the test above pins the flip.
  const box = { l: 1880, r: 1920, t: 920, b: 1030 };
  const p = place({ box, w: 1920, h: 1040, width: 384, height: 127, reserve: 127 });
  assert.equal(chipSide({ left: p.left, width: 384, w: 1920 }), 'left');
  assert.ok(p.left - CHIP >= 8, 'the chips still fit on screen to the left');
});

// #61: a two-digit count ("12 / 12") is wider than a chip, so the group's foot grows and a deck
// that fitted its chips can need the left edge instead.
test('chipSide: the caller can pass the group\'s real foot, wider than a single chip', () => {
  const fitsChip = 1920 - 8 - CHIP - 384;   // room for a 28px foot on the right
  const fitsWide = 1920 - 8 - 44 - 384;     // room for a 40px count plus its gap on the right
  assert.equal(chipSide({ left: fitsChip, width: 384, w: 1920 }), 'right');
  assert.equal(chipSide({ left: fitsChip, width: 384, w: 1920, chip: 44 }), 'left');
  assert.equal(chipSide({ left: fitsWide, width: 384, w: 1920, chip: 44 }), 'right');
  // GAP_CHIP is the gap the caller adds to the group's width; CHIP is a chip plus that gap.
  // The chip is a round card button (--round-btn-size in design/tokens.css, 24px, #136).
  assert.equal(CHIP, 24 + GAP_CHIP);
});

// #61: the bell must be at the same screen x with the stack open and closed, including next to a
// screen edge where the shell box is clamped and the deck is wider than the pill.
const PILL = 118, DECK = 384;

// The pill's absolute left edge, given the shell's placement for a pet centred at cx. pillShift is
// the nudge from where centring the pill in the shell would put it.
function pillLeft(cx, width) {
  const box = { l: cx - 30, r: cx + 30, t: 900, b: 1030 };
  const p = place({ box, w: 1920, h: 1040, width, height: width === PILL ? 38 : 127, reserve: 127 });
  return p.left + (width - PILL) / 2 + pillShift({ box, w: 1920, left: p.left, width, pillWidth: PILL });
}

test('pillShift: the pill does not move when the deck widens, mid-screen or at either edge', () => {
  for (const cx of [60, 140, 300, 900, 1780, 1860]) {
    assert.equal(pillLeft(cx, PILL), pillLeft(cx, DECK), `pill moved with the pet centred at ${cx}px`);
  }
});

test('pillShift: a closed shell is the pill width, so nothing shifts', () => {
  const box = { l: 870, r: 930, t: 900, b: 1030 };
  const p = place({ box, w: 1920, h: 1040, width: PILL, height: 38, reserve: 127 });
  assert.equal(pillShift({ box, w: 1920, left: p.left, width: PILL, pillWidth: PILL }), 0);
  assert.equal(pillLeft(60, PILL), 8); // clamped to the margin, no shift needed
});

test('pillShift: the shifted pill stays inside the shell box, so the shell hit test still covers it', () => {
  for (const cx of [60, 300, 900, 1860]) {
    const box = { l: cx - 30, r: cx + 30, t: 900, b: 1030 };
    const p = place({ box, w: 1920, h: 1040, width: DECK, height: 127, reserve: 127 });
    const left = pillLeft(cx, DECK);
    assert.ok(left >= p.left, 'pill starts at or right of the shell');
    assert.ok(left + PILL <= p.left + DECK, 'pill ends at or left of the shell edge');
  }
});

// #138: an open stack no longer folds when the pointer leaves (#101), so "the stack is open" cannot
// be what keeps the pet still: with Follow cursor on, the pet would never walk again after a thread
// finished. The pet is held only while the user is on the stack or the pet, or swiping a card.
test('hold: an open stack holds the pet only while the pointer is on it', () => {
  // The pointer is away from the pet and the shell: nothing holds it, whatever the state.
  for (const state of ['idle', 'hovered', 'expanded']) {
    assert.equal(holdsPet({ state, overPet: false, overShell: false, swiping: false }), false, state);
  }
  // On the pet or on the shell of an open stack or pill: held, so it does not walk off under the pointer.
  assert.equal(holdsPet({ state: 'expanded', overPet: true, overShell: false, swiping: false }), true);
  assert.equal(holdsPet({ state: 'expanded', overPet: false, overShell: true, swiping: false }), true);
  assert.equal(holdsPet({ state: 'hovered', overPet: true, overShell: false, swiping: false }), true);
  // Idle has no pill or stack to protect.
  assert.equal(holdsPet({ state: 'idle', overPet: true, overShell: true, swiping: false }), false);
});

test('hold: the follow-up bar holds the pet while the user types, with the pointer anywhere (#137)', () => {
  assert.equal(holdsPet({ state: 'expanded', overPet: false, overShell: false, swiping: false, replying: true }), true);
  assert.equal(holdsPet({ state: 'expanded', overPet: false, overShell: false, swiping: false, replying: false }), false);
});

test('hold: a card swipe holds the pet even when the pointer is off the shell', () => {
  assert.equal(holdsPet({ state: 'expanded', overPet: false, overShell: false, swiping: true }), true);
  assert.equal(holdsPet({ state: 'idle', overPet: false, overShell: false, swiping: true }), true);
});

// #137: the follow-up bar overlaps the cards peeking out behind the front one, so the deck is as tall
// as the larger of the peek and the bar. It is always reserved, so opening the bar cannot flip the side.
test('reserveHeight: the follow-up bar is reserved, taking the larger of the peek and the bar', () => {
  const base = reserveHeight({ pill: 38, gap: 4, card: 64, step: 7 });
  assert.equal(base, 38 + 4 + 64 + 21);
  assert.equal(reserveHeight({ pill: 38, gap: 4, card: 64, step: 7, bar: 36 }), 38 + 4 + 64 + (4 + 36)); // 40 > 21
  assert.equal(reserveHeight({ pill: 38, gap: 4, card: 64, step: 7, bar: 10 }), base); // a bar inside the peek adds nothing
  assert.equal(reserveHeight({ pill: 38, gap: 4, card: 64, step: 7, bar: 0 }), base);
});

test('reserveHeight: reserving the bar decides the side before it opens, so opening it cannot flip it', () => {
  // The pet's box ends at 700 and the window is 843 high: below needs 700 + 8 (gap) + reserve + 8 (margin).
  const box = { l: 800, r: 900, t: 600, b: 700 };
  const args = { box, w: 1920, h: 843, width: 384, height: 106 };
  const peekOnly = reserveHeight({ card: 64 }); // 127: fits exactly
  const withBar = reserveHeight({ card: 64, bar: 36 }); // 146: does not
  assert.equal(place({ ...args, reserve: peekOnly }).side, 'below');
  assert.equal(place({ ...args, reserve: withBar }).side, 'above');
  // Once the bar is reserved, its own height changes nothing: the shell grows to the reserve, not past it.
  assert.equal(place({ ...args, height: 146, reserve: withBar }).side, 'above');
});

test('replyBarEdge: the bar goes below the front card when the shell is below the pet, above it when above', () => {
  assert.equal(replyBarEdge('below'), 'below');
  assert.equal(replyBarEdge('above'), 'above');
  assert.equal(replyBarEdge(undefined), 'below');
});
