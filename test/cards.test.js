'use strict';
// Uses made-up runs and a temp folder; never real T3 data.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createCardStore, KEEP_MS } = require('../src/main/cards');
const { relTime, depth, keepFront, stepIndex, keyEffect, swipeOutcome, wheelStepper, withLive, replyBarWanted } = require('../src/shared/card-view');

const H = 3600 * 1000;
const NOW = 1_800_000_000_000;
const run = (n, extra = {}) => ({ runId: `run-${n}`, threadId: `thread-${n}`, title: `Thread ${n}`, status: 'completed', completedAt: NOW - n * 60_000, snippet: `Answer ${n}`, ...extra });

test('cards: newest first, no duplicates, no thread ids in the view', () => {
  const s = createCardStore({ now: () => NOW });
  assert.equal(s.add(run(3)), true);
  assert.equal(s.add(run(1)), true);
  assert.equal(s.add(run(2, { status: 'failed' })), true);
  assert.equal(s.add(run(1)), false);
  const v = s.view();
  assert.deepEqual(v.map((c) => c.id), ['run-1', 'run-2', 'run-3']);
  assert.equal(v[1].status, 'failed');
  assert.ok(v.every((c) => !('threadId' in c)));
  assert.equal(s.get('run-2').threadId, 'thread-2');
});

test('cards: bad runs are ignored', () => {
  const s = createCardStore({ now: () => NOW });
  assert.equal(s.add(null), false);
  assert.equal(s.add(run(1, { runId: '../x y' })), false);
  assert.equal(s.add(run(1, { completedAt: 'soon' })), false);
  assert.equal(s.view().length, 0);
});

test('cards: cap keeps the newest; an older run arriving late does not push a newer one out', () => {
  const s = createCardStore({ cap: 3, now: () => NOW });
  for (const n of [5, 4, 3, 2]) s.add(run(n));
  assert.deepEqual(s.view().map((c) => c.id), ['run-2', 'run-3', 'run-4']);
  assert.equal(s.add(run(9)), false); // older than everything held
  assert.equal(s.add(run(1)), true);
  assert.deepEqual(s.view().map((c) => c.id), ['run-1', 'run-2', 'run-3']);
});

test('cards: read and unread count, mark all read, dismiss', () => {
  const s = createCardStore({ now: () => NOW });
  for (const n of [1, 2, 3]) s.add(run(n));
  assert.equal(s.unread(), 3);
  assert.equal(s.markRead('run-2'), true);
  assert.equal(s.markRead('run-2'), false);
  assert.equal(s.unread(), 2);
  assert.equal(s.view().find((c) => c.id === 'run-2').read, true);
  assert.equal(s.dismiss('run-1'), true);
  assert.equal(s.dismiss('run-1'), false);
  assert.equal(s.unread(), 1);
  assert.equal(s.markAllRead(), true);
  assert.equal(s.unread(), 0);
  assert.equal(s.markRead('nope'), false);
});

test('cards: mark all read clears the badge, survives a restart, and a new turn is unread again', () => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-cards-'));
  const file = path.join(d, 'cards.json');
  try {
    let s = createCardStore({ file, now: () => NOW });
    for (const n of [1, 2]) s.add(run(n));
    assert.equal(s.markAllRead(), true);
    assert.equal(s.unread(), 0);
    assert.equal(s.markAllRead(), false); // nothing left to mark: no write either
    // a restart: the status source replays the same runs, still read
    s = createCardStore({ file, now: () => NOW });
    for (const n of [1, 2]) s.add(run(n));
    assert.equal(s.unread(), 0);
    // a newer turn on a thread is unread again, as with one-by-one reading
    s.add(run(0, { completedAt: NOW + 60_000 }));
    assert.deepEqual(s.view().map((c) => [c.id, c.read]), [['run-0', false], ['run-1', true], ['run-2', true]]);
    assert.equal(s.unread(), 1);
  } finally { fs.rmSync(d, { recursive: true, force: true }); }
});

