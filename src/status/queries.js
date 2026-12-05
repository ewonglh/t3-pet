// Turns T3 Code's state DB into one pet status. Read-only: only SELECTs, on a connection the
// caller opened with readOnly. Shared by the in-process reader and poll-child.js.
'use strict';
const S = require('../shared/snooze');

const RECENT_MS = 6000; // how long "done" / "error" stays up after a run finishes
const STALE_RUN_MS = 6 * 60 * 60 * 1000; // ignore "running" rows left behind by a crash
// A thought older than this is not shown on the live card (#195): a run can go a while between
// reasoning steps (a long tool call), and a line that stopped changing 60 s ago reads as stuck.
const THOUGHT_MAX_AGE_MS = 60 * 1000;

const LIVE = `t.thread_id IS NULL OR (t.archived_at IS NULL AND t.deleted_at IS NULL)`;

// Settled threads: T3 Code moves a thread to its "settled" side when it is done and you have moved
// on (mostly by auto-settle, some manually). They should not show as cards or as the live card.
// Settled state lives in threads.payload_json as settledAt / unsettledAt (`settledOverride` also
// records a manual settle or un-settle). A thread counts as settled when it was settled more
// recently than it was un-settled. Needs the payload_json column; a build without it (or without
// the keys) counts every thread as active, so this keeps working across versions.
const settledNow = (alias) => `(json_extract(${alias}.payload_json, '$.settledAt') IS NOT NULL
  AND (json_extract(${alias}.payload_json, '$.unsettledAt') IS NULL
    OR json_extract(${alias}.payload_json, '$.settledAt') > json_extract(${alias}.payload_json, '$.unsettledAt')))`;
const notSettled = (has) => (has ? `AND NOT ${settledNow('t')}` : '');

// Snoozed ("asleep") threads (#111): T3 Code hides a thread until a timer (or a hand-raise) wakes
// it. The pet treats one like a settled thread. The rules are the same ones the live path uses
// (src/shared/snooze.js); SQL cannot express them (they compare several timestamps and a request
// kind), so the few threads that have a snooze are read as facts and filtered here. The map is
// rebuilt on each poll. A build without the runtime-request kind column reads a NULL there, which
// counts as no request, so older schemas keep working.
const snoozeSql = (hasKind) => `SELECT t.thread_id, t.title,
    json_extract(t.payload_json, '$.snoozedUntil') AS snoozed_until,
    json_extract(t.payload_json, '$.snoozedAt') AS snoozed_at,
    json_extract(t.payload_json, '$.lastVisitedAt') AS last_visited_at,
    json_extract(t.payload_json, '$.updatedAt') AS updated_at,
    json_extract(t.payload_json, '$.latestRunCompletedAt') AS latest_run_completed_at,
    json_extract(t.payload_json, '$.pendingGuestMessageCount') AS guest_count,
    (SELECT ${hasKind ? 'q.kind' : 'NULL'} FROM orchestration_v2_projection_runtime_requests q
      WHERE q.thread_id = t.thread_id AND q.status = 'pending'
        -- Only a live run can wait on you: T3 leaves orphaned pending rows behind.
        AND EXISTS (SELECT 1 FROM orchestration_v2_projection_runs rr WHERE rr.thread_id = q.thread_id AND rr.status = 'running')
      ORDER BY q.created_at DESC LIMIT 1) AS request_kind,
    (SELECT q.created_at FROM orchestration_v2_projection_runtime_requests q
      WHERE q.thread_id = t.thread_id AND q.status = 'pending'
        AND EXISTS (SELECT 1 FROM orchestration_v2_projection_runs rr WHERE rr.thread_id = q.thread_id AND rr.status = 'running')
      ORDER BY q.created_at DESC LIMIT 1) AS request_created_at,
    (SELECT r.run_id FROM orchestration_v2_projection_runs r
      WHERE r.thread_id = t.thread_id ORDER BY r.requested_at DESC LIMIT 1) AS run_id,
    (SELECT r.status FROM orchestration_v2_projection_runs r
      WHERE r.thread_id = t.thread_id ORDER BY r.requested_at DESC LIMIT 1) AS run_status,
    (SELECT r.completed_at FROM orchestration_v2_projection_runs r
      WHERE r.thread_id = t.thread_id ORDER BY r.requested_at DESC LIMIT 1) AS run_completed_at
  FROM orchestration_v2_projection_threads t
  WHERE json_extract(t.payload_json, '$.snoozedUntil') IS NOT NULL`;

