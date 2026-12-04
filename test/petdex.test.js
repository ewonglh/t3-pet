'use strict';
// Petdex Browse (#163). The pure parsing/checks/filter/eviction, and the install + cache back end,
// run with a fake fetch and throwaway folders. No network, no Electron, no real pet art: the sheets
// are generated stand-in headers, exactly as test/pets.test.js does.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const petdex = require('../src/shared/petdex');
const { createPetdex, CATALOGUE_URL } = require('../src/main/petdex');

// ---- fake images (headers only; just enough for pets.js readImageSize) -------------------------
function fakePng(w, h) {
  const b = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(b, 0);
  b.writeUInt32BE(13, 8); b.write('IHDR', 12, 'ascii');
  b.writeUInt32BE(w, 16); b.writeUInt32BE(h, 20);
  return b;
}
// A WebP header only: RIFF....WEBP + a VP8X chunk with the width and height. Enough for both
// readImageSize (pets.js) and the signature check in src/shared/petdex.js.
function fakeWebp(w, h) {
  const b = Buffer.alloc(40);
  b.write('RIFF', 0, 'ascii'); b.writeUInt32LE(b.length - 8, 4); b.write('WEBP', 8, 'ascii');
  b.write('VP8X', 12, 'ascii'); b.writeUInt32LE(10, 16);
  b.writeUIntLE(w - 1, 24, 3); b.writeUIntLE(h - 1, 27, 3);
  return b;
}

const rm = (d) => fs.rmSync(d, { recursive: true, force: true });
function mktmp(prefix) { return fs.mkdtempSync(path.join(os.tmpdir(), prefix)); }

// A minimal Response for guarded(): no stream, so readCapped takes the arrayBuffer path.
function fakeResponse(body, { status = 200, type = 'application/octet-stream' } = {}) {
  const buf = Buffer.isBuffer(body) ? body : Buffer.from(body);
  return {
    ok: status >= 200 && status < 300, status,
    headers: { get: (k) => (String(k).toLowerCase() === 'content-length' ? String(buf.length) : null) },
    arrayBuffer: async () => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength),
  };
}
function redirectResponse(loc) {
  return { ok: false, status: 302, headers: { get: (k) => (String(k).toLowerCase() === 'location' ? loc : null) }, body: null };
}

// A catalogue with two good pets and assorted junk, plus a route table for the fake fetch.
function catalogueBody() {
  return {
    generatedAt: '2026-12-01T00:00:00.000Z',
    total: 3,
    pets: [
      { slug: 'boba', displayName: 'Boba Tea', kind: 'creature', submittedBy: 'railly',
        spritesheetUrl: 'https://assets.petdex.dev/pets/boba-a1/sprite.webp', petJsonUrl: 'https://assets.petdex.dev/pets/boba-a1/petjson.json' },
      { slug: 'mecha', displayName: 'Mecha 小白', kind: 'character', submittedBy: ' Someone ',
        spritesheetUrl: 'https://assets.petdex.dev/pets/mecha-b2/sprite.webp', petJsonUrl: 'https://assets.petdex.dev/pets/mecha-b2/petjson.json' },
      { slug: '../evil', displayName: 'Bad', kind: 'object', spritesheetUrl: 'https://evil.example/x', petJsonUrl: 'https://assets.petdex.dev/x/petjson.json' },
      { slug: 'nope slug', displayName: 'Bad slug', kind: 'object', spritesheetUrl: 'https://assets.petdex.dev/n/s', petJsonUrl: 'https://assets.petdex.dev/n/j' },
      { slug: 'http-pet', displayName: 'Insecure', kind: 'object', spritesheetUrl: 'http://assets.petdex.dev/p/x/s.webp', petJsonUrl: 'https://assets.petdex.dev/p/x/j.json' },
    ],
  };
}

// ---- shared: catalogue parsing ------------------------------------------------------------------
test('parseCatalogue keeps good pets in order and drops bad ones', () => {
  const r = petdex.parseCatalogue(catalogueBody());
  assert.equal(r.ok, true);
  assert.deepEqual(r.pets.map((p) => p.slug), ['boba', 'mecha']);
  assert.equal(r.total, 3);
  // compact form: no full URLs, just asset paths
  assert.equal(r.pets[0].sheet, '/pets/boba-a1/sprite.webp');
  assert.equal(r.pets[0].json, '/pets/boba-a1/petjson.json');
  assert.equal(r.pets[0].name, 'Boba Tea');
  assert.equal(r.pets[0].kind, 'creature');
  assert.equal(r.pets[0].by, 'railly');
  assert.equal(r.pets[1].by, 'Someone'); // trimmed
  assert.equal(r.pets[1].name, 'Mecha 小白');
});

