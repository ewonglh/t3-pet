// What one status poll costs (src/status/t3-status.js tickNative, #127). Builds a throwaway
// database shaped like T3 Code's projection tables, with made-up data (never the real database), and
// times the same three calls a poll makes: computeStatus, finishedRuns and latestTitle.
//
// Usage:
//   node scripts/bench-status-poll.mjs [--threads 300] [--runs 3000] [--messages 30000] [--indexed] [--ticks 300]
//   node scripts/bench-status-poll.mjs --write-db <file>     write the fixture and stop (for measure-resources.ps1 -StateDb)
//
// Without indexes every query scans its table, which is the pessimistic case; --indexed adds the
// indexes T3 Code is likely to have. The real database's size and indexes are unknown to this
// script, so read the result as a range, not as the real cost.
import { DatabaseSync } from 'node:sqlite';
import { createRequire } from 'node:module';
import fs from 'node:fs';

const require = createRequire(import.meta.url);
const { computeStatus, finishedRuns, latestTitle } = require('../src/status/queries');

const args = process.argv.slice(2);
const opt = (name, def) => { const i = args.indexOf(`--${name}`); return i < 0 ? def : args[i + 1]; };
const has = (name) => args.includes(`--${name}`);
const threads = Number(opt('threads', 300));
const runs = Number(opt('runs', 3000));
const messages = Number(opt('messages', 30000));
const ticks = Number(opt('ticks', 300));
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
  insThread.run(`th-${i}`, `Thread number ${i}`, null, null, JSON.stringify({ settledAt: i % 3 === 0 ? iso(now - i * 3600e3) : null }));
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

const tick = () => { computeStatus(db); finishedRuns(db); latestTitle(db); };
for (let i = 0; i < 20; i++) tick(); // warm the prepared statements
const times = [];
const cpu0 = process.cpuUsage();
for (let i = 0; i < ticks; i++) {
  const t = process.hrtime.bigint();
  tick();
  times.push(Number(process.hrtime.bigint() - t) / 1e6);
}
const cpu = process.cpuUsage(cpu0);
times.sort((a, b) => a - b);
const mean = times.reduce((a, b) => a + b, 0) / times.length;
const cpuMs = (cpu.user + cpu.system) / 1000 / ticks;
console.log(JSON.stringify({
  fixture: { threads, runs, messages, indexed: has('indexed') },
  ticks,
  meanMs: +mean.toFixed(3),
  p95Ms: +times[Math.floor(times.length * 0.95)].toFixed(3),
  cpuMsPerTick: +cpuMs.toFixed(3),
  cpuPctOfOneCoreAt1s: +(cpuMs / 1000 * 100).toFixed(3),
}));
