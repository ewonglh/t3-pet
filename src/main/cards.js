// Completed-thread cards: one per thread (its latest finished turn), newest first, and which are
// read or dismissed.
// Read and dismissed marks are saved in cards.json in Electron's userData folder (never under
// ~/.t3), so a restart does not bring dismissed cards back: at start-up the status source reports
// the last 24 hours of runs again. Marks older than that are dropped when the file is written.
//
// Snoozed threads (#111). A thread that is asleep has its card taken out of the list (hide); a
// wake brings its latest card back, unread and at the front, with a "Woke" chip (wake). Opening or
// dismissing the card clears the chip, and so does a visit to the thread in T3 Code (markVisited).
// Opening or dismissing a woken card is saved too (wokeSeen, wokeGone: run id -> wake time), so
// the start-up replay of that same wake does not bring the chip or a dismissed card back.
// See docs/cards.md for the rules.
'use strict';
const fs = require('node:fs');

const CAP = 20; // cards held; the oldest drop off when a new one arrives
const KEEP_MS = 25 * 60 * 60 * 1000; // a little over the 24 hours the status source replays
// A wake is replayed at every start-up until the thread is visited in T3 Code, however old it is,
// so its marks are kept for longer than the turn marks.
const WOKE_KEEP_MS = 30 * 24 * 60 * 60 * 1000;
const KINDS = { read: KEEP_MS, dismissed: KEEP_MS, wokeSeen: WOKE_KEEP_MS, wokeGone: WOKE_KEEP_MS };
const MAX_MARKS = 1000;
const MAX_BYTES = 256 * 1024;
const RUN_ID = /^[\w.:-]{1,200}$/;

const isId = (v) => typeof v === 'string' && RUN_ID.test(v);
const isTime = (v) => typeof v === 'number' && Number.isFinite(v) && v > 0;

const emptyMarks = () => Object.fromEntries(Object.keys(KINDS).map((k) => [k, new Map()]));

// marks: { [runId]: time } for each kind (completedAt, or the wake time for a woken card). Anything
// odd in the file is skipped.
function readMarks(file) {
  const empty = emptyMarks();
  try {
    if (fs.statSync(file).size > MAX_BYTES) return empty;
    const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
    for (const kind of Object.keys(KINDS)) {
      const obj = raw && typeof raw[kind] === 'object' && raw[kind] ? raw[kind] : {};
      for (const [id, at] of Object.entries(obj)) if (isId(id) && isTime(at)) empty[kind].set(id, at);
    }
  } catch { /* missing or corrupt: start clean */ }
  return empty;
}

function writeMarks(file, marks, now) {
  const out = {};
  for (const [kind, keep] of Object.entries(KINDS)) {
    const recent = [...marks[kind]].filter(([, at]) => now - at <= keep)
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
  const marks = file ? readMarks(file) : emptyMarks();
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
  // A woken card's read and dismissed marks are dated by its wake, so a turn older than the replay
  // window does not lose them at the next write.
  const markAt = sortAt;
  // Opening or dismissing a woken card answers that wake for good: saved, so its replay at the
  // next start-up stays quiet (wake below).
  const ackWake = (c, gone) => {
    const at = chip.get(c.runId);
    if (at === undefined) return;
    chip.delete(c.runId);
    marks.wokeSeen.set(c.runId, at);
    if (gone) marks.wokeGone.set(c.runId, at);
  };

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
      // This wake was already opened or dismissed in the pet (maybe before a restart).
      if ((marks.wokeGone.get(run.runId) || 0) >= wokeAt) return false;
      if ((marks.wokeSeen.get(run.runId) || 0) >= wokeAt) {
        seen = true;
        if (!marks.read.has(run.runId)) marks.read.set(run.runId, wokeAt);
      }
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

    // The thread was visited in T3 Code at `at` (#111): its card, if woken at or before that visit,
    // is no longer news, so its chip goes. Other threads' chips are untouched. Returns true if a
    // chip was cleared.
    markVisited(threadId, at) {
      const key = String(threadId || '');
      const t = Number(at);
      if (!key || !Number.isFinite(t)) return false;
      let changed = false;
      for (const c of cards) {
        if (keyOf(c) !== key) continue;
        const wokeAt = chip.get(c.runId);
        if (wokeAt !== undefined && wokeAt <= t) { chip.delete(c.runId); changed = true; }
      }
      return changed;
    },

    get(runId) { return cards.find((c) => c.runId === runId) || null; },

    // Opening a card marks it read, which clears its Woke chip too (#111).
    markRead(runId) {
      const c = this.get(runId);
      if (!c || marks.read.has(runId)) return false;
      marks.read.set(runId, markAt(c));
      ackWake(c, false);
      save();
      return true;
    },

    markAllRead() {
      let changed = false;
      for (const c of cards) {
        if (!marks.read.has(c.runId)) { marks.read.set(c.runId, markAt(c)); changed = true; }
        if (chip.has(c.runId)) { ackWake(c, false); changed = true; }
      }
      if (changed) save();
      return changed;
    },

    dismiss(runId) {
      const c = this.get(runId);
      if (!c) return false;
      cards = cards.filter((x) => x !== c);
      marks.dismissed.set(runId, markAt(c));
      ackWake(c, true);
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
