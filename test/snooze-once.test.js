'use strict';
// One poll reads the snoozed-thread list once (#210). The read is the query in src/status/queries.js
// that extracts $.snoozedUntil; every reader runs it to filter asleep threads out of the status and
// the cards, and before #210 each of the three calls made its own. The count here is of the
// statement's executions, through a wrapped db.prepare, on a throwaway file database: never real T3
// data. The poll driven is the in-thread reader's tickNative; poll-worker.js and poll-child.js make
// the same three calls with the same arguments, which their own source check below pins down.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { createStatusSource } = require('../src/status');
const queries = require('../src/status/queries');

const HOUR = 3600000;
const SNOOZE_SQL = /\$\.snoozedUntil/;

// A DatabaseSync whose statements are wrapped so every execution of the snooze query is counted.
function countingDatabase(counts) {
  return class CountingDatabaseSync extends DatabaseSync {
    prepare(sql) {
      const stmt = super.prepare(sql);
      if (!SNOOZE_SQL.test(sql)) return stmt;
      return new Proxy(stmt, {
        get(target, prop) {
          const v = Reflect.get(target, prop);
          if (typeof v !== 'function') return v;
          if (prop !== 'all' && prop !== 'get') return v.bind(target);
          return (...args) => { counts.snooze++; return v.apply(target, args); };
        },
      });
    }
  };
}

// A database with a snoozed (asleep) thread, a live thread with a just-finished run, and a stale
// running row on the asleep thread, so both calls have something to filter.
function writeFixture(file) {
  const db = new DatabaseSync(file);
  const now = Date.now();
  db.exec(`
    CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
    CREATE TABLE orchestration_v2_projection_runs (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
    CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id TEXT, created_at TEXT, status TEXT);
    CREATE TABLE orchestration_v2_projection_messages (message_id TEXT, thread_id TEXT, run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);
  `);
  const thread = db.prepare('INSERT INTO orchestration_v2_projection_threads VALUES (?, ?, ?, ?, ?)');
  thread.run('th-sleep', 'Asleep', null, null, JSON.stringify({
    snoozedUntil: new Date(now + HOUR).toISOString(), snoozedAt: new Date(now - 60000).toISOString() }));
  thread.run('th-live', 'Live work', null, null, JSON.stringify({}));
  const run = db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)');
  run.run('r-live', 'th-live', 'completed', new Date(now - 60000).toISOString(), new Date(now - 2000).toISOString());
  run.run('r-sleep', 'th-sleep', 'running', new Date(now - 5000).toISOString(), null);
  db.close();
}

function setup() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-snooze-once-'));
  const file = path.join(dir, 'state.sqlite');
  writeFixture(file);
  const counts = { snooze: 0 };
  const src = createStatusSource({ dbPath: file, useWorker: false, log: () => {} });
  src.DatabaseSync = countingDatabase(counts); // the in-thread reader's connection
  const cleanup = () => { src.stop(); fs.rmSync(dir, { recursive: true, force: true }); };
  return { src, file, counts, cleanup };
}

test('a poll reads the snoozed list once, not three times', () => {
  const { src, counts, cleanup } = setup();
  try {
    src.start(); // opens the database and runs the first poll
    counts.snooze = 0;
    src.tick();
    assert.equal(counts.snooze, 1, 'one snooze read a poll');
  } finally { cleanup(); }
});

test('the poll reports what the queries report with no set passed, so behaviour is unchanged', () => {
  const { src, file, cleanup } = setup();
  try {
    const statuses = [];
    const runs = [];
    src.onActivityChange((s) => statuses.push(s));
    src.onRunCompleted((r) => runs.push(r.runId));
    src.start();
    src.tick();

    const db = new DatabaseSync(file, { readOnly: true });
    try {
      const expected = queries.computeStatus(db);
      assert.deepEqual(statuses.at(-1), expected, 'the activity matches computeStatus');
      assert.deepEqual(runs, queries.finishedRuns(db).map((r) => r.runId), 'the runs match finishedRuns');
      assert.equal(expected.state, 'done', 'the asleep thread is filtered out of the status');
      assert.equal(expected.threadId, 'th-live');
      assert.deepEqual(runs, ['r-live'], 'the asleep thread is filtered out of the cards');
    } finally { db.close(); }
  } finally { cleanup(); }
});

test('the Worker and the child pass the same asleep set down', () => {
  // Their read functions cannot be driven from here without a Worker or a second process, so their
  // source is checked: a dropped argument or a second snooze read fails this test.
  for (const name of ['poll-worker.js', 'poll-child.js']) {
    const text = fs.readFileSync(path.join(__dirname, '..', 'src', 'status', name), 'utf8');
    assert.equal((text.match(/snoozeState\(db, now\)/g) || []).length, 1, `${name} reads the snoozed list once`);
    assert.match(text, /asleepSet\(snoozes\)/, `${name} builds the asleep set from that read`);
    assert.match(text, /computeStatus\(db, now, asleep\)/, `${name} passes the set to computeStatus`);
    assert.match(text, /finishedRuns\(db, now, asleep\)/, `${name} passes the set to finishedRuns`);
  }
});
