'use strict';
// The snooze and wake rules (#111), ported from T3 Code's threadSettled.ts. Copied case for case
// from its threadSnoozed.test.ts (pingdotgg/t3code), plus the mappings the pet adds. Made-up
// timestamps only; no T3 data.
const test = require('node:test');
const assert = require('node:assert/strict');
const S = require('../src/shared/snooze');

const NOW = '2026-04-10T12:00:00.000Z';
const SNOOZED_AT = '2026-04-10T09:00:00.000Z';
const FUTURE_WAKE = '2026-04-11T09:00:00.000Z';
const PAST_WAKE = '2026-04-10T10:00:00.000Z';
const nowMs = Date.parse(NOW);
const t = (s) => Date.parse(s);

// The same facts T3's makeShell builds: a snooze, an optional question or approval, and a failure.
function shell(input = {}) {
  return S.facts({
    snoozedUntil: input.snoozedUntil ?? null,
    snoozedAt: input.snoozedAt ?? (input.snoozedUntil != null ? SNOOZED_AT : null),
    lastVisitedAt: input.lastVisitedAt ?? null,
    updatedAt: input.updatedAt ?? null,
    requestKind: input.pending === 'approval' ? 'command' : input.pending === 'user-input' ? 'user_input' : null,
    requestCreatedAt: input.pending == null ? null : (input.pendingUserInputAt ?? SNOOZED_AT),
    latestRunStatus: input.runStatus ?? null,
    latestRunCompleted: input.turnCompletedAt ?? null,
    pendingGuestMessageCount: input.guestCount ?? 0,
  });
}

const asleep = (f, now = NOW) => S.effectiveSnoozed(f, { now });
const wokeAt = (f, now = NOW) => S.threadWokeAt(f, { now });

// A shell just snoozed, with the timer still running.
const snoozed = (extra = {}) => shell({ snoozedUntil: FUTURE_WAKE, ...extra });

test('no snooze, a malformed one, or one already past: awake', () => {
  assert.equal(asleep(shell()), false);
  assert.equal(asleep(shell({ snoozedUntil: 'not-a-date' })), false);
  assert.equal(asleep(shell({ snoozedUntil: PAST_WAKE })), false);
  assert.equal(wokeAt(shell()), null);
  assert.equal(wokeAt(shell({ snoozedUntil: 'not-a-date' })), null);
});

test('a future snooze is asleep; at the timer it wakes, and reports the timer as when', () => {
  assert.equal(asleep(snoozed()), true);
  assert.equal(wokeAt(snoozed()), null);
  assert.equal(asleep(snoozed(), FUTURE_WAKE), false);
  assert.equal(wokeAt(snoozed(), FUTURE_WAKE), FUTURE_WAKE);
});

test('an indefinite snooze never wakes by itself', () => {
  const f = shell({ snoozedUntil: S.INDEFINITE_SNOOZE_UNTIL });
  assert.equal(S.isIndefiniteSnooze(S.INDEFINITE_SNOOZE_UNTIL), true);
  assert.equal(asleep(f, NOW), true);
  assert.equal(asleep(f, S.INDEFINITE_SNOOZE_UNTIL), false); // at the far timer it lapses (T3 rule)
  assert.equal(wokeAt(f), null);
  assert.equal(S.nextWakeIn([{ facts: f }], { now: nowMs }), null); // nothing to schedule
});

test('an existing question is deferred to the timer; a new one wakes it at once', () => {
  const q = snoozed({ pending: 'user-input', pendingUserInputAt: SNOOZED_AT });
  assert.equal(asleep(q), true);
  assert.equal(wokeAt(q), null);

  const fresh = { ...q, requestCreatedAt: PAST_WAKE };
  assert.equal(asleep(fresh), false);
  assert.equal(wokeAt(fresh), PAST_WAKE);

  // An unreadable time keeps the question visible, as T3 does.
  assert.equal(asleep({ ...q, requestCreatedAt: 'invalid' }), false);
});

test('an approval (any non-question request) wakes it at once, even one from before the snooze', () => {
  const f = snoozed({ pending: 'approval', pendingUserInputAt: SNOOZED_AT, updatedAt: '2026-04-10T11:00:00.000Z' });
  assert.equal(asleep(f), false);
  assert.equal(wokeAt(f), '2026-04-10T11:00:00.000Z'); // the thread's updatedAt, its last activity
});

test('a guest message wakes it', () => {
  assert.equal(asleep(snoozed({ guestCount: 2 })), false);
  assert.equal(asleep(snoozed({ guestCount: 0 })), true);
});

