'use strict';
// The optional live source and the fallback, driven by a fake transport: no socket library, no
// server, no secret. The fake speaks the frame shapes docs/live-data.md records.
const test = require('node:test');
const assert = require('node:assert/strict');
const { LiveStatusSource, socketUrl } = require('../src/status/live-source');
const { FallbackStatusSource, preferLive } = require('../src/status/fallback-source');
const F = require('../src/status/ws-frames');

// A transport that records what the client sends and lets the test push frames back. Each
// connect() returns one handle; `down()` simulates the socket closing.
function fakeTransport() {
  const created = [];
  return {
    created,
    connect(opts) {
      const handle = {
        opts,
        frames: [],
        closed: false,
        send(text) { this.frames.push(F.decodeFrame(text)); },
        close() { this.closed = true; },
        push(frame) { opts.onFrame(JSON.stringify(frame)); },
        down(reason = 'test closed it') { opts.onDown(new Error(reason)); },
      };
      created.push(handle);
      return Promise.resolve(handle);
    },
    get last() { return created[created.length - 1]; },
  };
}

// A clock the test advances by hand, so backoff timers fire when the test says so.
function fakeClock() {
  const timers = [];
  return {
    timers,
    now: () => Date.now(),
    schedule(fn, ms) { const t = { fn, ms, cancelled: false }; timers.push(t); return t; },
    unschedule(t) { if (t) t.cancelled = true; },
    fireNext() {
      const t = timers.find((x) => !x.cancelled);
      if (!t) return false;
      t.cancelled = true;
      t.fn();
      return true;
    },
  };
}

function live(overrides = {}) {
  const transport = fakeTransport();
  const clock = fakeClock();
  const src = new LiveStatusSource({
    token: 'a-token', baseUrl: 'http://127.0.0.1:3773', log: () => {},
    transport, now: clock.now, schedule: clock.schedule, unschedule: clock.unschedule, ...overrides,
  });
  return { src, transport, clock };
}

const snapshot = (threads, extra = {}) => ({
  _tag: 'Chunk', requestId: 1, values: [{ kind: 'snapshot', snapshot: { snapshotSequence: 10, threads, archivedThreads: [], ...extra } }],
});

async function flush() { await new Promise((r) => setImmediate(r)); }

test('socketUrl puts the ticket and protocol on the /ws path, with ws(s) for http(s)', () => {
  assert.equal(socketUrl('http://127.0.0.1:3773', 'abc def'),
    'ws://127.0.0.1:3773/ws?orchestrationProtocol=2&wsTicket=abc%20def');
  assert.equal(socketUrl('https://host.test:9000/', 't'), 'wss://host.test:9000/ws?orchestrationProtocol=2&wsTicket=t');
});

test('no token: the source stays off and never connects', async () => {
  const { src, transport } = live({ token: '' });
  const modes = [];
  src.onModeChange((m) => modes.push(m));
  src.start();
  await flush();
  assert.equal(src.paired, false);
  assert.equal(transport.created.length, 0);
  assert.deepEqual(modes, ['error']);
});

test('a token: connect, subscribe, and go live once the shell synchronises', async () => {
  const { src, transport } = live();
  const modes = [];
  src.onModeChange((m) => modes.push(m));
  src.start();
  await flush();
  const h = transport.last;
  assert.equal(h.frames[0]._tag, 'Request');
  assert.equal(h.frames[0].tag, 'orchestration.subscribeShell');
  assert.equal(h.frames[0].payload.requestCompletionMarker, true, 'without it T3 Code never sends synchronized');
  assert.equal(src.connected, true);
  assert.equal(src.ready, false);
  h.push(snapshot([{ threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' }]));
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'synchronized' }] });
  assert.equal(src.ready, true);
  assert.equal(src.mode, 'live');
  assert.ok(h.frames.some((f) => f._tag === 'Ack'));
});

test('status events come from the shell, deduplicated, and a finished run is reported once', async () => {
  const { src, transport } = live();
  const seen = [];
  const runs = [];
  src.onActivityChange((s) => seen.push(s.state));
  src.onRunCompleted((r) => runs.push(r.runId));
  src.start();
  await flush();
  const h = transport.last;
  const finishedAt = new Date(Date.now() - 100).toISOString();
  h.push(snapshot([{ threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' }]));
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'thread.updated', sequence: 11, thread: { threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' } }] });
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'thread.updated', sequence: 12, thread: { threadId: 'a', title: 'Work', status: 'completed', latestRunId: 'r1', latestRunCompletedAt: finishedAt } }] });
  // The server sending the same update again (a duplicate delta) is not a second completion.
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'thread.updated', sequence: 13, thread: { threadId: 'a', title: 'Work', status: 'completed', latestRunId: 'r1', latestRunCompletedAt: finishedAt } }] });
  assert.deepEqual(seen.slice(0, 2), ['working', 'done']);
  assert.deepEqual(runs, ['r1']);
});

