// The shapes on T3 Code's orchestration WebSocket, and the mapping from its thread list to the
// pet's status. Plain functions and one small model: no socket, no clock, no secrets, so the wire
// format is testable from hand-written frames. See docs/live-data.md for where each shape came from.
//
// The connection speaks Effect RPC's JSON wire format: one JSON object per frame, discriminated by
// `_tag`. A request/response call sends `Request` and gets one `Exit`; a streaming call sends
// `Request` and gets `Chunk` frames followed by one `Exit`.
'use strict';
const { parseTime, RECENT_MS } = require('./queries');
const S = require('../shared/snooze');

// ORCHESTRATION_PROTOCOL_VERSION: the server answers 426 without it. See docs/live-data.md.
const PROTOCOL = 2;

// The three calls this module knows about. #23 uses the first; #25 builds the second's payload.
const TAGS = {
  subscribeShell: 'orchestration.subscribeShell',
  dispatchCommand: 'orchestration.dispatchCommand',
};

// OrchestrationV2RunStatus, split into "still going" and "finished". `completed` and `failed` end a
// turn and produce a card, as they do in the database poller; `interrupted`, `cancelled` and
// `rolled_back` end a run without one.
const LIVE_STATUS = new Set(['queued', 'preparing', 'starting', 'running', 'waiting']);
const CARD_STATUS = new Set(['completed', 'failed']);

// ---- frames ----------------------------------------------------------------------------------

// A call. `headers` is an empty array: the encoded RPC message always carries the field.
// Effect RPC encodes request ids as strings (they are bigints on the server), and echoes them back
// as strings, so every id the client makes or compares is a string.
const rpcId = (v) => (v === undefined || v === null ? undefined : String(v));

function requestFrame(id, tag, payload) {
  return { _tag: 'Request', id: rpcId(id), tag, payload: payload || {}, headers: [] };
}

// A stream message was received: tell the server it may send the next one.
function ackFrame(requestId) {
  return { _tag: 'Ack', requestId: rpcId(requestId) };
}

// Cancel an in-flight request, including its stream.
function interruptFrame(requestId) {
  return { _tag: 'Interrupt', requestId: rpcId(requestId) };
}

const pingFrame = () => ({ _tag: 'Ping' });
const pongFrame = () => ({ _tag: 'Pong' });
const eofFrame = () => ({ _tag: 'Eof' });

// ---- commands (#25) --------------------------------------------------------------------------
// The input to orchestration.dispatchCommand is the OrchestrationV2Command union (docs/live-data.md).
// Both builders are pure: the caller supplies the ids (a fresh UUID per command), so they are
// testable without a clock or a socket. `reason` and `holdQueue` are optional; omit them when unset
// rather than sending undefined.
function interruptCommand({ commandId, threadId, runId, reason, holdQueue } = {}) {
  const cmd = { type: 'run.interrupt', commandId, threadId, runId };
  if (typeof reason === 'string' && reason) cmd.reason = reason;
  if (typeof holdQueue === 'boolean') cmd.holdQueue = holdQueue;
  return cmd;
}

// message.dispatch needs more than the text: a messageId, an empty attachments list, the actor and
// source (OrchestrationV2CreationFields) and a dispatchMode. All three of the last are required by
// T3's contract, so the builder always sends a valid one and throws a RangeError for a value the
// contract does not have, rather than sending a command the server will refuse.
// Contract: packages/contracts/src/orchestrationV2.ts in pingdotgg/t3code (the actor and source
// enums near the top, and the `dispatchMode` union in the message.dispatch struct).
const CREATED_BY = Object.freeze(['user', 'agent', 'system']);
const CREATION_SOURCES = Object.freeze(['web', 'mobile', 'mcp', 'provider', 'server']);
// What T3's own web client sends: createdBy 'user', creationSource 'web'. The pet is neither a web
// nor a mobile client, but 'web' is the value the contract's user-typed messages carry; 'mcp',
// 'provider' and 'server' mark agent-made work and may be treated differently by the server.
const DEFAULT_CREATED_BY = 'user';
const DEFAULT_CREATION_SOURCE = 'web';

// The dispatchMode a plain message to an idle thread gets from T3's web client (client-runtime
// commands.ts, `startThreadTurn`): start_immediately. defer_start and restart_active are valid in
// the contract but not used by the pet.
const DEFAULT_DISPATCH_MODE = Object.freeze({ type: 'start_immediately' });

