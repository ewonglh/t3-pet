'use strict';
// Uses generated stand-in folders in a temp directory; no real pet art is read or committed.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { listPets } = require('../src/main/pets');
const { readSettings, writeSettings, SECTIONS, DEFAULTS, POLL_CHOICES, BUILTIN_FPS_KEY, FPS_MIN, FPS_MAX, fpsKeyFor, readPetFps, petFpsFor, migratePetFps } = require('../src/main/settings');

function fakePng(w, h) {
  const b = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(b, 0);
  b.writeUInt32BE(13, 8); b.write('IHDR', 12, 'ascii'); b.writeUInt32BE(w, 16); b.writeUInt32BE(h, 20);
  return b;
}
const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-list-'));
const rm = (d) => fs.rmSync(d, { recursive: true, force: true });
function addPet(root, folder, manifest, sheet = fakePng(1536, 1872)) {
  const dir = path.join(root, folder);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'pet.json'), JSON.stringify({ spritesheetPath: 's.png', ...manifest }));
  if (sheet) fs.writeFileSync(path.join(dir, 's.png'), sheet);
}

test('lists valid pets by display name, skipping broken folders', () => {
  const a = tmp();
  try {
    addPet(a, 'zed', { displayName: 'Zed' });
    addPet(a, 'amy', { displayName: 'Amy' }, fakePng(1536, 2288));
    addPet(a, 'wrong-size', { displayName: 'Wrong' }, fakePng(100, 100));
    addPet(a, 'no-sheet', { displayName: 'None' }, null);
    fs.mkdirSync(path.join(a, 'empty'));
    fs.writeFileSync(path.join(a, 'file.txt'), 'x');
    const list = listPets([a]);
    assert.deepEqual(list.map((p) => [p.key, p.name, p.rows]), [['amy', 'Amy', 11], ['zed', 'Zed', 9]]);
  } finally { rm(a); }
});

test('an earlier folder hides the same pet in a later one; missing roots are fine', () => {
  const a = tmp(), b = tmp();
  try {
    addPet(a, 'boba', { displayName: 'First' });
    addPet(b, 'boba', { displayName: 'Second' });
    addPet(b, 'keqing', { displayName: 'Keqing' });
    const list = listPets([a, path.join(a, 'nope'), b]);
    assert.deepEqual(list.map((p) => p.name), ['First', 'Keqing']);
  } finally { rm(a); rm(b); }
});

const empty = structuredClone(DEFAULTS);

test('settings: round trip, defaults, and bad files', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.deepEqual(readSettings(file), empty);
    assert.equal(writeSettings(file, { pet: 'boba', follow: false }), true);
    assert.deepEqual(readSettings(file), { ...empty, pet: 'boba' });
    assert.equal(writeSettings(file, { pet: null, follow: false }), true);
    assert.deepEqual(readSettings(file), empty);
    fs.writeFileSync(file, '{not json');
    assert.deepEqual(readSettings(file), empty);
    fs.writeFileSync(file, JSON.stringify({ pet: '../../etc' }));
    assert.deepEqual(readSettings(file), empty);
    fs.writeFileSync(file, JSON.stringify({ pet: 42 }));
    assert.deepEqual(readSettings(file), empty);
    assert.equal(writeSettings(path.join(d, 'missing', 'settings.json'), { pet: 'x' }), false);
  } finally { rm(d); }
});

test('settings: follow cursor is off until turned on, and remembered', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(readSettings(file).follow, false); // first run: no file
    assert.equal(writeSettings(file, { pet: 'boba', follow: true }), true);
    assert.deepEqual(readSettings(file), { ...empty, pet: 'boba', follow: true }); // on, after a restart
    assert.equal(writeSettings(file, { pet: 'boba', follow: false }), true);
    assert.equal(readSettings(file).follow, false); // off, after a restart
    fs.writeFileSync(file, JSON.stringify({ pet: 'boba' })); // a file from before the setting existed
    assert.deepEqual(readSettings(file), { ...empty, pet: 'boba' });
    fs.writeFileSync(file, JSON.stringify({ follow: 'yes' }));
    assert.equal(readSettings(file).follow, false); // only true turns it on
  } finally { rm(d); }
});