// Subagents: T3 links each subagent's thread to the thread that started it. A subagent is part of
// its parent's work, so its own runs never become a card, a "done" flash or the live thread, and a
// parent counts as working while any of its subagents runs. A subagent waiting on you is the
// exception: it still shows (pending), since the question has to be answered in its own thread.
// Older T3 builds have no subagents table; then every thread counts as a top-level one.
const SUBAGENTS = 'orchestration_v2_projection_subagents';
const SUB_DONE = `('completed', 'failed', 'cancelled', 'interrupted', 'rolled_back')`;
const notSubagent = (has, col) => (has ? `AND NOT EXISTS (SELECT 1 FROM ${SUBAGENTS} c WHERE c.child_thread_id = ${col})` : '');

const sqlFor = (hasSubagents, hasPayload, canSnooze = false, hasKind = false) => ({
  running: `SELECT r.run_id, r.thread_id, r.requested_at, t.title FROM orchestration_v2_projection_runs r
    LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
    WHERE r.status = 'running' AND (${LIVE}) ${notSubagent(hasSubagents, 'r.thread_id')} ${notSettled(hasPayload)} ORDER BY r.requested_at DESC`,
  // Parent threads with subagents still running, whether or not the parent's own run has ended.
  ...(hasSubagents ? {
    busy: `SELECT s.thread_id, MAX(s.started_at) AS started_at, COUNT(*) AS n, t.title FROM ${SUBAGENTS} s
      LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = s.thread_id
      WHERE s.completed_at IS NULL AND s.status NOT IN ${SUB_DONE} AND (${LIVE}) ${notSubagent(hasSubagents, 's.thread_id')} ${notSettled(hasPayload)}
      GROUP BY s.thread_id ORDER BY MAX(s.started_at) DESC`,
  } : {}),
  pending: `SELECT q.thread_id, q.created_at, t.title FROM orchestration_v2_projection_runtime_requests q
    LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = q.thread_id
    WHERE q.status = 'pending' AND (${LIVE}) ${notSettled(hasPayload)}
      -- T3 leaves orphaned 'pending' rows on threads whose run already ended; only a live run can wait on you.
      AND EXISTS (SELECT 1 FROM orchestration_v2_projection_runs r
        WHERE r.thread_id = q.thread_id AND r.status = 'running')
    ORDER BY q.created_at DESC`,
  finished: `SELECT r.run_id, r.thread_id, r.status, r.completed_at, t.title FROM orchestration_v2_projection_runs r
    LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
    WHERE r.status IN ('completed', 'failed') AND r.completed_at IS NOT NULL ${notSubagent(hasSubagents, 'r.thread_id')} ${notSettled(hasPayload)}
    ORDER BY r.completed_at DESC LIMIT 5`,
  // Cards: finished runs on threads that still exist, are not archived or deleted, and are not
  // settled. completed_at is an ISO string in UTC, so comparing it as text sorts correctly.
  cards: `SELECT r.run_id, r.thread_id, r.status, r.completed_at, t.title FROM orchestration_v2_projection_runs r
    JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
    WHERE r.status IN ('completed', 'failed') AND r.completed_at >= ?
      AND t.archived_at IS NULL AND t.deleted_at IS NULL ${notSubagent(hasSubagents, 'r.thread_id')} ${notSettled(hasPayload)}
    ORDER BY r.completed_at DESC LIMIT ?`,
  // A run has many assistant messages (narration between tool calls); the last finished one is the answer.
  answer: `SELECT json_extract(payload_json, '$.text') AS text FROM orchestration_v2_projection_messages
    WHERE run_id = ? AND role = 'assistant' AND streaming = 0
      AND json_extract(payload_json, '$.text') IS NOT NULL
    ORDER BY created_at DESC LIMIT 1`,
  // The live card's thought (#195): the newest reasoning step of the run that thread is doing. A
  // run-scoped lookup on the (run_id, ordinal) index, so it is a short range scan rather than a
  // table scan. Only the first 200 characters are read here; src/shared/thought.js cuts it to a line.
  thought: `SELECT substr(json_extract(payload_json, '$.text'), 1, 200) AS text, updated_at
    FROM orchestration_v2_projection_turn_items
    WHERE run_id = ? AND type = 'reasoning' ORDER BY ordinal DESC LIMIT 1`,
  ...(canSnooze ? { snoozes: snoozeSql(hasKind) } : {}),
});

