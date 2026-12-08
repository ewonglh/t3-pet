// Synthetic T3 state for a native preview profile (#217).
//
// Builds one small SQLite file with the same tables the native build reads, and the sample
// threads the Windows checklist asks for: completed, working, waiting, sleeping, woken and seen
// (acknowledged). Every title, id and message here is invented; nothing is copied from the
// owner's T3 database. Times are seeded relative to `now`, so a sleep, a wake and a visit are
// observable on the next poll.
//
// The file is rewritten in place rather than replaced: Windows will not let a second process
// replace a database the running preview has open. Schema stays fixed across rewrites, so the
// running build's prepared statements keep working.
//
// This is fixture data for the local reply demo. It cannot exercise the real live-server RPC.
'use strict';
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');

const { assertInsideRoot, markerText, previewPaths, readMarker, validatePreviewRoot } = require('./preview-profile');

const MINUTE = 60 * 1000;

// Every table the native status reader names. Kept whole for every scenario so the reader's
// schema detection (subagents, payload_json, runtime requests, kind) sees the same shape each
// rewrite.
const SCHEMA = `
  CREATE TABLE IF NOT EXISTS orchestration_v2_projection_threads
    (thread_id TEXT PRIMARY KEY, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
  CREATE TABLE IF NOT EXISTS orchestration_v2_projection_runs
    (run_id TEXT PRIMARY KEY, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
  CREATE TABLE IF NOT EXISTS orchestration_v2_projection_runtime_requests
    (request_id TEXT PRIMARY KEY, thread_id TEXT, created_at TEXT, status TEXT, kind TEXT);
  CREATE TABLE IF NOT EXISTS orchestration_v2_projection_messages
    (message_id TEXT PRIMARY KEY, thread_id TEXT, run_id TEXT, role TEXT, streaming INTEGER,
     created_at TEXT, payload_json TEXT);
  CREATE TABLE IF NOT EXISTS orchestration_v2_projection_turn_items
    (turn_item_id TEXT PRIMARY KEY, thread_id TEXT, run_id TEXT, ordinal INTEGER, type TEXT,
     status TEXT, updated_at TEXT, payload_json TEXT);
  CREATE TABLE IF NOT EXISTS orchestration_v2_projection_subagents
    (subagent_id TEXT PRIMARY KEY, thread_id TEXT, child_thread_id TEXT, status TEXT,
     started_at TEXT, completed_at TEXT);
`;

const TABLES = [
  'orchestration_v2_projection_subagents',
  'orchestration_v2_projection_turn_items',
  'orchestration_v2_projection_messages',
  'orchestration_v2_projection_runtime_requests',
  'orchestration_v2_projection_runs',
  'orchestration_v2_projection_threads',
];

const iso = (ms) => new Date(ms).toISOString();
const payload = (value) => (value == null ? null : JSON.stringify(value));

// A sample thread and its runs. Every block returns the same shape, so scenarios are a union.
function block({ thread, runs = [], requests = [], messages = [], turnItems = [] }) {
  return { threads: [thread], runs, requests, messages, turnItems };
}

function completedBlock(now, { id, title, completedAgoMs, answer }) {
  const completedAt = now - completedAgoMs;
  const runId = `${id}-run`;
  return block({
    thread: { id, title, payload: null },
    runs: [{ id: runId, thread: id, status: 'completed', requested: completedAt - MINUTE, completed: completedAt }],
    messages: answer
      ? [{ id: `${runId}-answer`, runId, thread: id, role: 'assistant', streaming: 0, at: completedAt, text: answer }]
      : [],
  });
}