test('settings: the window remembers its last section, and only known ones count', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(readSettings(file).section, 'general', 'first run opens General');
    for (const section of SECTIONS) {
      assert.equal(writeSettings(file, { section }), true);
      assert.equal(readSettings(file).section, section);
    }
    fs.writeFileSync(file, JSON.stringify({ section: 'nope' }));
    assert.equal(readSettings(file).section, 'general');
    fs.writeFileSync(file, JSON.stringify({ section: 3 }));
    assert.equal(readSettings(file).section, 'general');
    assert.equal(writeSettings(file, { section: 'keyboard' }), true);
    assert.equal(readSettings(file).section, 'keyboard', 'a known section is written');
    assert.equal(writeSettings(file, { section: 'bogus' }), true);
    assert.equal(readSettings(file).section, 'general', 'an unknown section is not written');
  } finally { rm(d); }
});

test('settings: an old saved section that names a removed or renamed pane opens its new one', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    // Appearance merged into General; Live data is now Connection (both were saved before #16).
    for (const [old, now] of [['appearance', 'general'], ['live', 'service']]) {
      fs.writeFileSync(file, JSON.stringify({ section: old }));
      assert.equal(readSettings(file).section, now, `"${old}" opens "${now}"`);
      assert.ok(SECTIONS.includes(readSettings(file).section), 'the migrated section is a real pane');
    }
    // A section this layout kept reads as itself, unchanged.
    for (const kept of ['general', 'pets', 'cards', 'keyboard', 'service', 'about']) {
      fs.writeFileSync(file, JSON.stringify({ section: kept }));
      assert.equal(readSettings(file).section, kept);
    }
  } finally { rm(d); }
});

test('settings: the window size is kept only when it is a sane pair of integers', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(readSettings(file).window, null, 'first run: the default size');
    assert.equal(writeSettings(file, { window: { width: 1024, height: 700 } }), true);
    assert.deepEqual(readSettings(file).window, { width: 1024, height: 700 });
    fs.writeFileSync(file, JSON.stringify({ window: { width: 100, height: 700 } })); // below the minimum
    assert.equal(readSettings(file).window, null);
    fs.writeFileSync(file, JSON.stringify({ window: { width: 1024.5, height: 700 } })); // not an integer
    assert.equal(readSettings(file).window, null);
    fs.writeFileSync(file, JSON.stringify({ window: { width: 1024 } })); // half a size
    assert.equal(readSettings(file).window, null);
    fs.writeFileSync(file, JSON.stringify({ window: 'big' }));
    assert.equal(readSettings(file).window, null);
    fs.writeFileSync(file, JSON.stringify({ window: { width: 99999, height: 99999 } })); // absurd
    assert.equal(readSettings(file).window, null);
    assert.equal(writeSettings(file, { window: { width: 1, height: 1 } }), true);
    assert.equal(readSettings(file).window, null, 'an out-of-range write falls back to the default');
  } finally { rm(d); }
});

test('settings: card keybinds are kept, and a missing or odd one falls back to its default', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.deepEqual(readSettings(file).keys, DEFAULTS.keys, 'first run: the defaults');
    assert.equal(writeSettings(file, { keys: { prev: 'k', open: 'Control+o' } }), true);
    assert.deepEqual(readSettings(file).keys, { prev: 'k', next: 'Down', open: 'Control+o', settle: 'Delete' });
    fs.writeFileSync(file, JSON.stringify({ keys: { prev: 'bad chord', next: 'Control+Up', open: '', settle: 42 } }));
    assert.deepEqual(readSettings(file).keys, { prev: 'Up', next: 'Control+Up', open: 'Enter', settle: 'Delete' });
    fs.writeFileSync(file, JSON.stringify({ keys: 'nope' }));
    assert.deepEqual(readSettings(file).keys, DEFAULTS.keys);
    fs.writeFileSync(file, JSON.stringify({ keys: { escape: 'me' } }));
    assert.deepEqual(readSettings(file).keys, DEFAULTS.keys, 'unknown actions are dropped');
  } finally { rm(d); }
});

test('settings: the test commands keep their own toggle and bindings, off by default', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    const first = readSettings(file);
    assert.equal(first.testKeys, false, 'off until turned on');
    assert.deepEqual(first.test, DEFAULTS.test);
    assert.equal(writeSettings(file, { testKeys: true, test: { done: 'Control+Alt+9' } }), true);
    const after = readSettings(file);
    assert.equal(after.testKeys, true);
    assert.equal(after.test.done, 'Control+Alt+9');
    assert.equal(after.test.idle, 'Control+Alt+1', 'the others keep their defaults');
    fs.writeFileSync(file, JSON.stringify({ testKeys: 'yes', test: { done: 'oops oops' } }));
    const odd = readSettings(file);
    assert.equal(odd.testKeys, false, 'only true turns them on');
    assert.deepEqual(odd.test, DEFAULTS.test);
  } finally { rm(d); }
});