const LOOKBACK_MS = 24 * 60 * 60 * 1000; // how far back completed runs are reported at start-up
const MAX_CARD_RUNS = 20;
const SNIPPET_MAX = 160;

const hasTable = (db, name) => !!db.prepare(`SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?`).get(name);
const hasColumn = (db, table, column) => {
  try { return db.prepare(`PRAGMA table_info(${table})`).all().some((c) => c.name === column); } catch { return false; }
};

const cache = new WeakMap();
function stmts(db) {
  let s = cache.get(db);
  if (!s) {
    // Prepared on first use, so a query only needs the tables it reads. A build without the
    // payload_json column (or the subagents table) falls back to the older, unfiltered queries.
    const hasSubagents = hasTable(db, SUBAGENTS);
    const hasPayload = hasColumn(db, 'orchestration_v2_projection_threads', 'payload_json');
    // Snoozes need the payload plus the two tables their facts come from; a DB with only some of
    // those (an old build, the tests) keeps working without the filter.
    const canSnooze = hasPayload && hasTable(db, 'orchestration_v2_projection_runs')
      && hasTable(db, 'orchestration_v2_projection_runtime_requests');
    const hasKind = canSnooze && hasColumn(db, 'orchestration_v2_projection_runtime_requests', 'kind');
    s = {};
    for (const [k, sql] of Object.entries(sqlFor(hasSubagents, hasPayload, canSnooze, hasKind))) {
      let stmt = null;
      Object.defineProperty(s, k, { get: () => stmt || (stmt = db.prepare(sql)) });
    }
    s.hasPayload = hasPayload;
    cache.set(db, s);
  }
  return s;
}

// T3 stores ISO strings in UTC; tolerate a missing "Z" or a space separator.
function parseTime(v) {
  if (v == null) return NaN;
  if (typeof v === 'number') return v > 1e12 ? v : v * 1000;
  let s = String(v).trim().replace(' ', 'T');
  if (!/[zZ]|[+-]\d\d:?\d\d$/.test(s)) s += 'Z';
  return Date.parse(s);
}

// The snoozed threads: their facts, their state by the shared rule, and the thread as a card when
// its latest run can supply one (for a wake to bring the card back). One query, over the snoozed
// threads only, so a database with no snoozes costs nothing extra.
function snoozeState(db, now = Date.now()) {
  const s = stmts(db);
  if (!s.snoozes) return [];
  return s.snoozes.all().map((row) => {
    const facts = S.fromRow(row);
    const state = S.stateOf(facts, { now });
    const completedAt = parseTime(row.run_completed_at);
    const run = row.run_id && Number.isFinite(completedAt)
      ? { runId: row.run_id, threadId: row.thread_id, title: row.title || '', status: row.run_status === 'failed' ? 'failed' : 'completed', completedAt }
      : null;
    return { threadId: row.thread_id, title: row.title || '', facts, state, run };
  });
}

