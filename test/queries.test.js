'use strict';
// Builds a throwaway in-memory database with just the columns the queries use, so no real T3
// data is read.
const test = require('node:test');
const assert = require('node:assert/strict');
const { DatabaseSync } = require('node:sqlite');
const { computeStatus, finishedRuns, latestTitle, snoozeState } = require('../src/status/queries');

const NOW = Date.parse('2026-11-25T10:00:00Z');
const iso = (msAgo) => new Date(NOW - msAgo).toISOString();

function makeDb() {
  const db = new DatabaseSync(':memory:');
  db.exec(`
    CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT);
    CREATE TABLE orchestration_v2_projection_runs (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
    CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id TEXT, created_at TEXT, status TEXT);
    CREATE TABLE orchestration_v2_projection_turn_items (turn_item_id TEXT PRIMARY KEY, thread_id TEXT, run_id TEXT, ordinal INTEGER, type TEXT, status TEXT, updated_at TEXT, payload_json TEXT);
  `);
  db.prepare('INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES (?, ?)').run('th-1', 'Fix login redirect');
  return db;
}
const run = (db, id, status, requestedAgo, completedAgo) =>
  db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)')
    .run(id, 'th-1', status, iso(requestedAgo), completedAgo == null ? null : iso(completedAgo));

test('idle has no thread id', () => {
  const s = computeStatus(makeDb(), NOW);
  assert.equal(s.state, 'idle');
  assert.equal(s.threadId, undefined);
});

test('working carries the thread id', () => {
  const db = makeDb();
  run(db, 'r1', 'running', 5000, null);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'working');
  assert.equal(s.threadId, 'th-1');
  assert.equal(s.title, 'Fix login redirect');
});

test('a run that just completed is done, with its thread id', () => {
  const db = makeDb();
  run(db, 'r1', 'completed', 60000, 2000);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'done');
  assert.equal(s.threadId, 'th-1');
});

test('a run that just failed is an error, with its thread id', () => {
  const db = makeDb();
  run(db, 'r1', 'failed', 60000, 1000);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'error');
  assert.equal(s.threadId, 'th-1');
});

test('waiting needs a pending request on a thread with a running run', () => {
  const db = makeDb();
  run(db, 'r1', 'running', 5000, null);
  db.prepare('INSERT INTO orchestration_v2_projection_runtime_requests VALUES (?, ?, ?)').run('th-1', iso(1000), 'pending');
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'waiting');
  assert.equal(s.threadId, 'th-1');
});

test('an old completed run is idle again', () => {
  const db = makeDb();
  run(db, 'r1', 'completed', 600000, 300000);
  assert.equal(computeStatus(db, NOW).state, 'idle');
});

test('live: the running thread, kept while a finished run flashes done', () => {
  const db = makeDb();
  db.prepare('INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES (?, ?)').run('th-2', 'Write docs');
  run(db, 'r1', 'completed', 60000, 2000); // th-1 just finished: the pet shows done
  db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)').run('r2', 'th-2', 'running', iso(5000), null);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'done');
  assert.deepEqual(s.live, { state: 'working', title: 'Write docs', threadId: 'th-2', more: 0, threadIds: ['th-2'], subagents: 0 });
});

test('live: waiting comes first, and other active threads are counted once each', () => {
  const db = makeDb();
  db.prepare('INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES (?, ?)').run('th-2', 'Write docs');
  run(db, 'r1', 'running', 9000, null);
  db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)').run('r2', 'th-2', 'running', iso(5000), null);
  db.prepare('INSERT INTO orchestration_v2_projection_runtime_requests VALUES (?, ?, ?)').run('th-1', iso(1000), 'pending');
  const s = computeStatus(db, NOW);
  assert.deepEqual(s.live, { state: 'waiting', title: 'Fix login redirect', threadId: 'th-1', more: 1, threadIds: ['th-1', 'th-2'], subagents: 0 });
  assert.equal(computeStatus(makeDb(), NOW).live, null);
});

// th-1 (the parent) started a subagent whose thread is sub-1.
function withSubagent(db, { status = 'running', startedAgo = 4000, completedAgo = null } = {}) {
  db.exec(`
    CREATE TABLE IF NOT EXISTS orchestration_v2_projection_subagents (subagent_id TEXT, thread_id TEXT, child_thread_id TEXT, status TEXT, started_at TEXT, completed_at TEXT);
    CREATE TABLE IF NOT EXISTS orchestration_v2_projection_messages (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);
  `);
  db.prepare('INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES (?, ?)').run('sub-1', 'Subagent task');
  db.prepare('INSERT INTO orchestration_v2_projection_subagents VALUES (?, ?, ?, ?, ?, ?)')
    .run('s1', 'th-1', 'sub-1', status, iso(startedAgo), completedAgo == null ? null : iso(completedAgo));
  return db;
}
const subRun = (db, id, status, requestedAgo, completedAgo) =>
  db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)')
    .run(id, 'sub-1', status, iso(requestedAgo), completedAgo == null ? null : iso(completedAgo));