test('parseCatalogue rejects non-manifests and a catalogue with nothing usable', () => {
  assert.equal(petdex.parseCatalogue(null).ok, false);
  assert.equal(petdex.parseCatalogue({}).ok, false);
  assert.equal(petdex.parseCatalogue({ pets: [] }).ok, false);
  assert.equal(petdex.parseCatalogue({ pets: [{ slug: '../x' }] }).ok, false);
});

test('parseCatalogue keeps Petdex order (it does not sort)', () => {
  const body = { total: 2, pets: [
    { slug: 'zeta', displayName: 'Zeta', kind: 'object', spritesheetUrl: 'https://assets.petdex.dev/z/s', petJsonUrl: 'https://assets.petdex.dev/z/j' },
    { slug: 'alpha', displayName: 'Alpha', kind: 'object', spritesheetUrl: 'https://assets.petdex.dev/a/s', petJsonUrl: 'https://assets.petdex.dev/a/j' },
  ] };
  assert.deepEqual(petdex.parseCatalogue(body).pets.map((p) => p.slug), ['zeta', 'alpha']);
});

// ---- slug and URL checks ------------------------------------------------------------------------
test('safeSlug accepts folder-safe names and refuses separators, .. and odd input', () => {
  for (const ok of ['boba', 'paper-ledger-spacer', 'a.b_c-1', 'x1']) assert.equal(petdex.safeSlug(ok), ok);
  for (const bad of ['../x', 'a/b', 'a\\b', '', '.', '..', 42, null, undefined, {}, ' lead', '-dash']) {
    assert.equal(petdex.safeSlug(bad), null, JSON.stringify(bad));
  }
});

test('allowedUrl accepts only https on the two Petdex hosts, with no port or credentials', () => {
  assert.ok(petdex.allowedUrl('https://assets.petdex.dev/pets/x/sprite.webp'));
  assert.ok(petdex.allowedUrl('https://petdex.dev/pets/boba'));
  for (const bad of [
    'http://assets.petdex.dev/x', 'https://evil.example/x', 'https://assets.petdex.dev.evil.example/x',
    'https://assets.petdex.dev:8443/x', 'https://user@assets.petdex.dev/x', 'ftp://assets.petdex.dev/x',
    'not a url', '', null,
  ]) assert.equal(petdex.allowedUrl(bad), null, String(bad));
});

test('assetUrl rebuilds a CDN url from a catalogue path and re-checks it', () => {
  assert.equal(petdex.assetUrl('/pets/boba-a1/sprite.webp'), 'https://assets.petdex.dev/pets/boba-a1/sprite.webp');
  for (const bad of ['pets/x', 'https://evil/x', 'a\\b', null, '', '/x?y=1']) assert.equal(petdex.assetUrl(bad), null, String(bad));
});

test('petPageUrl is the credit link or null', () => {
  assert.equal(petdex.petPageUrl('boba'), 'https://petdex.dev/pets/boba');
  assert.equal(petdex.petPageUrl('../x'), null);
});

test('safeFileName accepts a plain image name and refuses folders, walks and other types', () => {
  for (const ok of ['spritesheet.webp', 'spritesheet.png', 'sheet-2.png']) assert.equal(petdex.safeFileName(ok), ok);
  for (const bad of ['../x.webp', 'a/b.webp', 'a\\b.webp', '', '.webp', 'x.gif', 'x', ' sheet.png', null, 7]) {
    assert.equal(petdex.safeFileName(bad), null, JSON.stringify(bad));
  }
});

test('sniffImage reads the type from the bytes, not the name', () => {
  assert.equal(petdex.sniffImage(fakePng(1536, 1872)), 'image/png');
  assert.equal(petdex.sniffImage(fakeWebp(1536, 1872)), 'image/webp');
  assert.equal(petdex.sniffImage(Buffer.from('this is not an image at all')), null);
  assert.equal(petdex.sniffImage(Buffer.from([0x89, 0x50])), null); // too short
  assert.equal(petdex.sniffImage(null), null);
});