test('settings: launch at login is off until turned on, and a non-boolean never turns it on', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(readSettings(file).launchAtLogin, false);
    assert.equal(writeSettings(file, { launchAtLogin: true }), true);
    assert.equal(readSettings(file).launchAtLogin, true);
    fs.writeFileSync(file, JSON.stringify({ launchAtLogin: 'yes' }));
    assert.equal(readSettings(file).launchAtLogin, false);
    fs.writeFileSync(file, JSON.stringify({ launchAtLogin: 1 }));
    assert.equal(readSettings(file).launchAtLogin, false);
  } finally { rm(d); }
});

test('settings: the polling interval is 1 s, 5 s or 30 s only, and 1 s by default', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.deepEqual(POLL_CHOICES, [1000, 5000, 30000], 'the owner decision: three choices, no live');
    assert.equal(readSettings(file).pollMs, 1000);
    for (const ms of POLL_CHOICES) {
      assert.equal(writeSettings(file, { pollMs: ms }), true);
      assert.equal(readSettings(file).pollMs, ms);
    }
    for (const bad of [0, 500, 2000, 60000, '1000', null]) {
      fs.writeFileSync(file, JSON.stringify({ pollMs: bad }));
      assert.equal(readSettings(file).pollMs, 1000, `${JSON.stringify(bad)} is not offered`);
    }
    assert.equal(writeSettings(file, { pollMs: 1234 }), true);
    assert.equal(readSettings(file).pollMs, 1000, 'an unoffered write falls back to the default');
  } finally { rm(d); }
});

test('settings: the hover radius is kept inside 80 to 400 px, defaulting to 220', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(readSettings(file).gazeRadius, 220);
    assert.equal(writeSettings(file, { gazeRadius: 300 }), true);
    assert.equal(readSettings(file).gazeRadius, 300);
    fs.writeFileSync(file, JSON.stringify({ gazeRadius: 10 }));
    assert.equal(readSettings(file).gazeRadius, 80, 'clamped up to the minimum');
    fs.writeFileSync(file, JSON.stringify({ gazeRadius: 9000 }));
    assert.equal(readSettings(file).gazeRadius, 400, 'clamped down to the maximum');
    fs.writeFileSync(file, JSON.stringify({ gazeRadius: 250.5 }));
    assert.equal(readSettings(file).gazeRadius, 220, 'not a whole number: default');
    fs.writeFileSync(file, JSON.stringify({ gazeRadius: '220' }));
    assert.equal(readSettings(file).gazeRadius, 220);
  } finally { rm(d); }
});