test('subagents: the parent stays working while its subagent runs, and the subagent is not live', () => {
  const db = withSubagent(makeDb());
  run(db, 'r1', 'completed', 60000, 50000); // the parent's turn ended long enough ago: no done flash
  subRun(db, 'r2', 'running', 4000, null);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'working');
  assert.equal(s.threadId, 'th-1');
  assert.deepEqual(s.live, { state: 'working', title: 'Fix login redirect', threadId: 'th-1', more: 0, threadIds: ['th-1'], subagents: 1 });
});

test('subagents: a finished subagent run is no card and no done flash', () => {
  const db = withSubagent(makeDb(), { status: 'completed', completedAgo: 2000 });
  run(db, 'r1', 'completed', 60000, 50000);
  subRun(db, 'r2', 'completed', 9000, 2000);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'idle'); // not "done": the subagent finishing is not the parent finishing
  assert.deepEqual(finishedRuns(db, NOW).map((r) => r.runId), ['r1']);
});

test('subagents: finished, failed or stale subagents do not keep the parent working', () => {
  for (const opts of [{ status: 'completed', completedAgo: 1000 }, { status: 'interrupted', completedAgo: 1000 }, { startedAgo: 7 * 60 * 60 * 1000 }]) {
    const db = withSubagent(makeDb(), opts);
    run(db, 'r1', 'completed', 60000, 50000);
    assert.equal(computeStatus(db, NOW).state, 'idle', JSON.stringify(opts));
  }
});

test('subagents: one waiting on you still shows, since it is answered in its own thread', () => {
  const db = withSubagent(makeDb());
  subRun(db, 'r2', 'running', 4000, null);
  db.prepare('INSERT INTO orchestration_v2_projection_runtime_requests VALUES (?, ?, ?)').run('sub-1', iso(1000), 'pending');
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'waiting');
  assert.equal(s.live.threadId, 'sub-1');
  assert.deepEqual(s.live.threadIds, ['sub-1', 'th-1']);
});

// Settled threads: T3 stores settledAt / unsettledAt inside threads.payload_json. A thread settled
// more recently than it was un-settled is settled, and must not become a card, a done flash or the
// live card. This schema has payload_json, so the filter is active.
function makeSettledDb() {
  const db = new DatabaseSync(':memory:');
  db.exec(`
    CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
    CREATE TABLE orchestration_v2_projection_runs (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
    CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id TEXT, created_at TEXT, status TEXT);
    CREATE TABLE orchestration_v2_projection_messages (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);
  `);
  return db;
}
const addSettledThread = (db, id, title, { settledAgo = null, unsettledAgo = null } = {}) =>
  db.prepare('INSERT INTO orchestration_v2_projection_threads (thread_id, title, payload_json) VALUES (?, ?, ?)').run(
    id, title, JSON.stringify({
      settledAt: settledAgo == null ? null : iso(settledAgo),
      unsettledAt: unsettledAgo == null ? null : iso(unsettledAgo),
    }));
const runOn = (db, id, thread, status, requestedAgo, completedAgo) =>
  db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)')
    .run(id, thread, status, iso(requestedAgo), completedAgo == null ? null : iso(completedAgo));

test('settled: a settled thread\'s finished run is no card', () => {
  const db = makeSettledDb();
  addSettledThread(db, 'th-settled', 'Old work', { settledAgo: 1000 });
  addSettledThread(db, 'th-active', 'Live work');
  runOn(db, 'r1', 'th-settled', 'completed', 60000, 2000);
  runOn(db, 'r2', 'th-active', 'completed', 60000, 3000);
  const ids = finishedRuns(db, NOW).map((r) => r.runId);
  assert.deepEqual(ids, ['r2']);
});

test('settled: a thread un-settled after settling is active again', () => {
  const db = makeSettledDb();
  addSettledThread(db, 'th-1', 'Fix login redirect', { settledAgo: 90000, unsettledAgo: 1000 });
  runOn(db, 'r1', 'th-1', 'completed', 60000, 2000);
  assert.deepEqual(finishedRuns(db, NOW).map((r) => r.runId), ['r1']);
});