test('cards: marks survive a restart, so dismissed cards stay gone; old marks are dropped', () => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-cards-'));
  const file = path.join(d, 'cards.json');
  try {
    let s = createCardStore({ file, now: () => NOW });
    for (const n of [1, 2, 3]) s.add(run(n));
    s.dismiss('run-1');
    s.markRead('run-2');
    // a restart: the status source replays the same runs
    s = createCardStore({ file, now: () => NOW });
    for (const n of [1, 2, 3]) s.add(run(n));
    assert.deepEqual(s.view().map((c) => [c.id, c.read]), [['run-2', true], ['run-3', false]]);
    // much later, the next write drops marks older than the replay window
    s = createCardStore({ file, now: () => NOW + KEEP_MS + H });
    s.add(run(0, { completedAt: NOW + KEEP_MS }));
    s.markRead('run-0');
    const saved = JSON.parse(fs.readFileSync(file, 'utf8'));
    assert.deepEqual(Object.keys(saved.read), ['run-0']);
    assert.deepEqual(Object.keys(saved.dismissed), []);
    // a corrupt file just means no marks
    fs.writeFileSync(file, '{oops');
    s = createCardStore({ file, now: () => NOW });
    s.add(run(1));
    assert.equal(s.view().length, 1);
  } finally { fs.rmSync(d, { recursive: true, force: true }); }
});

test('cards: one card per thread, showing its latest turn', () => {
  const s = createCardStore({ now: () => NOW });
  const turn = (id, mins, extra = {}) => ({ runId: id, threadId: 'thread-a', title: 'Thread A', status: 'completed', completedAt: NOW - mins * 60_000, snippet: id, ...extra });
  s.add(run(50));
  assert.equal(s.add(turn('a1', 30)), true);
  assert.equal(s.add(turn('a2', 10)), true); // newer turn replaces the card
  assert.deepEqual(s.view().map((c) => c.id), ['a2', 'run-50']);
  assert.equal(s.add(turn('a0', 60)), false); // an older turn arriving late is ignored
  assert.deepEqual(s.view().map((c) => c.id), ['a2', 'run-50']);
  // a new turn after reading is unread again
  s.markRead('a2');
  assert.equal(s.unread(), 1);
  s.add(turn('a3', 1));
  assert.deepEqual(s.view().map((c) => [c.id, c.read]), [['a3', false], ['run-50', false]]);
  // a new turn after dismissing brings the thread back
  s.dismiss('a3');
  assert.equal(s.add(turn('a4', 0)), true);
  assert.equal(s.view()[0].id, 'a4');
});

test('cards: after a restart, a dismissed latest turn keeps older turns of that thread away', () => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-cards-'));
  const file = path.join(d, 'cards.json');
  const turn = (id, mins) => ({ runId: id, threadId: 'thread-a', title: 'Thread A', status: 'completed', completedAt: NOW - mins * 60_000, snippet: '' });
  try {
    let s = createCardStore({ file, now: () => NOW });
    s.add(turn('a1', 30));
    s.add(turn('a2', 10));
    s.dismiss('a2');
    // restart: the status source replays oldest first
    s = createCardStore({ file, now: () => NOW });
    assert.equal(s.add(turn('a1', 30)), true);
    assert.equal(s.add(turn('a2', 10)), true); // dismissed, but it still removes the older card
    assert.deepEqual(s.view(), []);
  } finally { fs.rmSync(d, { recursive: true, force: true }); }
});

test('view: relative times', () => {
  assert.equal(relTime(NOW - 10_000, NOW), 'now');
  assert.equal(relTime(NOW + 60_000, NOW), 'now');
  assert.equal(relTime(NOW - 5 * 60_000, NOW), '5m');
  assert.equal(relTime(NOW - 3 * H, NOW), '3h');
  assert.equal(relTime(NOW - 50 * H, NOW), '2d');
});

test('view: deck depth and keeping the front card', () => {
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((i) => depth(i, 1)), ['passed', '0', '1', '2', '3', 'far']);
  assert.equal(keepFront(['a', 'b', 'c'], ['n', 'a', 'b', 'c'], 1), 2); // new card on top: b stays in front
  assert.equal(keepFront(['a', 'b', 'c'], ['a', 'c'], 1), 1); // b dismissed: c moves up
  assert.equal(keepFront(['a', 'b'], ['a'], 1), 0);
  assert.equal(keepFront([], [], 0), 0);
});

