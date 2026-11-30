'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { readPetScale, petScalePercent, PET_SCALE_MIN, PET_SCALE_MAX, PET_SCALE_STEP, PET_SCALE_DEFAULT } = require('../src/shared/pet-scale');
const { readSettings, writeSettings, DEFAULTS } = require('../src/main/settings');

// #142: the size is 0.5 to 2 in steps of 0.25, 1 by default.
test('readPetScale: every offered step is kept as it is', () => {
  for (const v of [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2]) assert.equal(readPetScale(v), v);
  assert.equal(PET_SCALE_MIN, 0.5);
  assert.equal(PET_SCALE_MAX, 2);
  assert.equal(PET_SCALE_STEP, 0.25);
  assert.equal(PET_SCALE_DEFAULT, 1);
});

test('readPetScale: clamps to the range', () => {
  assert.equal(readPetScale(0.1), 0.5);
  assert.equal(readPetScale(0), 0.5);
  assert.equal(readPetScale(-3), 0.5);
  assert.equal(readPetScale(2.5), 2);
  assert.equal(readPetScale(9000), 2);
  assert.equal(readPetScale(Infinity), 1, 'not finite: the default, not the maximum');
});

test('readPetScale: rounds to the nearest step', () => {
  assert.equal(readPetScale(1.1), 1);
  assert.equal(readPetScale(1.13), 1.25);
  assert.equal(readPetScale(1.6), 1.5);
  assert.equal(readPetScale(1.9), 2);
  assert.equal(readPetScale(0.6), 0.5);
});

test('readPetScale: anything that is not a number gives the default', () => {
  for (const v of [undefined, null, NaN, '1.5', '', true, {}, [], [2]]) assert.equal(readPetScale(v), 1, String(v));
});

test('petScalePercent: the whole percentage Settings shows', () => {
  assert.equal(petScalePercent(1.25), 125);
  assert.equal(petScalePercent(0.5), 50);
  assert.equal(petScalePercent(2), 200);
  assert.equal(petScalePercent('nope'), 100);
  assert.equal(petScalePercent(1.1), 100, 'a stray value is snapped first');
});

// settings.json: read and write both go through readPetScale, so a hand-edited file is safe.
test('settings: petScale defaults to 1, round trips, and is clamped on read and write', () => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-scale-'));
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(DEFAULTS.petScale, 1);
    assert.equal(readSettings(file).petScale, 1, 'no file: the default');
    assert.equal(writeSettings(file, { petScale: 1.75 }), true);
    assert.equal(readSettings(file).petScale, 1.75);
    assert.equal(JSON.parse(fs.readFileSync(file, 'utf8')).petScale, 1.75);
    fs.writeFileSync(file, JSON.stringify({ petScale: 10 }));
    assert.equal(readSettings(file).petScale, 2, 'clamped down to the maximum');
    fs.writeFileSync(file, JSON.stringify({ petScale: 0.01 }));
    assert.equal(readSettings(file).petScale, 0.5, 'clamped up to the minimum');
    fs.writeFileSync(file, JSON.stringify({ petScale: 1.3 }));
    assert.equal(readSettings(file).petScale, 1.25, 'rounded to a step');
    fs.writeFileSync(file, JSON.stringify({ petScale: '1.5' }));
    assert.equal(readSettings(file).petScale, 1, 'a string is not a size');
    fs.writeFileSync(file, JSON.stringify({ pet: null }));
    assert.equal(readSettings(file).petScale, 1, 'a file from before the setting: the default');
    assert.equal(writeSettings(file, { petScale: 99 }), true);
    assert.equal(JSON.parse(fs.readFileSync(file, 'utf8')).petScale, 2, 'a bad value is never written');
    assert.equal(writeSettings(file, {}), true);
    assert.equal(JSON.parse(fs.readFileSync(file, 'utf8')).petScale, 1, 'missing: written as the default');
  } finally { fs.rmSync(d, { recursive: true, force: true }); }
});