// A dispatchMode in the shape the contract wants, or a RangeError. `mode` is a type name, or an
// object with a type (and a targetRunId for steer_active). Missing means the idle-thread default.
//   start_immediately   start a run now (the thread is idle)
//   queue_after_active  wait behind the run that is going (#125 Queue)
//   steer_active        feed the active run; needs targetRunId (#125 Steer)
function dispatchModeOf(mode) {
  if (mode === undefined || mode === null) return { ...DEFAULT_DISPATCH_MODE };
  const type = typeof mode === 'string' ? mode : mode && mode.type;
  switch (type) {
    case 'start_immediately':
    case 'queue_after_active':
      return { type };
    case 'steer_active': {
      const targetRunId = typeof mode === 'object' ? mode.targetRunId : undefined;
      if (typeof targetRunId !== 'string' || !targetRunId) {
        throw new RangeError('dispatchMode steer_active needs a targetRunId');
      }
      return { type, targetRunId };
    }
    default:
      throw new RangeError(`unsupported dispatchMode: ${String(type)}`);
  }
}

// The optional deliveryIntent beside dispatchMode (contract: 'auto' | 'steer' | 'restart'). T3's web
// client sets it to the mode the user picked, except for a queue, which it leaves out (#125).
const DELIVERY_INTENTS = Object.freeze(['auto', 'steer', 'restart']);

function messageDispatchCommand({
  commandId, threadId, messageId, text, attachments = [], createdBy, creationSource, dispatchMode, deliveryIntent,
} = {}) {
  const by = createdBy || DEFAULT_CREATED_BY;
  const source = creationSource || DEFAULT_CREATION_SOURCE;
  if (!CREATED_BY.includes(by)) throw new RangeError(`unsupported createdBy: ${String(by)}`);
  if (!CREATION_SOURCES.includes(source)) throw new RangeError(`unsupported creationSource: ${String(source)}`);
  if (deliveryIntent !== undefined && !DELIVERY_INTENTS.includes(deliveryIntent)) {
    throw new RangeError(`unsupported deliveryIntent: ${String(deliveryIntent)}`);
  }
  const cmd = {
    type: 'message.dispatch',
    commandId,
    threadId,
    messageId,
    text: typeof text === 'string' ? text : '',
    attachments: Array.isArray(attachments) ? attachments : [],
    createdBy: by,
    creationSource: source,
    dispatchMode: dispatchModeOf(dispatchMode),
  };
  if (deliveryIntent !== undefined) cmd.deliveryIntent = deliveryIntent;
  return cmd;
}

// A follow-up to a thread whose run is going (#125), in the two ways T3 Code's own composer sends
// one (client-runtime commands.ts, `startThreadTurn`):
//   queue  dispatchMode queue_after_active, no deliveryIntent: the message waits for the run to end.
//   steer  dispatchMode start_immediately with deliveryIntent 'steer': the server feeds it into the
//          run that is going. The contract's steer_active (which needs a targetRunId) is not what
//          the web client sends, so the pet does not use it.
// Returns the fields to give messageDispatchCommand, or throws a RangeError for any other kind.
const FOLLOW_UPS = Object.freeze(['queue', 'steer']);
function followUpDispatch(kind) {
  switch (kind) {
    case 'queue': return { dispatchMode: { type: 'queue_after_active' } };
    case 'steer': return { dispatchMode: { type: 'start_immediately' }, deliveryIntent: 'steer' };
    default: throw new RangeError(`unsupported follow-up: ${String(kind)}`);
  }
}

// The Request for a command. payload is the command itself (the union is dispatchCommand's input).
function dispatchRequestFrame(id, command) {
  return requestFrame(id, TAGS.dispatchCommand, command);
}


function encode(frame) {
  return JSON.stringify(frame);
}

// One frame from the socket, or null for anything that is not a tagged object. A server that sends
// something unexpected must not take the connection down.
function decodeFrame(text) {
  let value;
  try { value = JSON.parse(String(text)); } catch { return null; }
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  return typeof value._tag === 'string' && value._tag ? value : null;
}

// What a frame is, in the terms the client needs. Unknown tags are 'other', which the client
// ignores (the server may call the client; the pet does not use that).
function classify(frame) {
  if (!frame || typeof frame._tag !== 'string') return { type: 'other' };
  switch (frame._tag) {
    case 'Chunk': return { type: 'chunk', requestId: rpcId(frame.requestId), values: Array.isArray(frame.values) ? frame.values : [] };
    case 'Exit': return { type: 'exit', requestId: rpcId(frame.requestId), exit: frame.exit || null };
    case 'Defect': return { type: 'defect', requestId: rpcId(frame.requestId), cause: frame.cause };
    case 'Ping': return { type: 'ping' };
    case 'Pong': return { type: 'pong' };
    default: return { type: 'other', tag: frame._tag };
  }
}