test('view: a step stops at the ends instead of wrapping', () => {
  // Down (+1) goes to older cards; at the oldest it stays. Up (-1) goes back; at the newest it stays.
  assert.equal(stepIndex(0, 1, 5), 1);
  assert.equal(stepIndex(3, 1, 5), 4);
  assert.equal(stepIndex(4, 1, 5), 4); // last card: no wrap to the first
  assert.equal(stepIndex(4, -1, 5), 3);
  assert.equal(stepIndex(0, -1, 5), 0); // first card: no wrap to the last
  assert.equal(stepIndex(0, -1, 1), 0); // one card
  assert.equal(stepIndex(0, 1, 1), 0);
  assert.equal(stepIndex(0, 1, 0), 0); // no cards
  assert.equal(stepIndex(0, -5, 5), 0); // any negative step is one card, not five
});

test('view: the open and settle keys act on the front card like a click does', () => {
  const done = { id: 'r1', live: false, thread: 't1' };
  assert.equal(keyEffect('open', done), 'open'); // Enter opens the completed card's thread
  assert.equal(keyEffect('settle', done), 'settle'); // Delete dismisses it, like its x
  // A live card opens its thread, but has no x to settle: the key does nothing, like the missing button.
  const live = { id: 'live', live: true, thread: 't9' };
  assert.equal(keyEffect('open', live), 'live');
  assert.equal(keyEffect('open', { id: 'live', live: true, thread: null }), null); // forced, no thread
  assert.equal(keyEffect('settle', live), null);
  // Nothing in front: neither key does anything. Unknown actions are ignored.
  assert.equal(keyEffect('open', null), null);
  assert.equal(keyEffect('settle', null), null);
  assert.equal(keyEffect('next', done), null);
});

test('view: wheel steps one card per notch, adds up trackpad deltas, and paces a fling', () => {
  const step = wheelStepper({ threshold: 50, gap: 150, idle: 250 });
  assert.equal(step(100, 0, 0), 1); // mouse notch down: older card
  assert.equal(step(100, 0, 50), 0); // too soon after a step
  assert.equal(step(-100, 0, 400), -1); // notch up: back to newer
  assert.equal(step(0, 0, 410), 0); // sideways scroll does nothing

  const pad = wheelStepper({ threshold: 50, gap: 150, idle: 250 });
  assert.equal(pad(20, 0, 0), 0);
  assert.equal(pad(20, 0, 16), 0);
  assert.equal(pad(20, 0, 32), 1); // 60px adds up to one step
  assert.equal(pad(20, 0, 1000), 0); // a pause clears the partial scroll
  assert.equal(pad(-20, 0, 1016), 0); // a change of direction starts again
  assert.equal(pad(-40, 0, 1032), -1);

  const lines = wheelStepper();
  assert.equal(lines(3, 1, 0), 1); // line mode: 3 lines is 120px
});

test('view: the live card goes in front and hides the older card of its thread', () => {
  const list = [{ id: 'r1', thread: 't1' }, { id: 'r2', thread: 't2' }];
  assert.equal(withLive(list, null), list);
  const deck = withLive(list, { state: 'working', title: 'Fix it', more: 2, thread: 't2' });
  assert.deepEqual(deck.map((c) => c.id), ['live', 'r1']);
  assert.deepEqual(deck[0], { id: 'live', live: true, state: 'working', title: 'Fix it', more: 2, subagents: 0, thread: 't2' });
  // a forced state has no thread: nothing is hidden
  assert.deepEqual(withLive(list, { state: 'waiting' }).map((c) => c.id), ['live', 'r1', 'r2']);
});

test('view: every running or waiting thread hides its older card, not only the live one', () => {
  const list = [{ id: 'r1', thread: 't1' }, { id: 'r2', thread: 't2' }, { id: 'r3', thread: 't3' }];
  const deck = withLive(list, { state: 'working', title: 'Fix it', more: 1, thread: 't2', threads: ['t2', 't1'] });
  assert.deepEqual(deck.map((c) => c.id), ['live', 'r3']);
  assert.equal(deck[0].more, 1); // "+1 more" still counts the hidden thread
  // nothing live, but a just-finished thread's old card is held back until its new one arrives
  assert.deepEqual(withLive(list, null, new Set(['r1'])).map((c) => c.id), ['r2', 'r3']);
  assert.equal(withLive(list, null, new Set()), list);
});