test('settings: petFps round-trips valid values, clamps to 1..30, and ignores bad keys/values', () => {
  assert.equal(BUILTIN_FPS_KEY, ':builtin');
  assert.equal(FPS_MIN, 1);
  assert.equal(FPS_MAX, 30);
  assert.equal(fpsKeyFor(null), ':builtin');
  assert.equal(fpsKeyFor(undefined), ':builtin');
  assert.equal(fpsKeyFor(''), ':builtin');
  assert.equal(fpsKeyFor(':builtin'), ':builtin');
  assert.equal(fpsKeyFor(12), ':builtin', 'not a string');
  // The key is the pet's display name (#130): spaces and non-ASCII are fine, ends are trimmed.
  assert.equal(fpsKeyFor('boba'), 'boba');
  assert.equal(fpsKeyFor('Boba Fett'), 'Boba Fett');
  assert.equal(fpsKeyFor('  Mochi 猫 '), 'Mochi 猫');
  assert.equal(fpsKeyFor('Pip'), 'Pip', 'an installed pet called Pip does not use the built-in key');
  assert.notEqual(fpsKeyFor('Pip'), fpsKeyFor(null));
  assert.equal(fpsKeyFor('   '), ':builtin');
  assert.equal(fpsKeyFor('__proto__'), ':builtin');
  assert.equal(fpsKeyFor('x'.repeat(200)), 'x'.repeat(80), 'capped at 80 characters');

  // readPetFps unit tests
  assert.deepEqual(readPetFps(null), {});
  assert.deepEqual(readPetFps([]), {});
  assert.deepEqual(readPetFps('string'), {});
  assert.deepEqual(readPetFps({ ':builtin': 12, 'boba': 24 }), { ':builtin': 12, 'boba': 24 });
  assert.deepEqual(readPetFps({ 'Boba Fett': 9, 'Mochi 猫': 11 }), { 'Boba Fett': 9, 'Mochi 猫': 11 });
  // Clamping
  assert.deepEqual(readPetFps({ ':builtin': 0, 'boba': 35 }), { ':builtin': 1, 'boba': 30 });
  // Non-integers ignored
  assert.deepEqual(readPetFps({ ':builtin': 12.5, 'boba': '15', 'amy': NaN }), {});
  // Bad keys dropped: empty, too long, and __proto__
  const longKey = 'k'.repeat(81);
  const bad = JSON.parse(`{"": 10, "${longKey}": 10, "__proto__": 10, "boba": 10}`);
  assert.deepEqual(readPetFps(bad), { 'boba': 10 });
  assert.equal(Object.getPrototypeOf(readPetFps(bad)), Object.prototype);
  // At most 200 entries
  const many = {};
  for (let i = 0; i < 250; i++) many[`pet ${i}`] = 10;
  assert.equal(Object.keys(readPetFps(many)).length, 200);
  // petFpsFor reads own keys only
  assert.equal(petFpsFor({ boba: 7 }, 'boba'), 7);
  assert.equal(petFpsFor({ boba: 7 }, 'constructor'), undefined);
  assert.equal(petFpsFor({ boba: 7 }, 'toString'), undefined);
  assert.equal(petFpsFor(undefined, 'boba'), undefined);

  // Persistence in settings.json
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.deepEqual(readSettings(file).petFps, {});
    assert.equal(writeSettings(file, { petFps: { ':builtin': 15, 'boba': 20 } }), true);
    assert.deepEqual(readSettings(file).petFps, { ':builtin': 15, 'boba': 20 });

    // Partial updates and clamping in writeSettings
    assert.equal(writeSettings(file, { petFps: { ':builtin': 0, 'boba': 40, 'Boba Fett': 10, '': 10 } }), true);
    assert.deepEqual(readSettings(file).petFps, { ':builtin': 1, 'boba': 30, 'Boba Fett': 10 });

    // File with bad data
    fs.writeFileSync(file, JSON.stringify({ petFps: { ':builtin': 'fast', 'boba': 14 } }));
    assert.deepEqual(readSettings(file).petFps, { 'boba': 14 });

    // A full set of long names still fits in the size limit and reads back whole
    const full = {};
    for (let i = 0; i < 200; i++) full[`${String(i).padStart(3, '0')}${'猫'.repeat(77)}`] = 12;
    assert.equal(writeSettings(file, { petFps: full }), true);
    assert.deepEqual(readSettings(file).petFps, full);
  } finally { rm(d); }
});

test('settings: migratePetFps moves folder-name keys to pet names and keeps the rest (#130)', () => {
  const installed = [
    { key: 'boba', name: 'Boba Fett' },
    { key: 'mochi', name: 'Mochi' },
    { key: 'same', name: 'same' },
  ];
  // A folder key moves to the pet's name; Pip, an unknown key and a key already a name stay.
  let r = migratePetFps({ ':builtin': 10, boba: 20, gone: 5, 'Boba Fett': 25 }, installed);
  assert.equal(r.changed, true);
  assert.deepEqual(r.petFps, { ':builtin': 10, gone: 5, 'Boba Fett': 25 }, 'the name already has a value: it wins, the folder key is dropped');
  r = migratePetFps({ ':builtin': 10, boba: 20, mochi: 6, gone: 5 }, installed);
  assert.equal(r.changed, true);
  assert.deepEqual(r.petFps, { ':builtin': 10, 'Boba Fett': 20, Mochi: 6, gone: 5 });
  // Running it again changes nothing
  const again = migratePetFps(r.petFps, installed);
  assert.equal(again.changed, false);
  assert.deepEqual(again.petFps, r.petFps);
  // A pet whose folder and name match needs no move
  assert.equal(migratePetFps({ same: 8 }, installed).changed, false);
  // Two pets with one name share the setting; the first folder's value is kept
  const twins = [{ key: 'a', name: 'Twin' }, { key: 'b', name: 'Twin' }];
  assert.deepEqual(migratePetFps({ a: 4, b: 9 }, twins).petFps, { Twin: 4 });
  // A key that is another installed pet's name is left alone, so swapped names cannot flip back and forth
  const swapped = [{ key: 'Cat', name: 'Dog' }, { key: 'Dog', name: 'Cat' }];
  const s = migratePetFps({ Cat: 3, Dog: 7 }, swapped);
  assert.equal(s.changed, false);
  assert.deepEqual(s.petFps, { Cat: 3, Dog: 7 });
  // Nothing installed, or odd input: nothing moves and nothing throws
  assert.equal(migratePetFps({ boba: 20 }, []).changed, false);
  assert.deepEqual(migratePetFps({ boba: 20 }, undefined).petFps, { boba: 20 });
  assert.deepEqual(migratePetFps(null, installed), { petFps: {}, changed: false });
});