// ---- search and kind filter ---------------------------------------------------------------------
const list = petdex.parseCatalogue(catalogueBody()).pets;
test('filterPets matches name or submitter, every word, case-insensitive', () => {
  assert.deepEqual(petdex.filterPets(list, 'boba').map((p) => p.slug), ['boba']);
  assert.deepEqual(petdex.filterPets(list, 'BOBA').map((p) => p.slug), ['boba']);
  assert.deepEqual(petdex.filterPets(list, 'railly').map((p) => p.slug), ['boba']); // submitter
  assert.deepEqual(petdex.filterPets(list, 'mecha 小白').map((p) => p.slug), ['mecha']); // every word
  assert.deepEqual(petdex.filterPets(list, 'boba nope').map((p) => p.slug), []);
  assert.equal(petdex.filterPets(list, '').length, 2); // empty query is everything
});

test('filterPets filters by kind, and combines with the query', () => {
  assert.deepEqual(petdex.filterPets(list, '', 'creature').map((p) => p.slug), ['boba']);
  assert.deepEqual(petdex.filterPets(list, '', 'character').map((p) => p.slug), ['mecha']);
  assert.deepEqual(petdex.filterPets(list, 'tea', 'creature').map((p) => p.slug), ['boba']);
  assert.deepEqual(petdex.filterPets(list, 'tea', 'object').map((p) => p.slug), []);
  assert.equal(petdex.filterPets(list, '', 'nonsense').length, 2); // unknown kind is ignored
});

test('filterPets returns the same list when unfiltered (no copy churn)', () => {
  assert.equal(petdex.filterPets(list, '', null), list);
});

// The owner's report (#163): "asdd" typed with Creature chosen still showed Character pets. The
// filter itself is right; these pin the exact behaviour the Browse select relies on, so a wiring
// slip shows up as a failing test rather than as a list that ignores the kind.
test('filterPets with a query that matches nothing, plus a kind, is empty', () => {
  for (const kind of petdex.KINDS) {
    assert.deepEqual(petdex.filterPets(list, 'asdd', kind), [], kind);
  }
  assert.deepEqual(petdex.filterPets(list, 'asdd', 'creature'), []);
});

test('filterPets by kind alone returns only that kind, and every pet once', () => {
  const byKind = petdex.KINDS.map((k) => petdex.filterPets(list, '', k).map((p) => p.slug));
  assert.deepEqual(byKind, [['mecha'], ['boba'], []]);
  // 'other' (a kind Petdex does not have) is never returned for one of the three choices.
  for (const pets of byKind) for (const slug of pets) assert.equal(['boba', 'mecha'].includes(slug), true);
});

// The native select's values must be exactly KINDS from src/shared/petdex.js, in order, plus '' for
// All kinds. Read from the markup itself, so a hand-typed option cannot drift.
test('the Browse kind select offers All kinds and exactly KINDS, in order', () => {
  const html = fs.readFileSync(path.join(__dirname, '..', 'src', 'settings', 'index.html'), 'utf8');
  const sel = /<select[^>]*id="browse-kind"[\s\S]*?<\/select>/.exec(html);
  assert.ok(sel, 'the kind select is in the settings page');
  const values = [...sel[0].matchAll(/<option value="([^"]*)"/g)].map((m) => m[1]);
  assert.deepEqual(values, ['', ...petdex.KINDS]);
});

test('formatCacheSize words a cache size for the footer', () => {
  assert.equal(petdex.formatCacheSize(0), '');
  assert.equal(petdex.formatCacheSize(NaN), '');
  assert.equal(petdex.formatCacheSize(-5), '');
  assert.equal(petdex.formatCacheSize(34 * 1024 * 1024), '34 MB');
  assert.equal(petdex.formatCacheSize(10.4 * 1024 * 1024), '10 MB');
  assert.equal(petdex.formatCacheSize(1.5 * 1024 * 1024), '1.5 MB');
  assert.equal(petdex.formatCacheSize(4 * 1024), '4 KB');
  assert.equal(petdex.formatCacheSize(300), '1 KB'); // never "0 KB" for a cache with something in it
});

