'use strict';
// Path and marker rules for a native preview profile (#217). Pure apart from throwaway folders
// under the OS temp directory; never real T3 data.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const P = require('../scripts/native-preview/preview-profile');

// A real, marked root under the temp directory, named the way the launcher names one.
function makeMarkedRoot() {
  const root = path.join(os.tmpdir(), P.previewRootName(P.newGuid()));
  fs.rmSync(root, { recursive: true, force: true });
  fs.mkdirSync(root);
  fs.writeFileSync(path.join(root, P.MARKER_NAME), P.markerText());
  return root;
}

test('a fresh root name is a direct temp child with a GUID leaf', () => {
  const guid = P.newGuid();
  const name = P.previewRootName(guid);
  assert.ok(P.isPreviewRootName(name));
  assert.match(name, /^t3pet-native-preview-[0-9a-f-]{36}$/);
});

test('only the GUID leaf counts as a preview root name', () => {
  assert.equal(P.isPreviewRootName('t3pet-native-preview-'), false);
  assert.equal(P.isPreviewRootName('t3pet-native-preview-not-a-guid'), false);
  assert.equal(P.isPreviewRootName('preview'), false);
  assert.equal(P.isPreviewRootName(undefined), false);
});

test('the marker is exactly the frozen preview marker', () => {
  assert.deepEqual(JSON.parse(P.markerText()), { version: 1, purpose: 't3-pet-native-preview' });
});

test('the paths all live under the root', () => {
  const root = path.join(os.tmpdir(), P.previewRootName('11112222-3333-4444-5555-666677778888'));
  const p = P.previewPaths(root);
  for (const [key, value] of Object.entries(p)) {
    if (key === 'root') continue;
    assert.ok(value.startsWith(root + path.sep), `${key} ${value} is inside ${root}`);
  }
  assert.equal(p.db, path.join(root, 'home', '.t3', 'userdata', 'statev2.sqlite'));
  assert.equal(p.environmentId, path.join(root, 'home', '.t3', 'userdata', 'environment-id'));
  assert.equal(p.exe, path.join(root, 'app', 't3pet-app.exe'));
});

test('a root outside the temp directory is refused', () => {
  const outside = path.join(os.homedir(), P.previewRootName(P.newGuid()));
  const result = P.validatePreviewRoot(outside, { tempDir: os.tmpdir(), mustExist: false });
  assert.equal(result.ok, false);
  assert.match(result.reason, /direct child of the temporary folder/);
});

test('a relative root is refused', () => {
  const result = P.validatePreviewRoot('t3pet-native-preview-11112222-3333-4444-5555-666677778888', { mustExist: false });
  assert.equal(result.ok, false);
  assert.match(result.reason, /absolute path/);
});

test('a nested folder that is not the temp child is refused', () => {
  const temp = os.tmpdir();
  const nested = path.join(temp, 'sub', P.previewRootName(P.newGuid()));
  const result = P.validatePreviewRoot(nested, { tempDir: temp, mustExist: false });
  assert.equal(result.ok, false);
  assert.match(result.reason, /direct child of the temporary folder/);
});

test('a folder whose leaf is not a GUID is refused', () => {
  const root = path.join(os.tmpdir(), 't3pet-native-preview-random');
  const result = P.validatePreviewRoot(root, { tempDir: os.tmpdir(), mustExist: false });
  assert.equal(result.ok, false);
  assert.match(result.reason, /named t3pet-native-preview-<guid>/);
});

test('a marked root validates, and an unmarked one is refused', () => {
  const marked = makeMarkedRoot();
  try {
    const ok = P.validatePreviewRoot(marked, { tempDir: os.tmpdir(), mustExist: true });
    assert.equal(ok.ok, true, ok.reason);
    assert.deepEqual(P.readMarker(marked), { version: 1, purpose: 't3-pet-native-preview' });

    fs.rmSync(path.join(marked, P.MARKER_NAME));
    const noMarker = P.validatePreviewRoot(marked, { tempDir: os.tmpdir(), mustExist: true });
    assert.equal(noMarker.ok, false);
    assert.match(noMarker.reason, /not a marked preview profile/);
  } finally {
    fs.rmSync(marked, { recursive: true, force: true });
  }
});

test('a marker with the wrong purpose or version is not accepted', () => {
  const root = makeMarkedRoot();
  try {
    fs.writeFileSync(path.join(root, P.MARKER_NAME), JSON.stringify({ version: 2, purpose: 't3-pet-native-preview' }));
    assert.equal(P.readMarker(root), null);
    fs.writeFileSync(path.join(root, P.MARKER_NAME), JSON.stringify({ version: 1, purpose: 'something-else' }));
    assert.equal(P.readMarker(root), null);
    fs.writeFileSync(path.join(root, P.MARKER_NAME), '{not json');
    assert.equal(P.readMarker(root), null);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('a missing folder fails when it must exist, and is fine when preparing', () => {
  const root = path.join(os.tmpdir(), P.previewRootName(P.newGuid()));
  fs.rmSync(root, { recursive: true, force: true });
  assert.equal(P.validatePreviewRoot(root, { tempDir: os.tmpdir(), mustExist: true }).ok, false);
  assert.equal(P.validatePreviewRoot(root, { tempDir: os.tmpdir(), mustExist: false }).ok, true);
});

test('a symlinked root is refused', (t) => {
  const target = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-link-target-'));
  const root = path.join(os.tmpdir(), P.previewRootName(P.newGuid()));
  fs.rmSync(root, { recursive: true, force: true });
  try {
    fs.symlinkSync(target, root, 'dir');
  } catch (error) {
    fs.rmSync(target, { recursive: true, force: true });
    t.skip(`cannot create a directory symlink here: ${error.code}`);
    return;
  }
  try {
    const result = P.validatePreviewRoot(root, { tempDir: os.tmpdir(), mustExist: false });
    assert.equal(result.ok, false);
    assert.match(result.reason, /symlink or junction/);
  } finally {
    fs.rmSync(root, { force: true });
    fs.rmSync(target, { recursive: true, force: true });
  }
});

test('assertInsideRoot allows a child and refuses an escape or a symlinked component', (t) => {
  const root = makeMarkedRoot();
  try {
    assert.equal(P.assertInsideRoot(root, path.join(root, 'home', 'x')), path.join(root, 'home', 'x'));
    assert.throws(() => P.assertInsideRoot(root, path.join(root, '..', 'other')), /outside the preview root/);
    assert.throws(() => P.assertInsideRoot(root, path.resolve(root, '..')), /outside the preview root/);

    // A junction inside the root that points elsewhere must be refused before a write goes through.
    const outside = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-outside-'));
    const link = path.join(root, 'home', 'escape');
    fs.mkdirSync(path.join(root, 'home'), { recursive: true });
    try {
      fs.symlinkSync(outside, link, 'dir');
    } catch (error) {
      fs.rmSync(outside, { recursive: true, force: true });
      t.diagnostic(`cannot create a directory symlink here: ${error.code}`);
      return;
    }
    try {
      assert.throws(() => P.assertInsideRoot(root, path.join(link, 'file')), /symlink or junction/);
    } finally {
      fs.rmSync(link, { recursive: true, force: true });
      fs.rmSync(outside, { recursive: true, force: true });
    }
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
