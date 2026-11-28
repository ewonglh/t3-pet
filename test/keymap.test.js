'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { DEFAULT_KEYS, withDefaults, build, actionFor } = require('../src/shared/keymap');

test('keymap: the defaults are Up and Down, one key per action', () => {
  assert.deepEqual(DEFAULT_KEYS, { prev: 'Up', next: 'Down' });
  const keys = Object.values(DEFAULT_KEYS);
  assert.equal(new Set(keys).size, keys.length, 'no key is bound twice');
});

test('keymap: the lookup maps each default key to its action, and nothing else', () => {
  assert.equal(actionFor('ArrowUp'), null, 'the browser name is not the accelerator name');
  assert.equal(actionFor('Up'), 'prev');
  assert.equal(actionFor('Down'), 'next');
  assert.equal(actionFor('Enter'), null);
  assert.equal(actionFor('Escape'), null);
  assert.equal(actionFor(''), null);
  assert.equal(actionFor(null), null);
  assert.equal(actionFor('up'), null, 'matching is exact');
});

test('keymap: build gives one lookup for a whole key event', () => {
  const map = build();
  assert.equal(map.get('Up'), 'prev');
  assert.equal(map.get('nope'), undefined);
});

test('keymap: settings can rebind, and a missing action keeps its default', () => {
  const keys = withDefaults({ prev: 'k' });
  assert.equal(keys.prev, 'k');
  assert.equal(keys.next, 'Down', 'not given: default');
  assert.equal(actionFor('k', keys), 'prev');
  assert.equal(actionFor('Up', keys), null, 'the old key is no longer bound');
});

test('keymap: odd settings values fall back to the default for that action', () => {
  const keys = withDefaults({ prev: '   ', next: 42 });
  assert.equal(keys.prev, 'Up');
  assert.equal(keys.next, 'Down');
  assert.deepEqual(withDefaults(null), DEFAULT_KEYS);
  assert.deepEqual(withDefaults('x'), DEFAULT_KEYS);
});

test('keymap: a clash resolves to the first action, so one key never fires twice', () => {
  const keys = withDefaults({ prev: 'x', next: 'x' });
  assert.equal(actionFor('x', keys), 'prev');
  assert.equal(build(keys).size, Object.keys(keys).length - 1);
});
