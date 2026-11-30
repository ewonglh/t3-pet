'use strict';
// Hand-written frames in the shapes docs/live-data.md records (#24): no socket, no T3 Code, no
// secret. The point is that the wire shapes and the mapping to the pet's status are pinned down.
const test = require('node:test');
const assert = require('node:assert/strict');
const F = require('../src/status/ws-frames');

const iso = (msAgo) => new Date(Date.now() - msAgo).toISOString();

test('a request frame carries the tag, payload, empty headers and an id', () => {
  const f = F.requestFrame(7, F.TAGS.subscribeShell, {});
  assert.deepEqual(f, { _tag: 'Request', id: '7', tag: 'orchestration.subscribeShell', payload: {}, headers: [] });
  assert.equal(F.encode(f), JSON.stringify(f));
});

test('the keepalive and acknowledgement frames match the wire shapes', () => {
  assert.deepEqual(F.pingFrame(), { _tag: 'Ping' });
  assert.deepEqual(F.pongFrame(), { _tag: 'Pong' });
  assert.deepEqual(F.ackFrame(3), { _tag: 'Ack', requestId: '3' });
  assert.deepEqual(F.interruptFrame(3), { _tag: 'Interrupt', requestId: '3' });
  assert.deepEqual(F.eofFrame(), { _tag: 'Eof' });
});

test('decodeFrame ignores anything that is not a tagged JSON object', () => {
  assert.equal(F.decodeFrame('not json'), null);
  assert.equal(F.decodeFrame('[1,2]'), null);
  assert.equal(F.decodeFrame('42'), null);
  assert.equal(F.decodeFrame('{"noTag":true}'), null);
  assert.deepEqual(F.decodeFrame('{"_tag":"Pong"}'), { _tag: 'Pong' });
});

test('classify sorts a Chunk, Exit, Defect and Ping; unknown tags are "other"', () => {
  assert.deepEqual(F.classify({ _tag: 'Chunk', requestId: 1, values: [{ kind: 'synchronized' }] }),
    { type: 'chunk', requestId: '1', values: [{ kind: 'synchronized' }] });
  assert.equal(F.classify({ _tag: 'Exit', requestId: 1, exit: { _tag: 'Success', value: { sequence: 3 } } }).type, 'exit');
  assert.equal(F.classify({ _tag: 'Defect', requestId: 1 }).type, 'defect');
  assert.equal(F.classify({ _tag: 'Ping' }).type, 'ping');
  assert.equal(F.classify({ _tag: 'Request', id: 9, tag: 'x' }).type, 'other');
});

test('exitValue and exitFailed read a success and a failure exit', () => {
  assert.deepEqual(F.exitValue({ _tag: 'Success', value: { sequence: 5 } }), { sequence: 5 });
  assert.equal(F.exitFailed({ _tag: 'Failure', cause: [{ _tag: 'EnvironmentAuthInvalidError' }] }), true);
  assert.equal(F.exitFailed({ _tag: 'Success', value: null }), false);
  assert.equal(F.failureTag({ _tag: 'Failure', cause: [{ _tag: 'Sequential', left: { _tag: 'EnvironmentAuthInvalidError' } }] }),
    'EnvironmentAuthInvalidError');
});

test('readTicket accepts a bare, an Exit-wrapped and a doubly wrapped ticket', () => {
  assert.deepEqual(F.readTicket({ ticket: 't1', expiresAt: 'soon' }), { ticket: 't1', expiresAt: 'soon' });
  assert.deepEqual(F.readTicket({ _tag: 'Success', value: { ticket: 't2' } }), { ticket: 't2', expiresAt: null });
  assert.deepEqual(F.readTicket({ _tag: 'Success', value: { value: { ticket: 't3' } } }), { ticket: 't3', expiresAt: null });
  assert.equal(F.readTicket({ nothing: true }), null);
  assert.equal(F.readTicket(null), null);
});

