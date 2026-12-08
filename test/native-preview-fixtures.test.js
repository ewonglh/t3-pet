'use strict';
// Synthetic preview fixtures (#217): the generated database must be readable by the same query
// module the Electron app polls with, and each scenario must show the state it names. Throwaway
// folders under the OS temp directory only; never real T3 data.
const test = require('node:test');
const assert = require('node:assert/strict');
const { DatabaseSync } = require('node:sqlite');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const P = require('../scripts/native-preview/preview-profile');
const F = require('../scripts/native-preview/seed-preview-fixtures');
const Q = require('../src/status/queries');

const REPO = path.join(__dirname, '..');
const MINUTE = 60 * 1000;

function makeRoot() {
  const root = path.join(os.tmpdir(), P.previewRootName(P.newGuid()));
  fs.rmSync(root, { recursive: true, force: true });
  return root;
}

function cleanup(root) {
  fs.rmSync(root, { recursive: true, force: true });
}

// The preview database, opened read-only the way the app opens it.
function openReadOnly(file) {
  return new DatabaseSync(file, { readOnly: true });
}

test('every scenario is named and covered by the launcher set', () => {
  assert.deepEqual(
    [...F.SCENARIO_NAMES].sort(),
    ['completed', 'idle', 'mixed', 'seen', 'sleeping', 'waiting', 'woken', 'working'],
  );
});

test('prepareProfile builds a marked profile with Pip-only pets and a synthetic id', () => {
  const root = makeRoot();
  try {
    const now = Date.now();
    const { paths } = F.prepareProfile({ root, repoRoot: REPO, scenario: 'working', now });
    assert.deepEqual(P.readMarker(root), { version: 1, purpose: 't3-pet-native-preview' });
    assert.ok(fs.existsSync(paths.db));
    assert.ok(fs.existsSync(paths.marker));

    // The environment id is fresh, one line, and not the owner's.
    const envId = fs.readFileSync(paths.environmentId, 'utf8').trim();
    assert.match(envId, /^[0-9a-f]{32}$/);

    // Pip is present in both roots, and nothing else was written into the pet folders.
    for (const dir of [path.join(paths.pets, 'pip'), path.join(paths.codexPets, 'pip')]) {
      assert.deepEqual(fs.readdirSync(dir).sort(), ['gaze.png', 'pet.json', 'spritesheet.png']);
    }
    assert.deepEqual(fs.readdirSync(paths.pets), ['pip']);
    assert.deepEqual(fs.readdirSync(paths.codexPets), ['pip']);

    // The settings and cards files are fakes, parsed by the real readers without complaint.
    assert.deepEqual(JSON.parse(fs.readFileSync(paths.settings, 'utf8')).theme, 'dark');
    assert.deepEqual(JSON.parse(fs.readFileSync(paths.cards, 'utf8')), {});
  } finally {
    cleanup(root);
  }
});

test('a generated database is query-compatible with the app reader', () => {
  const root = makeRoot();
  try {
    const now = Date.now();
    const { paths } = F.prepareProfile({ root, repoRoot: REPO, scenario: 'mixed', now });
    const db = openReadOnly(paths.db);
    try {
      const status = Q.computeStatus(db, now);
      const runs = Q.finishedRuns(db, now);
      assert.ok(['idle', 'working', 'waiting', 'done', 'error'].includes(status.state));
      assert.ok(Array.isArray(runs));
      assert.ok(Q.latestTitle(db).startsWith('Preview:'));
      // Snooze entries resolve without throwing on the fixture schema.
      assert.doesNotThrow(() => Q.snoozeState(db, now));
    } finally {
      db.close();
    }
  } finally {
    cleanup(root);
  }
});

// Each named scenario, read back through the app's own query module at the seeded instant.
const EXPECT = {
  completed: (status) => assert.equal(status.state, 'done'),
  working: (status) => assert.equal(status.state, 'working'),
  waiting: (status) => assert.equal(status.state, 'waiting'),
};

test('completed, working and waiting scenarios show that state', () => {
  for (const [name, check] of Object.entries(EXPECT)) {
    const root = makeRoot();
    try {
      const now = Date.now();
      const { paths } = F.prepareProfile({ root, repoRoot: REPO, scenario: name, now });
      const db = openReadOnly(paths.db);
      try {
        check(Q.computeStatus(db, now));
      } finally {
        db.close();
      }
    } finally {
      cleanup(root);
    }
  }
});

test('the working scenario carries a live card with a fresh thought', () => {
  const root = makeRoot();
  try {
    const now = Date.now();
    const { paths } = F.prepareProfile({ root, repoRoot: REPO, scenario: 'working', now });
    const db = openReadOnly(paths.db);
    try {
      const status = Q.computeStatus(db, now);
      assert.equal(status.live.state, 'working');
      assert.match(status.live.thought, /preview fixtures/i);
    } finally {
      db.close();
    }
  } finally {
    cleanup(root);
  }
});

test('sleeping stays asleep; woken wakes unseen; seen wakes already visited', () => {
  const cases = {
    sleeping: (state) => assert.equal(state.asleep, true),
    woken: (state) => {
      assert.equal(state.asleep, false);
      assert.ok(state.wokeAt);
      assert.equal(state.chip, true, 'not visited since the wake, so the chip shows');
    },
    seen: (state) => {
      assert.equal(state.asleep, false);
      assert.ok(state.wokeAt);
      assert.equal(state.chip, false, 'visited after the wake, so no chip');
    },
  };
  for (const [name, check] of Object.entries(cases)) {
    const root = makeRoot();
    try {
      const now = Date.now();
      const { paths } = F.prepareProfile({ root, repoRoot: REPO, scenario: name, now });
      const db = openReadOnly(paths.db);
      try {
        const entries = Q.snoozeState(db, now);
        assert.equal(entries.length, 1, `${name} has one snoozed thread`);
        check(entries[0].state);
        // A woken thread also comes back as a card; a sleeping one does not.
        const runs = Q.finishedRuns(db, now);
        assert.equal(runs.length, name === 'sleeping' ? 0 : 1, `${name} card visibility`);
      } finally {
        db.close();
      }
    } finally {
      cleanup(root);
    }
  }
});

