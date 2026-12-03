'use strict';
// Automatic updates (#169): the state machine and its labels (src/shared/update-state.js), and the
// Electron wiring (src/main/updater.js) driven by a fake autoUpdater. No Electron and no network.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const U = require('../src/shared/update-state');
const { createUpdater, START_DELAY_MS } = require('../src/main/updater');

// ---- the state machine ----------------------------------------------------------------------

test('update state: idle -> checking -> available -> downloading -> downloaded', () => {
  let s = U.initial();
  assert.equal(s.kind, 'idle');
  s = U.checking();
  assert.equal(s.kind, 'checking');
  s = U.available({ version: 'v0.7.0', releaseNotes: 'Fixed things.' });
  assert.deepEqual([s.kind, s.version, s.notes], ['available', '0.7.0', 'Fixed things.']);
  s = U.downloading(s);
  assert.deepEqual([s.kind, s.percent, s.version], ['downloading', 0, '0.7.0']);
  s = U.progress(s, { percent: 42.4 });
  assert.deepEqual([s.kind, s.percent], ['downloading', 42]);
  s = U.downloaded(s, { version: '0.7.0' });
  assert.deepEqual([s.kind, s.version], ['downloaded', '0.7.0']);
});

test('update state: no update goes to none, a failure goes to error with one plain line', () => {
  assert.equal(U.none().kind, 'none');
  const e = U.failed(U.checking(), new Error('net::ERR_INTERNET_DISCONNECTED\n    at somewhere.js:1:1'));
  assert.deepEqual([e.kind, e.message], ['error', 'net::ERR_INTERNET_DISCONNECTED']);
  assert.equal(U.failed(e, new Error('net::ERR_INTERNET_DISCONNECTED')), e, 'the same failure makes no change');
  assert.equal(U.failed(U.checking(), new Error('x'.repeat(500))).message.length, 200);
  assert.equal(U.failed(U.checking(), new Error('')).message, 'Could not check for updates.');
});

test('update state: progress moves only a running download, and only when the percent changes', () => {
  assert.equal(U.progress(U.available({ version: '1.0.0' }), { percent: 10 }).kind, 'available');
  const d = U.downloading(U.available({ version: '1.0.0' }));
  const a = U.progress(d, { percent: 10 });
  assert.equal(a.percent, 10);
  assert.equal(U.progress(a, { percent: 10.2 }), a, 'the same whole percent is not a new state');
  assert.equal(U.progress(a, { percent: 900 }).percent, 100);
  assert.equal(U.progress(a, { percent: -5 }).percent, 0);
  assert.equal(U.progress(a, { percent: 'nonsense' }).percent, 10);
});

test('update state: release notes are plain text, never markup', () => {
  const html = '<h3>What\'s new</h3><ul><li>Faster <b>cards</b></li><li>Fixed <a href="https://x.test">the tray</a></li></ul><script>alert(1)</script><p>A &amp; B</p>';
  const text = U.notesText(html);
  assert.ok(!/[<>]/.test(text), text);
  assert.ok(text.includes('Faster cards'));
  assert.ok(text.includes('Fixed the tray'));
  assert.ok(text.includes('A & B'));
  assert.ok(!text.includes('alert(1)'), 'script contents are dropped');
  assert.equal(U.notesText([{ version: '0.7.0', note: 'One' }, { version: '0.6.0', note: '<p>Two</p>' }]), 'One\n\nTwo');
  assert.equal(U.notesText(null), '');
  assert.equal(U.notesText('x'.repeat(5000)).length, U.MAX_NOTES);
  // The available state carries the text; an element filled with textContent would show it as written.
  assert.equal(U.available({ version: '1.0.0', releaseNotes: '<img src=x onerror=alert(1)>hi' }).notes, 'hi');
});

// ---- release notes as blocks (#190) -----------------------------------------------------------

const NOTES_V062 = fs.readFileSync(path.join(__dirname, 'fixtures', 'release-notes-v062.html'), 'utf8');
const firstText = (b) => (b.runs[0] ? b.runs[0].text : '');

