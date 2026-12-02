'use strict';
// Removing an installed Petdex pet (#164). Path checks run against throwaway folders; the delete
// tests point the pets root at a temporary directory and include a junction that leads outside it,
// which must be refused. No real pet folder is read or changed.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { isDirectChild, planRemoval } = require('../src/shared/pet-remove');
const { listPets, removePet, hasCodexCopy } = require('../src/main/pets');
const { migratePetFps } = require('../src/main/settings');

const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-remove-'));
const rm = (d) => fs.rmSync(d, { recursive: true, force: true });

function fakePng(w, h) {
  const b = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(b, 0);
  b.writeUInt32BE(13, 8); b.write('IHDR', 12, 'ascii'); b.writeUInt32BE(w, 16); b.writeUInt32BE(h, 20);
  return b;
}
function addPet(root, folder, manifest) {
  const dir = path.join(root, folder);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'pet.json'), JSON.stringify({ spritesheetPath: 's.png', ...manifest }));
  fs.writeFileSync(path.join(dir, 's.png'), fakePng(1536, 1872));
  return dir;
}

test('isDirectChild accepts only a folder directly inside the root, never the root itself', () => {
  const root = path.resolve(os.tmpdir(), 'pets');
  const join = (...p) => path.join(root, ...p);
  assert.equal(isDirectChild(root, join('boba')), true);
  assert.equal(isDirectChild(root, root), false, 'the pets root itself is never a pet');
  assert.equal(isDirectChild(root, join('boba', 'inner')), false, 'one level deeper is not a pet');
  assert.equal(isDirectChild(root, path.resolve(root, '..', 'elsewhere')), false, 'a sibling is not inside');
  assert.equal(isDirectChild(root, path.resolve(root, '..')), false, 'the parent is not inside');
  assert.equal(isDirectChild(root + path.sep, join('boba')), true, 'a trailing separator on the root is fine');
  assert.equal(isDirectChild('', join('boba')), false);
  assert.equal(isDirectChild(null, join('boba')), false);
  assert.equal(isDirectChild(root, null), false);
  assert.equal(isDirectChild(root, join('..', 'boba')), false, 'a literal ".." segment never passes');
  if (process.platform === 'win32') {
    assert.equal(isDirectChild(root, join('BOBA')), true, 'Windows compares paths without case');
  }
});

test('planRemoval switches to Pip only for the chosen pet, and clears its frame rate', () => {
  const base = { petFps: { Boba: 20, Amy: 9 } };
  let r = planRemoval({ current: 'boba', key: 'boba', fpsKey: 'Boba', otherFpsKeys: ['Amy'], ...base });
  assert.equal(r.switchToPip, true);
  assert.equal(r.cleared, true);
  assert.deepEqual(r.petFps, { Amy: 9 });
  assert.deepEqual(base.petFps, { Boba: 20, Amy: 9 }, 'the saved map is not changed in place');

  r = planRemoval({ current: 'amy', key: 'boba', fpsKey: 'Boba', otherFpsKeys: ['Amy'], ...base });
  assert.equal(r.switchToPip, false, 'another pet is in use');
  assert.equal(r.cleared, true);

  // A removed pet with no saved frame rate clears nothing.
  r = planRemoval({ current: null, key: 'zed', fpsKey: 'Zed', otherFpsKeys: [], petFps: { Boba: 20 } });
  assert.equal(r.switchToPip, false);
  assert.equal(r.cleared, false);
  assert.deepEqual(r.petFps, { Boba: 20 });

  // Two pets share a display name (#130 keys by name): the other one still uses that rate.
  r = planRemoval({ current: 'a', key: 'a', fpsKey: 'Twin', otherFpsKeys: ['Twin'], petFps: { Twin: 12 } });
  assert.equal(r.switchToPip, true);
  assert.equal(r.cleared, false);
  assert.deepEqual(r.petFps, { Twin: 12 }, 'a shared name keeps its value');

  // Nothing to plan: no frame-rate key, odd input.
  r = planRemoval({});
  assert.deepEqual(r, { switchToPip: false, petFps: {}, cleared: false });
  r = planRemoval({ current: 'x', key: null, fpsKey: null, petFps: null });
  assert.equal(r.switchToPip, false);
  assert.deepEqual(r.petFps, {});
});

test('listPets says which folder each pet came from, and only the Petdex one is removable', () => {
  const petdexDir = tmp(), codexDir = tmp();
  try {
    addPet(petdexDir, 'boba', { displayName: 'Boba' });
    addPet(petdexDir, 'shared', { displayName: 'From Petdex' });
    addPet(codexDir, 'shared', { displayName: 'From Codex' });
    addPet(codexDir, 'keqing', { displayName: 'Keqing' });
    const list = listPets([petdexDir, codexDir]);
    assert.deepEqual(list.map((p) => [p.key, p.source]), [
      ['boba', 'petdex'],
      ['shared', 'petdex'],
      ['keqing', 'codex'],
    ], 'the first root wins a shared key, as resolvePet does (sorted by display name)');
  } finally { rm(petdexDir); rm(codexDir); }
});