const BLOCKS = {
  // Done flash: the run finished two seconds ago, inside the six-second window.
  completed: (now) => completedBlock(now, {
    id: 'th-preview-completed',
    title: 'Preview: completed run',
    completedAgoMs: 2 * 1000,
    answer: 'Preview fixture: the synthetic run finished and this is its answer.',
  }),
  // Working: a live run with a fresh reasoning step, so the live card shows a thought line.
  working: (now) => {
    const threadId = 'th-preview-working';
    const runId = 'run-preview-working';
    const requested = now - 20 * 1000;
    return block({
      thread: { id: threadId, title: 'Preview: working thread', payload: {} },
      runs: [{ id: runId, thread: threadId, status: 'running', requested, completed: null }],
      messages: [{ id: 'msg-preview-working', runId, thread: threadId, role: 'assistant', streaming: 1, at: now - 5 * 1000, text: 'Working on the synthetic task' }],
      turnItems: [{ id: 'turn-preview-working', runId, thread: threadId, ordinal: 1, type: 'reasoning', status: 'completed', updated: now - 15 * 1000, text: 'Reading the preview fixtures' }],
    });
  },
  // Waiting: a live run with a pending question, the highest-priority state.
  waiting: (now) => {
    const threadId = 'th-preview-waiting';
    const runId = 'run-preview-waiting';
    return block({
      thread: { id: threadId, title: 'Preview: waiting on you', payload: {} },
      runs: [{ id: runId, thread: threadId, status: 'running', requested: now - 90 * 1000, completed: null }],
      requests: [{ id: 'req-preview-waiting', thread: threadId, created: now - 30 * 1000, status: 'pending', kind: 'user_input' }],
    });
  },
  // Sleeping: the timer is still in the future and nothing raised a hand, so it is hidden.
  sleeping: (now) => completedBlock(now, {
    id: 'th-preview-sleeping',
    title: 'Preview: sleeping thread',
    completedAgoMs: 10 * MINUTE,
    answer: 'Preview fixture: a snoozed thread, hidden until its timer.',
  }),
  // Woken: the timer passed ten minutes ago and the thread was not visited since, so its card
  // returns with the "Woke" chip.
  woken: (now) => completedBlock(now, {
    id: 'th-preview-woken',
    title: 'Preview: woken thread',
    completedAgoMs: 30 * MINUTE,
    answer: 'Preview fixture: a snoozed thread whose timer has passed.',
  }),
  // Seen: woken, then visited after the wake, so the chip is cleared.
  seen: (now) => completedBlock(now, {
    id: 'th-preview-seen',
    title: 'Preview: acknowledged wake',
    completedAgoMs: 30 * MINUTE,
    answer: 'Preview fixture: a woken thread already visited.',
  }),
};

// The payload keys a snoozed thread carries. Applied after the block is built, so the sleep/wake
// times are one place.
function snoozePayload(now, { untilMs, snoozedAgoMs, visitedAgoMs }) {
  const out = {
    snoozedUntil: iso(untilMs),
    snoozedAt: iso(now - snoozedAgoMs),
    updatedAt: iso(now - snoozedAgoMs),
  };
  if (visitedAgoMs != null) out.lastVisitedAt = iso(now - visitedAgoMs);
  return out;
}

function merge(blocks) {
  return {
    threads: blocks.flatMap((b) => b.threads),
    runs: blocks.flatMap((b) => b.runs),
    requests: blocks.flatMap((b) => b.requests),
    messages: blocks.flatMap((b) => b.messages),
    turnItems: blocks.flatMap((b) => b.turnItems),
  };
}

// Scenario -> the sample threads it holds. `mixed` puts active and completed samples in one file.
const SCENARIOS = {
  idle: () => ({ threads: [], runs: [], requests: [], messages: [], turnItems: [] }),
  completed: (now) => merge([BLOCKS.completed(now)]),
  working: (now) => merge([BLOCKS.working(now)]),
  waiting: (now) => merge([BLOCKS.waiting(now)]),
  sleeping: (now) => {
    const data = merge([BLOCKS.sleeping(now)]);
    data.threads[0].payload = snoozePayload(now, { untilMs: now + 30 * MINUTE, snoozedAgoMs: 5 * MINUTE, visitedAgoMs: 10 * MINUTE });
    return data;
  },
  woken: (now) => {
    const data = merge([BLOCKS.woken(now)]);
    data.threads[0].payload = snoozePayload(now, { untilMs: now - MINUTE, snoozedAgoMs: 20 * MINUTE });
    return data;
  },
  seen: (now) => {
    const data = merge([BLOCKS.seen(now)]);
    data.threads[0].payload = snoozePayload(now, { untilMs: now - MINUTE, snoozedAgoMs: 20 * MINUTE, visitedAgoMs: 10 * 1000 });
    return data;
  },
  mixed: (now) => {
    const data = merge([
      BLOCKS.working(now),
      completedBlock(now, { id: 'th-preview-card-a', title: 'Preview: earlier card', completedAgoMs: 8 * MINUTE, answer: 'Preview fixture: a finished run from eight minutes ago.' }),
      completedBlock(now, { id: 'th-preview-card-b', title: 'Preview: older card', completedAgoMs: 45 * MINUTE, answer: 'Preview fixture: a finished run from forty-five minutes ago.' }),
      BLOCKS.sleeping(now),
      BLOCKS.woken(now),
    ]);
    data.threads.find((t) => t.id === 'th-preview-sleeping').payload =
      snoozePayload(now, { untilMs: now + 30 * MINUTE, snoozedAgoMs: 5 * MINUTE, visitedAgoMs: 10 * MINUTE });
    data.threads.find((t) => t.id === 'th-preview-woken').payload =
      snoozePayload(now, { untilMs: now - MINUTE, snoozedAgoMs: 20 * MINUTE });
    return data;
  },
};