test('isSettled follows the poller: settled more recently than un-settled', () => {
  const t = (s) => ({ settledAt: s });
  assert.equal(F.isSettled({}), false);
  assert.equal(F.isSettled(t('2026-11-01T00:00:00Z')), true);
  assert.equal(F.isSettled({ settledAt: '2026-11-01T00:00:00Z', unsettledAt: '2026-11-02T00:00:00Z' }), false);
  assert.equal(F.isSettled({ settledAt: '2026-11-03T00:00:00Z', unsettledAt: '2026-11-02T00:00:00Z' }), true);
});

test('threadOf reads the fields the pet uses, with defaults for anything missing', () => {
  const t = F.threadOf({
    threadId: 'th-1', title: 'Fix login', status: 'running', activeRunId: 'r1',
    latestRunCompletedAt: '2026-11-29T10:00:00Z', pendingRuntimeRequest: { id: 'q' },
  });
  assert.equal(t.threadId, 'th-1');
  assert.equal(t.runId, 'r1');
  assert.equal(t.waiting, true);
  assert.equal(t.status, 'running');
  assert.ok(t.completedAt > 0);
  const empty = F.threadOf({});
  assert.equal(empty.threadId, '');
  assert.equal(empty.status, 'idle');
  assert.equal(empty.completedAt, 0);
});

test('isLive skips archived, deleted, settled and subagent threads', () => {
  const base = { threadId: 'a', archived: false, deleted: false, settled: false, parent: null };
  assert.equal(F.isLive(base), true);
  assert.equal(F.isLive({ ...base, archived: true }), false);
  assert.equal(F.isLive({ ...base, settled: true }), false);
  assert.equal(F.isLive({ ...base, parent: 'p' }), false);
});

// ---- the model ------------------------------------------------------------------------------

function model() {
  const m = new F.ShellModel();
  m.apply({
    kind: 'snapshot',
    snapshot: {
      schemaVersion: 2, snapshotSequence: 100,
      threads: [
        { threadId: 'a', title: 'Build the parser', status: 'running', activeRunId: 'ra' },
        { threadId: 'b', title: 'Write the docs', status: 'idle' },
        { threadId: 'c', title: 'Old and settled', status: 'completed', latestRunId: 'rc', latestRunCompletedAt: iso(60000), settledAt: iso(1000) },
        { threadId: 'd', title: 'Archived thread', status: 'running', archivedAt: iso(1000) },
      ],
      archivedThreads: [],
    },
  });
  return m;
}

test('a snapshot sets the shell, and activity follows waiting > done > working > idle', () => {
  const m = model();
  assert.equal(m.synchronized, false);
  assert.equal(m.activity().state, 'working');
  assert.equal(m.activity().threadId, 'a');
  const live = m.activity().live;
  assert.equal(live.state, 'working');
  assert.deepEqual(live.threadIds, ['a']);
});

test('waiting on you outranks everything and points the live card at that thread', () => {
  const m = model();
  const finished = m.apply({
    kind: 'thread.updated', sequence: 101,
    thread: { threadId: 'b', title: 'Write the docs', status: 'running', activeRunId: 'rb', pendingRuntimeRequest: { kind: 'approval' } },
  });
  assert.equal(finished, null);
  const s = m.activity();
  assert.equal(s.state, 'waiting');
  assert.equal(s.threadId, 'b');
  assert.equal(s.live.state, 'waiting');
  assert.equal(s.live.more, 1); // thread a is also running
  assert.deepEqual(s.live.threadIds.sort(), ['a', 'b']);
});

test('a thread update that finishes a run reports it once, with a card-shaped record', () => {
  const m = model();
  const done = m.apply({
    kind: 'thread.updated', sequence: 102,
    thread: { threadId: 'a', title: 'Build the parser', status: 'completed', latestRunId: 'ra', latestRunCompletedAt: iso(200) },
  });
  assert.equal(done.runId, 'ra');
  assert.equal(done.threadId, 'a');
  assert.equal(done.status, 'completed');
  assert.equal(done.title, 'Build the parser');
  assert.equal(done.snippet, '');
  // The same thread re-sent does not report the run twice.
  assert.equal(m.apply({ kind: 'thread.updated', sequence: 103, thread: { threadId: 'a', title: 'Build the parser', status: 'completed', latestRunId: 'ra', latestRunCompletedAt: done.completedAt && new Date(done.completedAt).toISOString() } }), null);
  assert.equal(m.activity().state, 'done');
});

