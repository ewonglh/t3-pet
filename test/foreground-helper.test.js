'use strict';
// The Active window helper's loop (#156): the line protocol, one request in flight, the timeout, the
// fallback when the helper dies or never starts, and the restart back-off. A fake child stands in for
// powershell.exe, and a fake clock for the timers, so no process starts and nothing waits.
const test = require('node:test');
const assert = require('node:assert/strict');
const { EventEmitter } = require('node:events');
const H = require('../src/main/foreground-helper');

// A stand-in for the helper process: stdin writes are recorded, and answer() emits a line as stdout
// would. exit() fires the child's exit event.
function fakeChild() {
  const c = new EventEmitter();
  const written = [];
  c.stdin = new EventEmitter();
  c.stdin.writes = written;
  c.stdin.write = (s) => { written.push(s); return true; };
  c.stdin.end = () => { c.stdinEnded = true; };
  c.stdout = new EventEmitter();
  c.killed = false;
  c.kill = () => { c.killed = true; };
  c.answer = (line) => c.stdout.emit('data', Buffer.from(line + '\r\n'));
  c.exit = () => c.emit('exit', 0);
  return c;
}

// A clock whose timers only fire when advance() passes them.
function fakeClock() {
  let t = 0;
  let timers = [];
  let id = 0;
  return {
    now: () => t,
    setTimeoutFn: (fn, ms) => { const h = ++id; timers.push({ h, at: t + ms, fn }); return h; },
    clearTimeoutFn: (h) => { timers = timers.filter((x) => x.h !== h); },
    advance: (ms) => {
      t += ms;
      const due = timers.filter((x) => x.at <= t).sort((a, b) => a.at - b.at);
      timers = timers.filter((x) => x.at > t);
      for (const x of due) x.fn();
    },
    pending: () => timers.length,
  };
}

// One reader with a controllable child and fallback. `spawnFails(n)` makes the first n spawns throw.
function make(opts) {
  const clock = fakeClock();
  const children = [];
  const fallbacks = [];
  let spawnCalls = 0;
  let failNext = 0;
  const reader = H.createForegroundReader({
    spawn: () => {
      spawnCalls++;
      if (failNext > 0) { failNext--; throw new Error('no spawn'); }
      const c = fakeChild();
      children.push(c);
      return c;
    },
    oneShot: (cb) => { fallbacks.push(cb); },
    now: clock.now,
    setTimeoutFn: clock.setTimeoutFn,
    clearTimeoutFn: clock.clearTimeoutFn,
    requestTimeoutMs: 2000,
    retryMs: 60000,
    ...(opts || {}),
  });
  return {
    reader, clock, children, fallbacks,
    lastChild: () => children[children.length - 1],
    spawnCalls: () => spawnCalls,
    failSpawns: (n) => { failNext = n; },
  };
}

test('splitLines keeps the unfinished rest and handles CRLF and a split CRLF', () => {
  assert.deepEqual(H.splitLines(''), { lines: [], rest: '' });
  assert.deepEqual(H.splitLines('1,2,3,4\r\n'), { lines: ['1,2,3,4'], rest: '' });
  assert.deepEqual(H.splitLines('1,2,3,4\nnone\n'), { lines: ['1,2,3,4', 'none'], rest: '' });
  assert.deepEqual(H.splitLines('1,2,3,4\r'), { lines: [], rest: '1,2,3,4\r' });
  assert.deepEqual(H.splitLines('1,2\r\n3,4\r\n5'), { lines: ['1,2', '3,4'], rest: '5' });
});

test('readAnswer takes a rectangle or none, and nothing else', () => {
  assert.equal(H.readAnswer('0,0,1920,1080'), '0,0,1920,1080');
  assert.equal(H.readAnswer('-100,-50,500,300\r'), '-100,-50,500,300');
  assert.equal(H.readAnswer(' none '), 'none');
  assert.equal(H.readAnswer(''), null);
  assert.equal(H.readAnswer('Preparing modules for first use.'), null);
  assert.equal(H.readAnswer('0,0,1920'), null, 'three numbers is not a rectangle');
  assert.equal(H.readAnswer(undefined), null);
});