// The value an `Exit` carries on success, or undefined. A failure's cause is Effect's tagged
// representation, which the client only logs by tag.
function exitValue(exit) {
  if (!exit || typeof exit !== 'object') return undefined;
  if (exit._tag !== 'Success') return undefined;
  return exit.value;
}

// True for an `Exit` that failed, whatever its cause looks like.
function exitFailed(exit) {
  return !!exit && typeof exit === 'object' && exit._tag === 'Failure';
}

// The first `_tag` in a failure's cause, for a log line that names the error without dumping it.
function failureTag(exit) {
  const walk = (node, depth) => {
    if (!node || depth > 6) return '';
    if (typeof node === 'string') return '';
    if (Array.isArray(node)) {
      for (const n of node) { const t = walk(n, depth + 1); if (t) return t; }
      return '';
    }
    if (typeof node._tag === 'string' && node._tag !== 'Failure' && node._tag !== 'Sequential' && node._tag !== 'Parallel') return node._tag;
    for (const v of Object.values(node)) { const t = walk(v, depth + 1); if (t) return t; }
    return '';
  };
  return walk(exit && exit.cause, 0);
}

// ---- ticket ----------------------------------------------------------------------------------

// `{ ticket, expiresAt }` from the websocket-ticket call, however the server wrapped it: a bare
// object, or an RPC `Exit` around one. Returns null when there is no usable ticket.
function readTicket(body) {
  const looksRight = (v) => v && typeof v === 'object' && typeof v.ticket === 'string' && v.ticket;
  if (looksRight(body)) return { ticket: body.ticket, expiresAt: body.expiresAt || null };
  const value = exitValue(body);
  if (looksRight(value)) return { ticket: value.ticket, expiresAt: value.expiresAt || null };
  const nested = value && typeof value === 'object' ? value.value : null;
  if (looksRight(nested)) return { ticket: nested.ticket, expiresAt: nested.expiresAt || null };
  return null;
}

// ---- thread shells -> the pet's status -------------------------------------------------------

// A thread is settled when it was settled more recently than it was un-settled, the same rule the
// database poller uses (docs/live-data.md). Older builds have neither key, which counts as active.
function isSettled(shell) {
  const at = parseTime(shell.settledAt);
  const un = parseTime(shell.unsettledAt);
  return !!at && (!un || at > un);
}

const idOf = (shell) => (typeof shell.threadId === 'string' ? shell.threadId : typeof shell.id === 'string' ? shell.id : '');

// What the pet needs from one ThreadShell, in one place. Anything missing is treated as absent, so
// a shell from a newer or older T3 build degrades to "no data" rather than throwing. The snooze
// facts come from the same shell (docs/live-data.md) and are read at `now` by snoozeOf below.
function threadOf(shell) {
  const threadId = idOf(shell);
  const status = typeof shell.status === 'string' ? shell.status : 'idle';
  const completedAt = parseTime(shell.latestRunCompletedAt);
  return {
    threadId,
    title: typeof shell.title === 'string' ? shell.title : '',
    status,
    runId: typeof shell.latestRunId === 'string' ? shell.latestRunId
      : typeof shell.activeRunId === 'string' ? shell.activeRunId : null,
    activeRunId: typeof shell.activeRunId === 'string' ? shell.activeRunId : null,
    completedAt: Number.isFinite(completedAt) ? completedAt : 0,
    waiting: !!shell.pendingRuntimeRequest,
    // A subagent is part of the thread that started it (docs/cards.md). The field name is not
    // confirmed by the spike, so several plausible spellings are accepted; none present means a
    // top-level thread.
    parent: typeof shell.parentThreadId === 'string' ? shell.parentThreadId
      : typeof shell.parentThread === 'string' ? shell.parentThread : null,
    archived: !!shell.archivedAt,
    deleted: !!shell.deletedAt,
    settled: isSettled(shell),
    // Asleep (#111): the snooze facts are kept as they came and read again whenever the model is
    // looked at, because the timer passes with no frame from the shell to say so.
    snoozeFacts: S.fromShell(shell),
  };
}

// A thread's snooze state right now (#111). Kept out of the thread record itself because it changes
// as a timer passes, with no frame from the shell to say so, so the model asks again each time.
const snoozeOf = (thread, now) => (thread ? S.stateOf(thread.snoozeFacts || S.facts(), { now }) : S.stateOf(S.facts(), { now }));