test('settled: a settled thread with a stale running row is not the live card', () => {
  const db = makeSettledDb();
  addSettledThread(db, 'th-1', 'Fix login redirect', { settledAgo: 1000 });
  runOn(db, 'r1', 'th-1', 'running', 5000, null);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'idle');
  assert.equal(s.live, null);
});

test('settled: latestTitle skips settled threads', () => {
  const db = makeSettledDb();
  addSettledThread(db, 'th-1', 'Older active', {});
  addSettledThread(db, 'th-2', 'Newer but settled', { settledAgo: 1000 });
  assert.equal(latestTitle(db), 'Older active');
});

// Snoozed threads (#111): T3 stores snoozedUntil / snoozedAt (and lastVisitedAt) in payload_json,
// as it does settledAt. An asleep thread is hidden like a settled one; a hand-raise wakes it.
function makeSnoozeDb() {
  const db = new DatabaseSync(':memory:');
  db.exec(`
    CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
    CREATE TABLE orchestration_v2_projection_runs (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
    CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id TEXT, created_at TEXT, status TEXT, kind TEXT);
    CREATE TABLE orchestration_v2_projection_messages (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);
  `);
  return db;
}
const addSnoozeThread = (db, id, title, payload = {}) =>
  db.prepare('INSERT INTO orchestration_v2_projection_threads (thread_id, title, payload_json) VALUES (?, ?, ?)').run(id, title, JSON.stringify(payload));
const later = (ms) => new Date(NOW + ms).toISOString();

test('snooze: an asleep thread is not a card, nor the live card', () => {
  const db = makeSnoozeDb();
  addSnoozeThread(db, 'th-sleep', 'Asleep', { snoozedUntil: later(3600000), snoozedAt: iso(1000) });
  addSnoozeThread(db, 'th-awake', 'Awake', {});
  runOn(db, 'r1', 'th-sleep', 'running', 5000, null); // a stale running row
  runOn(db, 'r2', 'th-sleep', 'completed', 60000, 2000);
  runOn(db, 'r3', 'th-awake', 'completed', 60000, 3000);
  assert.deepEqual(finishedRuns(db, NOW).map((r) => r.runId), ['r3']);
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'done');
  assert.equal(s.threadId, 'th-awake');
  assert.deepEqual(s.live, null);
});

test('snooze: a passed timer wakes it, so its card is back', () => {
  const db = makeSnoozeDb();
  addSnoozeThread(db, 'th-1', 'Woke', { snoozedUntil: iso(1000), snoozedAt: iso(90000) });
  runOn(db, 'r1', 'th-1', 'completed', 60000, 2000);
  assert.deepEqual(finishedRuns(db, NOW).map((r) => r.runId), ['r1']);
});

test('snooze: a pending approval raises its hand early and shows at once', () => {
  const db = makeSnoozeDb();
  addSnoozeThread(db, 'th-1', 'Approval', { snoozedUntil: later(3600000), snoozedAt: iso(90000) });
  runOn(db, 'r1', 'th-1', 'running', 5000, null);
  db.prepare('INSERT INTO orchestration_v2_projection_runtime_requests VALUES (?, ?, ?, ?)').run('th-1', iso(1000), 'pending', 'command');
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'waiting');
  assert.equal(s.live.threadId, 'th-1');
});

test('snooze: a completed run does not wake it', () => {
  const db = makeSnoozeDb();
  addSnoozeThread(db, 'th-1', 'Still asleep', { snoozedUntil: later(3600000), snoozedAt: iso(90000) });
  runOn(db, 'r1', 'th-1', 'completed', 50000, 2000);
  assert.deepEqual(finishedRuns(db, NOW).map((r) => r.runId), []);
});

test('snooze: snoozeState reports asleep, woken and the run to show', () => {
  const db = makeSnoozeDb();
  addSnoozeThread(db, 'th-1', 'Asleep', { snoozedUntil: later(3600000), snoozedAt: iso(90000), lastVisitedAt: iso(1800000) });
  runOn(db, 'r1', 'th-1', 'completed', 60000, 2000);
  const [t] = snoozeState(db, NOW);
  assert.equal(t.threadId, 'th-1');
  assert.equal(t.state.asleep, true);
  assert.equal(t.title, 'Asleep');
  assert.equal(t.run.runId, 'r1');
  assert.equal(t.run.status, 'completed');
  // A wake the user has already visited in T3 is 'seen', so the card comes back without a chip.
  addSnoozeThread(db, 'th-2', 'Woke and seen', { snoozedUntil: later(3600000), snoozedAt: iso(90000), lastVisitedAt: later(1000) });
  runOn(db, 'r2', 'th-2', 'failed', 60000, 2000);
  db.prepare('INSERT INTO orchestration_v2_projection_runtime_requests VALUES (?, ?, ?, ?)').run('th-2', later(500), 'pending', 'command');
  const two = snoozeState(db, NOW);
  const woke = two.find((x) => x.threadId === 'th-2');
  assert.equal(woke.state.asleep, false);
  assert.equal(woke.state.chip, false);
});

