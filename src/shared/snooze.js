// Snoozed ("asleep") threads, and the wake that ends a snooze, ported from T3 Code's own client
// (#111): packages/client-runtime/src/state/threadSettled.ts in pingdotgg/t3code, functions
// effectiveSnoozed, threadRaisedHandWhileSnoozed, threadWokeAt, pendingQuestionAt and failureEdgeAt.
// Plain facts in, plain answers out, so both status paths (the live shell and the database poller)
// and the card store share one rule and the tests can pin it down without a socket or a database.
//
// The facts are the same shape whichever way they arrive: src/status/ws-frames.js maps the live
// shell with fromShell, src/status/queries.js maps a projection row with fromRow. A missing or odd
// value means "no data" and never counts as snoozed, so an older T3 build keeps working.
//
// A thread is asleep when its snooze timer is in the future and it has not raised its hand since it
// was snoozed. A hand-raise is a pending approval or other runtime request, a question newer than
// the snooze, a subagent request, a waiting guest message, or a run that failed after the snooze.
// A completed run never ends a snooze: a long-running snoozed thread keeps finishing background
// work and stays hidden until its timer. The pet treats an asleep thread like a settled one, and
// shows a woken one with its "Woke" chip (docs/cards.md).
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Snooze = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // A snooze so far out it never ends by itself: the thread stays asleep until woken by hand.
  const INDEFINITE_SNOOZE_UNTIL = '9999-12-31T23:59:59.000Z';

  const str = (v) => (typeof v === 'string' && v ? v : null);
  const num = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
  const parseMs = (v) => {
    if (v == null) return NaN;
    const n = typeof v === 'number' ? v : Date.parse(String(v));
    return Number.isFinite(n) ? n : NaN;
  };
  // T3's rules take an ISO string; the pet's clocks are epoch milliseconds, so both are accepted.
  const iso = (now) => (typeof now === 'number' ? new Date(now).toISOString()
    : now instanceof Date ? now.toISOString()
    : typeof now === 'string' && now ? now : new Date().toISOString());

  // The facts every rule below reads. `latestRunStatus` is the latest run's status ('failed' when
  // the thread's latest turn failed); `requestKind` is the kind of the one pending runtime request,
  // if any ('user_input' for a question, anything else for an approval or other request).
  function facts(input = {}) {
    const f = input || {};
    return {
      snoozedUntil: str(f.snoozedUntil),
      snoozedAt: str(f.snoozedAt),
      lastVisitedAt: str(f.lastVisitedAt),
      updatedAt: str(f.updatedAt),
      latestRunCompletedAt: str(f.latestRunCompletedAt),
      requestKind: str(f.requestKind),
      requestCreatedAt: str(f.requestCreatedAt),
      latestRunStatus: str(f.latestRunStatus),
      latestRunCompleted: str(f.latestRunCompleted),
      pendingSubagentRequest: !!f.pendingSubagentRequest,
      pendingGuestMessageCount: num(f.pendingGuestMessageCount),
    };
  }

  // A live v2 shell (OrchestrationV2ThreadShell). `status` is the thread's shell status, which is
  // 'idle' or a run status; T3 reads the latest run as 'completed' once the thread is idle.
  // pendingSubagentRequest is not on this wire shape: subagent shells are not listed in the
  // snapshot (docs/live-data.md), so the pet leaves it false and the child thread's own request is
  // what shows.
  function fromShell(shell = {}) {
    const s = shell || {};
    const request = s.pendingRuntimeRequest || null;
    const status = typeof s.status === 'string' ? s.status : null;
    return facts({
      snoozedUntil: s.snoozedUntil,
      snoozedAt: s.snoozedAt,
      lastVisitedAt: s.lastVisitedAt,
      updatedAt: s.updatedAt,
      latestRunCompletedAt: s.latestRunCompletedAt,
      requestKind: request && request.kind,
      requestCreatedAt: request && request.createdAt,
      latestRunStatus: status === 'idle' ? 'completed' : status,
      latestRunCompleted: s.latestRunCompletedAt,
      pendingSubagentRequest: false,
      pendingGuestMessageCount: s.pendingGuestMessageCount,
    });
  }

  // A projection row from src/status/queries.js: the thread's payload_json snooze keys, its latest
  // pending runtime request, and its latest run.
  function fromRow(row = {}) {
    const r = row || {};
    return facts({
      snoozedUntil: r.snoozed_until,
      snoozedAt: r.snoozed_at,
      lastVisitedAt: r.last_visited_at,
      updatedAt: r.updated_at,
      latestRunCompletedAt: r.latest_run_completed_at,
      requestKind: r.request_kind,
      requestCreatedAt: r.request_created_at,
      latestRunStatus: r.run_status,
      latestRunCompleted: r.run_completed_at,
      pendingSubagentRequest: false,
      pendingGuestMessageCount: r.guest_count,
    });
  }

  // When the thread last asked for you: the question's creation time. T3 also has a separate
  // pendingUserInputAt; the shell's summary's createdAt is the one the pet can see.
  function pendingQuestionAt(f) {
    return f.requestKind === 'user_input' ? f.requestCreatedAt : null;
  }

  // When the latest run failed, the time the failure happened, or undefined when nothing failed.
  // A failure with no completion time is null: T3 treats it as not a wake, since it cannot tell
  // whether it came after the snooze.
  function failureEdgeAt(f) {
    if (f.latestRunStatus !== 'failed' && f.latestRunStatus !== 'error') return undefined;
    return f.latestRunCompleted || null;
  }

  // Any of these ends a snooze early. Ported from T3's threadRaisedHandWhileSnoozed, check for
  // check: the approval check also covers auth_refresh (T3's hasPendingApprovals leaves that one
  // out, but the request check beside it brings it back).
  function raisedHand(f) {
    if (f.requestKind != null && f.requestKind !== 'user_input') return true;
    if (f.requestKind === 'user_input'
      && (f.snoozedAt == null || f.requestCreatedAt == null || !(parseMs(f.requestCreatedAt) <= parseMs(f.snoozedAt)))) {
      // Snoozing an existing question means "ask me later": only a newer question wakes it early.
      // A missing or unusable time keeps the request visible, as T3 does.
      return true;
    }
    if (f.pendingSubagentRequest) return true;
    if (f.pendingGuestMessageCount > 0) return true;
    const failedAt = failureEdgeAt(f);
    return failedAt !== undefined
      && (f.snoozedAt == null || (failedAt != null && parseMs(failedAt) > parseMs(f.snoozedAt)));
  }

  function isIndefiniteSnooze(snoozedUntil) {
    return parseMs(snoozedUntil) >= parseMs(INDEFINITE_SNOOZE_UNTIL);
  }

  // Asleep: the timer is still in the future and nothing has raised its hand since the snooze.
  function effectiveSnoozed(f, options = {}) {
    if (f.snoozedUntil == null) return false;
    const wakeAt = parseMs(f.snoozedUntil);
    if (Number.isNaN(wakeAt)) return false;
    if (wakeAt <= parseMs(iso(options.now))) return false;
    return !raisedHand(f);
  }

  // When it woke: the earliest hand-raise that ended the snooze, or the timer once that has passed.
  // An early hand-raise stays authoritative after the scheduled time: reporting the timer then
  // would bring back a chip the user already cleared by visiting.
  function threadWokeAt(f, options = {}) {
    if (f.snoozedUntil == null) return null;
    const wakeAt = parseMs(f.snoozedUntil);
    if (Number.isNaN(wakeAt)) return null;
    if (raisedHand(f)) {
      const failedAt = failureEdgeAt(f);
      const questionAt = pendingQuestionAt(f);
      const freshFailure = failedAt != null && (f.snoozedAt == null || parseMs(failedAt) > parseMs(f.snoozedAt));
      const freshQuestion = questionAt != null && f.snoozedAt != null && parseMs(questionAt) > parseMs(f.snoozedAt);
      if (freshFailure && (!freshQuestion || parseMs(failedAt) >= parseMs(questionAt))) return failedAt;
      if (freshQuestion) return questionAt;
      return f.updatedAt || f.snoozedAt || null;
    }
    return wakeAt <= parseMs(iso(options.now)) ? f.snoozedUntil : null;
  }

  // Whether the wake has not been seen yet: the thread has not been visited at or after it. The
  // card's own opened and dismissed marks are kept by the card store, which clears the chip too.
  function wokeUnseen(f, wokeAt) {
    if (wokeAt == null) return false;
    const at = parseMs(wokeAt);
    if (Number.isNaN(at)) return false;
    if (f.lastVisitedAt == null) return true;
    const visited = parseMs(f.lastVisitedAt);
    return Number.isNaN(visited) || visited < at;
  }

  // What the pet does with one thread: asleep (no card, not unread, never the live card), woken at
  // (a chip, once seen), and whether that wake is still showing.
  function stateOf(f, options = {}) {
    const asleep = effectiveSnoozed(f, options);
    if (asleep) return { asleep: true, wokeAt: null, chip: false };
    const wokeAt = threadWokeAt(f, options);
    return { asleep: false, wokeAt, chip: wokeUnseen(f, wokeAt) };
  }

  // How long until the next snooze timer passes among these threads, so the live path can re-check
  // without waiting for a frame from the shell. Only the earliest future timer counts, and a
  // timer that never fires is left alone. null when nothing is waiting.
  function nextWakeIn(list, options = {}) {
    const now = parseMs(iso(options.now));
    let soonest = null;
    for (const item of Array.isArray(list) ? list : []) {
      const f = item && item.facts ? item.facts : item; // an entry ({ facts }) or facts alone
      if (!f || !effectiveSnoozed(f, options)) continue;
      if (isIndefiniteSnooze(f.snoozedUntil)) continue;
      const at = parseMs(f.snoozedUntil);
      if (Number.isNaN(at) || at <= now) continue;
      if (soonest === null || at < soonest) soonest = at;
    }
    return soonest === null ? null : soonest - now;
  }

  // The card a wake brings back: the thread's latest card, at the front and unread, carrying the
  // wake's time so the stack can tell a live wake from a replay at start-up (the live one has a
  // time after the stack started watching, so it opens the stack; overlay-shell newCardId).
  function wokeCard({ runId, threadId, title, status, completedAt }, wokeAt) {
    if (!threadId || !completedAt || wokeAt == null) return null;
    return {
      runId: runId || `${threadId}:${completedAt}`,
      threadId,
      title: title || '',
      status: status === 'failed' ? 'failed' : 'completed',
      completedAt,
      wokeAt,
      snippet: '',
    };
  }

  // The snooze state of each thread as it was on the last observation, so a source can tell what
  // changed. Both status paths feed it the same entries; it emits an event only when a thread's
  // state changes, and a thread that has gone away is forgotten. An entry is
  // { threadId, title, facts, run }, `run` the thread as a card ({ runId, threadId, title, status,
  // completedAt }) or null. Events (see onSnoozeChange in status-source.js):
  //   { threadId, title, asleep: true, wokeAt: null, seen: false, lastVisitedAt, run }
  //   { threadId, title, asleep: false, wokeAt, seen, lastVisitedAt, run }   woke
  //   { threadId, title, asleep: false, wokeAt: null, seen: false, lastVisitedAt, run }
  // The first observation emits each thread's current state too, so a start-up replay hides what was
  // asleep then. Its sleep and wake times are older than the card stack's watch, so a restored wake
  // does not open the stack (overlay-shell newCardId).
  function createSnoozeWatcher() {
    const last = new Map(); // threadId -> a signature of its state
    return {
      observe(entries, options = {}) {
        const out = [];
        const present = new Set();
        for (const e of Array.isArray(entries) ? entries : []) {
          const threadId = e && e.threadId;
          if (!threadId) continue;
          present.add(threadId);
          const s = stateOf(e.facts || facts(), options);
          const sig = s.asleep ? 'asleep' : s.wokeAt ? `wake:${s.wokeAt}:${s.chip ? 'chip' : 'seen'}` : 'awake';
          const prev = last.get(threadId);
          if (prev === sig) continue;
          last.set(threadId, sig);
          const base = {
            threadId,
            title: e.title || '',
            lastVisitedAt: (e.facts && e.facts.lastVisitedAt) || null,
            run: e.run || null,
          };
          if (s.asleep) out.push({ ...base, asleep: true, wokeAt: null, seen: false });
          else if (s.wokeAt) out.push({ ...base, asleep: false, wokeAt: s.wokeAt, seen: !s.chip });
          else if (prev && prev.startsWith('wake')) out.push({ ...base, asleep: false, wokeAt: null, seen: false });
        }
        for (const id of [...last.keys()]) if (!present.has(id)) last.delete(id);
        return out;
      },
      reset() { last.clear(); },
    };
  }

  return {
    INDEFINITE_SNOOZE_UNTIL,
    facts,
    fromShell,
    fromRow,
    pendingQuestionAt,
    failureEdgeAt,
    raisedHand,
    isIndefiniteSnooze,
    effectiveSnoozed,
    threadWokeAt,
    wokeUnseen,
    stateOf,
    nextWakeIn,
    wokeCard,
    createSnoozeWatcher,
  };
});