test('a Ping is answered with a Pong', async () => {
  const { src, transport } = live();
  src.start();
  await flush();
  const h = transport.last;
  h.push({ _tag: 'Ping' });
  assert.ok(h.frames.some((f) => f._tag === 'Pong'));
});

test('a refused ticket counts as auth and backs off to the maximum', async () => {
  const clock = fakeClock();
  const transport = { connect: () => Promise.reject(Object.assign(new Error('refused'), { kind: 'auth' })) };
  const src = new LiveStatusSource({ token: 'x', log: () => {}, transport, schedule: clock.schedule, unschedule: clock.unschedule, now: clock.now });
  const modes = [];
  src.onModeChange((m) => modes.push(m));
  src.start();
  await flush();
  assert.equal(modes[modes.length - 1], 'error');
  assert.equal(clock.timers.length, 1);
  assert.equal(clock.timers[0].ms, 30000); // the maximum, immediately
});

test('an ordinary failure backs off from about a second, doubling', async () => {
  const clock = fakeClock();
  const transport = { connect: () => Promise.reject(Object.assign(new Error('nope'), { kind: 'network' })) };
  const delays = [];
  const src = new LiveStatusSource({ token: 'x', log: () => {}, transport, schedule: (fn, ms) => { delays.push(ms); return clock.schedule(fn, ms); }, unschedule: clock.unschedule, now: clock.now });
  src.start();
  await flush();
  await clock.fireNext();
  await flush();
  await clock.fireNext();
  await flush();
  assert.equal(delays.length, 3);
  assert.ok(delays[0] >= 800 && delays[0] <= 1200, `first delay ${delays[0]}`);
  assert.ok(delays[1] >= 1600 && delays[1] <= 2400, `second delay ${delays[1]}`);
  assert.ok(delays[2] >= 3200 && delays[2] <= 4800, `third delay ${delays[2]}`);
});

test('a dropped socket goes not-ready and reconnects', async () => {
  const { src, transport, clock } = live();
  src.start();
  await flush();
  const first = transport.last;
  first.push(snapshot([{ threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' }]));
  first.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'synchronized' }] });
  assert.equal(src.ready, true);
  first.down('went away');
  assert.equal(src.connected, false);
  assert.equal(src.ready, false);
  assert.equal(src.mode, 'error');
  assert.equal(clock.timers.length, 1);
  await clock.fireNext();
  await flush();
  assert.equal(transport.created.length, 2, 'reconnects on a fresh socket');
});

test('stop cancels the retry and closes the socket', async () => {
  const { src, transport, clock } = live();
  src.start();
  await flush();
  transport.last.down();
  assert.equal(clock.timers.length, 1);
  src.stop();
  const before = transport.created.length;
  assert.equal(clock.fireNext(), false); // the timer was cancelled
  assert.equal(transport.created.length, before);
});

// ---- commands (#25) ---------------------------------------------------------------------------

async function readySource(threads = [{ threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' }]) {
  const ctx = live();
  ctx.src.start();
  await flush();
  const h = ctx.transport.last;
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'snapshot', snapshot: { snapshotSequence: 1, threads, archivedThreads: [] } }, { kind: 'synchronized' }] });
  return { ...ctx, h };
}

test('interrupt sends a run.interrupt dispatchCommand for the thread\'s active run', async () => {
  const { src, h } = await readySource();
  const p = src.interrupt({ threadId: 'a' });
  const sent = h.frames[h.frames.length - 1];
  assert.equal(sent._tag, 'Request');
  assert.equal(sent.tag, 'orchestration.dispatchCommand');
  assert.equal(sent.payload.type, 'run.interrupt');
  assert.equal(sent.payload.threadId, 'a');
  assert.equal(sent.payload.runId, 'r1');
  assert.ok(sent.payload.commandId, 'a fresh command id is generated');
  // The server answers the request with a success exit.
  h.push({ _tag: 'Exit', requestId: sent.id, exit: { _tag: 'Success', value: { sequence: 9 } } });
  assert.deepEqual(await p, { sequence: 9 });
});