test('update notes: the real v0.6.2 HTML reads as headings, paragraphs and nested items', () => {
  const blocks = U.noteBlocks(NOTES_V062);
  assert.equal(blocks[0].kind, 'paragraph', 'the summary line comes first');
  assert.equal(blocks[1].kind, 'heading');
  assert.deepEqual([blocks[1].level, firstText(blocks[1])], [2, 'Fixes']);
  const fix = blocks[2];
  assert.deepEqual([fix.kind, fix.depth], ['item', 0]);
  assert.deepEqual(fix.runs[0], { text: 'The mouse cursor no longer stutters.', bold: true, code: false });
  assert.deepEqual(blocks.slice(3, 5).map((b) => [b.kind, b.depth]), [['item', 1], ['item', 1]], 'two nested items');
  // No stray blank lines: a newline between tags leaves no empty block or run.
  for (const b of blocks) {
    assert.ok(b.runs.length > 0, `${b.kind} has runs`);
    for (const r of b.runs) {
      assert.ok(!r.text.includes('\n'), JSON.stringify(r.text));
      assert.ok(r.text.length > 0, 'no empty run');
    }
    assert.ok(b.runs.some((r) => r.text.trim()), `${b.kind} has text`);
  }
  // Headings arrive with their words, and only text: a link keeps "#185" and drops its href.
  assert.deepEqual(blocks.filter((b) => b.kind === 'heading').map(firstText), ['Fixes', 'Improvements', 'Updating', 'Notes']);
  const flat = JSON.stringify(blocks);
  assert.ok(!flat.includes('http'), 'no URL survives');
  assert.ok(!flat.includes('data-url'), 'no attribute survives');
  assert.ok(flat.includes('#185'), 'link text is kept');
});

test('update notes: markup in a note is text only, never followed', () => {
  const cases = [
    ['<img src=x onerror=alert(1)>', []],
    ['<script>alert(1)</script>', []],
    ['<a href="javascript:alert(1)">x</a>', ['x']],
    ['<p>a</p><script type="text/javascript">alert(1)</script><style>p{}</style><p>b</p>', ['a', 'b']],
  ];
  for (const [html, texts] of cases) {
    const blocks = U.noteBlocks(html);
    assert.deepEqual(blocks.map((b) => b.runs.map((r) => r.text).join(' ')), texts, html);
    const flat = JSON.stringify(blocks);
    assert.ok(!/script|onerror|javascript|style|href/i.test(flat), flat);
  }
});

test('update notes: the array form heads each release, and the text is capped', () => {
  const blocks = U.noteBlocks([
    { version: '0.7.0', note: '<p>One</p>' },
    { version: 'v0.6.0', note: '<h2>T</h2><ul><li>Two</li></ul>' },
  ]);
  assert.deepEqual(blocks.filter((b) => b.kind === 'heading').map(firstText), ['Version 0.7.0', 'Version 0.6.0', 'T']);
  assert.equal(blocks[0].kind, 'heading', 'each release opens with its version');
  assert.equal(blocks[0].level, 2);

  const long = U.noteBlocks('<p>' + 'word '.repeat(2000) + '</p><p>After</p>');
  const total = long.reduce((n, b) => n + b.runs.map((r) => r.text).join('').length, 0);
  assert.ok(total <= U.MAX_NOTES, `${total} <= ${U.MAX_NOTES}`);
  const last = long[long.length - 1].runs;
  assert.ok(last[last.length - 1].text.endsWith('…'), 'the last run ends with an ellipsis');
  assert.ok(!JSON.stringify(long).includes('After'), 'nothing is added once the cap is reached');

  assert.deepEqual(U.noteBlocks(null), []);
  assert.deepEqual(U.noteBlocks(''), []);
  assert.deepEqual(U.noteBlocks('   '), []);
  assert.deepEqual(U.noteBlocks([]), []);
});

test('update notes: the states carry the blocks next to the text', () => {
  const a = U.available({ version: '0.7.0', releaseNotes: '<h2>Fixes</h2><ul><li>One</li></ul>' });
  assert.equal(a.notes, 'Fixes\n- One');
  assert.deepEqual(a.blocks.map((b) => b.kind), ['heading', 'item']);
  const d = U.downloading(a);
  assert.deepEqual(d.blocks, a.blocks, 'a download carries the notes over');
  assert.equal(U.about(a).notes, a.notes, 'the About view keeps its plain text');
  assert.deepEqual(U.about(a).blocks, a.blocks, 'and carries the blocks to Settings');
  assert.deepEqual(U.about(U.initial(), { enabled: false }).blocks, [], 'nothing to show when updates are off');
});

test('update state: the tray item, per state', () => {
  assert.equal(U.tray(U.initial()), null);
  assert.equal(U.tray(U.checking()), null);
  assert.equal(U.tray(U.none()), null);
  assert.equal(U.tray(U.failed(U.initial(), new Error('x'))), null);
  assert.deepEqual(U.tray(U.available({ version: '0.7.0' })), { label: 'Update to v0.7.0…', enabled: true, action: 'download' });
  assert.deepEqual(U.tray(U.downloading(U.available({ version: '0.7.0' }))), { label: 'Downloading update… 0%', enabled: false, action: null });
  assert.deepEqual(U.tray(U.downloaded(U.downloading(U.available({ version: '0.7.0' })), { version: '0.7.0' })), { label: 'Restart to update', enabled: true, action: 'restart' });
});