// Swipe to dismiss (#58): past 96px (either side), or a flick of 0.6px/ms in the direction of
// travel, dismisses; otherwise the card snaps back.
test('swipeOutcome: distance and flick decide dismiss or snap', () => {
  assert.equal(swipeOutcome({ x: 0, vx: 0 }), 'snap');
  assert.equal(swipeOutcome({ x: 40, vx: 0 }), 'snap');
  assert.equal(swipeOutcome({ x: 95, vx: 0 }), 'snap');
  assert.equal(swipeOutcome({ x: 96, vx: 0 }), 'dismiss');
  assert.equal(swipeOutcome({ x: 160, vx: 0 }), 'dismiss');
  assert.equal(swipeOutcome({ x: -160, vx: 0 }), 'dismiss');
  // A quick flick dismisses even under the distance, but only the way it was thrown, and only if
  // it actually moved at least half the threshold (a twitch must not dismiss).
  assert.equal(swipeOutcome({ x: 60, vx: 0.9 }), 'dismiss');
  assert.equal(swipeOutcome({ x: -60, vx: -0.9 }), 'dismiss');
  assert.equal(swipeOutcome({ x: 30, vx: 0.9 }), 'snap'); // fast, but barely moved
  assert.equal(swipeOutcome({ x: 30, vx: -0.9 }), 'snap'); // flicked back the other way
  assert.equal(swipeOutcome({ x: 0, vx: 0.9 }), 'snap'); // no travel
  assert.equal(swipeOutcome({ x: 60, vx: 0.3 }), 'snap'); // moved but too slow
});

// #137: the follow-up bar belongs to the front completed card, and each way out of it is one of the
// inputs going false. The renderer asks the main process to take the window's focus back whenever this
// goes from true to false, so every close path has to show up here as false.
test('replyBarWanted: only while the front completed card has its bar open, the deck is up and the socket is connected', () => {
  const front = { id: 'a', thread: 'tok', live: false };
  const all = { front, open: true, shown: true, canCommand: true };
  assert.equal(replyBarWanted(all), true);
  assert.equal(replyBarWanted({ ...all, open: false }), false); // Escape, the X, the Reply button again, or sending
  assert.equal(replyBarWanted({ ...all, shown: false }), false); // the stack folded
  assert.equal(replyBarWanted({ ...all, canCommand: false }), false); // the live socket dropped
  assert.equal(replyBarWanted({ ...all, front: null }), false); // no card
  assert.equal(replyBarWanted({ ...all, front: { ...front, live: true, state: 'working' } }), true); // a working live card has one (#125)
  assert.equal(replyBarWanted({ ...all, front: { ...front, live: true, state: 'waiting' } }), false); // a thread waiting on you does not (#125)
  assert.equal(replyBarWanted({ ...all, front: { ...front, thread: null } }), false); // a card with no thread to send to
  assert.equal(replyBarWanted({}), false);
});

// Snooze (#111): a thread that goes to sleep loses its card; a wake brings its latest card back at
// the front and unread, with its "Woke" chip, even if it was dismissed. Opening, dismissing or a
// visit in T3 Code clears the chip.
test('cards: a thread that goes asleep hides its card, and a wake brings it back with a chip', () => {
  const s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.add(run(2)); // thread-2's card, finished 2 minutes ago
  assert.deepEqual(s.view().map((c) => c.id), ['run-1', 'run-2']);

  assert.equal(s.hide('thread-2'), true);
  assert.deepEqual(s.view().map((c) => c.id), ['run-1']);
  assert.equal(s.hide('thread-2'), false); // already gone

  // It wakes by a hand-raise: the card comes back, at the front, unread, with the wake time.
  const wokeAt = NOW + 60_000;
  const wokeRun = { runId: 'run-2', threadId: 'thread-2', title: 'Thread 2', status: 'completed', completedAt: NOW - 120_000 };
  assert.equal(s.wake('thread-2', wokeRun, { wokeAt }), true);
  const v = s.view();
  assert.deepEqual(v.map((c) => c.id), ['run-2', 'run-1']);
  assert.equal(v[0].wokeAt, wokeAt);
  assert.equal(v[0].read, false);
  assert.equal(s.unread(), 2);
});