test('settings: an old settings.json with a folder key migrates when the pet is listed, and saves by name (#130)', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    fs.writeFileSync(file, JSON.stringify({ petFps: { ':builtin': 15, boba: 20 } }));
    const read = readSettings(file);
    assert.deepEqual(read.petFps, { ':builtin': 15, boba: 20 }, 'reading alone does not guess; the pet list is needed');
    const { petFps, changed } = migratePetFps(read.petFps, [{ key: 'boba', name: 'Boba Fett' }]);
    assert.equal(changed, true);
    assert.equal(writeSettings(file, { ...read, petFps }), true);
    assert.deepEqual(readSettings(file).petFps, { ':builtin': 15, 'Boba Fett': 20 });
  } finally { rm(d); }
});

test('settings: idleDelayMs defaults to 2500, round-trips, clamps to 0..10000 and rounds to 500 (#118)', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(DEFAULTS.idleDelayMs, 2500);
    assert.equal(readSettings(file).idleDelayMs, 2500, 'no file: default');
    for (const ms of [0, 500, 2500, 10000]) {
      assert.equal(writeSettings(file, { idleDelayMs: ms }), true);
      assert.equal(readSettings(file).idleDelayMs, ms, `${ms} round-trips`);
    }
    fs.writeFileSync(file, JSON.stringify({ idleDelayMs: -1 }));
    assert.equal(readSettings(file).idleDelayMs, 0, 'clamped up');
    fs.writeFileSync(file, JSON.stringify({ idleDelayMs: 60000 }));
    assert.equal(readSettings(file).idleDelayMs, 10000, 'clamped down');
    fs.writeFileSync(file, JSON.stringify({ idleDelayMs: 1700 }));
    assert.equal(readSettings(file).idleDelayMs, 1500, 'rounded to a step');
    for (const bad of ['2500', null, true, {}]) {
      fs.writeFileSync(file, JSON.stringify({ idleDelayMs: bad }));
      assert.equal(readSettings(file).idleDelayMs, 2500, `${JSON.stringify(bad)} gives the default`);
    }
    assert.equal(writeSettings(file, { idleDelayMs: 99999 }), true);
    assert.equal(readSettings(file).idleDelayMs, 10000, 'a write is clamped too');
    assert.equal(writeSettings(file, { pet: null }), true);
    assert.equal(readSettings(file).idleDelayMs, 2500, 'missing on write: default');
  } finally { rm(d); }
});

test('settings: new installs float and never follow a display; saved values are kept (#140)', () => {
  const d = tmp();
  const file = path.join(d, 'settings.json');
  try {
    assert.deepEqual([DEFAULTS.gravity, DEFAULTS.display], [false, 'never']);
    const fresh = readSettings(file);
    assert.deepEqual([fresh.gravity, fresh.display], [false, 'never'], 'no file: the defaults');
    fs.writeFileSync(file, '{}');
    const bare = readSettings(file);
    assert.deepEqual([bare.gravity, bare.display], [false, 'never'], 'a file without these keys: the defaults');
    fs.writeFileSync(file, JSON.stringify({ pet: 'boba', follow: true }));
    const other = readSettings(file);
    assert.deepEqual([other.gravity, other.display, other.follow], [false, 'never', true], 'other keys do not change them');
    for (const display of ['cursor', 'window', 'never']) {
      for (const gravity of [true, false]) {
        fs.writeFileSync(file, JSON.stringify({ gravity, display }));
        const kept = readSettings(file);
        assert.deepEqual([kept.gravity, kept.display], [gravity, display], `saved ${gravity} / ${display} is kept`);
        assert.equal(writeSettings(file, kept), true);
        const again = readSettings(file);
        assert.deepEqual([again.gravity, again.display], [gravity, display], `${gravity} / ${display} round-trips`);
      }
    }
    for (const bad of ['nonsense', null, 3, {}, 'true']) {
      fs.writeFileSync(file, JSON.stringify({ gravity: bad, display: bad }));
      const odd = readSettings(file);
      assert.deepEqual([odd.gravity, odd.display], [false, 'never'], `${JSON.stringify(bad)} gives the defaults`);
    }
    fs.writeFileSync(file, 'not json');
    assert.deepEqual([readSettings(file).gravity, readSettings(file).display], [false, 'never'], 'a broken file: the defaults');
    assert.equal(writeSettings(file, { pet: null }), true);
    const written = JSON.parse(fs.readFileSync(file, 'utf8'));
    assert.deepEqual([written.gravity, written.display], [false, 'never'], 'missing on write: the defaults');
  } finally { rm(d); }
});
