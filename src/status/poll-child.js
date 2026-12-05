// Fallback poller, run with the system `node` when Electron's Node lacks node:sqlite:
//   node poll-child.js <path-to-statev2.sqlite>
// Prints one JSON line per poll: {"ok":true,"status":{...},"latestTitle":"..."} or
// {"ok":false,"error":"..."}. The cadence starts at POLL_MS and can be changed at any time by a
// JSON line on stdin, {"intervalMs": 30000} (see PollingStatusSource.setInterval).
'use strict';
const { asleepSet, computeStatus, finishedRuns, latestTitle, snoozeState } = require('./queries');

const dbPath = process.argv[2];
const POLL_MS = 1000;
let intervalMs = POLL_MS;
let DatabaseSync;
try {
  ({ DatabaseSync } = require('node:sqlite'));
} catch (e) {
  process.stdout.write(JSON.stringify({ ok: false, fatal: true, error: 'node:sqlite unavailable in ' + process.version }) + '\n');
  process.exit(2);
}

let db = null;
let timer = null;
function tick() {
  timer = setTimeout(tick, intervalMs); // schedule first, so one slow read cannot stack ticks
  try {
    if (!db) db = new DatabaseSync(dbPath, { readOnly: true });
    const now = Date.now();
    // One snooze read a poll, its asleep set passed to both queries (#210).
    const snoozes = snoozeState(db, now);
    const asleep = asleepSet(snoozes);
    const status = computeStatus(db, now, asleep);
    process.stdout.write(JSON.stringify({ ok: true, status, runs: finishedRuns(db, now, asleep), snoozes, latestTitle: latestTitle(db) }) + '\n');
  } catch (e) {
    try { db && db.close(); } catch {}
    db = null;
    process.stdout.write(JSON.stringify({ ok: false, error: String(e && e.message || e) }) + '\n');
  }
}

// A cadence change from the parent: retime the next poll from now.
let buf = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', (chunk) => {
  buf += chunk;
  let i;
  while ((i = buf.indexOf('\n')) >= 0) {
    const line = buf.slice(0, i).trim();
    buf = buf.slice(i + 1);
    if (!line) continue;
    try {
      const msg = JSON.parse(line);
      if (Number.isFinite(msg.intervalMs) && msg.intervalMs > 0) {
        intervalMs = msg.intervalMs;
        clearTimeout(timer);
        timer = setTimeout(tick, intervalMs);
      }
    } catch {}
  }
});
tick();
// Exit with the parent.
process.stdin.on('end', () => process.exit(0));
process.stdin.resume();
