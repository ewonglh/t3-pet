'use strict';
// Floating mode (#37): with gravity off the pet drifts and bobs in 2D instead of walking a floor.
// The helpers are pure, so they run here without Electron or a browser.
const test = require('node:test');
const assert = require('node:assert/strict');
const F = require('../src/shared/float');

const W = 1200;
const H = 800;

test('the float point stays inside the window, clear of the edges', () => {
  for (let now = 0; now < 120000; now += 137) {
    const p = F.point(now, 1.7, W, H);
    assert.ok(p.x >= F.MARGIN && p.x <= W - F.MARGIN, `x out of range at ${now}: ${p.x}`);
    assert.ok(p.alt >= 0 && p.alt <= H - F.MARGIN, `alt out of range at ${now}: ${p.alt}`);
  }
});

test('the float point never sits on the floor, so there is nothing to fall from', () => {
  for (let now = 0; now < 120000; now += 61) {
    const p = F.point(now, 3.1, W, H);
    assert.ok(p.alt > 0, `alt touched 0 at ${now}`);
  }
});

test('the float point moves in two dimensions', () => {
  const a = F.point(0, 0.5, W, H);
  const b = F.point(9000, 0.5, W, H);
  assert.ok(Math.abs(a.x - b.x) > 1, 'no horizontal drift');
  assert.ok(Math.abs(a.alt - b.alt) > 1, 'no vertical drift');
});

test('a different seed gives a different path', () => {
  const a = F.point(4321, 0.2, W, H);
  const b = F.point(4321, 2.9, W, H);
  assert.ok(Math.abs(a.x - b.x) > 1 || Math.abs(a.alt - b.alt) > 1);
});

test('a large window keeps the pet on screen and near the middle band', () => {
  const p = F.point(10000, 1.0, 3840, 2160);
  assert.ok(p.x >= F.MARGIN && p.x <= 3840 - F.MARGIN);
  assert.ok(p.alt >= 2160 * 0.2, 'floating should stay above the floor');
  assert.ok(p.alt <= 2160 - F.MARGIN);
});

test('the bob is small and oscillates', () => {
  const values = [];
  for (let now = 0; now < F.BOB_MS * 2; now += F.BOB_MS / 8) values.push(F.bob(now, 0.4));
  assert.ok(Math.max(...values) <= 2 && Math.min(...values) >= -2, 'bob should be a couple of pixels');
  assert.ok(Math.max(...values) - Math.min(...values) > 1, 'bob should move');
});
