// The optional live source: T3 Code's own orchestration WebSocket, so the pet follows runs as they
// change instead of waiting for the next database poll. Off until the owner pairs with a bearer
// token (see docs/live-data.md). The database poller stays the default, and is what runs whenever
// this source is not connected: src/status/fallback-source.js ties the two together.
//
// Authentication (docs/live-data.md): a bearer token mints a short-lived WebSocket ticket over
// HTTP; the ticket goes in the /ws query string with orchestrationProtocol=2. The token never
// leaves this process: it is not sent to the renderer and not written by this module.
//
// Everything that can fail is a normal path: no token, a refused ticket, a dropped socket. Each
// keeps the source "not connected", which is what tells the fallback to keep polling, and retries
// with backoff rather than spinning.
'use strict';
const { randomUUID } = require('node:crypto');
const { StatusSource } = require('./status-source');
const F = require('./ws-frames');
const S = require('../shared/snooze');

const DEFAULT_BASE_URL = 'http://127.0.0.1:3773'; // T3 Code's local server
const TICKET_PATH = '/api/auth/websocket-ticket/rpc';
const WS_PATH = '/ws';
// Backoff between attempts: 1 s, 2 s, 4 s … capped, with jitter, so a server that is restarting is
// picked up quickly and a wrong token is not retried in a tight loop.
const BACKOFF = { firstMs: 1000, maxMs: 30000 };

function baseUrlFromEnv(env = process.env) {
  const raw = (env.T3PET_T3_URL || '').trim();
  return raw ? raw.replace(/\/+$/, '') : DEFAULT_BASE_URL;
}

// http(s)://host:port -> ws(s)://host:port/ws?orchestrationProtocol=2&wsTicket=…
function socketUrl(baseUrl, ticket) {
  const u = new URL(baseUrl);
  u.protocol = u.protocol === 'https:' ? 'wss:' : 'ws:';
  u.pathname = WS_PATH;
  u.search = `?orchestrationProtocol=${F.PROTOCOL}&wsTicket=${encodeURIComponent(ticket)}`;
  return u.toString();
}

// A ticket over authenticated HTTP. Any failure throws an Error whose `kind` the source uses to
// decide whether to retry slowly (auth) or normally (network). The message never contains the token.
async function fetchTicket({ baseUrl, token, fetchImpl = globalThis.fetch }) {
  let res;
  try {
    res = await fetchImpl(`${baseUrl}${TICKET_PATH}`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
      body: '{}',
    });
  } catch (e) {
    throw Object.assign(new Error(`could not reach T3 Code at ${baseUrl}`), { kind: 'network', cause: e });
  }
  if (res.status === 401 || res.status === 403) {
    throw Object.assign(new Error(`T3 Code refused the pairing token (${res.status})`), { kind: 'auth' });
  }
  if (!res.ok) {
    throw Object.assign(new Error(`T3 Code answered the ticket request with ${res.status}`), { kind: 'network' });
  }
  let body = null;
  try { body = await res.json(); } catch { /* not JSON: readTicket finds nothing */ }
  const ticket = F.readTicket(body);
  if (!ticket) throw Object.assign(new Error('T3 Code sent no WebSocket ticket'), { kind: 'protocol' });
  return ticket;
}

// One line about a frame for T3PET_T3_DEBUG=1: its type, request id and item kinds. Never thread
// titles, messages or tokens.
function describeFrame(frame, what, text) {
  if (!frame) return `undecodable (${typeof text === 'string' ? text.length : 0} chars)`;
  const parts = [frame._tag, `id=${frame.requestId ?? frame.id ?? '-'}`];
  if (what.type === 'chunk') parts.push(`items=${what.values.map((v) => (v && v.kind) || typeof v).join(',') || 'none'}`);
  if (what.type === 'exit') parts.push(`exit=${(frame.exit && frame.exit._tag) || '?'}${F.exitFailed(frame.exit) ? `:${F.failureTag(frame.exit) || '?'}` : ''}`);
  return parts.join(' ');
}