test('dispatch sends a message.dispatch with the text, a message id and empty attachments', async () => {
  const { src, h } = await readySource();
  const p = src.dispatch({ threadId: 'a', text: 'try again' });
  const sent = h.frames[h.frames.length - 1];
  assert.equal(sent.tag, 'orchestration.dispatchCommand');
  assert.equal(sent.payload.type, 'message.dispatch');
  assert.equal(sent.payload.text, 'try again');
  assert.equal(sent.payload.threadId, 'a');
  assert.ok(sent.payload.messageId);
  assert.deepEqual(sent.payload.attachments, []);
  assert.deepEqual(sent.payload.dispatchMode, { type: 'start_immediately' });
  assert.equal(sent.payload.createdBy, 'user');
  assert.equal(sent.payload.creationSource, 'web');
  h.push({ _tag: 'Exit', requestId: sent.id, exit: { _tag: 'Success', value: { sequence: 10 } } });
  assert.deepEqual(await p, { sequence: 10 });
});

test('dispatch passes a queue or steer mode through, and rejects one the contract lacks', async () => {
  const { src, h } = await readySource();
  const q = src.dispatch({ threadId: 'a', text: 'next', dispatchMode: 'queue_after_active' });
  const sentQ = h.frames[h.frames.length - 1];
  assert.deepEqual(sentQ.payload.dispatchMode, { type: 'queue_after_active' });
  h.push({ _tag: 'Exit', requestId: sentQ.id, exit: { _tag: 'Success', value: { sequence: 11 } } });
  await q;
  const s = src.dispatch({ threadId: 'a', text: 'now', dispatchMode: { type: 'steer_active', targetRunId: 'r1' } });
  const sentS = h.frames[h.frames.length - 1];
  assert.deepEqual(sentS.payload.dispatchMode, { type: 'steer_active', targetRunId: 'r1' });
  h.push({ _tag: 'Exit', requestId: sentS.id, exit: { _tag: 'Success', value: { sequence: 12 } } });
  await s;
  const before = h.frames.length;
  await assert.rejects(() => src.dispatch({ threadId: 'a', text: 'x', dispatchMode: 'later' }), /dispatchMode/);
  assert.equal(h.frames.length, before, 'nothing is sent for an invalid mode');
});

test('dispatch with followUp "queue" sends queue_after_active and no deliveryIntent (#125)', async () => {
  const { src, h } = await readySource();
  const p = src.dispatch({ threadId: 'a', text: 'after this', followUp: 'queue' });
  const sent = h.frames[h.frames.length - 1];
  assert.equal(sent.payload.type, 'message.dispatch');
  assert.deepEqual(sent.payload.dispatchMode, { type: 'queue_after_active' });
  assert.equal('deliveryIntent' in sent.payload, false);
  h.push({ _tag: 'Exit', requestId: sent.id, exit: { _tag: 'Success', value: { sequence: 13 } } });
  assert.deepEqual(await p, { sequence: 13 });
});

test('dispatch with followUp "steer" sends start_immediately with deliveryIntent steer (#125)', async () => {
  const { src, h } = await readySource();
  const p = src.dispatch({ threadId: 'a', text: 'change course', followUp: 'steer' });
  const sent = h.frames[h.frames.length - 1];
  assert.deepEqual(sent.payload.dispatchMode, { type: 'start_immediately' });
  assert.equal(sent.payload.deliveryIntent, 'steer');
  assert.equal(sent.payload.text, 'change course');
  h.push({ _tag: 'Exit', requestId: sent.id, exit: { _tag: 'Success', value: { sequence: 14 } } });
  await p;
});

