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
    // saved under the name pet.json expects, not the CDN's "sprite.webp"
    assert.ok(fs.existsSync(path.join(dir, 'spritesheet.webp')));
    // no temp folders left behind
    const leftovers = fs.readdirSync(petsDir).filter((n) => n.startsWith('.tmp-'));
    assert.deepEqual(leftovers, []);
    assert.equal(r.name, 'Boba Tea');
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
    assert.match(bad.reason, /checks/);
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
test('getCatalogue fetches once, serves from memory within the TTL, refetches after', async () => {
  const cacheDir = mktmp('t3pet-cache-');
  const petsDir = mktmp('t3pet-pets-');
  try {
    let clock = 1_000_000;
    const base = makeFetch();
    const pd = createPetdex({ fetchImpl: base.fakeFetch, now: () => clock, cacheDir, petsDir });
    const a = await pd.getCatalogue();
    assert.equal(a.ok, true);
    const fetchedAfterFirst = base.calls.total;
    const b = await pd.getCatalogue();
    assert.equal(base.calls.total, fetchedAfterFirst, 'served from memory, no new fetch');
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
