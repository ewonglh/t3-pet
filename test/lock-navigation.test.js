'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const { EventEmitter } = require('node:events');
const { lockNavigation } = require('../src/main/lock-navigation');

const src = (...p) => fs.readFileSync(path.join(__dirname, '..', 'src', ...p), 'utf8');

test('a locked window refuses navigation and new windows', () => {
  const contents = new EventEmitter();
  contents.setWindowOpenHandler = (fn) => { contents.openHandler = fn; };
  lockNavigation(contents);
  let prevented = 0;
  contents.emit('will-navigate', { preventDefault: () => { prevented += 1; } }, 'https://example.com/');
  assert.equal(prevented, 1);
  assert.deepEqual(contents.openHandler({ url: 'https://example.com/' }), { action: 'deny' });
});

test('dragging and dropping onto a page is cancelled', () => {
  const document = new EventTarget();
  vm.runInNewContext(src('shared', 'no-drop.js'), { document });
  for (const type of ['dragover', 'drop']) {
    const event = new Event(type, { cancelable: true });
    document.dispatchEvent(event);
    assert.equal(event.defaultPrevented, true, type);
  }
});

test('both windows are locked and both pages load the drop guard', () => {
  assert.match(src('main.js'), /lockNavigation\(win\.webContents\)/);
  assert.match(src('main', 'settings-window.js'), /lockNavigation\(win\.webContents\)/);
  for (const page of ['renderer', 'settings']) {
    assert.match(src(page, 'index.html'), /<script src="\.\.\/shared\/no-drop\.js"><\/script>/, page);
  }
});

test('every message from the overlay checks who sent it', () => {
  const handlers = src('main.js').split(/(?=^ipcMain\.(?:on|handle)\()/m).slice(1);
  assert.ok(handlers.length > 5);
  for (const h of handlers) {
    const body = h.split(/^\}\);/m)[0];
    assert.match(body, /e\.sender/, h.split('\n')[0]);
  }
});