test('dispatch with a followUp needs a run going on the thread, and a known kind (#125)', async () => {
  const { src, h } = await readySource([
    { threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' },
    { threadId: 'done', title: 'Old', status: 'completed', latestRunId: 'r0' },
  ]);
  const before = h.frames.length;
  await assert.rejects(() => src.dispatch({ threadId: 'done', text: 'x', followUp: 'queue' }), /not running/);
  await assert.rejects(() => src.dispatch({ threadId: 'nobody', text: 'x', followUp: 'steer' }), /not running/);
  await assert.rejects(() => src.dispatch({ threadId: 'a', text: 'x', followUp: 'reply' }), /follow-up/);
  assert.equal(h.frames.length, before, 'nothing is sent');
  // A Reply on the completed thread (no followUp) still goes out as before.
  const p = src.dispatch({ threadId: 'done', text: 'one more thing' });
  const sent = h.frames[h.frames.length - 1];
  assert.deepEqual(sent.payload.dispatchMode, { type: 'start_immediately' });
  assert.equal('deliveryIntent' in sent.payload, false);
  h.push({ _tag: 'Exit', requestId: sent.id, exit: { _tag: 'Success', value: { sequence: 15 } } });
  await p;
});

test('a command refuses when not connected, and dispatch refuses empty text', async () => {
  const { src } = live();
  await assert.rejects(() => src.interrupt({ threadId: 'a' }), /not connected/);
  const ready = await readySource();
  await assert.rejects(() => ready.src.dispatch({ threadId: 'a', text: '   ' }), /empty/);
  await assert.rejects(() => ready.src.interrupt({ threadId: 'idle-thread' }), /nothing is running/);
});

test('a failed command exit rejects the promise with its tag', async () => {
  const { src, h } = await readySource();
  const p = src.interrupt({ threadId: 'a' });
  const sent = h.frames[h.frames.length - 1];
  h.push({ _tag: 'Exit', requestId: sent.id, exit: { _tag: 'Failure', cause: [{ _tag: 'ThreadNotFound' }] } });
  await assert.rejects(() => p, /ThreadNotFound/);
});

test('a stream that ends with a failure exits and reconnects, naming the failure', async () => {
  const { src, transport, clock } = live();
  src.start();
  await flush();
  const logs = [];
  src.log = (m) => logs.push(m);
  transport.last.push({ _tag: 'Exit', requestId: 1, exit: { _tag: 'Failure', cause: [{ _tag: 'EnvironmentAuthInvalidError' }] } });
  assert.equal(src.connected, false);
  assert.ok(logs.some((l) => l.includes('EnvironmentAuthInvalidError')));
  assert.equal(clock.timers.length, 1);
});

// ---- fallback ---------------------------------------------------------------------------------

// A stand-in for the poller: the test sets its activity and mode directly.
function fakePoller() {
  const { EventEmitter } = require('node:events');
  const e = new EventEmitter();
  return {
    mode: 'live',
    latestTitle: '',
    start() {}, stop() {}, setInterval() {},
    onActivityChange: (h) => { e.on('activity', h); return () => e.off('activity', h); },
    onRunCompleted: (h) => { e.on('run', h); return () => e.off('run', h); },
    onModeChange: (h) => { e.on('mode', h); return () => e.off('mode', h); },
    onSnoozeChange: (h) => { e.on('snooze', h); return () => e.off('snooze', h); },
    setActivity(s) { e.emit('activity', s); },
    setMode(m) { this.mode = m; e.emit('mode', m); },
    setSnooze(s) { e.emit('snooze', s); },
  };
}

test('preferLive keeps the polled status when the live one is idle but the poller is not', () => {
  assert.deepEqual(preferLive({ state: 'idle' }, { state: 'working' }), { state: 'working' });
  assert.deepEqual(preferLive({ state: 'done' }, { state: 'working' }), { state: 'done' });
  assert.deepEqual(preferLive(null, { state: 'working' }), { state: 'working' });
});

test('with no live source the fallback is just the poller', () => {
  const poller = fakePoller();
  const src = new FallbackStatusSource({ poller, live: null, log: () => {} });
  const seen = [];
  src.onActivityChange((s) => seen.push(s.state));
  src.start();
  poller.setActivity({ state: 'working', title: 't', key: 'working:t' });
  assert.deepEqual(seen, ['working']);
  assert.equal(src.paired, false);
  assert.equal(src.liveState.phase, 'off');
});

test('while the live source is connected its status wins; when it drops, the polled one does', () => {
  const poller = fakePoller();
  const { src: liveSrc, transport } = live();
  const src = new FallbackStatusSource({ poller, live: liveSrc, log: () => {} });
  const phases = [];
  src.onSourceChange((s) => phases.push(s.phase));
  src.start();
  poller.setActivity({ state: 'working', title: 'poll', key: 'working:poll', threadId: 'p' });
  return (async () => {
    await flush();
    const h = transport.last;
    h.push(snapshot([{ threadId: 'a', title: 'live', status: 'running', activeRunId: 'r1' }]));
    h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'synchronized' }] });
    assert.equal(src.connected, true);
    assert.equal(src.lastActivity.threadId, 'a'); // the live thread, not the polled one
    assert.equal(src.source, 'live');
    h.down();
    assert.equal(src.connected, false);
    assert.equal(src.source, 'poll');
    assert.equal(src.lastActivity.threadId, 'p'); // back to the poller's status
    assert.ok(phases.includes('connected'));
  })();
});