// Opens one connection: mints a ticket, then upgrades. onFrame gets each text frame; onDown is
// called once when the socket goes away (any reason). Resolves to { send, close }.
async function openSocket({ baseUrl, token, fetchImpl, WebSocketImpl, onFrame, onDown }) {
  const ticket = await fetchTicket({ baseUrl, token, fetchImpl });
  const url = socketUrl(baseUrl, ticket.ticket);
  const WS = WebSocketImpl || globalThis.WebSocket;
  if (typeof WS !== 'function') throw Object.assign(new Error('this Electron has no WebSocket'), { kind: 'protocol' });
  return await new Promise((resolve, reject) => {
    let ws;
    let down = false;
    const finishDown = (reason) => {
      if (down) return;
      down = true;
      onDown(reason);
    };
    try {
      ws = new WS(url);
    } catch (e) {
      reject(Object.assign(new Error(`could not open the socket: ${e.message}`), { kind: 'network' }));
      return;
    }
    ws.addEventListener('open', () => resolve({
      send: (text) => { try { ws.send(text); } catch { /* closing */ } },
      close: () => { try { ws.close(); } catch { /* already closed */ } },
    }));
    ws.addEventListener('message', (ev) => {
      if (typeof ev.data === 'string') onFrame(ev.data);
      else if (ev.data && typeof ev.data.toString === 'function') onFrame(ev.data.toString());
    });
    ws.addEventListener('error', () => { /* a close event follows; nothing to do twice */ });
    ws.addEventListener('close', (ev) => {
      const why = ev && ev.reason ? ` (${ev.reason})` : '';
      finishDown(new Error(`socket closed${why}`));
    });
    // A socket that never opens (a firewall that drops the upgrade) would otherwise hang here.
    setTimeout(() => {
      if (!down && ws.readyState !== 1) {
        try { ws.close(); } catch { /* ignore */ }
        reject(Object.assign(new Error('the socket did not open in time'), { kind: 'network' }));
      }
    }, 15000).unref?.();
  });
}

// StatusSource implementation backed by orchestration.subscribeShell over the WebSocket.
//
// Options:
//   token           bearer token (from the encrypted store, or T3PET_T3_TOKEN for a test run)
//   baseUrl         T3 Code's HTTP base, default http://127.0.0.1:3773 (T3PET_T3_URL overrides)
//   log             a one-line logger; it is never given the token
//   transport       { connect } for tests; defaults to openSocket above
//   now, setTimeout, clearTimeout   the clock, for tests
//   model           a ShellModel, for tests
class LiveStatusSource extends StatusSource {
  constructor({
    token = '', baseUrl = baseUrlFromEnv(), log = console.log,
    transport = null, now = Date.now, schedule = setTimeout, unschedule = clearTimeout,
    model = new F.ShellModel(), backoff = BACKOFF,
  } = {}) {
    super();
    this.token = typeof token === 'string' ? token.trim() : '';
    this.debug = process.env.T3PET_T3_DEBUG === '1';
    this.baseUrl = baseUrl;
    this.log = log;
    this.model = model;
    this.now = now;
    this.schedule = schedule;
    this.unschedule = unschedule;
    this.backoff = backoff;
    this.transport = transport || {
      connect: (o) => openSocket({ ...o, WebSocketImpl: globalThis.WebSocket }),
    };
    this.started = false;
    this.stopped = false;
    this.connected = false; // the socket is up
    this.ready = false; // and the shell snapshot has arrived: status from here on is live
    this.attempts = 0;
    this.retryTimer = null;
    this.handle = null;
    this.nextId = 1;
    this.calls = new Map(); // request id -> { resolve, reject } for request/response calls
    this.lastActivity = undefined;
    this.lastError = '';
    // Snooze (#111): the timer for the earliest future snoozedUntil, since the shell sends no frame
    // when one passes, and the last state seen per thread so a wake is reported once.
    this.wakeTimer = null;
    this.snooze = S.createSnoozeWatcher();
  }

  get paired() { return !!this.token; }

  start() {
    if (this.started) return;
    this.started = true;
    this.stopped = false;
    if (!this.paired) {
      this.setMode('error');
      this.log('[t3-live] no pairing token: the database poller is the source');
      return;
    }
    this.log(`[t3-live] connecting to ${this.baseUrl}`);
    this.attempt();
  }

  stop() {
    this.stopped = true;
    this.unschedule(this.retryTimer);
    this.retryTimer = null;
    this.unschedule(this.wakeTimer);
    this.wakeTimer = null;
    this.dropConnection();
    this.setMode('starting');
  }

  // Polling has no cadence here; the method exists so the two sources share an interface.
  setInterval() {}