// The remembered kind (#163) is stored beside the view, and reads back as one of the four offered
// values only; anything else, or nothing at all, is All kinds.
test('browseKind is remembered and only the four offered values survive a read', () => {
  const { readSettings, writeSettings, DEFAULTS, readBrowseKind } = require('../src/main/settings');
  assert.equal(DEFAULTS.browseKind, '');
  for (const k of ['', 'character', 'creature', 'object']) assert.equal(readBrowseKind(k), k);
  for (const bad of ['Character', 'other', null, undefined, 7, {}]) assert.equal(readBrowseKind(bad), '', String(bad));
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-browse-'));
  const file = path.join(d, 'settings.json');
  try {
    assert.equal(readSettings(file).browseKind, '', 'no file: All kinds');
    assert.equal(writeSettings(file, { browseKind: 'creature' }), true);
    assert.equal(readSettings(file).browseKind, 'creature');
    assert.equal(JSON.parse(fs.readFileSync(file, 'utf8')).browseKind, 'creature');
    fs.writeFileSync(file, JSON.stringify({ browseKind: 'bogus' }));
    assert.equal(readSettings(file).browseKind, '', 'an unknown kind reads as All kinds');
    assert.equal(writeSettings(file, { browseKind: 'bogus' }), true);
    assert.equal(JSON.parse(fs.readFileSync(file, 'utf8')).browseKind, '', 'a bad value is never written');
  } finally { fs.rmSync(d, { recursive: true, force: true }); }
});

// ---- cache eviction -----------------------------------------------------------------------------
test('planEviction deletes least-recently-used first until under the cap', () => {
  const files = [
    { path: 'c', size: 40, at: 300 },
    { path: 'a', size: 30, at: 100 },
    { path: 'b', size: 30, at: 200 },
  ];
  assert.deepEqual(petdex.planEviction(files, 200), []); // 100 <= 200
  assert.deepEqual(petdex.planEviction(files, 70).map((f) => f.path), ['a']); // drop the oldest 30 -> 70, at the cap
  assert.deepEqual(petdex.planEviction(files, 69).map((f) => f.path), ['a', 'b']); // then the next oldest
  assert.deepEqual(petdex.planEviction(files, 0).map((f) => f.path), ['a', 'b', 'c']);
});

// ---- thumbnail data URL validation --------------------------------------------------------------
test('parseThumbDataUrl accepts a small png data url and refuses the rest', () => {
  const good = 'data:image/png;base64,' + Buffer.from('not really a png but long enough xx').toString('base64');
  assert.equal(typeof petdex.parseThumbDataUrl(good), 'string');
  assert.equal(petdex.parseThumbDataUrl('data:image/svg+xml;base64,AAAA'), null);
  assert.equal(petdex.parseThumbDataUrl('http://x/y.png'), null);
  assert.equal(petdex.parseThumbDataUrl('data:image/png;base64,' + 'A'.repeat(200000)), null); // over cap
});

// ---- install: the write / check / rename path ---------------------------------------------------
// A fake fetch that serves the catalogue, a good pet (valid sheet), and a broken pet (wrong size).
function makeFetch({ clock } = {}) {
  const calls = { total: 0, urls: [] };
  const good = { json: JSON.stringify({ id: 'boba', displayName: 'Boba Tea', spritesheetPath: 'spritesheet.webp' }), sheet: fakePng(1536, 1872) };
  const broken = { json: JSON.stringify({ spritesheetPath: 'spritesheet.png' }), sheet: fakePng(512, 512) };
  async function fakeFetch(url) {
    calls.total += 1; calls.urls.push(url);
    if (url === CATALOGUE_URL) return redirectResponse('https://assets.petdex.dev/redirected.json');
    if (url === 'https://assets.petdex.dev/redirected.json') return fakeResponse(JSON.stringify(catalogueBody()), { type: 'application/json' });
    if (url === 'https://assets.petdex.dev/pets/boba-a1/petjson.json') return fakeResponse(good.json);
    if (url === 'https://assets.petdex.dev/pets/boba-a1/sprite.webp') return fakeResponse(good.sheet);
    if (url === 'https://evil.example/x') throw new Error('refused by host allow-list'); // never called
    if (url.endsWith('/broken-pet/petjson.json')) return fakeResponse(broken.json);
    if (url.endsWith('/broken-pet/sprite.png')) return fakeResponse(broken.sheet);
    throw new Error('unexpected url ' + url);
  }
  return { fakeFetch, calls, good, broken };
}
// an extra good pet 'broken-pet' pointing at the wrong-size sheet, added to a catalogue variant
function catalogueWithBroken() {
  const c = catalogueBody();
  c.pets.unshift({ slug: 'broken-pet', displayName: 'Broken', kind: 'object', submittedBy: 'x',
    spritesheetUrl: 'https://assets.petdex.dev/pets/broken-pet/sprite.png', petJsonUrl: 'https://assets.petdex.dev/pets/broken-pet/petjson.json' });
  return c;
}