// The threads that are asleep right now, by the same rules the live path uses (#111): their ids,
// for filtering runs and activity.
function asleepThreads(db, now = Date.now()) {
  return asleepSet(snoozeState(db, now));
}

// The same set, made from entries already read by snoozeState: one poll reads the snoozed list once
// and hands its asleep set to computeStatus and finishedRuns (#210).
function asleepSet(entries) {
  return new Set((Array.isArray(entries) ? entries : []).filter((t) => t.state.asleep).map((t) => t.threadId));
}

// Priority: waiting on you > error > done > working > idle. `asleep` is the set from asleepSet(); a
// caller that has already read the snoozed list passes it so the list is not scanned again (#210).
// Without one this reads it itself, so other callers and the tests work as they did.
function computeStatus(db, now = Date.now(), asleep = null) {
  const s = stmts(db);
  const asleepIds = asleep || asleepThreads(db, now);
  const keep = (rows) => (asleepIds.size ? rows.filter((r) => !asleepIds.has(r.thread_id)) : rows);
  const pending = keep(s.pending.all());
  const fresh = (v) => !(now - parseTime(v) > STALE_RUN_MS);
  const busy = s.busy ? keep(s.busy.all()).filter((r) => fresh(r.started_at)) : [];
  const own = keep(s.running.all()).filter((r) => fresh(r.requested_at));
  // A parent whose own run has ended but whose subagents are still going is still working.
  const running = [
    ...own,
    ...busy.filter((b) => !own.some((r) => r.thread_id === b.thread_id))
      .map((b) => ({ thread_id: b.thread_id, requested_at: b.started_at, title: b.title })),
  ].sort((a, b) => parseTime(b.requested_at) - parseTime(a.requested_at));
  const subagents = new Map(busy.map((b) => [b.thread_id, b.n]));
  const recent = keep(s.finished.all()).filter((r) => {
    const t = parseTime(r.completed_at);
    return t && now - t <= RECENT_MS && now - t > -60000;
  });
  const failed = recent.find((r) => r.status === 'failed');
  const completed = recent.find((r) => r.status === 'completed');
  const live = liveOf(pending, running, subagents);
  // The live card's thought (#195): the newest reasoning step of the run the live card's thread is
  // doing. A waiting thread has no running row of its own in `pending`, so `running` is where its
  // run_id is. A parent working only for a subagent has no run_id here, and gets no thought rather
  // than another thread's.
  if (live && live.state === 'working') {
    const top = running.find((r) => r.thread_id === live.threadId);
    const thought = top && top.run_id ? thoughtOf(db, top.run_id, now) : null;
    if (thought) Object.assign(live, thought);
  }

  if (pending.length) {
    const p = pending[0];
    return { state: 'waiting', title: p.title || '', count: pending.length, key: `waiting:${p.thread_id}:${p.created_at}`, threadId: p.thread_id || null, live };
  }
  if (failed) return { state: 'error', title: failed.title || '', count: 1, key: `error:${failed.run_id}`, threadId: failed.thread_id || null, live };
  if (completed) return { state: 'done', title: completed.title || '', count: 1, key: `done:${completed.run_id}`, threadId: completed.thread_id || null, live };
  if (running.length) {
    const r = running[0];
    return { state: 'working', title: r.title || '', count: running.length, key: `working:${r.thread_id}`, threadId: r.thread_id || null, live };
  }
  return { state: 'idle', title: '', count: 0, key: 'idle', live: null };
}

// The latest reasoning step of one run, as the live card's source (#195): the first 200 characters
// of its text and when it was written (epoch ms). Null when the run has no reasoning row yet, or the
// newest one is older than THOUGHT_MAX_AGE_MS. The display line (markdown stripped, cut to 60) is
// made from this in the main process by src/shared/thought.js: this file is loaded by the poller's
// Worker and child too, and they cannot reach a module inside app.asar.
function thoughtOf(db, runId, now) {
  let row;
  try { row = stmts(db).thought.get(runId); } catch { return null; } // no turn_items table: no thought
  if (!row || typeof row.text !== 'string') return null;
  const at = parseTime(row.updated_at);
  if (!at || now - at > THOUGHT_MAX_AGE_MS) return null;
  return { thought: row.text, thoughtAt: at };
}

