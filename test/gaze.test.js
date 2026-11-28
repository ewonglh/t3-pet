'use strict';
// Gaze frames (the optional t3-pet extension, see src/shared/gaze.js and docs/pets.md). Stand-in
// pet files are generated in a temp folder; the one real pet read is Pip, which is ours.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { loadPetFolder, loadDefaultPet } = require('../src/main/pets');
const Gaze = require('../src/shared/gaze');

function fakePng(w, h) {
  const b = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(b, 0);
  b.writeUInt32BE(13, 8); b.write('IHDR', 12, 'ascii'); b.writeUInt32BE(w, 16); b.writeUInt32BE(h, 20);
  return b;
}
function makePetDir(manifest, sheet = fakePng(1536, 1872), gaze = fakePng(576, 624)) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-gaze-'));
  fs.writeFileSync(path.join(dir, 'pet.json'), JSON.stringify(manifest));
  if (sheet) fs.writeFileSync(path.join(dir, 'spritesheet.png'), sheet);
  if (gaze) fs.writeFileSync(path.join(dir, 'gaze.png'), gaze);
  return dir;
}
const rm = (d) => fs.rmSync(d, { recursive: true, force: true });

test('gaze sheet is a 3x3 grid of 192x208 frames', () => {
  assert.deepEqual([Gaze.FRAME_W, Gaze.FRAME_H, Gaze.COLS, Gaze.ROWS], [192, 208, 3, 3]);
  assert.equal(Gaze.SHEET_W, 576);
  assert.equal(Gaze.SHEET_H, 624);
  assert.equal(Gaze.isGazeSheet(576, 624), true);
  assert.equal(Gaze.isGazeSheet(1536, 1872), false);
  assert.equal(Gaze.isGazeSheet(576, 623), false);
});

test('frame order is row by row, and centre sits in the middle', () => {
  assert.deepEqual(Gaze.NAMES, ['up-left', 'up', 'up-right', 'left', 'centre', 'right', 'down-left', 'down', 'down-right']);
  assert.equal(Gaze.CENTRE, 4);
});

test('angle to frame picks the nearest of the eight directions', () => {
  const deg = (d) => Gaze.frameForAngle((d * Math.PI) / 180);
  const name = (d) => Gaze.NAMES[deg(d)];
  assert.equal(name(0), 'right');
  assert.equal(name(90), 'down');
  assert.equal(name(180), 'left');
  assert.equal(name(-90), 'up');
  assert.equal(name(45), 'down-right');
  assert.equal(name(135), 'down-left');
  assert.equal(name(-45), 'up-right');
  assert.equal(name(-135), 'up-left');
  // Between directions, the nearer one wins, and the boundary is even.
  assert.equal(name(20), 'right');
  assert.equal(name(70), 'down');
  assert.equal(name(-100), 'up');
  // Never the centre frame: that is chosen for a cursor too close to the sprite.
  for (let d = -180; d <= 180; d += 7) assert.notEqual(deg(d), Gaze.CENTRE);
});

test('angleGap wraps around at +-180 degrees', () => {
  const near = (a, b) => Gaze.angleGap((a * Math.PI) / 180, (b * Math.PI) / 180);
  assert.equal(near(0, 0), 0);
  assert.ok(Math.abs(near(179, -179) - (2 * Math.PI) / 180) < 1e-9); // across the wrap
  assert.ok(Math.abs(near(0, 90) - Math.PI / 2) < 1e-9);
  assert.ok(Math.abs(near(-30, 30) - Math.PI / 3) < 1e-9);
});

test('frameForCursor turns towards a cursor around the sprite, with a centre dead zone', () => {
  const name = (cx, cy, near = 0) => Gaze.NAMES[Gaze.frameForCursor(100, 100, cx, cy, near)];
  assert.equal(name(200, 100), 'right');
  assert.equal(name(0, 100), 'left');
  assert.equal(name(100, 0), 'up');
  assert.equal(name(100, 200), 'down');
  assert.equal(name(200, 200), 'down-right');
  assert.equal(name(0, 200), 'down-left');
  assert.equal(name(0, 0), 'up-left');
  assert.equal(name(200, 0), 'up-right');
  // Exactly on the sprite centre has no direction.
  assert.equal(name(100, 100), 'centre');
  // Inside the near radius, even a diagonal gives the centre frame; outside it, a direction.
  assert.equal(name(110, 110, 20), 'centre');
  assert.equal(name(110, 110, 5), 'down-right');
});

test('a pet with a gaze image exposes it', () => {
  const dir = makePetDir({ spritesheetPath: 'spritesheet.png', gazePath: 'gaze.png' });
  try {
    const p = loadPetFolder(dir);
    assert.equal(p.ok, true, p.reason);
    assert.deepEqual(p.warnings, []);
    assert.ok(p.gaze);
    assert.equal(p.gaze.mime, 'image/png');
    assert.ok(Buffer.isBuffer(p.gaze.bytes));
  } finally { rm(dir); }
});

test('a pet with no gaze image is a plain Petdex pet', () => {
  const dir = makePetDir({ spritesheetPath: 'spritesheet.png' });
  try {
    const p = loadPetFolder(dir);
    assert.equal(p.ok, true, p.reason);
    assert.equal(p.gaze, null);
    assert.deepEqual(p.warnings, []);
  } finally { rm(dir); }
});

test('a broken or wrongly sized gaze image is ignored with a warning, not fatal', () => {
  const cases = [
    [{ gazePath: 'missing.png' }, null, /gaze image ignored: cannot read gaze image/],
    [{ gazePath: 'gaze.png' }, Buffer.from('not an image'), /not a readable/],
    [{ gazePath: 'gaze.png' }, fakePng(1536, 1872), /expected 576x624/],
    [{ gazePath: '../gaze.png' }, null, /outside/],
    [{ gazePath: 'gaze.gif' }, fakePng(576, 624), /\.webp or \.png/],
    [{ gazePath: 42 }, fakePng(576, 624), /no gazePath/],
  ];
  for (const [extra, gaze, pattern] of cases) {
    const dir = makePetDir({ spritesheetPath: 'spritesheet.png', ...extra }, fakePng(1536, 1872), gaze);
    try {
      const p = loadPetFolder(dir);
      assert.equal(p.ok, true, `should still load: ${JSON.stringify(extra)}`);
      assert.equal(p.gaze, null);
      assert.match(p.warnings.join(' '), pattern);
    } finally { rm(dir); }
  }
});

test('Pip, the built-in pet, ships a valid gaze image', () => {
  const p = loadDefaultPet();
  assert.equal(p.ok, true, p.reason);
  assert.deepEqual(p.warnings, []);
  assert.ok(p.gaze, 'Pip should have gaze frames');
  assert.equal(p.gaze.mime, 'image/png');
  assert.ok(p.gaze.bytes.length > 1000);
});