test('install writes to a temp folder, checks it, and renames into place', async () => {
  const petsDir = mktmp('t3pet-pets-');
  const cacheDir = mktmp('t3pet-cache-');
  try {
    // Point the catalogue fetch at the broken-and-good variant so both slugs resolve.
    const base = makeFetch();
    async function fetchImpl(url, init) {
      if (url === 'https://assets.petdex.dev/redirected.json') return fakeResponse(JSON.stringify(catalogueWithBroken()), { type: 'application/json' });
      return base.fakeFetch(url, init);
    }
    const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
    const r = await pd.install('boba');
    assert.equal(r.ok, true, r.reason);
    const dir = path.join(petsDir, 'boba');
    assert.ok(fs.existsSync(path.join(dir, 'pet.json')));
    // The CDN's "sprite.webp" holds PNG bytes, and pet.json names "spritesheet.webp". Saved under
    // the name pet.json expects, with the extension its bytes really have, and pet.json says so.
    assert.ok(fs.existsSync(path.join(dir, 'spritesheet.png')), 'saved as the PNG it is');
    assert.equal(JSON.parse(fs.readFileSync(path.join(dir, 'pet.json'), 'utf8')).spritesheetPath, 'spritesheet.png');
    // no temp folders left behind
    const leftovers = fs.readdirSync(petsDir).filter((n) => n.startsWith('.tmp-'));
    assert.deepEqual(leftovers, []);
    assert.equal(r.name, 'Boba Tea');
    // and the normal loader accepts the folder
    const { loadPetFolder } = require('../src/main/pets');
    assert.equal(loadPetFolder(dir).ok, true);
  } finally { rm(petsDir); rm(cacheDir); }
});

test('install leaves no folder when the download fails, and no temp folder remains', async () => {
  const petsDir = mktmp('t3pet-pets-');
  const cacheDir = mktmp('t3pet-cache-');
  try {
    let mode = 'ok';
    async function fetchImpl(url) {
      if (url === CATALOGUE_URL) return redirectResponse('https://assets.petdex.dev/redirected.json');
      if (url === 'https://assets.petdex.dev/redirected.json') return fakeResponse(JSON.stringify(catalogueWithBroken()), { type: 'application/json' });
      if (url === 'https://assets.petdex.dev/pets/boba-a1/petjson.json') return fakeResponse(JSON.stringify({ spritesheetPath: 'spritesheet.webp' }));
      if (url === 'https://assets.petdex.dev/pets/boba-a1/sprite.webp') {
        if (mode === 'network') throw new Error('ECONNRESET');
        return fakeResponse(Buffer.from('this is not an image, just text for a test'));
      }
      throw new Error('unexpected url ' + url);
    }
    const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
    mode = 'network';
    const net = await pd.install('boba');
    assert.equal(net.ok, false);
    assert.ok(!fs.existsSync(path.join(petsDir, 'boba')), 'no half-written folder on network failure');
    mode = 'garbage';
    const bad = await pd.install('boba');
    assert.equal(bad.ok, false);
    // Refused either by the image check on the bytes or by loadPetFolder's own checks; both are
    // "this pet did not pass", and neither leaves a folder.
    assert.match(bad.reason, /not a PNG or WebP|checks/);
    assert.ok(!fs.existsSync(path.join(petsDir, 'boba')));
    assert.deepEqual(fs.readdirSync(petsDir).filter((n) => n.startsWith('.tmp-')), [], 'temp cleaned up');
  } finally { rm(petsDir); rm(cacheDir); }
});

test('install re-checks the slug and refuses an unknown pet', async () => {
  const petsDir = mktmp('t3pet-pets-');
  const cacheDir = mktmp('t3pet-cache-');
  try {
    const { fakeFetch } = makeFetch();
    const pd = createPetdex({ fetchImpl: fakeFetch, cacheDir, petsDir });
    assert.equal((await pd.install('../escape')).ok, false);
    assert.equal((await pd.install('ghost')).ok, false); // not in the catalogue
    assert.ok(!fs.existsSync(path.join(petsDir, 'escape')));
  } finally { rm(petsDir); rm(cacheDir); }
});

