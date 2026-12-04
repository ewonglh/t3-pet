// Both status sources behind the one StatusSource interface: the database poller (the default) and
// the optional live WebSocket source (#23). The poller runs the pet on its own. When a pairing
// token is set, the live source is tried too; while it is connected its status wins, and whenever
// it is not (no token, refused, dropped, reconnecting) the poller's status is what the pet shows.
//
// `source` says which one the current status came from ('poll' or 'live'). The main process sends
// it to the renderer only as a pair of booleans: stop is offered on a live card while the socket is
// connected (#25), and a follow-up field on a completed card likewise.
'use strict';
const { StatusSource } = require('./status-source');

// A live status is used rather than the polled one when it exists and is not idle: a live "idle"
// while the poller still sees a run is a gap in the socket's state, not the truth. The poller
// reads the whole table each time, so it never has that gap.
//
// The live card's thought (#195) can only come from the database, so it rides along with the live
// status rather than replacing it: when the live status wins and is working, the polled thought for
// the same thread is copied onto it (the socket carries no reasoning and the poll is up to one
// interval behind). A live status that is waiting, or another thread's, keeps none.
function preferLive(liveStatus, polled) {
  if (!liveStatus) return polled;
  if (liveStatus.state === 'idle' && polled && polled.state !== 'idle') return polled;
  return withThought(liveStatus, polled);
}

// Copy the polled thought onto a live status, but only for a working thread and only when both name
// the same thread. Returns the live status itself when nothing applies.
function withThought(liveStatus, polled) {
  if (!liveStatus || liveStatus.state !== 'working') return liveStatus;
  const l = liveStatus.live;
  const p = polled && polled.live;
  if (!l || !p || !p.thought || l.threadId !== p.threadId || l.state !== 'working') return liveStatus;
  return { ...liveStatus, live: { ...l, thought: p.thought, thoughtAt: p.thoughtAt } };
}

class FallbackStatusSource extends StatusSource {
  // poller: a PollingStatusSource. live: a LiveStatusSource, or null when no token is paired.
  constructor({ poller, live = null, log = console.log } = {}) {
    super();
    this.poller = poller;
    this.live = live;
    this.log = log;
    this.connected = false; // the live socket has the shell and is delivering
    this.livePhase = 'off'; // 'off' | 'connecting' | 'connected' | 'failed', for the settings window
    this.pollActivity = undefined;
    this.liveActivity = undefined;
    this.lastActivity = undefined;
    this.lastMode = undefined;

    poller.onActivityChange((s) => { this.pollActivity = s; this.publishActivity(); });
    poller.onRunCompleted((run) => this.emit('run-completed', run));
    poller.onModeChange(() => this.publishMode());
    // Snooze (#111): both sources report the same events; a wake seen by either is a wake.
    poller.onSnoozeChange((e) => this.emit('snooze', e));
    if (live) {
      live.onActivityChange((s) => { this.liveActivity = s; this.publishActivity(); });
      live.onRunCompleted((run) => this.emit('run-completed', run));
      live.onSnoozeChange((e) => this.emit('snooze', e));
      live.onModeChange((m) => {
        this.connected = m === 'live';
        this.livePhase = m === 'live' ? 'connected' : m === 'error' ? 'failed' : 'connecting';
        this.publishActivity();
        this.publishMode();
        this.emit('source', this.liveState);
      });
    }
  }

  get paired() { return !!this.live; }
  // The poller's title, unless the live source has a fresher one.
  titleFor() { return (this.live && this.live.latestTitle) || this.poller.latestTitle; }
  // 'live' while the socket is connected and showing something that is not idle, else 'poll'.
  get source() {
    if (this.connected && this.lastActivity && this.lastActivity.state !== 'idle') return 'live';
    return 'poll';
  }
  // What the live connection is doing, for the settings window.
  get liveState() {
    return { paired: !!this.live, phase: this.livePhase, connected: this.connected };
  }

  onSourceChange(handler) { return this.subscribe('source', handler); }

  start() {
    this.poller.start();
    if (this.live) this.live.start();
  }

  stop() {
    this.poller.stop();
    if (this.live) this.live.stop();
  }

  setInterval(ms) { this.poller.setInterval(ms); }

  // Commands over the socket (#25). Both refuse when not connected, so the main process can call
  // them only where the buttons are shown; they never fall back to the poller, which cannot write.
  interrupt(args) {
    return this.live && this.connected ? this.live.interrupt(args) : Promise.reject(new Error('not connected'));
  }
  dispatch(args) {
    return this.live && this.connected ? this.live.dispatch(args) : Promise.reject(new Error('not connected'));
  }

  // The live source wins while connected, except for an idle that the poller contradicts.
  currentActivity() {
    return this.connected ? preferLive(this.liveActivity, this.pollActivity) : this.pollActivity;
  }

  publishActivity() {
    const status = this.currentActivity();
    const key = JSON.stringify(status);
    if (key === this.lastActivity) return;
    this.lastActivity = status;
    this.emit('activity', status);
    this.emit('source', this.liveState); // the source can change with the activity
  }

  // The app-wide mode: 'live' while the socket is connected, otherwise the poller's own mode
  // (live / demo / error). The live source's own "can't connect" never reaches here: while it is
  // retrying, the poller is the source that works, so the pet is not in error.
  publishMode() {
    const mode = this.connected ? 'live' : (this.poller.mode || 'starting');
    if (mode === this.lastMode) return;
    this.lastMode = mode;
    this.mode = mode; // the read-only property the interface documents
    this.emit('mode', mode);
  }
}

function createFallbackSource({ poller, live = null, log = console.log } = {}) {
  return new FallbackStatusSource({ poller, live, log });
}

module.exports = { createFallbackSource, preferLive, FallbackStatusSource };
