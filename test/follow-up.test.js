// Queue and Steer on the live card (#125): the frames, the Enter / Ctrl+Enter choice, the saved
// setting and the card rules. Nothing here needs Electron or a T3 server.
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const F = require('../src/status/ws-frames');
const FU = require('../src/shared/follow-up');
const V = require('../src/shared/card-view');
const { readSettings, writeSettings, DEFAULTS, FOLLOW_UP_CHOICES, readFollowUp } = require('../src/main/settings');

const base = { commandId: 'c', threadId: 't', messageId: 'm', text: 'x' };

// ---- frames ------------------------------------------------------------------------------------

test('queue: queue_after_active and no deliveryIntent, as T3\'s own composer sends it', () => {
  const cmd = F.messageDispatchCommand({ ...base, ...F.followUpDispatch('queue') });
  assert.deepEqual(cmd, {
    type: 'message.dispatch',
    commandId: 'c',
    threadId: 't',
    messageId: 'm',
    text: 'x',
    attachments: [],
    createdBy: 'user',
    creationSource: 'web',
    dispatchMode: { type: 'queue_after_active' },
  });
  assert.equal('deliveryIntent' in cmd, false);
});

test('steer: start_immediately with deliveryIntent "steer", not steer_active', () => {
  const cmd = F.messageDispatchCommand({ ...base, ...F.followUpDispatch('steer') });
  assert.deepEqual(cmd, {
    type: 'message.dispatch',
    commandId: 'c',
    threadId: 't',
    messageId: 'm',
    text: 'x',
    attachments: [],
    createdBy: 'user',
    creationSource: 'web',
    dispatchMode: { type: 'start_immediately' },
    deliveryIntent: 'steer',
  });
});

test('reply is unchanged: start_immediately and no deliveryIntent', () => {
  const cmd = F.messageDispatchCommand(base);
  assert.deepEqual(cmd.dispatchMode, { type: 'start_immediately' });
  assert.equal('deliveryIntent' in cmd, false);
});

test('followUpDispatch knows only queue and steer, and hands out copies', () => {
  assert.deepEqual(F.FOLLOW_UPS, ['queue', 'steer']);
  for (const kind of ['reply', 'auto', '', undefined, null, 'steer_active']) {
    assert.throws(() => F.followUpDispatch(kind), /follow-up/);
  }
  const a = F.followUpDispatch('steer');
  a.dispatchMode.type = 'queue_after_active';
  assert.equal(F.followUpDispatch('steer').dispatchMode.type, 'start_immediately');
});

test('deliveryIntent: only the contract\'s values are sent', () => {
  for (const deliveryIntent of ['auto', 'steer', 'restart']) {
    assert.equal(F.messageDispatchCommand({ ...base, deliveryIntent }).deliveryIntent, deliveryIntent);
  }
  assert.throws(() => F.messageDispatchCommand({ ...base, deliveryIntent: 'queue' }), /deliveryIntent/);
  assert.throws(() => F.messageDispatchCommand({ ...base, deliveryIntent: null }), /deliveryIntent/);
});

// ---- Enter and Ctrl+Enter ----------------------------------------------------------------------

test('follow-up choice: Queue by default; Ctrl+Enter does the other one', () => {
  assert.equal(FU.DEFAULT, 'queue');
  assert.deepEqual(FU.CHOICES, ['queue', 'steer']);
  assert.equal(FU.forKey('queue', false), 'queue');
  assert.equal(FU.forKey('queue', true), 'steer');
  assert.equal(FU.forKey('steer', false), 'steer');
  assert.equal(FU.forKey('steer', true), 'queue');
  // A missing or odd saved value is the default.
  assert.equal(FU.forKey(undefined, false), 'queue');
  assert.equal(FU.forKey('nonsense', true), 'steer');
  assert.equal(FU.read('steer'), 'steer');
  assert.equal(FU.read(5), 'queue');
});

test('follow-up notice words and time', () => {
  assert.equal(FU.NOTICE.queue, 'Queued');
  assert.equal(FU.NOTICE.steer, 'Steered');
  assert.equal(FU.NOTICE_MS, 2000);
});

// ---- the saved setting -------------------------------------------------------------------------