const SCENARIO_NAMES = Object.keys(SCENARIOS);

function scenarioData(name, now = Date.now()) {
  const make = SCENARIOS[name];
  if (!make) {
    throw new Error(`unknown scenario "${name}"; choose one of: ${SCENARIO_NAMES.join(', ')}`);
  }
  return make(now);
}

// A fresh environment id for the preview profile: random, so it never mirrors the owner's.
function newEnvironmentId() {
  return crypto.randomUUID().replace(/-/g, '');
}

/** Writes `scenario` into the database at `dbPath`, replacing only that file's rows. */
function writeScenarioTo(dbPath, name, now = Date.now()) {
  const data = scenarioData(name, now);
  const db = new DatabaseSync(dbPath);
  try {
    db.exec('PRAGMA busy_timeout = 2000;');
    db.exec(SCHEMA);
    db.exec('BEGIN IMMEDIATE;');
    try {
      for (const table of TABLES) db.exec(`DELETE FROM ${table};`);
      const thread = db.prepare('INSERT INTO orchestration_v2_projection_threads (thread_id, title, archived_at, deleted_at, payload_json) VALUES (?, ?, NULL, NULL, ?)');
      for (const t of data.threads) thread.run(t.id, t.title, payload(t.payload));
      const run = db.prepare('INSERT INTO orchestration_v2_projection_runs (run_id, thread_id, status, requested_at, completed_at) VALUES (?, ?, ?, ?, ?)');
      for (const r of data.runs) run.run(r.id, r.thread, r.status, iso(r.requested), r.completed == null ? null : iso(r.completed));
      const request = db.prepare('INSERT INTO orchestration_v2_projection_runtime_requests (request_id, thread_id, created_at, status, kind) VALUES (?, ?, ?, ?, ?)');
      for (const q of data.requests) request.run(q.id, q.thread, iso(q.created), q.status, q.kind);
      const message = db.prepare('INSERT INTO orchestration_v2_projection_messages (message_id, thread_id, run_id, role, streaming, created_at, payload_json) VALUES (?, ?, ?, ?, ?, ?, ?)');
      for (const m of data.messages) message.run(m.id, m.thread, m.runId, m.role, m.streaming, iso(m.at), payload({ text: m.text }));
      const item = db.prepare('INSERT INTO orchestration_v2_projection_turn_items (turn_item_id, thread_id, run_id, ordinal, type, status, updated_at, payload_json) VALUES (?, ?, ?, ?, ?, ?, ?, ?)');
      for (const t of data.turnItems) item.run(t.id, t.thread, t.runId, t.ordinal, t.type, t.status, iso(t.updated), payload({ text: t.text }));
      db.exec('COMMIT;');
    } catch (error) {
      db.exec('ROLLBACK;');
      throw error;
    }
  } finally {
    db.close();
  }
  return data;
}

// Pip's three files: from a checkout's assets/pets/pip when there is one (so the repository runs
// the same code), otherwise from the bundle's own pets/pip, which sits beside this script.
const PIP_FILES = ['pet.json', 'spritesheet.png', 'gaze.png'];

function pipSourceDir({ repoRoot, bundleRoot }) {
  if (repoRoot) {
    const checkout = path.join(repoRoot, 'assets', 'pets', 'pip');
    if (PIP_FILES.every((name) => fs.existsSync(path.join(checkout, name)))) return checkout;
  }
  const bundled = path.join(bundleRoot, 'pets', 'pip');
  if (PIP_FILES.every((name) => fs.existsSync(path.join(bundled, name)))) return bundled;
  throw new Error(
    `no Pip art found at ${repoRoot ? path.join(repoRoot, 'assets', 'pets', 'pip') : '(no checkout)'} or ${bundled}`,
  );
}

function copyPip(sourceDir, destDir) {
  fs.mkdirSync(destDir, { recursive: true });
  for (const name of PIP_FILES) {
    fs.copyFileSync(path.join(sourceDir, name), path.join(destDir, name));
  }
}

/**
 * Creates the whole profile under a fresh, marked root: directories, marker, database, environment
 * id, the Pip-only pet folders, and a fake settings and cards file. Pip's art comes from
 * `repoRoot` when given (a checkout), else from `bundleRoot` (the unpacked preview bundle).
 * Nothing outside `root` is read or written.
 */