test('install replaces an existing pet only after the new one passes the checks', async () => {
  const petsDir = mktmp('t3pet-pets-');
  const cacheDir = mktmp('t3pet-cache-');
  try {
    // pre-install an old boba
    const dir = path.join(petsDir, 'boba');
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, 'pet.json'), JSON.stringify({ id: 'boba', displayName: 'Old Boba', spritesheetPath: 'spritesheet.webp' }));
    fs.writeFileSync(path.join(dir, 'spritesheet.webp'), fakePng(1536, 1872));
    let mode = 'ok';
    async function fetchImpl(url) {
      if (url === CATALOGUE_URL) return redirectResponse('https://assets.petdex.dev/redirected.json');
      if (url === 'https://assets.petdex.dev/redirected.json') return fakeResponse(JSON.stringify(catalogueWithBroken()), { type: 'application/json' });
      if (url.endsWith('/boba-a1/petjson.json')) return fakeResponse(JSON.stringify({ id: 'boba', displayName: 'New Boba', spritesheetPath: 'spritesheet.webp' }));
      if (url.endsWith('/boba-a1/sprite.webp')) {
        if (mode === 'bad') return fakeResponse(Buffer.from('garbage not an image'));
        return fakeResponse(fakePng(1536, 2288));
      }
      throw new Error('unexpected url ' + url);
    }
    const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
    mode = 'bad';
    const failed = await pd.install('boba');
    assert.equal(failed.ok, false);
    // the old pet is still there, unchanged
    assert.match(fs.readFileSync(path.join(dir, 'pet.json'), 'utf8'), /Old Boba/);
    assert.deepEqual(fs.readdirSync(petsDir).filter((n) => n.startsWith('.tmp-') || n.includes('.old-')), []);
    mode = 'ok';
    const ok = await pd.install('boba');
    assert.equal(ok.ok, true, ok.reason);
    assert.match(fs.readFileSync(path.join(dir, 'pet.json'), 'utf8'), /New Boba/);
    assert.deepEqual(fs.readdirSync(petsDir).filter((n) => n.includes('.old-')), [], 'no backup left behind');
  } finally { rm(petsDir); rm(cacheDir); }
});

// ---- catalogue cache: TTL and one fetch at a time -----------------------------------------------
test('cacheBytes counts the catalogue and thumbnails, and zero before there is a cache', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    const { fakeFetch } = makeFetch();
    const pd = createPetdex({ fetchImpl: fakeFetch, cacheDir, petsDir });
    assert.equal((await pd.cacheBytes()), 0, 'nothing cached yet');
    await pd.getCatalogue();
    const withCatalogue = (await pd.cacheBytes());
    assert.ok(withCatalogue > 0, 'the catalogue file counts');
    // A thumbnail written to the cache adds its own bytes to the same total.
    const png = 'data:image/png;base64,' + Buffer.from('x'.repeat(400)).toString('base64');
    await pd.putThumbnail('boba', png);
    assert.ok((await pd.cacheBytes()) > withCatalogue, 'thumbnails count too');
    pd.clearCache();
    assert.equal((await pd.cacheBytes()), 0, 'a cleared cache is nothing');
  } finally { rm(cacheDir); rm(petsDir); }
});

test('getCatalogue fetches once, serves from memory within the TTL, refetches after', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    let clock = 1_000_000;
    const base = makeFetch();
    const pd = createPetdex({ fetchImpl: base.fakeFetch, now: () => clock, cacheDir, petsDir });
    const a = await pd.getCatalogue();
    assert.equal(a.ok, true);
    // The footer's "updated …" comes from this: the time the list it holds was fetched.
    assert.equal(a.updatedAt, 1_000_000);
    const fetchedAfterFirst = base.calls.total;
    const b = await pd.getCatalogue();
    assert.equal(base.calls.total, fetchedAfterFirst, 'served from memory, no new fetch');
    assert.equal(b.updatedAt, 1_000_000, 'a served list keeps the age it was fetched at');
    clock += 25 * 60 * 60 * 1000; // past the day
    await pd.getCatalogue();
    assert.ok(base.calls.total > fetchedAfterFirst, 'refetched after the TTL');
    const forced = await pd.getCatalogue({ force: true });
    assert.equal(forced.ok, true);
  } finally { rm(cacheDir); rm(petsDir); }
});

test('a fresh instance reads the on-disk catalogue cache without fetching', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    let clock = 5_000_000;
    const base = makeFetch();
    const pd1 = createPetdex({ fetchImpl: base.fakeFetch, now: () => clock, cacheDir, petsDir });
    await pd1.getCatalogue();
    const after = base.calls.total;
    const pd2 = createPetdex({ fetchImpl: base.fakeFetch, now: () => clock, cacheDir, petsDir });
    const r = await pd2.getCatalogue();
    assert.equal(r.ok, true);
    assert.equal(r.cached, true);
    assert.equal(base.calls.total, after, 'read from disk cache, no network');
  } finally { rm(cacheDir); rm(petsDir); }
});

