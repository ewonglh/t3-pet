// Turns T3 Code's state DB into one pet status. Read-only: only SELECTs, on a connection the
// caller opened with readOnly. Shared by the in-process reader and poll-child.js.
'use strict';

const RECENT_MS = 6000; // how long "done" / "error" stays up after a run finishes
const STALE_RUN_MS = 6 * 60 * 60 * 1000; // ignore "running" rows left behind by a crash

const LIVE = `t.thread_id IS NULL OR (t.archived_at IS NULL AND t.deleted_at IS NULL)`;

// Subagents: T3 links each subagent's thread to the thread that started it. A subagent is part of
// its parent's work, so its own runs never become a card, a "done" flash or the live thread, and a
// parent counts as working while any of its subagents runs. A subagent waiting on you is the
// exception: it still shows (pending), since the question has to be answered in its own thread.
// Older T3 builds have no subagents table; then every thread counts as a top-level one.
const SUBAGENTS = 'orchestration_v2_projection_subagents';
const SUB_DONE = `('completed', 'failed', 'cancelled', 'interrupted', 'rolled_back')`;
const notSubagent = (col, has) => (has ? `AND NOT EXISTS (SELECT 1 FROM ${SUBAGENTS} c WHERE c.child_thread_id = ${col})` : '');

const sqlFor = (has) => ({
  running: `SELECT r.thread_id, r.requested_at, t.title FROM orchestration_v2_projection_runs r
    LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
    WHERE r.status = 'running' AND (${LIVE}) ${notSubagent('r.thread_id', has)} ORDER BY r.requested_at DESC`,
  // Parent threads with subagents still running, whether or not the parent's own run has ended.
  ...(has ? {
    busy: `SELECT s.thread_id, MAX(s.started_at) AS started_at, COUNT(*) AS n, t.title FROM ${SUBAGENTS} s
      LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = s.thread_id
      WHERE s.completed_at IS NULL AND s.status NOT IN ${SUB_DONE} AND (${LIVE}) ${notSubagent('s.thread_id', has)}
      GROUP BY s.thread_id ORDER BY MAX(s.started_at) DESC`,
  } : {}),
  pending: `SELECT q.thread_id, q.created_at, t.title FROM orchestration_v2_projection_runtime_requests q
    LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = q.thread_id
    WHERE q.status = 'pending' AND (${LIVE})
      -- T3 leaves orphaned 'pending' rows on threads whose run already ended; only a live run can wait on you.
      AND EXISTS (SELECT 1 FROM orchestration_v2_projection_runs r
        WHERE r.thread_id = q.thread_id AND r.status = 'running')
    ORDER BY q.created_at DESC`,
  finished: `SELECT r.run_id, r.thread_id, r.status, r.completed_at, t.title FROM orchestration_v2_projection_runs r
    LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
    WHERE r.status IN ('completed', 'failed') AND r.completed_at IS NOT NULL ${notSubagent('r.thread_id', has)}
    ORDER BY r.completed_at DESC LIMIT 5`,
  // Cards: finished runs on threads that still exist and are not archived or deleted.
  // completed_at is an ISO string in UTC, so comparing it as text sorts correctly.
  cards: `SELECT r.run_id, r.thread_id, r.status, r.completed_at, t.title FROM orchestration_v2_projection_runs r
    JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
    WHERE r.status IN ('completed', 'failed') AND r.completed_at >= ?
      AND t.archived_at IS NULL AND t.deleted_at IS NULL ${notSubagent('r.thread_id', has)}
    ORDER BY r.completed_at DESC LIMIT ?`,
  // A run has many assistant messages (narration between tool calls); the last finished one is the answer.
  answer: `SELECT json_extract(payload_json, '$.text') AS text FROM orchestration_v2_projection_messages
    WHERE run_id = ? AND role = 'assistant' AND streaming = 0
      AND json_extract(payload_json, '$.text') IS NOT NULL
    ORDER BY created_at DESC LIMIT 1`,
});

const LOOKBACK_MS = 24 * 60 * 60 * 1000; // how far back completed runs are reported at start-up
const MAX_CARD_RUNS = 20;
const SNIPPET_MAX = 160;

const cache = new WeakMap();
function stmts(db) {
  let s = cache.get(db);
  if (!s) {
    // Prepared on first use, so a query only needs the tables it reads.
    const has = !!db.prepare(`SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?`).get(SUBAGENTS);
    s = {};
    for (const [k, sql] of Object.entries(sqlFor(has))) {
      let stmt = null;
      Object.defineProperty(s, k, { get: () => stmt || (stmt = db.prepare(sql)) });
    }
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

// Priority: waiting on you > error > done > working > idle.
function computeStatus(db, now = Date.now()) {
  const s = stmts(db);
  const pending = s.pending.all();
  const fresh = (v) => !(now - parseTime(v) > STALE_RUN_MS);
  const busy = s.busy ? s.busy.all().filter((r) => fresh(r.started_at)) : [];
  const own = s.running.all().filter((r) => fresh(r.requested_at));
  // A parent whose own run has ended but whose subagents are still going is still working.
  const running = [
    ...own,
    ...busy.filter((b) => !own.some((r) => r.thread_id === b.thread_id))
      .map((b) => ({ thread_id: b.thread_id, requested_at: b.started_at, title: b.title })),
  ].sort((a, b) => parseTime(b.requested_at) - parseTime(a.requested_at));
  const subagents = new Map(busy.map((b) => [b.thread_id, b.n]));
  const recent = s.finished.all().filter((r) => {
    const t = parseTime(r.completed_at);
    return t && now - t <= RECENT_MS && now - t > -60000;
  });
  const failed = recent.find((r) => r.status === 'failed');
  const completed = recent.find((r) => r.status === 'completed');
  const live = liveOf(pending, running, subagents);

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
// thread is live (not archived or deleted) and that finished within the look-back window.
function finishedRuns(db, now = Date.now()) {
  const since = new Date(now - LOOKBACK_MS).toISOString();
  return stmts(db).cards.all(since, MAX_CARD_RUNS).map((r) => ({
    runId: r.run_id,
    threadId: r.thread_id,
    title: r.title || '',
    status: r.status === 'failed' ? 'failed' : 'completed',
    completedAt: parseTime(r.completed_at),
    snippet: answerSnippet(db, r.run_id),
  }));
}

// Most recent thread title, used as the bubble caption for demo hotkeys.
function latestTitle(db) {
  try {
    const row = db.prepare(`SELECT title FROM orchestration_v2_projection_threads
      WHERE archived_at IS NULL AND deleted_at IS NULL AND title IS NOT NULL AND title != ''
      ORDER BY rowid DESC LIMIT 1`).get();
    return row ? row.title : '';
  } catch {
    return '';
  }
}

module.exports = { computeStatus, finishedRuns, makeSnippet, latestTitle, LOOKBACK_MS, parseTime, RECENT_MS };