// A thread that can show on the pet or the live card: not archived, deleted, settled, asleep, or a
// subagent's. An asleep thread is hidden like a settled one; a woken one (a hand-raise) shows as
// usual. A subagent waiting on you is the exception, the same as in the poller.
function isLive(thread, now = Date.now()) {
  if (!thread.threadId || thread.archived || thread.deleted || thread.settled) return false;
  if (snoozeOf(thread, now).asleep) return false;
  return !thread.parent;
}

// The card a wake brings back (#111): the thread's latest card, back at the front and unread, with
// its "Woke" chip. Its time is the wake's, so the deck sorts and reads it as the news it is (see
// snooze.wokeCard).
function wokeCardOf(thread, wokeAt) {
  if (!thread || !thread.threadId || !thread.completedAt || wokeAt == null) return null;
  return S.wokeCard({
    runId: thread.runId, threadId: thread.threadId, title: thread.title,
    status: thread.status === 'failed' ? 'failed' : 'completed', completedAt: thread.completedAt,
  }, wokeAt);
}

// A thread's latest turn as a plain card record ({ runId, threadId, title, status, completedAt }),
// or null. The card store turns one into a card when the thread wakes.
function cardOf(thread) {
  if (!thread || !thread.threadId || !thread.completedAt) return null;
  return {
    runId: thread.runId || `${thread.threadId}:${thread.completedAt}`,
    threadId: thread.threadId,
    title: thread.title,
    status: thread.status === 'failed' ? 'failed' : 'completed',
    completedAt: thread.completedAt,
  };
}

// The shell list as the pet's status: a snapshot, then deltas. Activity follows the poller's
// priority (waiting > error > done > working > idle); the live card follows the poller's rule too
// (the latest waiting thread, else the latest running one). `order` is most recently updated first.
class ShellModel {
  constructor({ recentMs = RECENT_MS, now = Date.now } = {}) {
    this.recentMs = recentMs;
    this.now = now;
    this.reset();
  }

  reset() {
    this.threads = new Map(); // threadId -> thread record
    this.order = []; // threadIds, most recently updated first
    this.sequence = 0;
    this.synchronized = false;
  }

  get(id) { return this.threads.get(id) || null; }

  // The run a thread is doing right now, for run.interrupt (#25): the active run while its status
  // is a live one, else null (nothing to stop).
  activeRunId(threadId) {
    const t = this.get(threadId);
    if (!t || !LIVE_STATUS.has(t.status)) return null;
    return t.activeRunId || t.runId || null;
  }

  // One value from a `Chunk`. Returns the run that just finished, as onRunCompleted wants it, or
  // null. The snapshot itself reports nothing: the runs it holds finished before the pet looked.
  apply(item) {
    if (!item || typeof item !== 'object') return null;
    switch (item.kind) {
      case 'snapshot': {
        const snapshot = item.snapshot || {};
        this.reset();
        this.sequence = Number(snapshot.snapshotSequence) || 0;
        this.putAll(snapshot.threads);
        this.putAll(snapshot.archivedThreads);
        return null;
      }
      case 'thread.updated': {
        if (Number.isFinite(item.sequence)) this.sequence = Math.max(this.sequence, item.sequence);
        const thread = threadOf(item.thread || {});
        if (!thread.threadId) return null;
        const before = this.threads.get(thread.threadId) || null;
        this.threads.set(thread.threadId, thread);
        this.touch(thread.threadId);
        return this.finished(before, thread, this.now());
      }
      case 'thread.removed': {
        if (Number.isFinite(item.sequence)) this.sequence = Math.max(this.sequence, item.sequence);
        const id = typeof item.threadId === 'string' ? item.threadId : '';
        if (id) { this.threads.delete(id); this.order = this.order.filter((x) => x !== id); }
        return null;
      }
      case 'synchronized':
        this.synchronized = true;
        return null;
      default:
        return null; // project.updated, snapshot-required and anything new
    }
  }

  putAll(list) {
    for (const shell of Array.isArray(list) ? list : []) {
      const thread = threadOf(shell || {});
      if (!thread.threadId) continue;
      this.threads.set(thread.threadId, thread);
      this.order.push(thread.threadId);
    }
  }

  touch(id) {
    const at = this.order.indexOf(id);
    if (at >= 0) this.order.splice(at, 1);
    this.order.unshift(id);
  }

