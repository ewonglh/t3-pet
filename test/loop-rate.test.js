'use strict';
// The pet loop's rate (#154): chosen from what the pet is doing, never from the display's refresh
// rate. The helpers are pure, so they run here without Electron.
const test = require('node:test');
const assert = require('node:assert/strict');
const LR = require('../src/shared/loop-rate');
const F = require('../src/shared/float');

test('a floating pet loops at 30 a second', () => {
  assert.equal(LR.loopFps({ mode: 'float', chasing: false, vx: 0, smooth: false }), 30);
});

test('dragging and falling loop at 60 a second', () => {
  assert.equal(LR.loopFps({ mode: 'drag', chasing: false, vx: 0, smooth: false }), 60);
  assert.equal(LR.loopFps({ mode: 'fall', chasing: false, vx: 0, smooth: false }), 60);
});

test('chasing or walking on the ground loops at 60 a second', () => {
  assert.equal(LR.loopFps({ mode: 'ground', chasing: true, vx: 0, smooth: false }), 60);
  assert.equal(LR.loopFps({ mode: 'ground', chasing: false, vx: 80, smooth: false }), 60);
  assert.equal(LR.loopFps({ mode: 'ground', chasing: false, vx: -80, smooth: false }), 60);
});

test('a smooth animation (hop, squash) keeps 60 a second, floating or not', () => {
  assert.equal(LR.loopFps({ mode: 'float', chasing: false, vx: 0, smooth: true }), 60);
  assert.equal(LR.loopFps({ mode: 'ground', chasing: false, vx: 0, smooth: true }), 60);
});

test('a pet standing still on the ground rests on the slow timer', () => {
  assert.equal(LR.loopFps({ mode: 'ground', chasing: false, vx: 0, smooth: false }), 0);
  assert.equal(LR.loopFps({ mode: 'ground', chasing: false, vx: 0.4, smooth: false }), 0);
});

test('no rate is above 60, and none depends on the display', () => {
  for (const mode of ['ground', 'float', 'fall', 'drag']) {
    for (const chasing of [false, true]) {
      for (const smooth of [false, true]) {
        for (const vx of [0, 1, 500]) {
          const fps = LR.loopFps({ mode, chasing, vx, smooth });
          assert.ok(fps === 0 || (fps >= 30 && fps <= 60), `${mode} ${chasing} ${smooth} ${vx}: ${fps}`);
        }
      }
    }
  }
});

test('frameDelay spaces loops by the frame time, less the time the last loop took', () => {
  assert.ok(Math.abs(LR.frameDelay(30, 0) - 33.333) < 0.01);
  assert.ok(Math.abs(LR.frameDelay(60, 0) - 16.667) < 0.01);
  assert.ok(Math.abs(LR.frameDelay(60, 5) - 11.667) < 0.01);
  assert.equal(LR.frameDelay(60, 40), 0, 'a loop that ran long starts the next at once');
  assert.ok(Math.abs(LR.frameDelay(30, -5) - 33.333) < 0.01, 'a clock that went backwards waits one frame');
});

// ---- a floating pet rests (#155) ----------------------------------------------------------------
const awake = { mode: 'float', chasing: false, vx: 0, smooth: false, asleep: false, hold: false, hover: false, press: false };

test('a floating pet that is asleep, held or hovered rests on the slow timer', () => {
  for (const k of ['asleep', 'hold', 'hover']) {
    const s = { ...awake, [k]: true };
    assert.equal(LR.floatRests(s), true, k);
    assert.equal(LR.loopFps(s), 0, k);
    assert.equal(LR.isMoving(s), false, k);
  }
});

test('an awake floating pet does not rest', () => {
  assert.equal(LR.floatRests(awake), false);
  assert.equal(LR.loopFps(awake), 30);
  assert.equal(LR.isMoving(awake), true);
});

test('a press on a floating pet keeps the loop going, even hovered or held', () => {
  for (const k of ['asleep', 'hold', 'hover']) {
    const s = { ...awake, [k]: true, press: true };
    assert.equal(LR.floatRests(s), false, k);
    assert.equal(LR.loopFps(s), 30, k);
  }
});

test('a resting float still draws a smooth animation (the wake hop) at 60', () => {
  assert.equal(LR.loopFps({ ...awake, asleep: true, smooth: true }), 60);
  assert.equal(LR.loopFps({ ...awake, hover: true, smooth: true }), 60);
});

test('resting is for floating: a gravity-on pet is decided as before', () => {
  const ground = { ...awake, mode: 'ground' };
  assert.equal(LR.isMoving({ ...ground, asleep: true, chasing: true }), true);
  assert.equal(LR.isMoving({ ...ground, hover: true }), false);
  assert.equal(LR.loopFps({ ...ground, hover: true, vx: 90 }), 60);
  for (const mode of ['drag', 'fall']) assert.equal(LR.loopFps({ ...awake, mode, asleep: true }), 60);
  for (const mode of ['drag', 'fall']) assert.equal(LR.isMoving({ ...awake, mode, hover: true }), true);
});

test('the bob clock follows real time while awake, so an awake pet bobs as it always did', () => {
  const c = LR.bobClock();
  for (const now of [0, 1000, 53000, 900000]) assert.equal(c.at(now, false), now);
});

test('the bob freezes while the pet rests', () => {
  const c = LR.bobClock();
  c.at(10000, false);
  const frozen = c.at(10500, true);
  assert.equal(frozen, 10500);
  for (const now of [11000, 20000, 3600000]) assert.equal(c.at(now, true), frozen);
  assert.equal(F.bob(c.at(60000, true), 1.3), F.bob(frozen, 1.3));
});

test('the bob carries on from where it froze when the pet wakes, with no jump', () => {
  const c = LR.bobClock();
  c.at(10000, false);
  c.at(10500, true);
  const wakeAt = 10500 + 47000; // asleep for 47 s
  const first = F.bob(c.at(wakeAt, false), 0.7);
  assert.equal(first, F.bob(10500, 0.7), 'the first frame after the rest equals the last one before it');
  // and from then on it advances in real time
  assert.equal(c.at(wakeAt + 400, false), 10500 + 400);
  // a second rest freezes again from the new position
  const again = c.at(wakeAt + 900, true);
  assert.equal(c.at(wakeAt + 9000, true), again);
  assert.equal(c.at(wakeAt + 9500, false), again);
});

test('no bob step between frames is bigger than the bob moves at 30 a second', () => {
  const c = LR.bobClock();
  let prev = F.bob(c.at(0, false), 2.1), worst = 0, now = 0;
  const plan = [[0, 3000, false], [3000, 9000, true], [9000, 14000, false], [14000, 15000, true], [15000, 20000, false]];
  for (const [from, to, resting] of plan) {
    for (now = from; now < to; now += 33) {
      const v = F.bob(c.at(now, resting), 2.1);
      worst = Math.max(worst, Math.abs(v - prev));
      prev = v;
    }
  }
  const mostItMoves = (2 * Math.PI / F.BOB_MS) * 1.6 * 33; // art px per 33 ms at the steepest
  assert.ok(worst <= mostItMoves * 1.05, 'a step of ' + worst + ' is bigger than ' + mostItMoves);
});
