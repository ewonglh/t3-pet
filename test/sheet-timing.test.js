'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DEFAULT_FPS, FPS_SETTING_MIN, FPS_SETTING_MAX, IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP, IDLE_DELAY_DEFAULT, overrideFps, rowFps, oneShotSeconds, readIdleDelay, idleCycle } = require('../src/shared/sheet-timing');
const { ROW } = require('../src/shared/pet-rows');
const { loadPetFolder } = require('../src/main/pets');

const NAMES = Object.keys(ROW);

test('no fps means the default on every row', () => {
  const r = rowFps(undefined, NAMES, 9);
  assert.deepEqual(r.fps, new Array(9).fill(DEFAULT_FPS));
  assert.deepEqual(r.warnings, []);
});

test('a number applies to every row, including the extra v2 rows', () => {
  assert.deepEqual(rowFps(12, NAMES, 11).fps, new Array(11).fill(12));
});

test('an object sets named rows and leaves the rest at the default', () => {
  const r = rowFps({ running: 12, idle: 4 }, NAMES, 9);
  assert.equal(r.fps[ROW.running], 12);
  assert.equal(r.fps[ROW.idle], 4);
  assert.equal(r.fps[ROW.failed], DEFAULT_FPS);
  assert.deepEqual(r.warnings, []);
});

test('bad values fall back to the default and warn', () => {
  for (const bad of [0, 61, -3, NaN, Infinity, 'fast', [8], true]) {
    const r = rowFps(bad, NAMES, 9);
    assert.deepEqual(r.fps, new Array(9).fill(DEFAULT_FPS), String(bad));
    assert.equal(r.warnings.length, 1, String(bad));
  }
  const r = rowFps({ running: 'x', nonsense: 5, failed: 100, waving: 10 }, NAMES, 9);
  assert.equal(r.fps[ROW.waving], 10);
  assert.equal(r.fps[ROW.running], DEFAULT_FPS);
  assert.equal(r.fps[ROW.failed], DEFAULT_FPS);
  assert.equal(r.warnings.length, 3);
});

test('a one-shot lasts as long as the pet\'s own row, so pets differ', () => {
  assert.equal(oneShotSeconds(4, 8), 0.5);   // a short row
  assert.equal(oneShotSeconds(8, 8), 1);     // a long row
  assert.equal(oneShotSeconds(6, 12), 0.5);  // same frames, faster pet
  assert.equal(oneShotSeconds(0, 8), 0.125); // an empty row still counts as one frame
});

test('the loader returns per-row fps and warnings from pet.json', () => {
  const png = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(png, 0);
  png.writeUInt32BE(13, 8); png.write('IHDR', 12, 'ascii'); png.writeUInt32BE(1536, 16); png.writeUInt32BE(1872, 20);
  const make = (fps) => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-fps-'));
    fs.writeFileSync(path.join(dir, 'pet.json'), JSON.stringify({ id: 'x', spritesheetPath: 's.png', fps }));
    fs.writeFileSync(path.join(dir, 's.png'), png);
    return dir;
  };
  const a = make({ failed: 14 }), b = make(99);
  try {
    const pa = loadPetFolder(a), pb = loadPetFolder(b);
    assert.equal(pa.ok, true);
    assert.equal(pa.fps.length, 9);
    assert.equal(pa.fps[ROW.failed], 14);
    assert.deepEqual(pa.warnings, []);
    assert.equal(pb.fps[ROW.failed], DEFAULT_FPS);
    assert.equal(pb.warnings.length, 1);
  } finally {
    fs.rmSync(a, { recursive: true, force: true });
    fs.rmSync(b, { recursive: true, force: true });
  }
});

test('overrideFps overrides all rows when given a valid integer in [1, 30]', () => {
  assert.equal(FPS_SETTING_MIN, 1);
  assert.equal(FPS_SETTING_MAX, 30);
  const base = [8, 8, 8, 8, 8, 8, 8, 8, 8];
  assert.deepEqual(overrideFps(base, 9, 1), new Array(9).fill(1));
  assert.deepEqual(overrideFps(base, 9, 30), new Array(9).fill(30));
  assert.deepEqual(overrideFps(base, 9, 14), new Array(9).fill(14));
  assert.deepEqual(overrideFps(base, 11, 20), new Array(11).fill(20));
});

test('overrideFps returns a copy of baseFps or default array when override is invalid', () => {
  const base = [10, 12, 10, 8, 8, 8, 8, 8, 8];
  for (const bad of [0, 31, -5, 100, 8.5, NaN, Infinity, -Infinity, '12', null, undefined, {}, []]) {
    const res = overrideFps(base, 9, bad);
    assert.deepEqual(res, base, `override: ${bad}`);
    assert.notEqual(res, base, 'must return a copy of baseFps');
  }
  // When baseFps is not an array, falls back to DEFAULT_FPS
  assert.deepEqual(overrideFps(null, 9, 0), new Array(9).fill(DEFAULT_FPS));
  assert.deepEqual(overrideFps(undefined, 9, 'fast'), new Array(9).fill(DEFAULT_FPS));
});

