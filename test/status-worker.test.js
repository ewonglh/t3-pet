'use strict';
// The worker reader (#177): a real worker_threads Worker, run against a throwaway database file
// shaped like T3 Code's projection tables. Never real T3 data.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { createStatusSource } = require('../src/status');
const { computeStatus, finishedRuns, latestTitle } = require('../src/status/queries');

// A database with one thread and one just-completed run with an answer, so all three queries return
// something and their results can be compared against calling them directly.
function writeFixture() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-worker-'));
  const file = path.join(dir, 'state.sqlite');
  const db = new DatabaseSync(file);
  db.exec(`
    CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT);
    CREATE TABLE orchestration_v2_projection_runs (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
    CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id TEXT, created_at TEXT, status TEXT);
    CREATE TABLE orchestration_v2_projection_messages (message_id TEXT, thread_id TEXT, run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);
  `);
  const now = Date.now();
  db.prepare('INSERT INTO orchestration_v2_projection_threads VALUES (?, ?, ?, ?)').run('th-1', 'Fix login redirect', null, null);
  db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)').run(
    'r-1', 'th-1', 'completed', new Date(now - 70000).toISOString(), new Date(now - 2000).toISOString());
  db.prepare('INSERT INTO orchestration_v2_projection_messages VALUES (?, ?, ?, ?, ?, ?, ?)').run(
    'm-1', 'th-1', 'r-1', 'assistant', 0, new Date(now - 3000).toISOString(), JSON.stringify({ text: 'Done: fixed it.' }));
  db.close();
  return { dir, file, cleanup: () => fs.rmSync(dir, { recursive: true, force: true }) };
}

// A direct in-thread read of the same file, for comparing the Worker's answers against.
function directRead(file) {
  const db = new DatabaseSync(file, { readOnly: true });
  try {
    return { status: computeStatus(db), runs: finishedRuns(db), latestTitle: latestTitle(db) };
  } finally { db.close(); }
}

// Start a source on the Worker path, read the first activity and the runs it reports, then stop it
// (awaiting the Worker exit, so the database file is free before the temp folder is deleted).
function firstPoll(src) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('no poll within 5 s')), 5000);
    const runs = [];
    src.onRunCompleted((r) => runs.push(r));
    src.onActivityChange((status) => { clearTimeout(timer); resolve({ status, runs }); });
    src.start();
  });
}

test('the Worker returns the same results as calling the queries directly', async () => {
  const fixture = writeFixture();
  const src = createStatusSource({ dbPath: fixture.file, log: () => {} });
  try {
    const { status, runs } = await firstPoll(src);
    assert.equal(src.reader, 'worker', 'the default reader is the Worker');
    assert.equal(src.mode, 'live');

    const expect = directRead(fixture.file);
    assert.deepEqual(status, expect.status, 'the activity matches computeStatus');
    assert.equal(src.latestTitle, expect.latestTitle, 'the latest title matches latestTitle');
    assert.deepEqual(runs.map((r) => r.runId), expect.runs.map((r) => r.runId), 'the runs match finishedRuns');
    assert.equal(runs[0].snippet, 'Done: fixed it.', 'the answer snippet crosses the Worker boundary intact');
  } finally { await src.stop(); fixture.cleanup(); }
});

test('a missing database is demo mode and starts no Worker', async () => {
  const src = createStatusSource({ dbPath: path.join(os.tmpdir(), 't3pet-no-such-worker.sqlite'), log: () => {} });
  const modes = [];
  const acts = [];
  src.onModeChange((m) => modes.push(m));
  src.onActivityChange((s) => acts.push(s));
  try {
    src.start();
    assert.deepEqual(modes, ['demo']);
    assert.deepEqual(acts, [null]);
    assert.equal(src.worker, null, 'no Worker for a file that is not there');
  } finally { await src.stop(); }
});

test('stop() terminates the Worker and releases the database file', async () => {
  const fixture = writeFixture();
  const src = createStatusSource({ dbPath: fixture.file, log: () => {} });
  try {
    await firstPoll(src);
    assert.ok(src.worker, 'a Worker is running');
    await src.stop();
    assert.equal(src.worker, null, 'stop() cleared the Worker');
    // The folder can be deleted on Windows only once nothing holds the file, so this proves release.
    fs.rmSync(fixture.dir, { recursive: true, force: true });
    assert.equal(fs.existsSync(fixture.dir), false);
  } finally { await src.stop(); fixture.cleanup(); }
});

test('a Worker that cannot start falls back to reading in this thread, logging once', async () => {
  const fixture = writeFixture();
  const logs = [];
  const src = createStatusSource({ dbPath: fixture.file, log: (m) => logs.push(m) });
  // Point the Worker at a script that throws on load, the way a missing or broken worker file would.
  const broken = path.join(fixture.dir, 'broken-worker.js');
  fs.writeFileSync(broken, "throw new Error('boom on load');");
  src.workerScript = () => broken;
  try {
    const { status } = await firstPoll(src);
    assert.equal(src.reader, 'thread', 'the reader moved to this thread');
    assert.equal(status.state, 'done', 'the in-thread reader still reports the status');
    const fallbackLogs = logs.filter((l) => /reading in the main thread/.test(l));
    assert.equal(fallbackLogs.length, 1, 'the fallback is logged once');
  } finally { await src.stop(); fixture.cleanup(); }
});

test('a Worker read error is reported as an error and retried, not fatal', async () => {
  const fixture = writeFixture();
  const src = createStatusSource({ dbPath: fixture.file, log: () => {} });
  try {
    await firstPoll(src);
    const before = src.worker;
    src.onWorkerMessage({ ok: false, error: 'database disk image is malformed' });
    assert.equal(src.mode, 'error');
    assert.equal(src.worker, before, 'a bad read keeps the Worker');
    assert.equal(src.reader, 'worker');
  } finally { await src.stop(); fixture.cleanup(); }
});

test('a database that appears later goes from demo to live', async () => {
  // Start on an empty path (demo, no Worker), then write the fixture there: the next tick must read
  // it through a fresh Worker. This is the "T3 was not installed, then was" path.
  const fixture = writeFixture();
  const later = path.join(fixture.dir, 'later.sqlite');
  const src = createStatusSource({ dbPath: later, log: () => {} });
  const modes = [];
  src.onModeChange((m) => modes.push(m));
  try {
    src.start();
    assert.equal(src.mode, 'demo', 'nothing there yet');
    assert.equal(src.worker, null);

    fs.copyFileSync(fixture.file, later);
    const status = await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('did not go live within 5 s')), 5000);
      const off = src.onActivityChange((s) => { clearTimeout(timer); off(); resolve(s); });
      src.tick(); // the file is there now: start a Worker and read it
    });
    assert.equal(src.mode, 'live');
    assert.equal(status.state, 'done');
    assert.deepEqual(modes, ['demo', 'live']);
  } finally { await src.stop(); fixture.cleanup(); }
});

test('stopWorker clears a read that was out, so a later tick can start again', async () => {
  const fixture = writeFixture();
  const src = createStatusSource({ dbPath: fixture.file, log: () => {} });
  try {
    await firstPoll(src);
    // Pretend a read is out and the file then vanished: stopWorker must forget the in-flight read.
    src.inFlight = true;
    await src.stopWorker();
    assert.equal(src.worker, null);
    assert.equal(src.inFlight, false, 'a stale in-flight flag would block every later read');
  } finally { await src.stop(); fixture.cleanup(); }
});