  async attempt() {
    if (this.stopped) return;
    let handle;
    try {
      handle = await this.transport.connect({
        baseUrl: this.baseUrl,
        token: this.token,
        onFrame: (text) => this.onFrame(text),
        onDown: (err) => this.onDown(err),
      });
    } catch (err) {
      if (this.stopped) return;
      this.fail(err);
      return;
    }
    if (this.stopped) { handle.close(); return; }
    this.handle = handle;
    this.connected = true;
    this.attempts = 0;
    this.mode = this.mode; // keep: 'live' only once the snapshot is in
    const id = String(this.nextId++);
    this.subscribeId = id;
    // T3 Code sends the `synchronized` marker after the snapshot only when it is asked for one.
    handle.send(F.encode(F.requestFrame(id, F.TAGS.subscribeShell, F.SUBSCRIBE_SHELL_INPUT)));
    this.log('[t3-live] connected; subscribing to the thread shell');
  }

  onFrame(text) {
    const frame = F.decodeFrame(text);
    const what = F.classify(frame);
    if (this.debug) this.log(`[t3-live] frame ${describeFrame(frame, what, text)}`);
    switch (what.type) {
      case 'chunk':
        this.onChunk(what);
        break;
      case 'exit':
        // A request/response call (#25) settles its promise here.
        if (what.requestId !== this.subscribeId && this.calls.has(what.requestId)) {
          const pending = this.calls.get(what.requestId);
          this.calls.delete(what.requestId);
          if (F.exitFailed(what.exit)) {
            const tag = F.failureTag(what.exit);
            pending.reject(new Error(`the command failed${tag ? `: ${tag}` : ''}`));
          } else {
            pending.resolve(F.exitValue(what.exit));
          }
          break;
        }
        // The subscribe stream ended. Either it failed (a bad token is the usual cause) or the
        // server closed it; either way, reconnect.
        if (F.exitFailed(what.exit)) {
          const tag = F.failureTag(what.exit);
          this.fail(Object.assign(new Error(`subscribeShell failed${tag ? `: ${tag}` : ''}`), { kind: 'protocol' }));
          this.dropConnection();
        } else if (what.requestId === this.subscribeId || what.requestId === undefined) {
          this.onDown(new Error('the shell stream ended'));
        }
        break;
      case 'defect':
        this.fail(Object.assign(new Error('the server reported a defect'), { kind: 'protocol' }));
        this.dropConnection();
        break;
      case 'ping':
        if (this.handle) this.handle.send(F.encode(F.pongFrame()));
        break;
      default:
        break;
    }
  }

  onChunk({ requestId, values }) {
    if (requestId !== this.subscribeId) return;
    for (const value of values) {
      const finished = this.model.apply(value);
      if (finished) this.emit('run-completed', finished);
    }
    if (this.handle) this.handle.send(F.encode(F.ackFrame(requestId)));
    if (this.model.synchronized && !this.ready) {
      this.ready = true;
      this.setMode('live');
      this.log('[t3-live] shell synchronised; status is live');
    }
    this.publishSnooze();
    this.publishActivity();
  }

  // Snooze (#111): report each thread that went to sleep or woke, and set a timer for the earliest
  // snoozedUntil still in the future, because the shell sends nothing when one passes. A wake seen
  // here is news (the card stack may open for it); the ones the watcher reports on its first
  // observation carry their own age, so the stack can tell a start-up replay from a live wake.
  publishSnooze() {
    const now = this.now();
    const events = this.snooze.observe(this.model.snoozedThreads(now), { now });
    for (const e of events) this.emit('snooze', e);
    this.scheduleWake(now);
  }

  // A timer for when the earliest snooze still in the future passes, so the thread can be re-checked
  // then. A timer that never fires (an indefinite snooze) is left alone. The re-check publishes the
  // new state, which sets the next timer.
  scheduleWake(now = this.now()) {
    this.unschedule(this.wakeTimer);
    this.wakeTimer = null;
    if (this.stopped || !this.ready) return;
    const until = S.nextWakeIn(this.model.snoozedThreads(now).map((t) => t.facts), { now });
    if (until == null) return;
    // setTimeout gives up past about 24.8 days (it fires at once), so an indefinite snooze never
    // reaches here (nextWakeIn skips it) and anything further off is re-checked in a day's chunks.
    const wait = Math.max(50, Math.min(until + 25, 24 * 60 * 60 * 1000));
    this.wakeTimer = this.schedule(() => { this.wakeTimer = null; this.publishSnooze(); this.publishActivity(); }, wait);
    this.wakeTimer?.unref?.();
  }

  onDown(err) {
    if (this.stopped) return;
    this.dropConnection();
    this.fail(err || new Error('connection lost'));
  }

