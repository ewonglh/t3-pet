// Completed-thread cards: one per thread (its latest finished turn), newest first, and which are
// read or dismissed.
// Read and dismissed marks are saved in cards.json in Electron's userData folder (never under
// ~/.t3), so a restart does not bring dismissed cards back: at start-up the status source reports
// the last 24 hours of runs again. Marks older than that are dropped when the file is written.
//
// Snoozed threads (#111). A thread that is asleep has its card taken out of the list (hide); a
// wake brings its latest card back, unread and at the front, with a "Woke" chip (wake). Opening or
// dismissing the card clears the chip, and so does a visit to the thread in T3 Code (markVisited).
// The chip lives only in memory: a wake is news for this run of the pet, not for the next one.
// See docs/cards.md for the rules.
'use strict';
const fs = require('node:fs');

const CAP = 20; // cards held; the oldest drop off when a new one arrives
const KEEP_MS = 25 * 60 * 60 * 1000; // a little over the 24 hours the status source replays
const MAX_MARKS = 1000;
const MAX_BYTES = 256 * 1024;
const RUN_ID = /^[\w.:-]{1,200}$/;

const isId = (v) => typeof v === 'string' && RUN_ID.test(v);
const isTime = (v) => typeof v === 'number' && Number.isFinite(v) && v > 0;

// marks: { [runId]: completedAt } for each kind. Anything odd in the file is skipped.
function readMarks(file) {
  const empty = { read: new Map(), dismissed: new Map() };
  try {
    if (fs.statSync(file).size > MAX_BYTES) return empty;
    const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
    for (const kind of ['read', 'dismissed']) {
      const obj = raw && typeof raw[kind] === 'object' && raw[kind] ? raw[kind] : {};
      for (const [id, at] of Object.entries(obj)) if (isId(id) && isTime(at)) empty[kind].set(id, at);
    }
  } catch { /* missing or corrupt: start clean */ }
  return empty;
}

