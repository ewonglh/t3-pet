// What one status poll costs (src/status/t3-status.js tickNative, #127). Builds a throwaway
// database shaped like T3 Code's projection tables, with made-up data (never the real database), and
// times the calls a poll makes: the snooze read (snoozeState), computeStatus, finishedRuns and
// latestTitle. Since #210 the snooze list is read once and the asleep set is passed to the other two.
//
// Usage:
//   node scripts/bench-status-poll.mjs [--threads 300] [--runs 3000] [--messages 30000] [--indexed] [--ticks 300]
//                                      [--payload 0] [--snoozed 0]
//   node scripts/bench-status-poll.mjs --write-db <file>     write the fixture and stop (for measure-resources.ps1 -StateDb)
//
// Without indexes every query scans its table, which is the pessimistic case; --indexed adds the
// indexes T3 Code is likely to have. The real database's size and indexes are unknown to this
// script, so read the result as a range, not as the real cost. `--payload` pads each thread's
// payload_json to that many characters (0 is the small payload the older figures used) and
// `--snoozed` gives the first N threads a future snooze timer, so the snooze query has rows to work on.
import { DatabaseSync } from 'node:sqlite';
import { createRequire } from 'node:module';
import fs from 'node:fs';

const require = createRequire(import.meta.url);
const { asleepSet, computeStatus, finishedRuns, latestTitle, snoozeState } = require('../src/status/queries');

const args = process.argv.slice(2);
const opt = (name, def) => { const i = args.indexOf(`--${name}`); return i < 0 ? def : args[i + 1]; };
const has = (name) => args.includes(`--${name}`);
const threads = Number(opt('threads', 300));
const runs = Number(opt('runs', 3000));
const messages = Number(opt('messages', 30000));
const ticks = Number(opt('ticks', 300));
const payload = Number(opt('payload', 0));
const snoozed = Number(opt('snoozed', 0));
const file = opt('write-db', null);

const db = new DatabaseSync(file || ':memory:');
db.exec(`
  CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
  CREATE TABLE orchestration_v2_projection_runs (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
  CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id TEXT, created_at TEXT, status TEXT);
  CREATE TABLE orchestration_v2_projection_subagents (subagent_id TEXT, thread_id TEXT, child_thread_id TEXT, status TEXT, started_at TEXT, completed_at TEXT);
  CREATE TABLE orchestration_v2_projection_messages (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);
`);
if (has('indexed')) {
  db.exec(`
    CREATE INDEX i_runs_status ON orchestration_v2_projection_runs (status, completed_at);
    CREATE INDEX i_runs_thread ON orchestration_v2_projection_runs (thread_id);
    CREATE INDEX i_threads_id ON orchestration_v2_projection_threads (thread_id);
    CREATE INDEX i_msgs_run ON orchestration_v2_projection_messages (run_id, created_at);
  `);
}
const iso = (ms) => new Date(ms).toISOString();
const now = Date.now();
db.exec('BEGIN');
const insThread = db.prepare('INSERT INTO orchestration_v2_projection_threads VALUES (?, ?, ?, ?, ?)');
for (let i = 0; i < threads; i++) {
  const threadPayload = { settledAt: i % 3 === 0 ? iso(now - i * 3600e3) : null };
  if (i < snoozed) Object.assign(threadPayload, { snoozedUntil: iso(now + 3600e3), snoozedAt: iso(now - i * 1000) });
  const json = JSON.stringify(payload > 0 ? { ...threadPayload, pad: 'p'.repeat(payload) } : threadPayload);
  insThread.run(`th-${i}`, `Thread number ${i}`, null, null, json);
}
const insRun = db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)');
for (let i = 0; i < runs; i++) {
  insRun.run(`run-${i}`, `th-${i % threads}`, 'completed', iso(now - (runs - i) * 600e3), iso(now - (runs - i) * 600e3 + 120e3));
}
const insMsg = db.prepare('INSERT INTO orchestration_v2_projection_messages VALUES (?, ?, ?, ?, ?)');
const text = 'x'.repeat(900);
for (let i = 0; i < messages; i++) {
  insMsg.run(`run-${i % runs}`, i % 5 === 0 ? 'assistant' : 'tool', 0, iso(now - i * 1000), JSON.stringify({ text }));
}
db.exec('COMMIT');
if (file) { db.close(); console.log(`wrote ${file} (${(fs.statSync(file).size / 1048576).toFixed(1)} MB)`); process.exit(0); }

// A poll with a run working and one waiting on the user, which is the heavier branch.
db.prepare('INSERT INTO orchestration_v2_projection_runs VALUES (?, ?, ?, ?, ?)').run('run-live', 'th-1', 'running', iso(now - 60e3), null);

// Count the snooze query's executions (#210): every other query goes through untouched.
let snoozeReads = 0;
const rawPrepare = db.prepare.bind(db);
db.prepare = (sql) => {
  const stmt = rawPrepare(sql);
  if (!/\$\.snoozedUntil/.test(sql)) return stmt;
  return new Proxy(stmt, {
    get(target, prop) {
      if (prop === 'all') return (...a) => { snoozeReads++; return target.all(...a); };
      const v = Reflect.get(target, prop);
      return typeof v === 'function' ? v.bind(target) : v;
    },
  });
};

// Before #210: each of the three calls read the snoozed list itself.
const legacyTick = () => { snoozeState(db); computeStatus(db); finishedRuns(db); latestTitle(db); };
// After #210: one read, and its asleep set passed down.
const newTick = () => {
  const asleep = asleepSet(snoozeState(db));
  computeStatus(db, undefined, asleep); finishedRuns(db, undefined, asleep); latestTitle(db);
};
// The read on its own, so the saving can be read per read as well as per poll.
const snoozeOnly = () => { snoozeState(db); };

// One timed batch. `n` is the number of snooze reads the batch made, divided by its ticks.
function measure(name, fn) {
  for (let i = 0; i < 20; i++) fn(); // warm the prepared statements
  const before = snoozeReads;
  const times = [];
  const cpu0 = process.cpuUsage();
  for (let i = 0; i < ticks; i++) {
    const t = process.hrtime.bigint();
    fn();
    times.push(Number(process.hrtime.bigint() - t) / 1e6);
  }
  const cpu = process.cpuUsage(cpu0);
  times.sort((a, b) => a - b);
  const mean = times.reduce((a, b) => a + b, 0) / times.length;
  const cpuMs = (cpu.user + cpu.system) / 1000 / ticks;
  return {
    name,
    snoozeReadsPerTick: +((snoozeReads - before) / ticks).toFixed(3),
    meanMs: +mean.toFixed(3),
    p95Ms: +times[Math.floor(times.length * 0.95)].toFixed(3),
    cpuMsPerTick: +cpuMs.toFixed(3),
    cpuPctOfOneCoreAt1s: +(cpuMs / 1000 * 100).toFixed(3),
  };
}

console.log(JSON.stringify({
  fixture: { threads, runs, messages, payload, snoozed, indexed: has('indexed') },
  ticks,
  snoozeRead: measure('snooze-read', snoozeOnly),
  legacy: measure('legacy', legacyTick),
  once: measure('once', newTick),
}, null, 2));
