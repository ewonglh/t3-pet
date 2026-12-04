// Polls T3 Code's state DB (read-only) about once a second and emits 'status'.
// Uses node:sqlite inside Electron when available, else spawns the system `node` with
// poll-child.js. If the DB file doesn't exist we stay in demo mode (hotkeys only).
'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { StatusSource } = require('./status-source');
const { computeStatus, finishedRuns, latestTitle, snoozeState } = require('./queries');
const S = require('../shared/snooze');
const { unpackedPath } = require('./unpacked');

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
  constructor({ dbPath = defaultDbPath(), intervalMs = 1000, log = console.log } = {}) {
    super();
    this.dbPath = dbPath;
    this.intervalMs = intervalMs;
    this.log = log;
    this.DatabaseSync = loadNativeSqlite();
    this.db = null;
    this.child = null;
    this.timer = null;
    this.lastError = '';
    this.stopped = false;
    this.lastActivity = undefined; // JSON of the last activity we emitted
    this.knownRuns = null; // run ids seen on the last poll; null until the first poll
    this.snooze = S.createSnoozeWatcher(); // #111: what was asleep or woken on the last poll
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
    this.log(`[t3] state db: ${this.dbPath} (reader: ${this.DatabaseSync ? 'node:sqlite in Electron' : 'system node child'})`);
    this.tick();
  }

  stop() {
    this.stopped = true;
    clearTimeout(this.timer);
    this.closeDb();
    this.killChild();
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

  tick() {
    if (this.stopped) return;
    if (!fs.existsSync(this.dbPath)) {
      this.closeDb();
      this.killChild();
      this.setMode('demo');
      this.publishActivity(null);
      return this.schedule(5000);
    }
    if (this.DatabaseSync) return this.tickNative();
    this.ensureChild();
    this.schedule(5000); // keep checking the file still exists
  }

  tickNative() {
    try {
      if (!this.db) this.db = new this.DatabaseSync(this.dbPath, { readOnly: true });
      const now = Date.now();
      // Snooze first (#111): an asleep thread is not a card or the live thread, and both reads
      // filter it out; a wake makes its card come back.
      this.publishSnooze(snoozeState(this.db, now), now);
      const status = computeStatus(this.db, now);
      const runs = finishedRuns(this.db, now);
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