// The thread to show on the live card, whatever the pet is showing: the latest one waiting on you,
// else the latest one running. `more` counts the other threads that are running or waiting, and
// `threadIds` lists every one of them (the live one included), so their older cards can be hidden.
// `subagents` counts the live thread's running subagents.
// A "done" or "error" flash outranks working for the pet, but not for the card.
function liveOf(pending, running, subagents = new Map()) {
  const top = pending[0] || running[0];
  if (!top) return null;
  const threads = new Set([...pending, ...running].map((r) => r.thread_id).filter(Boolean));
  return {
    state: pending[0] ? 'waiting' : 'working',
    title: top.title || '',
    threadId: top.thread_id || null,
    more: Math.max(0, threads.size - 1),
    threadIds: [...threads],
    subagents: subagents.get(top.thread_id) || 0,
  };
}

// One line of plain text from a message: markdown marks and line breaks removed, cut at max.
function makeSnippet(text, max = SNIPPET_MAX) {
  if (typeof text !== 'string') return '';
  let s = text
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/^\s{0,3}(#{1,6}|[-*+>]|\d+[.)])\s+/gm, '')
    .replace(/[*_`~]+/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  if (s.length > max) s = s.slice(0, max - 1).trimEnd() + '…';
  return s;
}

// A finished run's answer never changes, so look it up once.
const snippets = new Map();
function answerSnippet(db, runId) {
  if (snippets.has(runId)) return snippets.get(runId);
  const row = stmts(db).answer.get(runId);
  const snippet = row ? makeSnippet(row.text) : '';
  if (snippets.size >= 200) snippets.delete(snippets.keys().next().value);
  snippets.set(runId, snippet);
  return snippet;
}

// Finished runs for cards, newest first, in the shape onRunCompleted emits. Only runs whose
// thread is live (not archived or deleted) and that finished within the look-back window. A run on
// an asleep thread is left out, as a settled one is (#111); a woken thread's card shows as usual.
// `asleep` is the same optional set computeStatus takes, so one poll reads the snoozed list once.
function finishedRuns(db, now = Date.now(), asleep = null) {
  const since = new Date(now - LOOKBACK_MS).toISOString();
  const asleepIds = asleep || asleepThreads(db, now);
  return stmts(db).cards.all(since, MAX_CARD_RUNS)
    .filter((r) => !asleepIds.has(r.thread_id))
    .map((r) => ({
      runId: r.run_id,
      threadId: r.thread_id,
      title: r.title || '',
      status: r.status === 'failed' ? 'failed' : 'completed',
      completedAt: parseTime(r.completed_at),
      snippet: answerSnippet(db, r.run_id),
    }));
}

// Most recent thread title, used as the bubble caption for demo hotkeys. Settled threads are
// skipped, same as the cards. The prepared statement is cached with the others.
function latestTitle(db) {
  try {
    let s = cache.get(db);
    if (!s) { stmts(db); s = cache.get(db); }
    if (!s.latestTitleStmt) {
      s.latestTitleStmt = db.prepare(`SELECT t.title FROM orchestration_v2_projection_threads t
        WHERE t.archived_at IS NULL AND t.deleted_at IS NULL AND t.title IS NOT NULL AND t.title != ''
          ${notSettled(s.hasPayload)}
        ORDER BY t.rowid DESC LIMIT 1`);
    }
    const row = s.latestTitleStmt.get();
    return row ? row.title : '';
  } catch {
    return '';
  }
}

module.exports = { asleepSet, asleepThreads, computeStatus, finishedRuns, makeSnippet, latestTitle, snoozeState, LOOKBACK_MS, parseTime, RECENT_MS };
