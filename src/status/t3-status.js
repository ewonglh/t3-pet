// Polls T3 Code's state DB (read-only) about once a second and emits 'status'.
// The reader runs in a node:worker_threads Worker by default (poll-worker.js), so the queries never
// block the Electron main thread (#177). If the Worker cannot start or dies, the reader falls back
// to this thread (with the same 64 MB cache pragma), and failing that to the system `node` process
// running poll-child.js. If the DB file doesn't exist we stay in demo mode (hotkeys only).
'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { Worker } = require('node:worker_threads');
const { StatusSource } = require('./status-source');
const { asleepSet, computeStatus, finishedRuns, latestTitle, snoozeState } = require('./queries');
const S = require('../shared/snooze');
const { unpackedPath } = require('./unpacked');

const DEMO_RECHECK_MS = 5000; // how often demo mode and a running Worker are checked for the file

function defaultDbPath() {
  return process.env.T3_STATE_DB || path.join(os.homedir(), '.t3', 'userdata', 'statev2.sqlite');
}

function loadNativeSqlite() {
  if (process.env.T3PET_SQLITE === 'child') return null;
  try {
    // eslint-disable-next-line global-require
    const { DatabaseSync } = require('node:sqlite');
    return typeof DatabaseSync === 'function' ? DatabaseSync : null;
  } catch {
    return null;
  }
}

// StatusSource implementation that polls T3 Code's SQLite state about once a second.
class PollingStatusSource extends StatusSource {
  // useWorker: false keeps the native reader on this thread (and T3PET_SQLITE=child forces the
  // system-node child). Tests use useWorker: false to drive tick() synchronously.
  constructor({ dbPath = defaultDbPath(), intervalMs = 1000, log = console.log, useWorker = true } = {}) {
    super();
    this.dbPath = dbPath;
    this.intervalMs = intervalMs;
    this.log = log;
    const native = loadNativeSqlite();
    this.DatabaseSync = native; // the in-thread reader, used if the Worker is off or fails
    this.useWorker = useWorker && !!native; // only the native reader can move to a Worker
    this.reader = native ? (this.useWorker ? 'worker' : 'thread') : 'child';
    this.db = null;
    this.worker = null;
    this.child = null;
    this.timer = null;
    this.lastError = '';
    this.stopped = false;
    this.inFlight = false; // a read is out with the Worker; no second one is asked for until it replies
    this.lastActivity = undefined; // JSON of the last activity we emitted
    this.knownRuns = null; // run ids seen on the last poll; null until the first poll
    this.snooze = S.createSnoozeWatcher(); // #111: what was asleep or woken on the last poll
  }

  get readerLabel() {
    if (this.reader === 'worker') return 'node:sqlite worker';
    if (this.reader === 'thread') return 'node:sqlite in Electron';
    return 'system node child';
  }

  // Where the Worker script lives on disk. The Worker cannot load a file inside app.asar;
  // electron-builder unpacks src/status/*.js beside the archive, and this points at that copy in a
  // packaged build (the same as the child poller). Overridable so a test can inject a broken script.
  workerScript() {
    return unpackedPath(path.join(__dirname, 'poll-worker.js'));
  }

  // Emit only when the activity changed.
  publishActivity(status) {
    const k = JSON.stringify(status);
    if (k === this.lastActivity) return;
    this.lastActivity = k;
    this.emit('activity', status);
  }

  // Emit each run we have not seen before, oldest first. The first poll reports everything in
  // the look-back window (see queries.js), so runs finished while the pet was closed appear.
  publishRuns(runs) {
    const known = this.knownRuns || new Set();
    this.knownRuns = new Set(runs.map((r) => r.runId));
    for (const r of runs.filter((x) => !known.has(x.runId)).reverse()) this.emit('run-completed', r);
  }

  start() {
    this.log(`[t3] state db: ${this.dbPath} (reader: ${this.readerLabel})`);
    this.tick();
  }

  // Returns a promise that settles once the Worker (if any) has stopped and released the database
  // file, so a caller that deletes the file afterwards does not race it on Windows.
  async stop() {
    this.stopped = true;
    clearTimeout(this.timer);
    this.closeDb();
    this.killChild();
    await this.stopWorker();
  }