test('settings: followUp defaults to queue, round trips and ignores anything else', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-followup-'));
  const file = path.join(dir, 'settings.json');
  try {
    assert.equal(DEFAULTS.followUp, 'queue');
    assert.equal(readSettings(file).followUp, 'queue', 'no file: the default');
    assert.equal(writeSettings(file, { followUp: 'steer' }), true);
    assert.equal(readSettings(file).followUp, 'steer');
    assert.equal(writeSettings(file, { followUp: 'queue' }), true);
    assert.equal(readSettings(file).followUp, 'queue');
    fs.writeFileSync(file, JSON.stringify({ followUp: 'later' }));
    assert.equal(readSettings(file).followUp, 'queue', 'an unknown choice: the default');
    fs.writeFileSync(file, JSON.stringify({ followUp: true }));
    assert.equal(readSettings(file).followUp, 'queue', 'a non-string: the default');
    fs.writeFileSync(file, JSON.stringify({ pet: null }));
    assert.equal(readSettings(file).followUp, 'queue', 'a file from before the setting: the default');
    assert.equal(writeSettings(file, {}), true);
    assert.equal(readSettings(file).followUp, 'queue', 'writing nothing saves the default');
    fs.writeFileSync(file, '{ not json');
    assert.equal(readSettings(file).followUp, 'queue', 'a corrupt file: the default');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
  assert.deepEqual(FOLLOW_UP_CHOICES, ['queue', 'steer']);
  assert.equal(readFollowUp('steer'), 'steer');
  assert.equal(readFollowUp(undefined), 'queue');
});

// ---- the card and its bar ----------------------------------------------------------------------

const live = (over = {}) => ({ id: 'live', live: true, state: 'working', thread: 't1', title: 'Work', ...over });
const done = (over = {}) => ({ id: 'run-1', live: undefined, status: 'completed', thread: 't1', title: 'Work', ...over });

test('a working live card can take a follow-up; a waiting one cannot; completed cards as before', () => {
  assert.equal(V.followable(live()), true);
  assert.equal(V.followable(live({ state: 'waiting' })), false, 'a thread waiting on you has no message button');
  assert.equal(V.followable(live({ thread: null })), false, 'a forced tray card has no thread');
  assert.equal(V.followable(done()), true);
  assert.equal(V.followable(done({ thread: null })), false);
  assert.equal(V.followable(null), false);
});

test('which bar a card gets', () => {
  assert.equal(V.barKind(live()), 'live');
  assert.equal(V.barKind(done()), 'reply');
  assert.equal(V.barKind(null), 'reply');
});

test('the bar is wanted for a working live card, never for a waiting one, and Reply still works', () => {
  const on = { open: true, shown: true, canCommand: true };
  assert.equal(V.replyBarWanted({ front: live(), ...on }), true);
  assert.equal(V.replyBarWanted({ front: live({ state: 'waiting' }), ...on }), false);
  assert.equal(V.replyBarWanted({ front: done(), ...on }), true, 'Reply on a completed card is unchanged');
  for (const off of [{ open: false }, { shown: false }, { canCommand: false }]) {
    assert.equal(V.replyBarWanted({ front: live(), ...on, ...off }), false);
    assert.equal(V.replyBarWanted({ front: done(), ...on, ...off }), false);
  }
  assert.equal(V.replyBarWanted({ front: null, ...on }), false);
});

test('settings: the thought toggle is on by default and survives a round trip (#195)', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-thought-'));
  const file = path.join(dir, 'settings.json');
  try {
    assert.equal(readSettings(file).showThought, true, 'no file: on');
    assert.equal(DEFAULTS.showThought, true);
    assert.equal(writeSettings(file, { showThought: false }), true);
    assert.equal(readSettings(file).showThought, false, 'off is saved');
    assert.equal(writeSettings(file, { showThought: true }), true);
    assert.equal(readSettings(file).showThought, true);
    assert.equal(writeSettings(file, {}), true);
    assert.equal(readSettings(file).showThought, true, 'a file with no key means on, not missing');
    fs.writeFileSync(file, JSON.stringify({ showThought: 'no' }));
    assert.equal(readSettings(file).showThought, true, 'only false turns it off');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