test('interrupted and cancelled runs end without a card, and settled threads are ignored', () => {
  const m = model();
  assert.equal(m.apply({ kind: 'thread.updated', sequence: 104, thread: { threadId: 'a', title: 'x', status: 'cancelled', latestRunId: 'ra', latestRunCompletedAt: iso(10) } }), null);
  assert.equal(m.apply({ kind: 'thread.updated', sequence: 105, thread: { threadId: 'a', title: 'x', status: 'completed', latestRunId: 'ra', latestRunCompletedAt: iso(10), settledAt: iso(5) } }), null);
  assert.equal(m.activity().state, 'idle');
});

test('a removed thread leaves the shell and the status', () => {
  const m = model();
  m.apply({ kind: 'thread.removed', sequence: 106, location: 'active', threadId: 'a' });
  assert.equal(m.get('a'), null);
  assert.equal(m.activity().state, 'idle');
});

test('synchronized marks the end of the catch-up; project and unknown items are ignored', () => {
  const m = model();
  assert.equal(m.apply({ kind: 'project.updated', project: {} }), null);
  assert.equal(m.apply({ kind: 'something.new' }), null);
  m.apply({ kind: 'synchronized' });
  assert.equal(m.synchronized, true);
});

test('a later snapshot replaces the shell rather than merging into it', () => {
  const m = model();
  m.apply({ kind: 'snapshot', snapshot: { snapshotSequence: 200, threads: [{ threadId: 'z', title: 'Only one', status: 'running', activeRunId: 'rz' }], archivedThreads: [] } });
  assert.equal(m.get('a'), null);
  assert.equal(m.activity().threadId, 'z');
  assert.equal(m.sequence, 200);
});

test('subagents are folded into their parent and never become the live thread', () => {
  const m = new F.ShellModel();
  m.apply({ kind: 'snapshot', snapshot: { threads: [
    { threadId: 'p', title: 'Parent', status: 'idle' },
    { threadId: 'c1', title: 'Child', status: 'running', activeRunId: 'rc', parentThreadId: 'p' },
  ], archivedThreads: [] } });
  assert.equal(m.activity().state, 'idle'); // the child's run does not lift the parent on its own
  assert.equal(m.liveThreads().length, 1); // only the parent is a top-level thread
});

// ---- commands (#25) -------------------------------------------------------------------------

test('interruptCommand builds run.interrupt with the required fields, and optional ones only when set', () => {
  assert.deepEqual(F.interruptCommand({ commandId: 'c1', threadId: 'th', runId: 'r1' }),
    { type: 'run.interrupt', commandId: 'c1', threadId: 'th', runId: 'r1' });
  assert.deepEqual(F.interruptCommand({ commandId: 'c1', threadId: 'th', runId: 'r1', reason: 'user', holdQueue: true }),
    { type: 'run.interrupt', commandId: 'c1', threadId: 'th', runId: 'r1', reason: 'user', holdQueue: true });
  // An empty reason and a non-boolean holdQueue are left out, not sent as junk.
  const f = F.interruptCommand({ commandId: 'c', threadId: 't', runId: 'r', reason: '', holdQueue: 'yes' });
  assert.equal('reason' in f, false);
  assert.equal('holdQueue' in f, false);
});

test('messageDispatchCommand fills the required fields with the values T3\'s web client sends', () => {
  const cmd = F.messageDispatchCommand({ commandId: 'c', threadId: 'th', messageId: 'm', text: 'hello' });
  // The whole frame, so a new or renamed field shows up here.
  assert.deepEqual(cmd, {
    type: 'message.dispatch',
    commandId: 'c',
    threadId: 'th',
    messageId: 'm',
    text: 'hello',
    attachments: [],
    createdBy: 'user',
    creationSource: 'web',
    dispatchMode: { type: 'start_immediately' },
  });
  // An override wins; a non-array attachments becomes [].
  const o = F.messageDispatchCommand({ commandId: 'c', threadId: 't', messageId: 'm', text: 'x', attachments: 'no', createdBy: 'agent', creationSource: 'mcp' });
  assert.deepEqual(o.attachments, []);
  assert.equal(o.createdBy, 'agent');
  assert.equal(o.creationSource, 'mcp');
});