function writeMarks(file, marks, now) {
  const out = {};
  for (const kind of ['read', 'dismissed']) {
    const recent = [...marks[kind]].filter(([, at]) => now - at <= KEEP_MS)
      .sort((a, b) => b[1] - a[1]).slice(0, MAX_MARKS);
    marks[kind] = new Map(recent);
    out[kind] = Object.fromEntries(recent);
  }
  try {
    const tmp = `${file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(out));
    fs.renameSync(tmp, file);
    return true;
  } catch {
    return false;
  }
}

// file: where marks are saved (null keeps them in memory, for tests). now: clock, for tests.
function createCardStore({ file = null, cap = CAP, now = Date.now } = {}) {
  const marks = file ? readMarks(file) : { read: new Map(), dismissed: new Map() };
  let cards = []; // { runId, threadId, title, status, completedAt, snippet, wokeAt? }, newest first
  // One card per thread: the latest finished turn. latest remembers the newest turn seen for each
  // thread, dismissed ones included, so an older turn arriving later never comes back.
  const latest = new Map(); // thread key -> completedAt
  const keyOf = (run) => (typeof run.threadId === 'string' && run.threadId ? run.threadId : `run:${run.runId}`);
  const chip = new Map(); // run id -> wake time, for a woken card not yet opened, dismissed or seen
  const awake = new Set(); // thread keys that woke while snoozed, so a later run there is not news
  const save = () => (file ? writeMarks(file, marks, now()) : true);
  // Newest first, and a woken card is news: it sorts by its wake too, so it comes to the front even
  // though its turn finished earlier.
  const sortAt = (c) => (typeof c.wokeAt === 'number' && c.wokeAt > c.completedAt ? c.wokeAt : c.completedAt);

  const cardOf = (run) => ({
    runId: run.runId,
    threadId: run.threadId,
    title: String(run.title || 'Untitled thread'),
    status: run.status === 'failed' ? 'failed' : 'completed',
    completedAt: run.completedAt,
    snippet: String(run.snippet || ''),
  });

  return {
    // A finished run from the status source. A newer turn on a thread replaces that thread's card
    // (and is unread again, even if the older card was read or dismissed). Returns true if the
    // list changed.
    add(run) {
      if (!run || !isId(run.runId) || !isTime(run.completedAt)) return false;
      const key = keyOf(run);
      const seen = latest.get(key);
      // A new turn on a thread that woke earlier ends that wake: its old card (with the chip) is
      // replaced by the fresh one below.
      if (awake.has(key)) {
        awake.delete(key);
        for (const c of cards) if (keyOf(c) === key) chip.delete(c.runId);
      }
      if (cards.some((c) => c.runId === run.runId)) return false;
      if (seen !== undefined && run.completedAt <= seen) return false; // an older turn
      latest.set(key, run.completedAt);
      const before = cards.length;
      cards = cards.filter((c) => keyOf(c) !== key);
      const replaced = cards.length !== before;
      if (marks.dismissed.has(run.runId)) return replaced;
      cards = [...cards.filter((c) => c.runId !== run.runId), cardOf(run)]
        .sort((a, b) => sortAt(b) - sortAt(a)).slice(0, cap);
      return cards.some((c) => c.runId === run.runId) || replaced;
    },

    // A thread went to sleep (#111): its card comes out of the list. Returns true if it changed.
    hide(threadId) {
      const key = String(threadId || '');
      if (!key) return false;
      const before = cards.length;
      cards = cards.filter((c) => keyOf(c) !== key);
      return cards.length !== before;
    },

    // A thread woke (#111). Its latest card comes back at the front and unread, with its chip, even
    // if it was dismissed before; `seen` (T3 Code was visited after the wake) brings it back with
    // no chip and its marks intact, or leaves it dismissed. `run` is the wake's thread as a card
    // ({ runId, threadId, title, status, completedAt }); without one there is no card to bring back
    // (the wake shows as the live card instead). Returns true if the list changed.
    wake(threadId, run, { wokeAt, seen = false } = {}) {
      const key = String(threadId || '');
      if (!key || !run || !isId(run.runId) || !isTime(run.completedAt) || !isTime(wokeAt)) return false;
      if (seen && marks.dismissed.has(run.runId)) return false;
      awake.add(key);
      const known = latest.get(key);
      if (known === undefined || run.completedAt >= known) latest.set(key, run.completedAt);
      const rest = cards.filter((c) => keyOf(c) !== key);
      if (seen) chip.delete(run.runId);
      else { marks.read.delete(run.runId); marks.dismissed.delete(run.runId); chip.set(run.runId, wokeAt); }
      const base = { ...cardOf(run), ...(seen ? {} : { wokeAt }) };
      cards = [...rest, base].sort((a, b) => sortAt(b) - sortAt(a)).slice(0, cap);
      return true;
    },

    // T3 Code was visited at `at` (#111): a card whose wake is at or before that visit is no longer
    // news, so its chip goes. Returns true if a chip was cleared.
    markVisited(at) {
      const t = Number(at);
      if (!Number.isFinite(t)) return false;
      let changed = false;
      for (const [runId, wokeAt] of chip) if (wokeAt <= t) { chip.delete(runId); changed = true; }
      return changed;
    },

    get(runId) { return cards.find((c) => c.runId === runId) || null; },

    // Opening a card marks it read, which clears its Woke chip too (#111).
    markRead(runId) {
      const c = this.get(runId);
      if (!c || marks.read.has(runId)) return false;
      marks.read.set(runId, c.completedAt);
      chip.delete(runId);
      save();
      return true;
    },

    markAllRead() {
      let changed = false;
      for (const c of cards) {
        if (!marks.read.has(c.runId)) { marks.read.set(c.runId, c.completedAt); changed = true; }
        if (chip.delete(c.runId)) changed = true;
      }
      if (changed) save();
      return changed;
    },

    dismiss(runId) {
      const c = this.get(runId);
      if (!c) return false;
      cards = cards.filter((x) => x !== c);
      marks.dismissed.set(runId, c.completedAt);
      chip.delete(runId);
      save();
      return true;
    },

    unread() { return cards.filter((c) => !marks.read.has(c.runId)).length; },

    // What the renderer gets: no thread ids (opening goes back through the main process). `wokeAt`
    // is when the card woke, or null: the renderer draws its "Woke" chip from it. It comes from the
    // chip map, so clearing the chip (open, dismiss, visit) clears what the renderer draws, while
    // the card keeps its place in the deck.
    view() {
      return cards.map((c) => ({
        id: c.runId, title: c.title, status: c.status, completedAt: c.completedAt,
        snippet: c.snippet, read: marks.read.has(c.runId), wokeAt: chip.get(c.runId) || null,
      }));
    },
  };
}

module.exports = { CAP, KEEP_MS, createCardStore, readMarks };