// Snooze (#111): the live source reports a thread that went to sleep or woke, and sets a timer for
// the earliest snoozedUntil so a passing timer is noticed without a frame from the shell.
test('snooze: a thread going to sleep and waking is reported once, and a timer is set', async () => {
  let now = Date.now();
  const { src, transport, clock } = live({ now: () => now });
  const events = [];
  src.onSnoozeChange((e) => events.push(e));
  src.start();
  await flush();
  const h = transport.last;
  const until = new Date(now + 3600000).toISOString();
  const snoozedAt = new Date(now - 1000).toISOString();
  h.push(snapshot([{ threadId: 'a', title: 'Sleepy', status: 'idle', latestRunId: 'ra', latestRunCompletedAt: snoozedAt, snoozedUntil: until, snoozedAt }]));
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'synchronized' }] });
  assert.equal(events.length, 1);
  assert.equal(events[0].threadId, 'a');
  assert.equal(events[0].asleep, true);
  assert.ok(events[0].run && events[0].run.runId === 'ra');
  // A timer is set for the earliest snooze (about an hour out).
  const timer = clock.timers.find((t) => !t.cancelled && t.ms > 3000000);
  assert.ok(timer, 'a wake timer was scheduled');

  // The timer fires: the thread wakes, and one wake event comes out, with the timer as when.
  now = Date.parse(until) + 1000;
  timer.cancelled = true; // a real timer is spent once it fires
  timer.fn();
  const wake = events.find((e) => e.asleep === false && e.wokeAt);
  assert.ok(wake);
  assert.equal(wake.wokeAt, until);
  assert.equal(wake.seen, false);
  // No more wake timers: nothing is still snoozed.
  assert.equal(clock.timers.filter((t) => !t.cancelled && t.ms > 3000000).length, 0);
});

test('snooze: a hand-raise wakes it straight away, at its own time', async () => {
  const { src, transport, clock } = live();
  const events = [];
  src.onSnoozeChange((e) => events.push(e));
  src.start();
  await flush();
  const h = transport.last;
  const now = Date.now();
  const until = new Date(now + 3600000).toISOString();
  const snoozedAt = new Date(now - 1000).toISOString();
  h.push(snapshot([{ threadId: 'a', title: 'Sleepy', status: 'running', activeRunId: 'ra', snoozedUntil: until, snoozedAt }]));
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'synchronized' }] });
  // A fresh failure raises its hand: the thread wakes now, before its timer.
  const failedAt = new Date(now + 500).toISOString();
  h.push({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'thread.updated', sequence: 3, thread: {
    threadId: 'a', title: 'Sleepy', status: 'failed', latestRunId: 'ra', latestRunCompletedAt: failedAt, snoozedUntil: until, snoozedAt,
  } }] });
  const wake = events.find((e) => e.asleep === false && e.wokeAt === failedAt);
  assert.ok(wake);
  assert.equal(wake.run.status, 'failed');
  void clock;
});

test('preferLive carries the polled thought onto a live working status (#195)', () => {
  const polled = { state: 'working', title: 'p', live: { state: 'working', threadId: 'a', thought: 'A fresh step', thoughtAt: 5 } };
  const liveWorking = { state: 'working', title: 'a', live: { state: 'working', threadId: 'a' } };
  const got = preferLive(liveWorking, polled);
  assert.equal(got.live.thought, 'A fresh step');
  assert.equal(got.live.thoughtAt, 5);
  assert.equal(liveWorking.live.thought, undefined, 'the input is not mutated');
  // A different thread, or no thought polled: nothing is copied.
  assert.equal(preferLive({ state: 'working', live: { state: 'working', threadId: 'b' } }, polled).live.thought, undefined);
  assert.equal(preferLive(liveWorking, { state: 'working', live: { state: 'working', threadId: 'a' } }).live.thought, undefined);
  // A live waiting status keeps no thought (its card says "Needs your input").
  const liveWaiting = { state: 'waiting', live: { state: 'waiting', threadId: 'a' } };
  assert.equal(preferLive(liveWaiting, polled).live.thought, undefined);
  // The polled status with no live card: just the polled status.
  assert.equal(preferLive(null, polled), polled);
});