test('the back-off refuses a restart until retryMs has passed, and reset lifts it', () => {
  const clock = fakeClock();
  const b = H.createBackoff({ retryMs: 60000, now: clock.now });
  assert.equal(b.allowed(), true);
  assert.equal(b.fail(), 60000);
  assert.equal(b.allowed(), false, 'just failed');
  clock.advance(59999);
  assert.equal(b.allowed(), false);
  clock.advance(1);
  assert.equal(b.allowed(), true, 'a minute later');
  b.fail();
  b.reset();
  assert.equal(b.allowed(), true);
});

test('the first read starts the helper once, writes one prompt and answers with the line', () => {
  const m = make();
  const got = [];
  assert.equal(m.reader.read((err, line) => got.push([err, line])), true);
  assert.equal(m.spawnCalls(), 1);
  assert.deepEqual(m.lastChild().stdin.writes, [H.PROMPT]);
  m.lastChild().answer('10,20,300,400');
  assert.deepEqual(got, [[null, '10,20,300,400']]);
  // a second read reuses the same process: no second spawn
  m.reader.read((err, line) => got.push([err, line]));
  assert.equal(m.spawnCalls(), 1);
  m.lastChild().answer('none');
  assert.deepEqual(got[1], [null, 'none']);
});

test('a read while one is in flight is refused, with no callback and no extra write', () => {
  const m = make();
  const got = [];
  assert.equal(m.reader.read((e, l) => got.push(l)), true);
  assert.equal(m.reader.read((e, l) => got.push(l)), false, 'busy');
  assert.equal(m.lastChild().stdin.writes.length, 1, 'one prompt, not two');
  m.lastChild().answer('0,0,10,10');
  assert.deepEqual(got, ['0,0,10,10'], 'only the first read answered');
});

test('a helper line that is not an answer is ignored, not counted as one', () => {
  const m = make();
  const got = [];
  m.reader.read((e, l) => got.push(l));
  m.lastChild().answer('WARNING: something');
  assert.deepEqual(got, [], 'noise does not settle the request');
  m.lastChild().answer('1,2,3,4');
  assert.deepEqual(got, ['1,2,3,4']);
});

test('no answer within the timeout calls back null, kills the helper and backs off', () => {
  const m = make();
  const got = [];
  m.reader.read((e, l) => got.push([e, l]));
  m.clock.advance(1999);
  assert.deepEqual(got, []);
  m.clock.advance(1);
  assert.deepEqual(got, [[null, null]]);
  assert.equal(m.lastChild().killed, true, 'no wedged helper left behind');
  assert.equal(m.reader.running(), false);
  // the next read falls back to the one-shot rather than spawning again
  m.reader.read((e, l) => got.push(['fallback', l]));
  assert.equal(m.spawnCalls(), 1, 'still one spawn: the back-off is on');
  assert.equal(m.fallbacks.length, 1);
  m.fallbacks[0]('7,8,9,10');
  assert.deepEqual(got[1], ['fallback', '7,8,9,10']);
});

function eventFailure(name) {
  test(`a helper that fires ${name} answers through the one-shot and backs off`, () => {
    const m = make();
    const got = [];
    m.reader.read((e, l) => got.push(l));
    if (name === 'exit') m.lastChild().exit();
    else m.lastChild().emit(name);
    assert.equal(m.fallbacks.length, 1, 'the one-shot answers this poll');
    m.fallbacks[0]('5,6,7,8');
    assert.deepEqual(got, ['5,6,7,8']);
    assert.equal(m.lastChild().killed, true);
  });
}
eventFailure('exit');
eventFailure('error');