// ---- the live card's thought (#195) -------------------------------------------------------------
// Synthetic turn items only: a reasoning row carries its text in payload_json.$.text, and updated_at
// is when it was written. No real T3 row is read by any of this.
let nextItem = 0;
function reasoning(db, runId, ordinal, text, writtenAgo, threadId = 'th-1') {
  db.prepare('INSERT INTO orchestration_v2_projection_turn_items VALUES (?, ?, ?, ?, ?, ?, ?, ?)').run(
    `i${++nextItem}`, threadId, runId, ordinal, 'reasoning', 'completed', iso(writtenAgo), JSON.stringify({ text }));
}
const otherItem = (db, runId, ordinal, type, text, writtenAgo) =>
  db.prepare('INSERT INTO orchestration_v2_projection_turn_items VALUES (?, ?, ?, ?, ?, ?, ?, ?)').run(
    `i${++nextItem}`, 'th-1', runId, ordinal, type, 'completed', iso(writtenAgo), JSON.stringify({ text }));

test('thought: a working run carries its newest reasoning step', () => {
  const db = makeDb();
  run(db, 'r1', 'running', 5000, null);
  reasoning(db, 'r1', 1, 'First step.', 20000);
  reasoning(db, 'r1', 3, 'The newest step.', 3000);
  const s = computeStatus(db, NOW);
  assert.equal(s.live.thought, 'The newest step.');
  assert.equal(s.live.thoughtAt, NOW - 3000);
});

test('thought: only the last 200 characters are read, and non-reasoning items are ignored', () => {
  const db = makeDb();
  run(db, 'r1', 'running', 5000, null);
  otherItem(db, 'r1', 1, 'assistant_message', 'Not a thought.', 4000);
  reasoning(db, 'r1', 2, 'x'.repeat(500), 3000);
  const s = computeStatus(db, NOW);
  assert.equal(s.live.thought.length, 200);
});

test('thought: none when the newest reasoning row is older than 60 s', () => {
  const db = makeDb();
  run(db, 'r1', 'running', 5000, null);
  reasoning(db, 'r1', 1, 'Stale step.', 61000);
  const s = computeStatus(db, NOW);
  assert.equal(s.live.thought, undefined);
});

test('thought: none when the run has no reasoning row yet, or another run has one', () => {
  const db = makeDb();
  run(db, 'r1', 'running', 5000, null);
  reasoning(db, 'r0', 1, 'An earlier run.', 3000); // a previous run's step must not be shown
  assert.equal(computeStatus(db, NOW).live.thought, undefined);
});

test('thought: never on a waiting card (the card keeps "Needs your input")', () => {
  const db = makeDb();
  run(db, 'r1', 'running', 5000, null);
  db.prepare('INSERT INTO orchestration_v2_projection_runtime_requests VALUES (?, ?, ?)').run('th-1', iso(1000), 'pending');
  reasoning(db, 'r1', 1, 'A fresh step.', 2000);
  const s = computeStatus(db, NOW);
  assert.equal(s.live.state, 'waiting');
  assert.equal(s.live.thought, undefined);
});

test('thought: a parent working only for a subagent gets none, not its old run\'s', () => {
  const db = withSubagent(makeDb());
  run(db, 'r1', 'completed', 60000, 50000);
  subRun(db, 'r2', 'running', 4000, null);
  reasoning(db, 'r1', 1, 'The parent\'s last step.', 3000); // fresh in time, but a finished run
  const s = computeStatus(db, NOW);
  assert.equal(s.state, 'working');
  assert.equal(s.live.thought, undefined);
});

test('thought: missing turn_items table is no thought, not an error', () => {
  const db = makeDb();
  db.exec('DROP TABLE orchestration_v2_projection_turn_items');
  run(db, 'r1', 'running', 5000, null);
  assert.equal(computeStatus(db, NOW).live.thought, undefined);
});