test('messageDispatchCommand always sends a valid dispatchMode', () => {
  const base = { commandId: 'c', threadId: 't', messageId: 'm', text: 'x' };
  const valid = ['start_immediately', 'queue_after_active', 'steer_active'];
  const inputs = [
    undefined, null, 'start_immediately', 'queue_after_active',
    { type: 'start_immediately' }, { type: 'queue_after_active' },
    { type: 'steer_active', targetRunId: 'r1' },
  ];
  for (const dispatchMode of inputs) {
    const cmd = F.messageDispatchCommand({ ...base, dispatchMode });
    assert.ok(cmd.dispatchMode && valid.includes(cmd.dispatchMode.type), `dispatchMode present for ${JSON.stringify(dispatchMode)}`);
  }
  // No argument at all still builds a command with one.
  assert.deepEqual(F.messageDispatchCommand().dispatchMode, { type: 'start_immediately' });
  // The default is a copy: changing one command must not change the next.
  const a = F.messageDispatchCommand(base);
  a.dispatchMode.type = 'queue_after_active';
  assert.equal(F.messageDispatchCommand(base).dispatchMode.type, 'start_immediately');
  assert.equal(F.DEFAULT_DISPATCH_MODE.type, 'start_immediately');
});

test('messageDispatchCommand accepts the queue and steer modes #125 needs', () => {
  const base = { commandId: 'c', threadId: 't', messageId: 'm', text: 'x' };
  assert.deepEqual(F.messageDispatchCommand({ ...base, dispatchMode: 'queue_after_active' }).dispatchMode, { type: 'queue_after_active' });
  assert.deepEqual(
    F.messageDispatchCommand({ ...base, dispatchMode: { type: 'steer_active', targetRunId: 'run-1', extra: 1 } }).dispatchMode,
    { type: 'steer_active', targetRunId: 'run-1' },
  );
});

test('messageDispatchCommand refuses values the contract does not have', () => {
  const base = { commandId: 'c', threadId: 't', messageId: 'm', text: 'x' };
  assert.throws(() => F.messageDispatchCommand({ ...base, dispatchMode: { type: 'steer_active' } }), /targetRunId/);
  assert.throws(() => F.messageDispatchCommand({ ...base, dispatchMode: { type: 'steer_active', targetRunId: '' } }), /targetRunId/);
  assert.throws(() => F.messageDispatchCommand({ ...base, dispatchMode: 'later' }), /dispatchMode/);
  assert.throws(() => F.messageDispatchCommand({ ...base, dispatchMode: {} }), /dispatchMode/);
  assert.throws(() => F.messageDispatchCommand({ ...base, creationSource: 'desktop' }), /creationSource/);
  assert.throws(() => F.messageDispatchCommand({ ...base, createdBy: 'robot' }), /createdBy/);
});

test('dispatchRequestFrame wraps a command as dispatchCommand', () => {
  const f = F.dispatchRequestFrame(9, { type: 'run.interrupt', commandId: 'c', threadId: 't', runId: 'r' });
  assert.equal(f._tag, 'Request');
  assert.equal(f.id, '9');
  assert.equal(f.tag, 'orchestration.dispatchCommand');
  assert.equal(f.payload.type, 'run.interrupt');
});

test('activeRunId returns the active run only while the thread is doing a live run', () => {
  const m = new F.ShellModel();
  m.apply({ kind: 'snapshot', snapshot: { threads: [
    { threadId: 'a', title: 'Run', status: 'running', activeRunId: 'ra' },
    { threadId: 'b', title: 'Done', status: 'completed', latestRunId: 'rb' },
  ], archivedThreads: [] } });
  assert.equal(m.activeRunId('a'), 'ra');
  assert.equal(m.activeRunId('b'), null);
  assert.equal(m.activeRunId('missing'), null);
});
