// The request/answer loop for the Active window reader (#156), with PowerShell kept out of it so it
// can be tested. One long-lived powershell.exe compiles the user32 wrapper once and then answers one
// line per line read on its stdin, instead of a new powershell.exe (and a csc.exe compile) per poll.
//
// Everything is injected: spawn, the one-shot fallback, the clock and the timers. The real process
// lives in src/main/foreground-window.js. The rules the reader keeps:
//   - at most one request in flight (a read while one is running is refused, and no callback
//     happens: the caller treats it as a missed poll);
//   - a request with no answer within requestTimeoutMs calls back null and drops the helper, so a
//     wedged PowerShell does not stack up behind a stuck pipe;
//   - a helper that exits or fails to start is replaced by today's one-shot poll for that read, so
//     the pet keeps following, and is not started again for retryMs (one fallback a minute, not a
//     spawn a poll).
//
// The answer is the window manager's own state: a rectangle, never a title, process or path.
'use strict';

const PROMPT = 'r\n'; // any line works; the helper ignores its content
const REQUEST_TIMEOUT_MS = 2000; // one answer takes about a millisecond (measured, #156)
const RESTART_RETRY_MS = 60000;

// "left,top,right,bottom" or "none": the only lines that answer a request. Anything else is noise
// (a module progress record, a stray warning) and is ignored rather than counted as an answer.
const ANSWER = /^(?:none|-?\d+,-?\d+,-?\d+,-?\d+)$/;

// Split what has arrived on stdout into complete lines and the unfinished rest. Both CRLF and LF: a
// pipe may split a CRLF across chunks.
function splitLines(buffer) {
  const parts = String(buffer == null ? '' : buffer).split(/\r?\n/);
  const rest = parts.pop();
  return { lines: parts, rest };
}

// The rectangle line an answer is, or null when the line does not answer a request.
function readAnswer(line) {
  const s = String(line == null ? '' : line).trim();
  return ANSWER.test(s) ? s : null;
}

// When the helper may be started again: allowed() until a failure, then not for retryMs.
function createBackoff(opts) {
  const retryMs = opts && opts.retryMs != null ? opts.retryMs : RESTART_RETRY_MS;
  const now = (opts && opts.now) || Date.now;
  let until = 0;
  return {
    allowed: () => now() >= until,
    fail: () => { until = now() + retryMs; return until; },
    reset: () => { until = 0; },
    until: () => until,
  };
}

// opts:
//   spawn()         starts the helper and returns a child with stdin (write, end), stdout ('data',
//                   'error'), kill() and 'error'/'exit' events; may throw when it cannot start.
//   oneShot(cb)     today's single execFile poll; cb(line) with a rectangle, "none" or null.
//   requestTimeoutMs, retryMs, now, setTimeoutFn, clearTimeoutFn   optional, for tests.
function createForegroundReader(opts) {
  const spawn = opts.spawn;
  const oneShot = opts.oneShot;
  const now = opts.now || Date.now;
  const setTimeoutFn = opts.setTimeoutFn || setTimeout;
  const clearTimeoutFn = opts.clearTimeoutFn || clearTimeout;
  const requestTimeoutMs = opts.requestTimeoutMs != null ? opts.requestTimeoutMs : REQUEST_TIMEOUT_MS;
  const backoff = createBackoff({ retryMs: opts.retryMs, now });

  let child = null; // the running helper, or null
  let gen = 0; // bumped on every drop, so a killed child's late events are ignored
  let pending = null; // { cb, timer } while a helper request is unanswered
  let busy = false; // true while the one-shot fallback is running
  let buf = '';

  function dropChild() {
    const c = child;
    child = null;
    gen++;
    buf = '';
    if (!c) return;
    try { c.stdin.end(); } catch { /* already gone */ }
    try { c.kill(); } catch { /* already gone */ }
  }

  // Settle the waiting request: the one-shot answer when the helper is gone (today's behaviour), or
  // null when the helper is there but did not answer in time.
  function failUseOneShot() {
    const p = pending;
    pending = null;
    dropChild();
    backoff.fail();
    if (!p) return;
    clearTimeoutFn(p.timer);
    fallback(p.cb);
  }
  function failNull() {
    const p = pending;
    pending = null;
    dropChild();
    backoff.fail();
    if (!p) return;
    clearTimeoutFn(p.timer);
    p.cb(null, null);
  }

  function fallback(cb) {
    busy = true;
    let done = false;
    const finish = (line) => {
      if (done) return;
      done = true;
      busy = false;
      cb(null, line || null);
    };
    try { oneShot(finish); } catch { finish(null); }
  }

  function attach(c) {
    const g = gen;
    c.stdout.on('data', (d) => { if (g === gen) onData(d); });
    c.stdout.on('error', () => { if (g === gen) failUseOneShot(); });
    c.stdin.on('error', () => { if (g === gen) failUseOneShot(); });
    c.on('error', () => { if (g === gen) failUseOneShot(); });
    c.on('exit', () => { if (g === gen) failUseOneShot(); });
  }

  function onData(d) {
    buf += d.toString('utf8');
    const { lines, rest } = splitLines(buf);
    buf = rest;
    for (const line of lines) {
      const answer = readAnswer(line);
      if (answer === null || !pending) continue;
      const p = pending;
      pending = null;
      clearTimeoutFn(p.timer);
      p.cb(null, answer);
    }
  }

  // Ask for the foreground rectangle. Calls cb(err, line) once, with line null when it could not be
  // read. Returns false when a request is already in flight: then no callback happens at all, and
  // the caller treats this poll as missed.
  function read(cb) {
    if (pending || busy) return false;
    if (!child) {
      if (!backoff.allowed()) { fallback(cb); return true; }
      try { child = spawn(); } catch { child = null; }
      if (!child) { backoff.fail(); fallback(cb); return true; }
      attach(child);
    }
    pending = { cb, timer: null };
    pending.timer = setTimeoutFn(() => { if (pending) failNull(); }, requestTimeoutMs);
    try { child.stdin.write(PROMPT); } catch { failUseOneShot(); }
    return true;
  }

  // Stop for good: kill the helper (no orphan powershell.exe) and settle anything waiting with null.
  // The next read starts a fresh helper at once, so leaving and re-entering the mode does not wait
  // out the back-off; a helper that keeps dying still gets one fallback a minute after its failure.
  function stop() {
    const p = pending;
    pending = null;
    if (p) {
      clearTimeoutFn(p.timer);
      p.cb(null, null);
    }
    busy = false;
    dropChild();
    backoff.reset();
  }

  return { read, stop, running: () => !!child };
}

module.exports = {
  PROMPT,
  REQUEST_TIMEOUT_MS,
  RESTART_RETRY_MS,
  ANSWER,
  splitLines,
  readAnswer,
  createBackoff,
  createForegroundReader,
};