  // A thread whose latest run just ended, as the poller's onRunCompleted reports one. The snippet
  // is empty: the answer text is in T3's message table, which the poller reads. An asleep thread
  // gets no card, the same as a settled one (#111); a woken one does.
  finished(before, thread, now = Date.now()) {
    if (!isLive(thread, now) || !CARD_STATUS.has(thread.status) || !thread.completedAt) return null;
    if (before && before.runId === thread.runId && before.completedAt === thread.completedAt
      && before.status === thread.status) return null;
    return {
      runId: thread.runId || `${thread.threadId}:${thread.completedAt}`,
      threadId: thread.threadId,
      title: thread.title,
      status: thread.status,
      completedAt: thread.completedAt,
      snippet: '',
    };
  }

  // In recency order, live threads only (asleep threads left out: #111).
  liveThreads(now = Date.now()) {
    return this.order.map((id) => this.threads.get(id)).filter((t) => t && isLive(t, now));
  }

  // Every thread that has ever been snoozed, with its facts, its state right now, and the thread as
  // a card when its latest run can supply one (for a wake to bring the card back, #111). The shell
  // sends no frame when a timer passes, so this is read again then.
  snoozedThreads(now = Date.now()) {
    const out = [];
    for (const id of this.order) {
      const t = this.threads.get(id);
      if (!t || !t.snoozeFacts || t.snoozeFacts.snoozedUntil == null) continue;
      out.push({
        threadId: t.threadId,
        title: t.title,
        facts: t.snoozeFacts,
        state: S.stateOf(t.snoozeFacts, { now }),
        run: cardOf(t), // the thread as a card; a wake supplies its own time
      });
    }
    return out;
  }

  activity(now = Date.now()) {
    const threads = this.liveThreads(now);
    const waiting = threads.filter((t) => t.waiting && LIVE_STATUS.has(t.status));
    const running = threads.filter((t) => LIVE_STATUS.has(t.status));
    const recent = threads.filter((t) => CARD_STATUS.has(t.status) && t.completedAt
      && now - t.completedAt <= this.recentMs && now - t.completedAt > -60000);
    const live = this.liveOf(waiting, running);
    const failed = recent.find((t) => t.status === 'failed');
    const completed = recent.find((t) => t.status === 'completed');

    if (waiting.length) {
      const t = waiting[0];
      return { state: 'waiting', title: t.title, count: waiting.length, key: `waiting:${t.threadId}`, threadId: t.threadId, live };
    }
    if (failed) return { state: 'error', title: failed.title, count: 1, key: `error:${failed.runId}`, threadId: failed.threadId, live };
    if (completed) return { state: 'done', title: completed.title, count: 1, key: `done:${completed.runId}`, threadId: completed.threadId, live };
    if (running.length) {
      const t = running[0];
      return { state: 'working', title: t.title, count: running.length, key: `working:${t.threadId}`, threadId: t.threadId, live };
    }
    return { state: 'idle', title: '', count: 0, key: 'idle', live: null };
  }

  // Same shape and rule as liveOf in queries.js: the latest waiting thread, else the latest
  // running one; `more` counts the others; `threadIds` lists every running or waiting thread.
  liveOf(waiting, running) {
    const top = waiting[0] || running[0];
    if (!top) return null;
    const all = [...waiting, ...running.filter((t) => !waiting.includes(t))];
    const ids = [...new Set(all.map((t) => t.threadId).filter(Boolean))];
    return {
      state: waiting.length ? 'waiting' : 'working',
      title: top.title,
      threadId: top.threadId,
      more: Math.max(0, ids.length - 1),
      threadIds: ids,
      subagents: 0, // the shell does not say how many subagents a thread has
    };
  }
}

// The subscribeShell payload. requestCompletionMarker asks the server to send `{ kind:
// 'synchronized' }` once the snapshot is out; without it the marker never comes and the pet would
// wait for it forever.
const SUBSCRIBE_SHELL_INPUT = Object.freeze({ requestCompletionMarker: true });

module.exports = {
  SUBSCRIBE_SHELL_INPUT,
  PROTOCOL,
  TAGS,
  LIVE_STATUS,
  CARD_STATUS,
  ShellModel,
  ackFrame,
  classify,
  decodeFrame,
  dispatchRequestFrame,
  encode,
  eofFrame,
  exitFailed,
  exitValue,
  failureTag,
  interruptCommand,
  interruptFrame,
  isLive,
  isSettled,
  snoozeOf,
  wokeCardOf,
  cardOf,
  DEFAULT_DISPATCH_MODE,
  dispatchModeOf,
  DELIVERY_INTENTS,
  FOLLOW_UPS,
  followUpDispatch,
  messageDispatchCommand,
  pingFrame,
  pongFrame,
  readTicket,
  requestFrame,
  threadOf,
};