  dropConnection() {
    this.connected = false;
    this.ready = false;
    const h = this.handle;
    this.handle = null;
    if (h) { try { h.close(); } catch { /* already gone */ } }
  }

  // Count an attempt as a failure and queue the next one. Auth failures back off to the maximum at
  // once: retrying a refused token every second would only fill the log.
  fail(err) {
    this.attempts += 1;
    const msg = (err && err.message) || 'connection failed';
    if (msg !== this.lastError) { this.lastError = msg; this.log(`[t3-live] ${msg}`); }
    if (!this.stopped) this.setMode('error');
    const auth = err && err.kind === 'auth';
    const delay = auth ? this.backoff.maxMs : this.nextDelay(this.attempts);
    this.log(`[t3-live] retrying in ${Math.round(delay / 1000)} s; the database poller covers meanwhile`);
    this.unschedule(this.retryTimer);
    this.retryTimer = this.schedule(() => this.attempt(), delay);
    this.retryTimer?.unref?.();
  }

  nextDelay(n) {
    const base = Math.min(this.backoff.maxMs, this.backoff.firstMs * 2 ** Math.max(0, n - 1));
    return Math.round(base * (0.8 + Math.random() * 0.4));
  }

  publishActivity() {
    const latest = this.model.liveThreads()[0];
    if (latest && latest.title) this.latestTitle = latest.title;
    const status = this.model.activity(this.now());
    const key = JSON.stringify(status);
    if (key === this.lastActivity) return;
    this.lastActivity = key;
    this.emit('activity', status);
  }

  setMode(mode) {
    if (mode === this.mode) return;
    this.mode = mode;
    this.log(`[t3-live] mode: ${mode}`);
    this.emit('mode', mode);
  }

  // A request/response call over the same connection (#25 uses this for dispatchCommand). Resolves
  // with the success value, rejects on a failure exit. Only usable while ready.
  call(tag, payload) {
    if (!this.ready || !this.handle) return Promise.reject(new Error('not connected'));
    const id = String(this.nextId++);
    return new Promise((resolve, reject) => {
      this.calls.set(id, { resolve, reject });
      this.handle.send(F.encode(F.requestFrame(id, tag, payload)));
    });
  }

  // The run a thread is doing now, or null (#25).
  activeRunId(threadId) { return this.model.activeRunId(threadId); }

  // Stop a running thread (run.interrupt). Requires the current active run id, which the pet knows
  // from the shell. Rejects when not connected, when there is nothing to stop, or when the server
  // refuses; resolves with the command's sequence.
  interrupt({ threadId, runId, reason, commandId = randomUUID(), holdQueue } = {}) {
    if (!this.ready) return Promise.reject(new Error('not connected'));
    const id = runId || this.activeRunId(threadId);
    if (!id) return Promise.reject(new Error('nothing is running on that thread'));
    return this.call(F.TAGS.dispatchCommand, F.interruptCommand({ commandId, threadId, runId: id, reason, holdQueue }));
  }

  // Send a follow-up message to a thread (message.dispatch). dispatchMode defaults to the idle-thread
  // mode (start_immediately), which is what a Reply on a completed card sends. `followUp` ('queue' or
  // 'steer', #125) is for a thread whose run is going: it picks the dispatchMode and deliveryIntent
  // T3's own composer sends (F.followUpDispatch) and needs a run to be active, so a message is never
  // queued or steered into a thread that has stopped. A value the contract does not have rejects the
  // promise instead of reaching the server.
  dispatch({ threadId, text, messageId = randomUUID(), commandId = randomUUID(), createdBy, creationSource, dispatchMode, deliveryIntent, followUp } = {}) {
    if (!this.ready) return Promise.reject(new Error('not connected'));
    if (typeof text !== 'string' || !text.trim()) return Promise.reject(new Error('the message is empty'));
    let command;
    try {
      if (followUp !== undefined) {
        const picked = F.followUpDispatch(followUp);
        if (!this.activeRunId(threadId)) return Promise.reject(new Error('That thread is not running any more.'));
        dispatchMode = picked.dispatchMode;
        deliveryIntent = picked.deliveryIntent;
      }
      command = F.messageDispatchCommand({ commandId, threadId, messageId, text, createdBy, creationSource, dispatchMode, deliveryIntent });
    } catch (err) {
      return Promise.reject(err);
    }
    return this.call(F.TAGS.dispatchCommand, command);
  }
}

module.exports = { LiveStatusSource, BACKOFF, DEFAULT_BASE_URL, baseUrlFromEnv, fetchTicket, openSocket, socketUrl };