test('a completed run does not wake a snoozed thread', () => {
  const f = snoozed({ runStatus: 'completed', turnCompletedAt: '2026-04-10T10:30:00.000Z' });
  assert.equal(asleep(f), true);
  assert.equal(wokeAt(f), null);
});

test('a stale failure, or a failure with no completion time, does not wake it', () => {
  const stale = snoozed({ runStatus: 'failed', turnCompletedAt: '2026-04-10T08:00:00.000Z' });
  assert.equal(asleep(stale), true);
  assert.equal(wokeAt(stale), null);
  const undated = snoozed({ runStatus: 'failed', turnCompletedAt: null });
  assert.equal(asleep(undated), true);
  assert.equal(wokeAt(undated), null);
});

test('a fresh failure wakes it at the failure time', () => {
  const f = snoozed({ runStatus: 'failed', turnCompletedAt: PAST_WAKE });
  assert.equal(asleep(f), false);
  assert.equal(wokeAt(f), PAST_WAKE);
});

test('an approval after a stale failure wakes at the approval, not the failure', () => {
  const f = snoozed({ pending: 'approval', pendingUserInputAt: SNOOZED_AT, runStatus: 'failed', turnCompletedAt: '2026-04-10T08:00:00.000Z', updatedAt: '2026-04-10T11:00:00.000Z' });
  assert.equal(asleep(f), false);
  assert.equal(wokeAt(f), '2026-04-10T11:00:00.000Z');
});

test('with a fresh question and a fresh failure, the later one is the wake', () => {
  const qFirst = snoozed({ pending: 'user-input', pendingUserInputAt: '2026-04-10T09:30:00.000Z', runStatus: 'failed', turnCompletedAt: PAST_WAKE });
  assert.equal(wokeAt(qFirst), PAST_WAKE);
  const fFirst = snoozed({ pending: 'user-input', pendingUserInputAt: PAST_WAKE, runStatus: 'failed', turnCompletedAt: '2026-04-10T10:30:00.000Z' });
  assert.equal(wokeAt(fFirst), '2026-04-10T10:30:00.000Z');
});

test('an early wake stays authoritative after the timer, so a cleared chip does not come back', () => {
  const f = snoozed({ pending: 'approval', updatedAt: '2026-04-10T10:00:00.000Z' });
  assert.equal(wokeAt(f, FUTURE_WAKE), '2026-04-10T10:00:00.000Z');
});

test('stateOf: asleep / woken-and-unseen / woken-and-seen / awake', () => {
  assert.deepEqual(S.stateOf(snoozed(), { now: NOW }), { asleep: true, wokeAt: null, chip: false });
  // woken by an approval, T3 not visited since: a chip
  const woke = snoozed({ pending: 'approval', updatedAt: PAST_WAKE, lastVisitedAt: '2026-04-10T09:30:00.000Z' });
  assert.deepEqual(S.stateOf(woke, { now: NOW }), { asleep: false, wokeAt: PAST_WAKE, chip: true });
  // visited at the wake or after: seen, no chip
  assert.equal(S.stateOf({ ...woke, lastVisitedAt: PAST_WAKE }, { now: NOW }).chip, false);
  assert.equal(S.stateOf({ ...woke, lastVisitedAt: '2026-04-10T11:00:00.000Z' }, { now: NOW }).chip, false);
  assert.deepEqual(S.stateOf(shell(), { now: NOW }), { asleep: false, wokeAt: null, chip: false });
});

test('nextWakeIn: the earliest future timer only, and nothing for an indefinite snooze', () => {
  const a = snoozed({ snoozedUntil: '2026-04-10T13:00:00.000Z' });
  const b = snoozed({ snoozedUntil: '2026-04-10T12:30:00.000Z' });
  const c = snoozed({ snoozedUntil: S.INDEFINITE_SNOOZE_UNTIL });
  assert.equal(S.nextWakeIn([{ facts: a }, { facts: b }, { facts: c }], { now: nowMs }), 30 * 60 * 1000);
  assert.equal(S.nextWakeIn([{ facts: c }], { now: nowMs }), null);
  assert.equal(S.nextWakeIn([], { now: nowMs }), null);
  assert.equal(S.nextWakeIn([{ facts: shell({ snoozedUntil: PAST_WAKE }) }], { now: nowMs }), null);
});