test('update state: the About text and its one button, per state', () => {
  const idle = U.about(U.initial());
  assert.deepEqual([idle.kind, idle.message, idle.primary, idle.canCheck], ['idle', '', null, true]);
  assert.equal(U.about(U.checking()).message, 'Checking for updates…');
  const av = U.about(U.available({ version: '0.7.0', releaseNotes: '<b>Notes</b>' }));
  assert.deepEqual([av.message, av.version, av.notes, av.primary, av.canCheck], ['Version 0.7.0 is available.', '0.7.0', 'Notes', { action: 'download', label: 'Update' }, false]);
  const dl = U.about(U.progress(U.downloading(U.available({ version: '0.7.0' })), { percent: 33 }));
  assert.deepEqual([dl.kind, dl.percent, dl.message, dl.primary, dl.canCheck], ['downloading', 33, 'Downloading version 0.7.0… 33%', null, false]);
  const dn = U.about(U.downloaded(U.downloading(U.available({ version: '0.7.0' }))));
  assert.deepEqual([dn.message, dn.primary, dn.canCheck], ['Version 0.7.0 will install the next time t3-pet quits.', { action: 'restart', label: 'Restart now' }, false]);
  assert.deepEqual([U.about(U.none()).message, U.about(U.none()).canCheck], ["You're up to date.", true]);
  const er = U.about(U.failed(U.checking(), new Error('offline')));
  assert.deepEqual([er.message, er.tone, er.canCheck], ['offline', 'error', true]);
  assert.equal(U.about(U.checking()).canCheck, false);
  const off = U.about(U.initial(), { enabled: false });
  assert.deepEqual([off.message, off.canCheck, off.primary], ['Updates are off.', false, null]);
  assert.equal(U.about(U.initial(), { enabled: false, offMessage: 'Updates only run in an installed build.' }).message, 'Updates only run in an installed build.');
});

test('update state: which runs may check', () => {
  assert.equal(U.shouldCheck({ packaged: true, env: {} }), true);
  assert.equal(U.shouldCheck({ packaged: false, env: {} }), false, 'a dev run never checks');
  assert.equal(U.shouldCheck({ packaged: true, env: { T3PET_NO_UPDATE: '1' } }), false);
  assert.equal(U.shouldCheck({ packaged: true, env: { T3PET_NO_UPDATE: '0' } }), true);
  assert.equal(U.shouldCheck({}), false);
});

// ---- the Electron wiring, with a fake autoUpdater --------------------------------------------

function fakeUpdater() {
  const handlers = new Map();
  const calls = [];
  return {
    calls,
    handlers,
    autoDownload: true,
    autoInstallOnAppQuit: false,
    logger: null,
    on(ev, fn) { handlers.set(ev, fn); },
    fire(ev, arg) { const fn = handlers.get(ev); if (fn) fn(arg); },
    checkForUpdates() { calls.push(['checkForUpdates']); return Promise.resolve(null); },
    downloadUpdate() { calls.push(['downloadUpdate']); return Promise.resolve([]); },
    quitAndInstall() { calls.push(['quitAndInstall']); },
  };
}

function make(opts = {}) {
  const autoUpdater = fakeUpdater();
  const changes = [];
  const timers = [];
  const up = createUpdater({
    autoUpdater,
    packaged: true,
    env: {},
    log: () => {},
    onChange: (s) => changes.push(s.kind),
    scheduleTimer: (fn, ms) => { timers.push({ fn, ms }); return timers.length; },
    ...opts,
  });
  return { autoUpdater, up, changes, timers };
}

test('updater: sets electron-updater flags: no auto-download, install on quit, console log', () => {
  const { autoUpdater } = make();
  assert.equal(autoUpdater.autoDownload, false);
  assert.equal(autoUpdater.autoInstallOnAppQuit, true);
  const lines = [];
  createUpdater({ autoUpdater, packaged: true, env: {}, log: (m) => lines.push(m) });
  autoUpdater.logger.info('Checking for update');
  autoUpdater.logger.error('boom');
  assert.deepEqual(lines, ['updater: Checking for update', 'updater: boom']);
});

test('updater: one check, about five seconds after start-up, and none without start()', () => {
  const { up, autoUpdater, timers } = make();
  up.start();
  assert.equal(timers.length, 1);
  assert.equal(timers[0].ms, START_DELAY_MS);
  assert.equal(START_DELAY_MS, 5000);
  assert.deepEqual(autoUpdater.calls, []);
  timers[0].fn();
  assert.deepEqual(autoUpdater.calls, [['checkForUpdates']]);
  up.start(); // never a second timer
  assert.equal(timers.length, 1);
});