test('a spawn that throws answers through the one-shot and backs off for a minute', () => {
  const m = make();
  m.failSpawns(1);
  const got = [];
  m.reader.read((e, l) => got.push(l));
  assert.equal(m.spawnCalls(), 1);
  assert.equal(m.fallbacks.length, 1, 'the one-shot answers this poll');
  m.fallbacks[0]('none');
  assert.deepEqual(got, ['none']);
  // within the minute: no spawn, one-shot only
  m.reader.read((e, l) => got.push(l));
  assert.equal(m.spawnCalls(), 1, 'still backed off');
  assert.equal(m.fallbacks.length, 2);
  m.fallbacks[1]('1,1,2,2');
  // after the minute: a fresh helper is tried (and this time it starts)
  m.clock.advance(60000);
  m.reader.read((e, l) => got.push(l));
  assert.equal(m.spawnCalls(), 2, 'retried once a minute');
  m.lastChild().answer('3,3,4,4');
  assert.deepEqual(got, ['none', '1,1,2,2', '3,3,4,4']);
});

test('stop kills the helper, settles a waiting read with null and allows an immediate restart', () => {
  const m = make();
  const got = [];
  m.reader.read((e, l) => got.push([e, l]));
  m.reader.stop();
  assert.deepEqual(got, [[null, null]], 'the waiting read is settled');
  assert.equal(m.lastChild().killed, true);
  assert.equal(m.reader.running(), false);
  // stop lifts the back-off too: entering the mode again starts a fresh helper straight away
  m.reader.read((e, l) => got.push([e, l]));
  assert.equal(m.spawnCalls(), 2);
  m.lastChild().answer('0,0,1,1');
  assert.deepEqual(got[1], [null, '0,0,1,1']);
});

test('a line that arrives after the helper was dropped does not answer anything', () => {
  const m = make();
  const got = [];
  m.reader.read((e, l) => got.push(l));
  const c = m.lastChild();
  m.reader.stop(); // drops it
  c.answer('9,9,9,9'); // a late line from the killed process
  assert.deepEqual(got, [null], 'only stop\'s null, not the late line');
});

test('a stale exit after a restart is ignored', () => {
  const m = make();
  const got = [];
  m.reader.read((e, l) => got.push(l));
  const first = m.lastChild();
  m.reader.stop(); // first is killed
  m.reader.read((e, l) => got.push(l)); // second helper
  const second = m.lastChild();
  first.exit(); // late event from the old one
  assert.equal(second.killed, false, 'the live helper is not killed by the dead one\'s event');
  assert.equal(m.fallbacks.length, 0, 'and no fallback was triggered');
  second.answer('0,0,2,2');
  assert.deepEqual(got, [null, '0,0,2,2']);
});

test('the one-shot running counts as busy: a read meanwhile is refused', () => {
  const m = make();
  m.failSpawns(1);
  const got = [];
  m.reader.read((e, l) => got.push(l));
  assert.equal(m.fallbacks.length, 1);
  assert.equal(m.reader.read((e, l) => got.push('second')), false, 'the fallback is in flight');
  m.fallbacks[0]('1,2,3,4');
  assert.deepEqual(got, ['1,2,3,4']);
});

test('foregroundRect calls back with the line itself, as src/main.js reads it', { skip: process.platform !== 'win32' }, async () => {
  // Swap child_process.spawn for a fake helper before foreground-window.js takes its copy.
  const cp = require('node:child_process');
  const realSpawn = cp.spawn;
  const child = fakeChild();
  cp.spawn = () => child;
  const modPath = require.resolve('../src/main/foreground-window');
  delete require.cache[modPath];
  try {
    const fw = require('../src/main/foreground-window');
    const got = [];
    assert.equal(fw.foregroundRect((...args) => got.push(args)), true);
    child.answer('10,20,300,400');
    assert.deepEqual(got, [['10,20,300,400']]);
    fw.stopForegroundHelper();
  } finally {
    cp.spawn = realSpawn;
    delete require.cache[modPath];
  }
});