test('fromShell maps the v2 wire shape: status idle reads as a completed latest run', () => {
  const f = S.fromShell({
    status: 'idle', snoozedUntil: FUTURE_WAKE, snoozedAt: SNOOZED_AT, lastVisitedAt: PAST_WAKE,
    updatedAt: PAST_WAKE, pendingRuntimeRequest: null, latestRunCompletedAt: PAST_WAKE, pendingGuestMessageCount: 0,
  });
  assert.equal(f.snoozedUntil, FUTURE_WAKE);
  assert.equal(f.latestRunStatus, 'completed');
  assert.equal(f.pendingGuestMessageCount, 0);
  assert.equal(asleep(f), true);
  const approval = S.fromShell({ status: 'waiting', snoozedUntil: FUTURE_WAKE, updatedAt: PAST_WAKE, pendingRuntimeRequest: { kind: 'command', createdAt: SNOOZED_AT } });
  assert.equal(approval.latestRunStatus, 'waiting'); // not a failure
  assert.equal(approval.requestKind, 'command');
  assert.equal(asleep(approval), false);
});

// A live failure is reported by status 'failed'. A run that failed once and is no longer failing
// (status 'idle' or 'completed') must not count as a wake.
test('fromShell: only status failed is a failure, and a fresh one is a wake', () => {
  const failed = S.fromShell({ status: 'failed', snoozedUntil: FUTURE_WAKE, snoozedAt: SNOOZED_AT, latestRunCompletedAt: PAST_WAKE });
  assert.equal(asleep(failed), false);
  assert.equal(wokeAt(failed), PAST_WAKE);
  const done = S.fromShell({ status: 'completed', snoozedUntil: FUTURE_WAKE, snoozedAt: SNOOZED_AT, latestRunCompletedAt: PAST_WAKE });
  assert.equal(asleep(done), true);
});

test('fromRow maps a projection row (payload_json keys and the latest run)', () => {
  const f = S.fromRow({
    snoozed_until: FUTURE_WAKE, snoozed_at: SNOOZED_AT, last_visited_at: null, updated_at: PAST_WAKE,
    latest_run_completed_at: PAST_WAKE, guest_count: null, request_kind: 'user_input', request_created_at: '2026-04-10T11:00:00.000Z',
    run_status: 'completed', run_completed_at: PAST_WAKE,
  });
  assert.equal(asleep(f), false); // a question newer than the snooze
  assert.equal(wokeAt(f), '2026-04-10T11:00:00.000Z');
});

test('wokeCard: the thread as a card, dated by its turn, dismissed if the wake has no turn', () => {
  const run = { runId: 'r1', threadId: 'th-1', title: 'Fix it', status: 'failed', completedAt: nowMs - 1000 };
  assert.deepEqual(S.wokeCard(run, PAST_WAKE), {
    runId: 'r1', threadId: 'th-1', title: 'Fix it', status: 'failed', completedAt: nowMs - 1000, wokeAt: PAST_WAKE, snippet: '',
  });
  assert.equal(S.wokeCard({ threadId: 'th-1', completedAt: 0 }, PAST_WAKE), null);
  assert.equal(S.wokeCard(run, null), null);
});

test('the watcher reports each change once, and a start-up observation reports the current state', () => {
  const w = S.createSnoozeWatcher();
  const entry = (facts, title = 'A') => ({ threadId: 'th-1', title, facts });
  const s = snoozed();
  const first = w.observe([entry(s)], { now: nowMs });
  assert.equal(first.length, 1);
  assert.equal(first[0].asleep, true);
  assert.equal(first[0].threadId, 'th-1');
  assert.deepEqual(w.observe([entry(s)], { now: nowMs }), []); // unchanged: nothing

  const woke = { ...s, requestKind: 'command', updatedAt: PAST_WAKE, lastVisitedAt: '2026-04-10T09:30:00.000Z' };
  const woken = w.observe([entry(woke)], { now: nowMs });
  assert.equal(woken.length, 1);
  assert.equal(woken[0].asleep, false);
  assert.equal(woken[0].wokeAt, PAST_WAKE);
  assert.equal(woken[0].seen, false); // not visited since the wake: the card gets its chip
  assert.equal(woken[0].lastVisitedAt, '2026-04-10T09:30:00.000Z');

  // A visit after the wake: seen, no chip. The state line changes, so it is reported once.
  const seen = w.observe([entry({ ...woke, lastVisitedAt: '2026-04-10T11:00:00.000Z' })], { now: nowMs });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].seen, true);

  // An unsnoozed thread stops being snoozed: one clear event.
  const cleared = w.observe([entry(shell())], { now: nowMs });
  assert.equal(cleared.length, 1);
  assert.equal(cleared[0].wokeAt, null);
  // A thread gone from the snapshot is forgotten, and comes back fresh next time: a thread with no
  // snooze is never news, so re-observing it reports nothing, while a snoozed one is reported again.
  w.observe([], { now: nowMs });
  assert.equal(w.observe([entry(shell())], { now: nowMs }).length, 0);
  w.observe([], { now: nowMs });
  assert.equal(w.observe([entry(s)], { now: nowMs }).length, 1);
});