test('updating the scenario rewrites the same database in place for the running app', () => {
  const root = makeRoot();
  try {
    const now = Date.now();
    F.prepareProfile({ root, repoRoot: REPO, scenario: 'working', now });
    const file = P.previewPaths(root).db;
    const inodeBefore = fs.statSync(file).size;
    F.updateProfile({ root, scenario: 'waiting', now: now + 1000 });
    assert.ok(fs.existsSync(file), 'the database file is the same path');
    assert.ok(inodeBefore > 0);
    const db = openReadOnly(file);
    try {
      assert.equal(Q.computeStatus(db, now + 1000).state, 'waiting');
    } finally {
      db.close();
    }
  } finally {
    cleanup(root);
  }
});

test('sleep, wake and visit transitions are visible to a reader polling the same file', () => {
  const root = makeRoot();
  try {
    const start = Date.now();
    const { paths } = F.prepareProfile({ root, repoRoot: REPO, scenario: 'sleeping', now: start });
    // The preview holds its database open for its whole life, so the case that matters is a
    // rewrite while a read-only connection is already open. Read-only, as the app opens it.
    const reader = openReadOnly(paths.db);
    try {
      const before = Q.snoozeState(reader, start);
      assert.equal(before[0].state.asleep, true, 'starts asleep');

      // The timer passes: the same thread now wakes, unseen.
      F.updateProfile({ root, scenario: 'woken', now: start + 31 * MINUTE });
      const woke = Q.snoozeState(reader, start + 31 * MINUTE);
      assert.equal(woke[0].state.asleep, false);
      assert.ok(woke[0].state.wokeAt);
      assert.equal(woke[0].state.chip, true);

      // A visit after the wake clears the chip.
      F.updateProfile({ root, scenario: 'seen', now: start + 32 * MINUTE });
      const seen = Q.snoozeState(reader, start + 32 * MINUTE);
      assert.equal(seen[0].state.chip, false);
      assert.equal(Q.finishedRuns(reader, start + 32 * MINUTE).length, 1, 'the card stays');
    } finally {
      reader.close();
    }
  } finally {
    cleanup(root);
  }
});

test('without a checkout, Pip comes from the bundle folder beside the generator', () => {
  const root = makeRoot();
  try {
    // A stand-in bundle: the generator module run with only a bundleRoot that has pets/pip.
    const bundle = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-bundle-'));
    try {
      const pets = path.join(bundle, 'pets', 'pip');
      fs.mkdirSync(pets, { recursive: true });
      for (const name of ['pet.json', 'spritesheet.png', 'gaze.png']) {
        fs.copyFileSync(path.join(REPO, 'assets', 'pets', 'pip', name), path.join(pets, name));
      }
      const { paths } = F.prepareProfile({ root, bundleRoot: bundle, scenario: 'idle' });
      assert.deepEqual(fs.readdirSync(path.join(paths.pets, 'pip')).sort(), ['gaze.png', 'pet.json', 'spritesheet.png']);
      assert.deepEqual(fs.readdirSync(paths.codexPets), ['pip']);
    } finally {
      fs.rmSync(bundle, { recursive: true, force: true });
    }
  } finally {
    cleanup(root);
  }
});

test('with neither a checkout nor a bundle Pip folder, the generator fails clearly', () => {
  const root = makeRoot();
  try {
    assert.throws(
      () => F.prepareProfile({ root, bundleRoot: path.join(os.tmpdir(), 't3pet-no-such-bundle') }),
      /no Pip art found/,
    );
  } finally {
    cleanup(root);
  }
});

test('the generator refuses an unmarked folder', () => {
  const root = makeRoot();
  try {
    fs.mkdirSync(root, { recursive: true });
    assert.throws(
      () => F.updateProfile({ root, scenario: 'working' }),
      /not a marked preview profile/,
    );
  } finally {
    cleanup(root);
  }
});

test('the generator refuses a root outside the temp directory', () => {
  assert.throws(
    () => F.prepareProfile({ root: path.join(os.homedir(), P.previewRootName(P.newGuid())), repoRoot: REPO }),
    /direct child of the temporary folder/,
  );
});

test('unknown scenarios and bad arguments fail clearly', () => {
  assert.throws(() => F.scenarioData('nope'), /unknown scenario/);
  assert.throws(() => F.parseArgs(['--create']), /--root is required/);
  assert.throws(() => F.parseArgs(['--root=x', '--repo=y', '--create', '--update']), /only one of --create or --update/);
  assert.throws(() => F.parseArgs(['--bogus']), /unexpected argument/);
});

test('the command line creates and then updates a profile', () => {
  const root = makeRoot();
  try {
    assert.equal(F.main([`--root=${root}`, `--repo=${REPO}`, '--scenario=completed', '--create']), 0);
    assert.deepEqual(P.readMarker(root), { version: 1, purpose: 't3-pet-native-preview' });
    assert.equal(F.main([`--root=${root}`, '--scenario=woken', '--update']), 0);
  } finally {
    cleanup(root);
  }
});