test('getCatalogue reports offline when the network fails and nothing is cached', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    const pd = createPetdex({ fetchImpl: async () => { throw new Error('ECONNREFUSED'); }, cacheDir, petsDir });
    const r = await pd.getCatalogue();
    assert.equal(r.ok, false);
    assert.equal(r.reason, 'offline');
  } finally { rm(cacheDir); rm(petsDir); }
});

test('a redirect cancelled by the fetch itself (Electron net.fetch) is refused, not reported offline', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    const pd = createPetdex({ fetchImpl: async () => { throw new Error('Redirect was cancelled'); }, cacheDir, petsDir });
    const r = await pd.getCatalogue();
    assert.equal(r.ok, false);
    assert.equal(r.reason, 'redirect not allowed');
  } finally { rm(cacheDir); rm(petsDir); }
});

// ---- thumbnail store and eviction ---------------------------------------------------------------
test('thumbnails round-trip through the disk cache; clearCache empties it', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    const pd = createPetdex({ fetchImpl: async () => { throw new Error('nope'); }, cacheDir, petsDir });
    const png = 'data:image/png;base64,' + Buffer.from('a fake little png payload xx').toString('base64');
    assert.equal(await pd.getThumbnail('boba'), null);
    const put = await pd.putThumbnail('boba', png);
    assert.equal(put.ok, true);
    assert.equal(await pd.getThumbnail('boba'), png);
    assert.equal(await pd.getThumbnail('../escape'), null); // bad slug
    assert.equal((await pd.putThumbnail('boba', 'data:image/svg+xml;base64,AAAA')).ok, false);
    assert.equal(pd.clearCache().ok, true);
    assert.equal(await pd.getThumbnail('boba'), null);
  } finally { rm(cacheDir); rm(petsDir); }
});

test('eviction keeps the thumbnail cache under its cap', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    const pd = createPetdex({ fetchImpl: async () => { throw new Error('nope'); }, cacheDir, petsDir });
    // small png payload; write enough distinct slugs that we can read the thumbs dir size back
    const png = 'data:image/png;base64,' + Buffer.from('x'.repeat(64)).toString('base64');
    for (let i = 0; i < 5; i++) await pd.putThumbnail('pet' + i, png);
    assert.ok(fs.existsSync(path.join(cacheDir, 'thumbs', 'pet0.png')));
    // the cap is 200 MB and these are tiny, so nothing should have been evicted
    assert.equal(fs.readdirSync(path.join(cacheDir, 'thumbs')).length, 5);
  } finally { rm(cacheDir); rm(petsDir); }
});

test('a full cache is trimmed to 90% of its cap, oldest first (#177)', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    const png = 'data:image/png;base64,' + Buffer.from('x'.repeat(100)).toString('base64');
    const pd = createPetdex({ fetchImpl: async () => { throw new Error('nope'); }, cacheDir, petsDir, cacheCap: 1000 });
    for (let i = 0; i < 12; i++) {
      await pd.putThumbnail('pet' + i, png);
      await pd.evict(); // let any pass this write started finish, so mtimes stay in order
      fs.utimesSync(path.join(cacheDir, 'thumbs', 'pet' + i + '.png'), i + 1, i + 1);
    }
    await pd.evict();
    const left = fs.readdirSync(path.join(cacheDir, 'thumbs')).sort();
    const bytes = left.reduce((n, f) => n + fs.statSync(path.join(cacheDir, 'thumbs', f)).size, 0);
    assert.ok(bytes <= 1000, 'under the cap: ' + bytes);
    assert.ok(left.includes('pet11.png'), 'the newest is kept');
    assert.ok(!left.includes('pet0.png'), 'the oldest went first');
  } finally { rm(cacheDir); rm(petsDir); }
});

test('writes under the cap are counted, not rescanned, and passes in flight are shared (#177)', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  const realReaddir = fs.promises.readdir;
  let scans = 0;
  fs.promises.readdir = async (...a) => { if (String(a[0]).endsWith('thumbs')) scans += 1; return realReaddir.apply(fs.promises, a); };
  try {
    const png = 'data:image/png;base64,' + Buffer.from('x'.repeat(64)).toString('base64');
    const pd = createPetdex({ fetchImpl: async () => { throw new Error('nope'); }, cacheDir, petsDir });
    await pd.putThumbnail('first', png);
    await pd.evict(); // the session's one scan
    const after = scans;
    for (let i = 0; i < 20; i++) await pd.putThumbnail('pet' + i, png);
    assert.equal(scans, after, 'no scan per write under the cap');
    assert.equal(pd.evict(), pd.evict(), 'one pass at a time');
    await pd.evict();
  } finally { fs.promises.readdir = realReaddir; rm(cacheDir); rm(petsDir); }
});