  // Change how often to check, while running: the next tick is rescheduled from now, so choosing a
  // faster interval does not wait out the old one. The child poller reads its cadence from stdin.
  setInterval(ms) {
    if (!Number.isFinite(ms) || ms <= 0) return;
    this.intervalMs = ms;
    if (this.child) {
      try { this.child.stdin.write(`${JSON.stringify({ intervalMs: ms })}\n`); } catch {}
    }
    if (!this.stopped) this.schedule(ms);
  }

  setMode(mode) {
    if (mode === this.mode) return;
    this.mode = mode;
    this.log(`[t3] mode: ${mode}`);
    this.emit('mode', mode);
  }

  schedule(ms) {
    if (this.stopped) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.tick(), ms);
  }

  logErrorOnce(msg) {
    if (msg !== this.lastError) { this.lastError = msg; this.log(`[t3] ${msg}`); }
  }

  // One tick: the file check, then a read by whichever reader is in use. With the Worker the read
  // is sent there and the reply's handler schedules the next tick, so this thread never waits on it.
  tick() {
    if (this.stopped) return;
    if (!fs.existsSync(this.dbPath)) {
      this.closeDb();
      this.killChild();
      void this.stopWorker(); // demo mode: no reader of a file that is gone
      this.setMode('demo');
      this.publishActivity(null);
      return this.schedule(DEMO_RECHECK_MS);
    }
    if (this.reader === 'worker') return this.tickWorker();
    if (this.reader === 'thread') return this.tickNative();
    this.ensureChild();
    this.schedule(DEMO_RECHECK_MS); // keep checking the file still exists
  }

  // Send a read to the Worker, starting it first if needed. While one is out we only re-check the
  // file on the slow cadence; the reply is what schedules the next read.
  tickWorker() {
    if (this.inFlight) return this.schedule(DEMO_RECHECK_MS);
    if (!this.worker) {
      if (!this.startWorker()) return; // startWorker reports and falls back on its own
    }
    this.inFlight = true;
    try {
      this.worker.postMessage({ read: true });
    } catch (e) {
      this.inFlight = false;
      void this.workerFallback(`worker not usable (${e.message})`);
    }
  }

  // Returns true when the Worker started; on failure it has already fallen back to the thread.
  startWorker() {
    const script = this.workerScript();
    let worker;
    try {
      worker = new Worker(script, { workerData: { dbPath: this.dbPath } });
    } catch (e) {
      void this.workerFallback(`worker not started (${e.message})`);
      return false;
    }
    this.worker = worker;
    // Ignore any message from a Worker we have already stopped or replaced.
    worker.on('message', (msg) => { if (this.worker === worker) this.onWorkerMessage(msg); });
    worker.on('error', (e) => {
      if (this.worker !== worker) return;
      void this.workerFallback(`worker failed (${(e && e.message) || e})`);
    });
    worker.on('exit', (code) => {
      if (this.worker !== worker) return;
      if (this.stopped) { this.worker = null; return; }
      void this.workerFallback(`worker exited (${code})`);
    });
    return true;
  }

  onWorkerMessage(msg) {
    if (!msg) return;
    if (msg.ok) {
      this.inFlight = false;
      this.lastError = '';
      if (msg.latestTitle) this.latestTitle = msg.latestTitle;
      this.setMode('live');
      this.publishSnooze(msg.snoozes || [], Date.now());
      this.publishRuns(msg.runs || []);
      this.publishActivity(msg.status);
      this.schedule(this.intervalMs);
    } else if (msg.fatal) {
      this.inFlight = false;
      void this.workerFallback(`worker has no node:sqlite (${msg.error})`);
    } else {
      // A bad read is not fatal: the DB is closed and reopened on the next read, like the child.
      this.inFlight = false;
      this.logErrorOnce(`read failed: ${msg.error}`);
      this.setMode('error');
      this.publishActivity(null);
      this.schedule(3000);
    }
  }

  // The Worker could not read, so stop it and read in this thread instead. One reader at a time:
  // the reader is switched synchronously (so no tick can start a second Worker while the terminate
  // is in flight) and the Worker is fully gone before the first in-thread read. Logged once.
  async workerFallback(reason) {
    if (this.reader !== 'worker') return; // already falling back, or already in this thread
    this.reader = 'thread';
    this.inFlight = false;
    this.logErrorOnce(`${reason}; reading in the main thread instead`);
    await this.stopWorker();
    if (!this.stopped) this.tickNative();
  }

  // Stop the Worker and forget any read that was out with it, so a later tick can start a fresh one.
  // (Demo mode uses this when the DB disappears; a returning DB must be readable again.)
  async stopWorker() {
    const w = this.worker;
    this.worker = null;
    this.inFlight = false;
    if (!w) return;
    try { w.postMessage({ stop: true }); } catch {}
    try { await w.terminate(); } catch {}
  }

  tickNative() {
    try {
      if (!this.db) {
        this.db = new this.DatabaseSync(this.dbPath, { readOnly: true });
        // A 64 MB page cache cut a poll on a large database from ~73 ms to ~15 ms (#177).
        try { this.db.exec('PRAGMA cache_size=-65536'); } catch {}
      }
      const now = Date.now();
      // Snooze first (#111): an asleep thread is not a card or the live thread, and both reads
      // filter it out; a wake makes its card come back. Read once and pass the asleep set down, so
      // one poll scans the snoozed list once (#210).
      const snoozes = snoozeState(this.db, now);
      this.publishSnooze(snoozes, now);
      const asleep = asleepSet(snoozes);
      const status = computeStatus(this.db, now, asleep);
      const runs = finishedRuns(this.db, now, asleep);
      this.latestTitle = latestTitle(this.db) || this.latestTitle;
      this.lastError = '';
      this.setMode('live');
      this.publishRuns(runs);
      this.publishActivity(status);
      this.schedule(this.intervalMs);
    } catch (e) {
      this.closeDb();
      this.logErrorOnce(`read failed: ${e.message}`);
      this.setMode('error');
      this.publishActivity(null);
      this.schedule(3000);
    }
  }

  // The snoozed threads, and what changed since the last poll (#111): one 'snooze' event per thread
  // that went to sleep, woke, or stopped being snoozed. The DB poller is the fallback source, so a
  // wake seen here is still a wake.
  publishSnooze(threads, now = Date.now()) {
    const events = this.snooze.observe(threads, { now });
    for (const e of events) this.emit('snooze', e);
  }

  closeDb() {
    if (this.db) { try { this.db.close(); } catch {} this.db = null; }
  }

  ensureChild() {
    if (this.child) return;
    const node = process.env.T3PET_NODE || 'node';
    // The system node cannot read inside app.asar; electron-builder unpacks the poller (and the
    // queries it requires) beside the archive, and this points at that copy in a packaged build.
    const script = unpackedPath(path.join(__dirname, 'poll-child.js'));
    let child;
    try {
      child = spawn(node, ['--no-warnings', script, this.dbPath], { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    } catch (e) {
      return this.childFailed(`could not start ${node}: ${e.message}`);
    }
    this.child = child;
    let buf = '';
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', (chunk) => {
      buf += chunk;
      let i;
      while ((i = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, i).trim();
        buf = buf.slice(i + 1);
        if (line) this.onChildLine(line);
      }
    });
    child.stderr.on('data', () => {});
    child.on('error', (e) => this.childFailed(`system node not usable (${e.code || e.message})`));
    child.on('exit', (code) => {
      if (this.child !== child) return;
      this.child = null;
      if (!this.stopped) this.childFailed(`poller exited (${code})`);
    });
  }

  onChildLine(line) {
    let msg;
    try { msg = JSON.parse(line); } catch { return; }
    if (msg.ok) {
      this.lastError = '';
      if (msg.latestTitle) this.latestTitle = msg.latestTitle;
      this.setMode('live');
      this.publishSnooze(msg.snoozes || [], Date.now());
      this.publishRuns(msg.runs || []);
      this.publishActivity(msg.status);
    } else {
      this.logErrorOnce(msg.error);
      this.setMode(msg.fatal ? 'demo' : 'error');
      this.publishActivity(null);
    }
  }

  childFailed(reason) {
    this.killChild();
    this.logErrorOnce(`${reason}; running in demo mode, retrying in 30 s`);
    this.setMode('demo');
    this.publishActivity(null);
    this.schedule(30000);
  }

  killChild() {
    if (this.child) {
      const c = this.child;
      this.child = null;
      try { c.kill(); } catch {}
    }
  }
}

module.exports = { PollingStatusSource, defaultDbPath };
