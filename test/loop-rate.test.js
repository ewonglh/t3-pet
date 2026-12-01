'use strict';
// The pet loop's rate (#154): chosen from what the pet is doing, never from the display's refresh
// rate. The helpers are pure, so they run here without Electron.
const test = require('node:test');
const assert = require('node:assert/strict');
const LR = require('../src/shared/loop-rate');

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