function prepareProfile({ root, repoRoot, bundleRoot, scenario = 'working', now = Date.now(), tempDir }) {
  const checked = validatePreviewRoot(root, { tempDir, mustExist: false });
  if (!checked.ok) throw new Error(checked.reason);
  const pip = pipSourceDir({ repoRoot, bundleRoot });
  const paths = previewPaths(checked.root);
  for (const dir of [paths.home, paths.userdata, paths.appdata, paths.appDir, paths.localAppData, paths.pets, paths.codexPets, paths.temp, paths.app]) {
    fs.mkdirSync(assertInsideRoot(checked.root, dir), { recursive: true });
  }
  fs.writeFileSync(assertInsideRoot(checked.root, paths.marker), markerText());
  copyPip(pip, assertInsideRoot(checked.root, path.join(paths.pets, 'pip')));
  copyPip(pip, assertInsideRoot(checked.root, path.join(paths.codexPets, 'pip')));
  fs.writeFileSync(assertInsideRoot(checked.root, paths.environmentId), `${newEnvironmentId()}\n`);
  // Settings shaped like the real file, so the settings window opens with its usual defaults.
  fs.writeFileSync(assertInsideRoot(checked.root, paths.settings), JSON.stringify({
    pet: null,
    follow: false,
    launchAtLogin: false,
    pollMs: 1000,
    theme: 'dark',
    section: 'general',
  }, null, 2));
  // No read or dismissed marks: every fixture card starts unread.
  fs.writeFileSync(assertInsideRoot(checked.root, paths.cards), '{}');
  writeScenarioTo(assertInsideRoot(checked.root, paths.db), scenario, now);
  return { paths, scenario };
}

/**
 * Rewrites the sample data of an existing marked profile, without touching the app: the running
 * preview picks the change up on its next poll. Refuses unmarked folders and path escapes.
 */
function updateProfile({ root, scenario, now = Date.now(), tempDir }) {
  const checked = validatePreviewRoot(root, { tempDir, mustExist: true });
  if (!checked.ok) throw new Error(checked.reason);
  if (!readMarker(checked.root)) throw new Error(`${checked.root} is not a marked preview profile`);
  const paths = previewPaths(checked.root);
  const db = assertInsideRoot(checked.root, paths.db);
  if (!fs.existsSync(db)) throw new Error(`the preview profile has no database at ${db}`);
  if (!fs.existsSync(paths.environmentId)) {
    fs.writeFileSync(assertInsideRoot(checked.root, paths.environmentId), `${newEnvironmentId()}\n`);
  }
  writeScenarioTo(db, scenario, now);
  return { paths, scenario };
}

// Command line: `--root=<path> [--repo=<checkout>] --scenario=<name> (--create|--update)`. The
// launcher calls this; `--repo` wins for Pip's art when it is a checkout, and the bundle's own
// pets/pip is the fallback.
function parseArgs(argv) {
  const out = { scenario: 'working', mode: null, repo: null };
  for (const arg of argv) {
    const match = /^--(root|repo|scenario|temp)=(.*)$/.exec(arg);
    if (match) {
      out[match[1]] = match[2];
      continue;
    }
    if (arg === '--create' || arg === '--update') {
      if (out.mode && out.mode !== arg.slice(2)) throw new Error('pass only one of --create or --update');
      out.mode = arg.slice(2);
      continue;
    }
    throw new Error(`unexpected argument ${arg}`);
  }
  if (!out.root) throw new Error('--root is required');
  if (!out.mode) throw new Error('pass --create or --update');
  return out;
}

function main(argv) {
  let args;
  try {
    args = parseArgs(argv);
  } catch (error) {
    console.error(`native-preview fixtures: ${error.message}`);
    console.error('usage: node seed-preview-fixtures.js --root=<path> [--repo=<checkout>] --scenario=<name> (--create|--update)');
    return 2;
  }
  try {
    const common = { root: args.root, scenario: args.scenario, tempDir: args.temp };
    const result = args.mode === 'create'
      ? prepareProfile({ ...common, repoRoot: args.repo || undefined, bundleRoot: __dirname })
      : updateProfile(common);
    console.log(`${args.mode}d preview profile ${result.paths.root} with scenario '${args.scenario}'`);
    return 0;
  } catch (error) {
    console.error(`native-preview fixtures: ${error.message}`);
    return 1;
  }
}

if (require.main === module) {
  process.exitCode = main(process.argv.slice(2));
}

module.exports = {
  SCENARIO_NAMES,
  main,
  newEnvironmentId,
  parseArgs,
  prepareProfile,
  scenarioData,
  updateProfile,
  writeScenarioTo,
};