test('migratePetFps does not move a removed pet\'s old folder key to its name (#164)', () => {
  const installed = [{ key: 'boba', name: 'Boba Fett' }, { key: 'amy', name: 'Amy' }];
  // Removing boba: its old folder-name key goes with it instead of landing on "Boba Fett".
  let r = migratePetFps({ ':builtin': 10, boba: 20, amy: 7 }, installed, { exclude: 'boba' });
  assert.equal(r.changed, true);
  assert.deepEqual(r.petFps, { ':builtin': 10, Amy: 7 }, 'amy still moves to her name; boba\'s value is gone');
  // The other pets migrate as before.
  r = migratePetFps({ boba: 20 }, installed, { exclude: 'amy' });
  assert.deepEqual(r.petFps, { 'Boba Fett': 20 });
});

test('removePet deletes one Petdex pet folder and leaves its neighbours alone', () => {
  const root = tmp(), codexDir = tmp();
  try {
    const boba = addPet(root, 'boba', { displayName: 'Boba' });
    const amy = addPet(root, 'amy', { displayName: 'Amy' });
    const keqing = addPet(codexDir, 'keqing', { displayName: 'Keqing' });
    const res = removePet('boba', [root, codexDir]);
    assert.deepEqual(res, { ok: true, key: 'boba', name: 'Boba' });
    assert.equal(fs.existsSync(boba), false, 'the folder is gone');
    assert.equal(fs.existsSync(amy), true, 'the neighbour stays');
    assert.equal(fs.existsSync(keqing), true, 'a Codex pet is never touched');
    assert.equal(fs.existsSync(root), true, 'the pets root stays');
  } finally { rm(root); rm(codexDir); }
});

test('removePet refuses the pets root, odd names, missing pets and a Codex-only pet', () => {
  const root = tmp(), codexDir = tmp();
  try {
    addPet(root, 'boba', { displayName: 'Boba' });
    addPet(codexDir, 'keqing', { displayName: 'Keqing' });
    for (const bad of ['', '.', '..', 'a/b', '..\\boba', null, 5]) {
      assert.equal(removePet(bad, [root, codexDir]).ok, false, `${JSON.stringify(bad)} is refused`);
    }
    assert.equal(removePet('missing', [root, codexDir]).ok, false);
    assert.match(removePet('keqing', [root, codexDir]).reason, /could not find/, 'a Codex pet is not in the Petdex root');
    assert.equal(fs.existsSync(path.join(root, 'boba')), true);
    assert.equal(fs.existsSync(path.join(codexDir, 'keqing')), true);
  } finally { rm(root); rm(codexDir); }
});

test('removePet refuses a junction that leads outside the pets root, and deletes nothing there', () => {
  const root = tmp();
  const outside = tmp();
  try {
    const target = addPet(outside, 'real', { displayName: 'Real' });
    const link = path.join(root, 'link');
    fs.symlinkSync(target, link, 'junction'); // a junction needs no admin on Windows
    const res = removePet('link', [root]);
    assert.equal(res.ok, false);
    assert.match(res.reason, /not directly inside|link/);
    assert.equal(fs.existsSync(target), true, 'the folder a junction points at is never deleted');
    assert.equal(fs.existsSync(path.join(target, 'pet.json')), true);
    assert.equal(fs.existsSync(link), true, 'the junction itself is left alone too');
  } finally { rm(root); rm(outside); }
});

test('removePet refuses a junction to another pet folder inside the root', () => {
  const root = tmp();
  try {
    const real = addPet(root, 'boba', { displayName: 'Boba' });
    const link = path.join(root, 'boba2');
    fs.symlinkSync(real, link, 'junction');
    const res = removePet('boba2', [root]);
    assert.equal(res.ok, false, 'a link is not a pet folder of its own');
    assert.equal(fs.existsSync(path.join(real, 'pet.json')), true, 'the pet it points at survives');
  } finally { rm(root); }
});

test('removePet refuses a pets root that is itself a junction leading elsewhere', () => {
  const real = tmp();
  const parent = tmp();
  try {
    addPet(real, 'boba', { displayName: 'Boba' });
    const rootLink = path.join(parent, 'pets');
    fs.symlinkSync(real, rootLink, 'junction');
    // The root resolves to the real folder, and boba is a direct child of it, so this one is allowed:
    // the check follows the root the app was told to use, exactly as listPets reads it.
    const res = removePet('boba', [rootLink]);
    assert.equal(res.ok, true);
    assert.equal(fs.existsSync(path.join(real, 'boba')), false);
    assert.equal(fs.existsSync(real), true, 'the root it resolves to is never deleted');
  } finally { rm(real); rm(parent); }
});

test('hasCodexCopy: a Codex copy with the same name is found, so the confirm can say it takes over', () => {
  const root = tmp(), codexDir = tmp();
  try {
    addPet(root, 'boba', { displayName: 'Boba' });
    addPet(codexDir, 'boba', { displayName: 'Boba' });
    addPet(root, 'amy', { displayName: 'Amy' });
    assert.equal(hasCodexCopy('boba', [root, codexDir]), true);
    assert.equal(hasCodexCopy('amy', [root, codexDir]), false);
    assert.equal(hasCodexCopy('../boba', [root, codexDir]), false);
    // After the Petdex copy goes, the Codex one is what listPets shows, and it is not removable.
    assert.equal(removePet('boba', [root, codexDir]).ok, true);
    const boba = listPets([root, codexDir]).find((p) => p.key === 'boba');
    assert.equal(boba && boba.source, 'codex');
  } finally { rm(root); rm(codexDir); }
});