// ---- security: every hop of a download is re-checked --------------------------------------------
// A fake fetch that answers every URL with the redirect the test names, recording each URL asked.
function redirector(map) {
  const asked = [];
  async function fetchImpl(url) {
    asked.push(url);
    const target = map[url];
    if (target === undefined) return fakeResponse('ok'); // nothing else should be reached
    if (target === 'throw') throw new Error('ECONNRESET');
    return redirectResponse(target);
  }
  return { fetchImpl, asked };
}

test('a redirect off Petdex is refused, and the target is never fetched', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    const { fetchImpl, asked } = redirector({ [CATALOGUE_URL]: 'https://evil.example/steal.json' });
    const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
    const r = await pd.getCatalogue();
    assert.equal(r.ok, false);
    assert.match(r.reason, /redirect not allowed/);
    assert.deepEqual(asked, [CATALOGUE_URL], 'the off-Petdex host was never contacted');
  } finally { rm(cacheDir); rm(petsDir); }
});

test('a redirect to http, another port, or with credentials is refused', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    for (const target of ['http://assets.petdex.dev/x', 'https://assets.petdex.dev:8443/x', 'https://u:p@assets.petdex.dev/x']) {
      const { fetchImpl, asked } = redirector({ [CATALOGUE_URL]: target });
      const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
      const r = await pd.getCatalogue();
      assert.equal(r.ok, false, target);
      assert.match(r.reason, /redirect not allowed/, target);
      assert.deepEqual(asked, [CATALOGUE_URL], target);
    }
  } finally { rm(cacheDir); rm(petsDir); }
});

test('a redirect loop stops after a bounded number of hops', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    // a -> b -> a forever
    const a = 'https://assets.petdex.dev/a.json';
    const b = 'https://assets.petdex.dev/b.json';
    const { fetchImpl, asked } = redirector({ [CATALOGUE_URL]: a, [a]: b, [b]: a });
    const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
    const r = await pd.getCatalogue();
    assert.equal(r.ok, false);
    assert.match(r.reason, /redirect loop/);
    assert.ok(asked.length <= 8, 'bounded, got ' + asked.length);
  } finally { rm(cacheDir); rm(petsDir); }
});

test('a download over its size cap is refused by content-length', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    // The catalogue cap is 8 MB; claim more than that without sending it.
    async function fetchImpl() {
      return {
        ok: true, status: 200,
        headers: { get: (k) => (String(k).toLowerCase() === 'content-length' ? String(9 * 1024 * 1024) : null) },
        body: null, arrayBuffer: async () => Buffer.alloc(0),
      };
    }
    const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
    const r = await pd.getCatalogue();
    assert.equal(r.ok, false);
    assert.match(r.reason, /too large/);
  } finally { rm(cacheDir); rm(petsDir); }
});

test('getSheet returns the sheet bytes and the type they have, not a data URL, and asks by slug only', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    // cometinha-style: a pet.json sheet URL ending .webp that serves PNG bytes.
    const base = makeFetch();
    async function fetchImpl(url, init) {
      if (url === 'https://assets.petdex.dev/redirected.json') return fakeResponse(JSON.stringify(catalogueBody()), { type: 'application/json' });
      return base.fakeFetch(url, init);
    }
    const pd = createPetdex({ fetchImpl, cacheDir, petsDir });
    const sheet = await pd.getSheet('boba');
    assert.equal(sheet.ok, true, sheet.reason);
    assert.equal(sheet.mime, 'image/png'); // the fake PNG bytes
    // The bytes travel as they are (a Buffer here, a Uint8Array after Electron's structured clone):
    // the renderer wraps them in a Blob, with no base64 string in between.
    assert.ok(Buffer.isBuffer(sheet.bytes) || sheet.bytes instanceof Uint8Array, 'bytes are a Buffer or Uint8Array');
    assert.deepEqual(Buffer.from(sheet.bytes), base.good.sheet);
    assert.equal(sheet.width, 1536);
    assert.equal(sheet.height, 1872);
    assert.equal(sheet.dataUrl, undefined, 'no base64 data URL is built');
    const ghost = await pd.getSheet('nope');
    assert.equal(ghost.ok, false);
    assert.equal(ghost.reason, 'unknown pet');
  } finally { rm(cacheDir); rm(petsDir); }
});
