'use strict';
// The Browse thumbnail queue (#177): only tiles on screen are fetched, and when there is a backlog
// the newest request (what is on screen now) goes first. The queue is plain JavaScript, so this
// runs it with a fake `run` that records what it was handed and settles when the test says so.
const test = require('node:test');
const assert = require('node:assert/strict');
const TQ = require('../src/shared/thumb-queue');

const tick = () => new Promise((r) => setImmediate(r));
const drain = async () => { for (let i = 0; i < 5; i++) await tick(); };

// A queue over a controllable "on screen" set, with runs that settle only when the test says so.
function harness({ limit = 2, onScreen = null, canRun = true, have = () => false } = {}) {
  const started = [];
  const waiters = [];
  const state = { onScreen, canRun, have };
  const q = TQ.create({
    limit,
    run: (slug) => { started.push(slug); return new Promise((resolve) => waiters.push(resolve)); },
    have: (slug) => state.have(slug),
    canRun: () => state.canRun,
    visible: () => state.onScreen,
  });
  return {
    q, started, state,
    // Settle one run (in start order), letting the queue start whatever it can next. `drain` lets
    // every start that is due happen: a start is deferred a microtask, so one tick is not enough.
    async finish() { const w = waiters.shift(); if (!w) return; w(); await drain(); },
    async add(slugs) { for (const s of slugs) q.add(s); await drain(); },
  };
}

test('thumb-queue: starts at most `limit` at once, and starts more as runs settle', async () => {
  const h = harness({ limit: 2 });
  await h.add(['a', 'b', 'c', 'd']);
  assert.equal(h.started.length, 2);
  assert.equal(h.q.queued(), 2);
  await h.finish();
  assert.equal(h.started.length, 3);
  await h.finish(); await h.finish();
  assert.deepEqual(h.started.slice().sort(), ['a', 'b', 'c', 'd']);
  assert.equal(h.q.queued(), 0);
});

test('thumb-queue: with a backlog, the newest request goes first (LIFO)', async () => {
  const h = harness({ limit: 2 });
  await h.add(['a', 'b']);            // fills both slots
  await h.add(['c', 'd', 'e']);       // backlog: c, d, e
  await h.finish();                   // one slot frees
  assert.equal(h.started[2], 'e', 'the newest queued slug starts next');
  await h.finish();
  assert.equal(h.started[3], 'd');
  await h.finish();
  assert.equal(h.started[4], 'c');
});

test('thumb-queue: a slug whose tile has left the screen is skipped, not fetched', async () => {
  const h = harness({ limit: 1, canRun: false });
  h.state.onScreen = new Set(['a', 'b']);
  await h.add(['a', 'b']);                        // backlog: a, then b; nothing running yet
  h.state.canRun = true;
  h.state.onScreen = new Set(['b']);              // a scrolled away before its turn came
  h.q.pump();
  await drain();
  assert.deepEqual(h.started, ['b'], 'a never starts');
  assert.equal(h.q.queued(), 1, 'a is still waiting its turn');
  await h.finish();                 // b settles; a\'s turn comes and it is culled
  assert.equal(h.q.queued(), 0, 'a is dropped from the queue');
  assert.deepEqual(h.started, ['b'], 'a is never fetched');
});

test('thumb-queue: the skipped slug is released, so scrolling back queues it again', async () => {
  const h = harness({ limit: 1 });
  h.state.onScreen = new Set([]);
  await h.add(['gone']);
  h.state.onScreen = new Set(['kept']);
  await h.add(['kept']);
  assert.deepEqual(h.started, ['kept']);
  await h.finish();
  assert.ok(!h.q.has('gone'), 'a skipped slug is not left in pending');
  h.state.onScreen = new Set(['gone']);
  await h.add(['gone']);
  assert.deepEqual(h.started, ['kept', 'gone']);
});

test('thumb-queue: a running slug finishes even if its tile leaves the screen', async () => {
  const h = harness({ limit: 1, canRun: false });
  h.state.onScreen = new Set(['a', 'b']);
  await h.add(['a', 'b']);            // backlog: a, then b
  h.state.canRun = true;
  h.q.pump();
  await drain();
  assert.deepEqual(h.started, ['b'], 'the newest starts first');
  assert.ok(h.q.has('b'), 'a running slug is still known to the queue');
  h.state.onScreen = new Set(['a']);
  await h.finish();
  assert.ok(!h.q.has('b'), 'a finished slug is released');
  assert.deepEqual(h.started, ['b', 'a']);
});

test('thumb-queue: nothing starts while canRun is false, and pump resumes it', async () => {
  const h = harness({ limit: 2, canRun: false });
  await h.add(['a', 'b']);
  assert.deepEqual(h.started, []);
  h.state.canRun = true;
  h.q.pump();
  await tick();
  assert.deepEqual(h.started.slice().sort(), ['a', 'b']);
});

test('thumb-queue: drop() clears waiting slugs and lets them queue again', async () => {
  const h = harness({ limit: 1, canRun: false });
  await h.add(['a', 'b', 'c']);       // c newest; all waiting
  h.state.canRun = true;
  h.q.pump();
  await drain();
  assert.deepEqual(h.started, ['c'], 'the newest starts; b, a wait');
  h.q.drop();
  assert.equal(h.q.queued(), 0);
  await h.finish();
  assert.deepEqual(h.started, ['c'], 'dropped slugs never start');
  assert.ok(!h.q.has('b') && !h.q.has('a'), 'dropped slugs are released from pending');
  await h.add(['a', 'b']);
  assert.equal(h.started.length, 2, 'they can be queued again');
});

test('thumb-queue: a slug already had is never queued', async () => {
  const h = harness({ limit: 2, have: (s) => s === 'b' });
  await h.add(['a', 'b']);
  assert.deepEqual(h.started, ['a']);
});

test('thumb-queue: a null visible set means no pruning (list view and tests)', async () => {
  const h = harness({ limit: 1 });
  h.state.onScreen = null;
  await h.add(['a', 'b']);            // a starts; b waits
  await h.finish();
  assert.deepEqual(h.started, ['a', 'b']);
});

test('thumb-queue: the same slug queued twice runs once', async () => {
  const h = harness({ limit: 1 });
  await h.add(['a', 'a', 'a']);
  await h.finish(); await h.finish();
  assert.deepEqual(h.started, ['a']);
});