test('readIdleDelay clamps to 0..10000, rounds to 500 and defaults otherwise (#118)', () => {
  assert.equal(IDLE_DELAY_DEFAULT, 2500);
  assert.equal(readIdleDelay(2500), 2500);
  assert.equal(readIdleDelay(0), 0);
  assert.equal(readIdleDelay(10000), 10000);
  assert.equal(readIdleDelay(-500), 0, 'clamped up');
  assert.equal(readIdleDelay(99999), 10000, 'clamped down');
  assert.equal(readIdleDelay(Infinity), IDLE_DELAY_DEFAULT, 'infinity is not a number to trust');
  assert.equal(readIdleDelay(1234), 1000, 'rounds to the nearest step');
  assert.equal(readIdleDelay(1250), 1500);
  for (let ms = IDLE_DELAY_MIN; ms <= IDLE_DELAY_MAX; ms += IDLE_DELAY_STEP) assert.equal(readIdleDelay(ms), ms, `step ${ms}`);
  for (const bad of ['2500', null, undefined, NaN, {}, [], true]) assert.equal(readIdleDelay(bad), IDLE_DELAY_DEFAULT, String(bad));
});

test('idleCycle plays the row once, rests on frame 0, then repeats (#118)', () => {
  // 4 frames at 4 fps = 1 s of play, then a 2 s pause: a 3 s cycle.
  const at = (t) => idleCycle(t, 4, 4, 2000);
  assert.deepEqual([0, 0.26, 0.51, 0.76].map((t) => at(t).col), [0, 1, 2, 3]);
  assert.ok([0, 0.26, 0.51, 0.76].every((t) => !at(t).resting), 'playing');
  for (const t of [1.0, 1.5, 2.9]) assert.deepEqual([at(t).col, at(t).resting], [0, true], `rests at ${t}`);
  assert.deepEqual([at(3).col, at(3).resting], [0, false], 'the next cycle starts on frame 0');
  assert.equal(at(3.26).col, 1);
  assert.equal(at(4.01).resting, true);
  assert.equal(at(6.51).col, 2, 'cycles keep repeating');
});

test('idleCycle starts on frame 0 and is not resting at t = 0, so the pause comes between plays only (#139)', () => {
  for (const [frames, fps, delay] of [[4, 4, 2000], [6, 8, 2500], [1, 8, 10000], [8, 12, 500]]) {
    const c = idleCycle(0, frames, fps, delay);
    assert.deepEqual([c.col, c.resting], [0, false], `${frames} frames at ${fps} fps, ${delay} ms pause`);
    assert.ok(c.waitMs > 0, 'it plays frame 0 before anything else');
  }
});

test('idleCycle with no pause is the plain loop and never rests (#118)', () => {
  for (const delay of [0, -100, NaN, undefined]) {
    for (let k = 0; k < 80; k++) {
      const t = (k + 0.5) / 16; // never exactly on a frame boundary
      const c = idleCycle(t, 6, 8, delay);
      assert.equal(c.resting, false);
      assert.equal(c.col, Math.floor(t * 8) % 6, `t=${t} delay=${delay}`);
    }
  }
});

test('idleCycle works at any frame rate, including #117 overrides (#118)', () => {
  for (const fps of [1, 3, 8, 12, 30]) {
    const play = 5 / fps;
    assert.equal(idleCycle(0, 5, fps, 2500).col, 0);
    assert.equal(idleCycle(play - 0.001, 5, fps, 2500).col, 4, `last frame at ${fps} fps`);
    assert.deepEqual([idleCycle(play + 0.001, 5, fps, 2500).col, idleCycle(play + 0.001, 5, fps, 2500).resting], [0, true], `rests at ${fps} fps`);
    assert.equal(idleCycle(play + 2.5 + 0.001, 5, fps, 2500).resting, false, `repeats at ${fps} fps`);
  }
});

test('idleCycle reports the wait until the next change, and survives odd input (#118)', () => {
  const rest = idleCycle(1.5, 4, 4, 2000); // 0.5 s into a pause that ends at 3 s
  assert.equal(rest.resting, true);
  assert.ok(Math.abs(rest.waitMs - 1500) < 1e-6, String(rest.waitMs));
  const play = idleCycle(0.1, 4, 4, 2000); // frame 0 lasts until 0.25 s
  assert.ok(Math.abs(play.waitMs - 150) < 1e-6, String(play.waitMs));
  assert.deepEqual([idleCycle(5, 1, 8, 2500).col, idleCycle(5, 0, 8, 2500).col, idleCycle(-3, 4, 8, 2500).col], [0, 0, 0], 'one frame, no frames, negative time');
  assert.equal(idleCycle(NaN, 4, 8, 2500).col, 0);
  assert.equal(idleCycle(0.3, 4, NaN, 2500).col, 2, 'a bad fps plays at the default');
});
