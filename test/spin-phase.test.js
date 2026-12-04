'use strict';
// #197: the live card's spinner looked static because fill() builds a fresh status icon on every
// update, so the CSS animation restarted at 0° each time. The rebuild now starts the icon mid-turn.
// The spinner also keeps turning with reduced motion (owner decision): nothing stops or replaces it.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { SPIN_MS, PHASE_MS, delay } = require('../src/shared/spin-phase');

const css = fs.readFileSync(path.join(__dirname, '..', 'design', 'pet.css'), 'utf8');

test('spin: the period is the one design/pet.css animates with', () => {
  const m = css.match(/\.card\[data-status="working"\] \.card__status \{[^}]*animation:\s*card-spin\s+([\d.]+)s\b/);
  assert.ok(m, 'the working card still spins with card-spin');
  assert.equal(Number(m[1]) * 1000, SPIN_MS, 'SPIN_MS must match the stylesheet, not be a guess');
  assert.match(css, /@keyframes card-spin \{/, 'the keyframes card-spin names exist');
  assert.equal(PHASE_MS, SPIN_MS, 'the phase is one turn');
});

test('spin: reduced motion does not stop or replace the working spinner (#197)', () => {
  // Every rule that names a working spinner may only set the spin itself.
  const rules = css.match(/[^{}]*(\.card\[data-status="working"\] \.card__status|\.pill__btn\[data-live="working"\] \.icon)[^{}]*\{[^}]*\}/g) || [];
  assert.ok(rules.length >= 2, 'both working spinners have rules');
  for (const r of rules) {
    const anim = r.match(/animation:\s*([^;]+);/);
    if (anim) assert.match(anim[1], /^card-spin /, `only card-spin animates a working spinner: ${r.trim()}`);
  }
  assert.doesNotMatch(css, /live-pulse/, 'the reduced-motion pulse is gone');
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
    assert.ok(Number(d.slice(1, -2)) < PHASE_MS, 'always inside one turn');
  }
  assert.equal(delay(-250), '-750ms', 'a negative clock is still a valid phase');
});