test('updater: no check when not packaged, or when T3PET_NO_UPDATE=1', () => {
  const dev = make({ packaged: false });
  assert.equal(dev.up.enabled, false);
  dev.up.start();
  dev.up.check();
  assert.equal(dev.timers.length, 0);
  assert.deepEqual(dev.autoUpdater.calls, []);
  const off = make({ env: { T3PET_NO_UPDATE: '1' } });
  assert.equal(off.up.enabled, false);
  off.up.start();
  off.up.check();
  assert.equal(off.timers.length, 0);
  assert.deepEqual(off.autoUpdater.calls, []);
});

test('updater: events drive the state, and the change is announced', () => {
  const { up, autoUpdater, changes } = make();
  autoUpdater.fire('checking-for-update');
  assert.equal(up.state().kind, 'checking');
  autoUpdater.fire('update-available', { version: '0.7.0', releaseNotes: '<p>New</p>' });
  assert.deepEqual([up.state().kind, up.state().version, up.state().notes], ['available', '0.7.0', 'New']);
  up.download();
  autoUpdater.fire('download-progress', { percent: 50 });
  assert.equal(up.state().percent, 50);
  autoUpdater.fire('update-downloaded', { version: '0.7.0' });
  assert.equal(up.state().kind, 'downloaded');
  assert.deepEqual(changes, ['checking', 'available', 'downloading', 'downloading', 'downloaded']);
});

test('updater: quitAndInstall is called only from the restart action, never on its own', () => {
  const { up, autoUpdater } = make();
  // Every state the updater can be in by itself, and still no restart.
  autoUpdater.fire('checking-for-update');
  autoUpdater.fire('update-available', { version: '0.7.0' });
  up.download();
  autoUpdater.fire('download-progress', { percent: 100 });
  assert.ok(!autoUpdater.calls.some(([c]) => c === 'quitAndInstall'));
  assert.equal(up.restart(), false, 'not before the download finishes');
  autoUpdater.fire('update-downloaded', { version: '0.7.0' });
  assert.ok(!autoUpdater.calls.some(([c]) => c === 'quitAndInstall'), 'downloaded alone never restarts');
  assert.equal(up.restart(), true);
  assert.deepEqual(autoUpdater.calls.filter(([c]) => c === 'quitAndInstall'), [['quitAndInstall']]);
  // Checking, the check button, and a second restart after the state moved on: nothing more happens.
  up.check();
  assert.equal(up.restart(), false);
  assert.equal(autoUpdater.calls.filter(([c]) => c === 'quitAndInstall').length, 1);
});

test('updater: Update only downloads while an update is offered; Check does not run mid-download', () => {
  const { up, autoUpdater } = make();
  assert.equal(up.download(), false, 'nothing offered yet');
  autoUpdater.fire('update-available', { version: '0.7.0' });
  assert.equal(up.download(), true);
  assert.equal(up.download(), false, 'a second press does not start another download');
  assert.equal(up.check(), false, 'no check while downloading');
  assert.deepEqual(autoUpdater.calls, [['downloadUpdate']]);
  autoUpdater.fire('update-downloaded', { version: '0.7.0' });
  assert.equal(up.check(), false, 'a downloaded update is not taken back by a check');
  autoUpdater.fire('update-not-available');
  assert.equal(up.state().kind, 'none');
  assert.equal(up.check(), true);
});

test('updater: Check does not take an offered update away either', () => {
  const { up, autoUpdater } = make();
  autoUpdater.fire('update-available', { version: '0.7.0' });
  assert.equal(up.check(), false);
  assert.deepEqual([up.state().kind, up.state().version], ['available', '0.7.0']);
});

test('updater: a check that finds nothing says so; a rejected check becomes an error line', async () => {
  const a = make();
  a.up.check();
  assert.equal(a.up.state().kind, 'checking');
  a.autoUpdater.fire('update-not-available');
  assert.equal(a.up.state().kind, 'none');
  const b = make();
  b.autoUpdater.checkForUpdates = () => { b.calls = 1; return Promise.reject(new Error('no network')); };
  b.up.check();
  await Promise.resolve();
  assert.deepEqual([b.up.state().kind, b.up.state().message], ['error', 'no network']);
  const c = make();
  c.autoUpdater.checkForUpdates = () => { throw new Error('sync failure'); };
  c.up.check();
  assert.deepEqual([c.up.state().kind, c.up.state().message], ['error', 'sync failure']);
});

test('updater: a repeated update-available after a download does not throw the offer away', () => {
  const { up, autoUpdater } = make();
  autoUpdater.fire('update-available', { version: '0.7.0' });
  up.download();
  autoUpdater.fire('update-downloaded', { version: '0.7.0' });
  autoUpdater.fire('update-available', { version: '0.7.0' });
  assert.equal(up.state().kind, 'downloaded');
  autoUpdater.fire('update-available', { version: '0.8.0' });
  assert.deepEqual([up.state().kind, up.state().version], ['available', '0.8.0']);
});