test('cards: a wake brings back a dismissed card, unread', () => {
  const s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.markRead('run-1');
  s.dismiss('run-1');
  assert.equal(s.view().length, 0);
  assert.equal(s.unread(), 0);
  const wokeRun = { runId: 'run-1', threadId: 'thread-1', title: 'Thread 1', status: 'completed', completedAt: NOW - 60_000 };
  assert.equal(s.wake('thread-1', wokeRun, { wokeAt: NOW + 1000 }), true);
  assert.deepEqual(s.view().map((c) => [c.id, c.read, c.wokeAt]), [['run-1', false, NOW + 1000]]);
});

test('cards: the chip clears on open, dismiss, mark all read, or a visit in T3 Code', () => {
  const wokeRun = (n) => ({ runId: `run-${n}`, threadId: `thread-${n}`, title: `Thread ${n}`, status: 'completed', completedAt: NOW - n * 60_000 });
  // open
  let s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.wake('thread-1', wokeRun(1), { wokeAt: NOW + 1000 });
  assert.equal(s.view()[0].wokeAt, NOW + 1000);
  s.markRead('run-1');
  assert.equal(s.view()[0].wokeAt, null);
  // dismiss
  s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.wake('thread-1', wokeRun(1), { wokeAt: NOW + 1000 });
  s.dismiss('run-1');
  assert.equal(s.view().length, 0);
  // mark all read
  s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.wake('thread-1', wokeRun(1), { wokeAt: NOW + 1000 });
  s.markAllRead();
  assert.equal(s.view()[0].wokeAt, null);
  // a visit after the wake
  s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.wake('thread-1', wokeRun(1), { wokeAt: NOW + 1000 });
  assert.equal(s.markVisited('thread-1', NOW + 500), false); // visited before the wake: the chip stays
  assert.equal(s.view()[0].wokeAt, NOW + 1000);
  assert.equal(s.markVisited('thread-1', NOW + 1000), true); // at the wake time: cleared
  assert.equal(s.view()[0].wokeAt, null);
});

test('cards: a visit to one thread leaves another thread\'s chip alone', () => {
  const wokeRun = (n) => ({ runId: `run-${n}`, threadId: `thread-${n}`, title: `Thread ${n}`, status: 'completed', completedAt: NOW - n * 60_000 });
  const s = createCardStore({ now: () => NOW });
  s.wake('thread-1', wokeRun(1), { wokeAt: NOW + 1000 });
  s.wake('thread-2', wokeRun(2), { wokeAt: NOW + 1000 });
  assert.equal(s.markVisited('thread-2', NOW + 5000), true);
  assert.deepEqual(s.view().map((c) => [c.id, c.wokeAt]).sort(), [['run-1', NOW + 1000], ['run-2', null]]);
});

test('cards: an opened or dismissed wake stays answered after a restart, even for an old turn', () => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-cards-'));
  const file = path.join(d, 'cards.json');
  // turns finished 3 days before the wake, far outside the replay window
  const wokeRun = (n) => ({ runId: `run-${n}`, threadId: `thread-${n}`, title: `Thread ${n}`, status: 'completed', completedAt: NOW - 72 * H - n });
  const wokeAt = NOW - H;
  try {
    let s = createCardStore({ file, now: () => NOW });
    s.wake('thread-1', wokeRun(1), { wokeAt });
    s.wake('thread-2', wokeRun(2), { wokeAt });
    s.markRead('run-1');
    s.dismiss('run-2');
    // a restart: the source replays the same, unvisited wakes
    s = createCardStore({ file, now: () => NOW + 2 * H });
    assert.equal(s.wake('thread-2', wokeRun(2), { wokeAt }), false); // dismissed: stays gone
    assert.equal(s.wake('thread-1', wokeRun(1), { wokeAt }), true); // opened: back, read, no chip
    assert.deepEqual(s.view().map((c) => [c.id, c.read, c.wokeAt]), [['run-1', true, null]]);
    assert.equal(s.unread(), 0);
    // a later wake of the same turn is news again
    assert.equal(s.wake('thread-2', wokeRun(2), { wokeAt: NOW + H }), true);
    assert.equal(s.view().find((c) => c.id === 'run-2').wokeAt, NOW + H);
  } finally {
    fs.rmSync(d, { recursive: true, force: true });
  }
});

