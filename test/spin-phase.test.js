'use strict';
// #197: the live card's spinner looked static because fill() builds a fresh status icon on every
// update, so the CSS animation restarted at 0° each time. The rebuild now starts the icon mid-turn.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { SPIN_MS, delay } = require('../src/shared/spin-phase');

const css = fs.readFileSync(path.join(__dirname, '..', 'design', 'pet.css'), 'utf8');

test('spin: the period is the one design/pet.css animates with', () => {
  const m = css.match(/\.card\[data-status="working"\] \.card__status \{[^}]*animation:\s*card-spin\s+([\d.]+)s\b/);
  assert.ok(m, 'the working card still spins with card-spin');
  assert.equal(Number(m[1]) * 1000, SPIN_MS, 'SPIN_MS must match the stylesheet, not be a guess');
  assert.match(css, /@keyframes card-spin \{/, 'the keyframes card-spin names exist');
});

test('spin: the pulse keyframes exist for reduced motion (#197)', () => {
  assert.match(css, /@keyframes card-live-pulse \{[^}]*opacity/s);
  assert.match(css, /@keyframes pill-live-pulse \{[^}]*filter/s);
  // The pulse replaces `animation: none` on both the card icon and the pill's working bell.
  assert.match(css, /prefers-reduced-motion: reduce\) \{ \.card\[data-status="working"\] \.card__status \{ animation: card-live-pulse 2s ease-in-out infinite; \} \}/);
  assert.match(css, /:root\[data-motion="reduce"\] \.card\[data-status="working"\] \.card__status \{ animation: card-live-pulse 2s ease-in-out infinite; \}/);
  assert.match(css, /prefers-reduced-motion: reduce\) \{ \.pill__btn\[data-live="working"\] \.icon \{ animation: pill-live-pulse 2s ease-in-out infinite; \} \}/);
  assert.match(css, /:root\[data-motion="reduce"\] \.pill__btn\[data-live="working"\] \.icon \{ animation: pill-live-pulse 2s ease-in-out infinite; \}/);
});

test('spin: a rebuilt icon resumes inside one turn, not at 0°', () => {
  assert.equal(delay(0), '-0ms');
  assert.equal(delay(250), '-250ms');
  assert.equal(delay(999), '-999ms');
  assert.equal(delay(1000), '-0ms', 'a whole turn is back at the top');
  assert.equal(delay(1234), '-234ms', 'the phase is the clock modulo the turn');
  assert.equal(delay(5400.9), '-400ms', 'fractional clocks are floored to whole ms');
});

test('spin: a clock that is not a number never produces a bad delay', () => {
  for (const bad of [undefined, null, NaN, Infinity, -Infinity, 'x', {}]) {
    const d = delay(bad);
    assert.match(d, /^-\d+ms$/, `delay(${String(bad)}) -> ${d}`);
    assert.ok(Number(d.slice(1, -2)) < SPIN_MS, 'always inside one turn');
  }
  assert.equal(delay(-250), '-750ms', 'a negative clock is still a valid phase');
});
