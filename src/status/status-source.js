// The one interface the rest of the app uses to learn what T3 Code is doing. Nothing outside
// src/status/ should know where the data comes from (SQLite polling today, maybe a WebSocket
// later), so a change in T3's storage or API is a one-file fix.
//
// A source emits three kinds of event. Each `on...` method returns a function that removes the
// handler.
//
//   onActivityChange(handler)  handler(status | null)
//     The current activity: { state: 'idle' | 'working' | 'waiting' | 'done' | 'error', title,
//     count, key, threadId, live }. Called when it changes, not on every poll. null means there is
//     no data (T3 not installed, or its database unreadable); see onModeChange.
//     live is the thread for the live card, or null: { state: 'working' | 'waiting', title,
//     threadId, more, threadIds }, where more counts the other running or waiting threads and
//     threadIds lists every running or waiting thread, the live one included. subagents counts the
//     live thread's running subagents: a thread counts as working while any of its subagents runs,
//     and subagent threads themselves are left out (of live, runs and the done flash) unless one is
//     waiting on you. It ignores the
//     done and error flashes, so it still names a running thread while the pet shows "done".
//     A working live also carries thought (string) and thoughtAt (epoch ms) when the run has a
//     reasoning step under 60 s old (#195). thought is the first 200 characters of the newest
//     reasoning item's text, cut to one line for display by src/shared/thought.js; it is absent on
//     a waiting live and when there is no fresh step, and the card then says "Working…".
//
//   onRunCompleted(handler)    handler({ runId, threadId, title, status, completedAt, snippet })
//     Called once per finished run, oldest first. status is 'completed' or 'failed'; completedAt
//     is epoch milliseconds; snippet is one plain-text line of the run's last answer ('' if none).
//     At start-up it also reports runs finished in the last 24 hours (while the pet was closed).
//     Runs on archived or deleted threads are skipped.
//
//   onModeChange(handler)      handler('starting' | 'live' | 'demo' | 'error')
//     live = reading T3 normally, demo = no T3 data found, error = data found but unreadable.
//
//   onSnoozeChange(handler)    handler({ threadId, title, asleep, wokeAt, seen, lastVisitedAt, run })
//     Snoozed ("asleep") threads (#111), the same rule on both paths (src/shared/snooze.js). asleep
//     true: hide the thread's card, it is not unread and is never the live card. asleep false with
//     wokeAt (ISO): it woke, so its card comes back; seen says T3 Code was already visited at or
//     after the wake, so the card returns with no "Woke" chip. run is the thread as a card
//     ({ runId, threadId, title, status, completedAt }) or null. asleep false with no wokeAt: the
//     thread is no longer snoozed; clear its card state. lastVisitedAt (ISO or null) is the
//     thread's visit time, so the chip can be cleared on any visit.
//
// Also: start(), stop(), setInterval(ms) to change the polling cadence while running, and the
// read-only properties `mode` and `latestTitle`.
'use strict';
const { EventEmitter } = require('node:events');

class StatusSource extends EventEmitter {
  constructor() {
    super();
    this.mode = 'starting';
    this.latestTitle = '';
  }

  start() { throw new Error('StatusSource.start() not implemented'); }
  stop() { throw new Error('StatusSource.stop() not implemented'); }
  setInterval(ms) { throw new Error('StatusSource.setInterval() not implemented'); }

  onActivityChange(handler) { return this.subscribe('activity', handler); }
  onRunCompleted(handler) { return this.subscribe('run-completed', handler); }
  onModeChange(handler) { return this.subscribe('mode', handler); }
  onSnoozeChange(handler) { return this.subscribe('snooze', handler); }

  subscribe(event, handler) {
    this.on(event, handler);
    return () => this.off(event, handler);
  }
}

module.exports = { StatusSource };
