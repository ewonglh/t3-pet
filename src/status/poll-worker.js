// Reads T3 Code's state DB off the Electron main thread, in a worker_threads Worker (#177).
// One read uses node:sqlite's DatabaseSync, opened read-only, with a 64 MB page cache: on a big
// database (the owner's is about 3 GB) that cache cut a poll from ~73 ms to ~15 ms, and running it
// here keeps the main thread free, so the overlay's low-level mouse hook and the cursor stay smooth.
//
// The main thread drives it, one read at a time, so two reads never overlap:
//   main -> worker   { read: true }   run the three queries once and reply
//   main -> worker   { stop: true }   close the DB and let the thread end
//   worker -> main   { ok: true, status, runs, snoozes, latestTitle }   plain data, safe to structured-clone
//   worker -> main   { ok: false, error }                     the read failed; the DB is reopened next time
//   worker -> main   { ok: false, fatal: true, error }        node:sqlite is missing; main reads in-thread
'use strict';
const { parentPort, workerData } = require('node:worker_threads');
const { asleepSet, computeStatus, finishedRuns, latestTitle, snoozeState } = require('./queries');

const { dbPath } = workerData || {};

let DatabaseSync;
try {
  ({ DatabaseSync } = require('node:sqlite'));
} catch {
  parentPort.postMessage({ ok: false, fatal: true, error: 'node:sqlite unavailable in worker' });
}

let db = null;

function openDb() {
  const conn = new DatabaseSync(dbPath, { readOnly: true });
  try { conn.exec('PRAGMA cache_size=-65536'); } catch { /* older SQLite: keep the default */ }
  return conn;
}

function closeDb() {
  if (db) { try { db.close(); } catch { /* already closed */ } db = null; }
}

// One read: the same three calls the in-thread reader makes. A failed read closes the DB so the
// next read opens it again, and is reported as a normal (non-fatal) error.
function read() {
  try {
    if (!db) db = openDb();
    const now = Date.now();
    // #111: asleep and woken threads, read once; #210: its asleep set goes to both queries below,
    // so one read scans the snoozed list once rather than three times.
    const snoozes = snoozeState(db, now);
    const asleep = asleepSet(snoozes);
    const status = computeStatus(db, now, asleep);
    const runs = finishedRuns(db, now, asleep);
    parentPort.postMessage({ ok: true, status, runs, snoozes, latestTitle: latestTitle(db) });
  } catch (e) {
    closeDb();
    parentPort.postMessage({ ok: false, error: String((e && e.message) || e) });
  }
}

parentPort.on('message', (msg) => {
  if (!msg) return;
  if (msg.stop) { closeDb(); return; }
  if (msg.read && DatabaseSync) read();
});