test('cards: a wake T3 already saw comes back with no chip and keeps its marks', () => {
  const s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.markRead('run-1');
  s.dismiss('run-1');
  const wokeRun = { runId: 'run-1', threadId: 'thread-1', title: 'Thread 1', status: 'completed', completedAt: NOW - 60_000 };
  // visited in T3 at or after the wake: it stays dismissed (nothing new to show)
  assert.equal(s.wake('thread-1', wokeRun, { wokeAt: NOW + 1000, seen: true }), false);
  assert.equal(s.view().length, 0);
  // read but not dismissed: it returns, no chip, still read
  const t = createCardStore({ now: () => NOW });
  t.add(run(1));
  t.markRead('run-1');
  assert.equal(t.wake('thread-1', wokeRun, { wokeAt: NOW + 1000, seen: true }), true);
  assert.deepEqual(t.view().map((c) => [c.id, c.read, c.wokeAt]), [['run-1', true, null]]);
});

test('cards: a new turn on a woken thread ends the wake, so the fresh card has no chip', () => {
  const s = createCardStore({ now: () => NOW });
  s.add(run(1));
  s.wake('thread-1', { runId: 'run-1', threadId: 'thread-1', title: 'Thread 1', status: 'completed', completedAt: NOW - 60_000 }, { wokeAt: NOW + 1000 });
  assert.equal(s.view()[0].wokeAt, NOW + 1000);
  s.add({ runId: 'run-1b', threadId: 'thread-1', title: 'Thread 1', status: 'completed', completedAt: NOW + 2000, snippet: 'new' });
  assert.deepEqual(s.view().map((c) => [c.id, c.wokeAt]), [['run-1b', null]]);
});

test('cards: a wake with no turn to show changes nothing', () => {
  const s = createCardStore({ now: () => NOW });
  s.add(run(1));
  assert.equal(s.wake('thread-1', null, { wokeAt: NOW + 1000 }), false);
  assert.equal(s.wake('thread-1', { runId: 'r', threadId: 'thread-1', completedAt: 0 }, { wokeAt: NOW + 1000 }), false);
  assert.deepEqual(s.view().map((c) => c.id), ['run-1']);
});

// #111: a woken card opens the stack like a newly finished run, but only for a wake seen while the
// pet runs; a wake restored at start-up has a time before the watch and does not.
test('newCardId: a fresh wake is news, a restored one (before the watch) is not', () => {
  const { newCardId } = require('../src/shared/overlay-shell');
  const since = NOW;
  const seen = new Set(['run-1']);
  const restored = [{ id: 'run-2', completedAt: NOW - 60_000, wokeAt: NOW - 1000 }];
  assert.equal(newCardId(seen, restored, since), null);
  const fresh = [{ id: 'run-2', completedAt: NOW - 60_000, wokeAt: NOW + 1000 }];
  assert.equal(newCardId(seen, fresh, since), 'run-2');
});

test('view: the live card carries the thought when there is one (#195)', () => {
  const list = [{ id: 'r1', thread: 't2' }];
  const deck = withLive(list, { state: 'working', title: 'Fix it', thread: 't2', thought: 'Reading the config' });
  assert.equal(deck[0].thought, 'Reading the config');
  // No thought, or an empty one: the key is absent, so the card keeps "Working…" and the key never
  // leaks into the compared data as "thought: undefined".
  assert.equal('thought' in withLive(list, { state: 'working', title: 'Fix it', thread: 't2' })[0], false);
  assert.equal('thought' in withLive(list, { state: 'working', title: 'Fix it', thread: 't2', thought: '' })[0], false);
});
