'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const {
  DEFAULT_KEYS, ACTIONS, DEFAULT_TEST_KEYS, TEST_COMMANDS,
  withDefaults, build, actionFor, fromEvent, valid, normalize, label, spoken, conflicts,
} = require('../src/shared/keymap');

test('keymap: the defaults are Up, Down, Enter and Delete, one key per action', () => {
  assert.deepEqual(DEFAULT_KEYS, { prev: 'Up', next: 'Down', open: 'Enter', settle: 'Delete' });
  const keys = Object.values(DEFAULT_KEYS);
  assert.equal(new Set(keys).size, keys.length, 'no key is bound twice');
});

test('keymap: the lookup maps each default key to its action, and nothing else', () => {
  assert.equal(actionFor('ArrowUp'), null, 'the browser name is not the accelerator name');
  assert.equal(actionFor('Up'), 'prev');
  assert.equal(actionFor('Down'), 'next');
  assert.equal(actionFor('Enter'), 'open');
  assert.equal(actionFor('Delete'), 'settle');
  assert.equal(actionFor('Escape'), null);
  assert.equal(actionFor(''), null);
  assert.equal(actionFor(null), null);
  assert.equal(actionFor('enter'), null, 'matching is exact');
});

test('keymap: build gives one lookup for a whole key event', () => {
  const map = build();
  assert.equal(map.get('Up'), 'prev');
  assert.equal(map.get('nope'), undefined);
});

test('keymap: settings can rebind, and a missing action keeps its default', () => {
  const keys = withDefaults({ prev: 'k', open: 'o' });
  assert.equal(keys.prev, 'k');
  assert.equal(keys.open, 'o');
  assert.equal(keys.next, 'Down', 'not given: default');
  assert.equal(keys.settle, 'Delete', 'not given: default');
  assert.equal(actionFor('k', keys), 'prev');
  assert.equal(actionFor('Up', keys), null, 'the old key is no longer bound');
});

test('keymap: odd settings values fall back to the default for that action', () => {
  const keys = withDefaults({ prev: '   ', next: 42, open: '  o  ' });
  assert.equal(keys.prev, 'Up');
  assert.equal(keys.next, 'Down');
  assert.equal(keys.open, 'o', 'trimmed');
  assert.deepEqual(withDefaults(null), DEFAULT_KEYS);
  assert.deepEqual(withDefaults('x'), DEFAULT_KEYS);
});

test('keymap: a clash resolves to the first action, so one key never fires twice', () => {
  const keys = withDefaults({ prev: 'x', next: 'x' });
  assert.equal(actionFor('x', keys), 'prev');
  assert.equal(build(keys).size, Object.keys(keys).length - 1);
});

test('keymap: the settings window lists every card action once, with a default each', () => {
  assert.deepEqual(ACTIONS.map((a) => a.action), Object.keys(DEFAULT_KEYS));
  for (const a of ACTIONS) assert.equal(typeof a.label, 'string');
  assert.equal(new Set(ACTIONS.map((a) => a.label)).size, ACTIONS.length, 'no two actions share a label');
});

test('keymap: the test commands match their defaults, and never overlap the card keys', () => {
  const numbers = { live: 0, idle: 1, working: 2, waiting: 3, done: 4, error: 5 };
  assert.deepEqual(TEST_COMMANDS.map((c) => c.action), Object.keys(DEFAULT_TEST_KEYS));
  for (const [action, key] of Object.entries(DEFAULT_TEST_KEYS)) assert.equal(key, `Control+Alt+${numbers[action]}`);
  const keys = Object.values(DEFAULT_TEST_KEYS);
  assert.equal(new Set(keys).size, keys.length);
  for (const k of keys) assert.equal(Object.values(DEFAULT_KEYS).includes(k), false);
});

test('keymap: a key event becomes an Electron accelerator, modifiers in a fixed order', () => {
  assert.equal(fromEvent({ key: 'ArrowUp' }), 'Up');
  assert.equal(fromEvent({ key: ' ' }), 'Space');
  assert.equal(fromEvent({ key: 'Enter' }), 'Enter');
  assert.equal(fromEvent({ key: 'Delete' }), 'Delete');
  assert.equal(fromEvent({ key: 'a', ctrlKey: true, altKey: true }), 'Control+Alt+a', 'control before alt');
  assert.equal(fromEvent({ key: 'k', altKey: true, ctrlKey: true }), 'Control+Alt+k', 'regardless of event order');
  assert.equal(fromEvent({ key: 'ArrowDown', shiftKey: true }), 'Shift+Down');
  assert.equal(fromEvent({ key: 'F5' }), 'F5');
  assert.equal(fromEvent({ key: 'F24' }), 'F24');
  assert.equal(fromEvent({ key: 'F25' }), '', 'no such function key');
  assert.equal(fromEvent({ key: 'Control' }), '', 'a modifier alone is not a binding');
  assert.equal(fromEvent({ key: 'Shift', ctrlKey: true }), '', 'nor a chord of modifiers');
  assert.equal(fromEvent({ key: 'Unidentified' }), '', 'not one key');
  assert.equal(fromEvent(null), '');
});

test('keymap: valid refuses empty, spaced and malformed accelerators', () => {
  assert.equal(valid('Up'), true);
  assert.equal(valid('Control+Alt+4'), true);
  assert.equal(valid('  Up  '), true);
  assert.equal(valid(''), false);
  assert.equal(valid('   '), false);
  assert.equal(valid('Control++Up'), false, 'an empty chord part');
  assert.equal(valid('a b'), false, 'a space inside');
  assert.equal(valid(null), false);
  assert.equal(valid(42), false);
  assert.equal(valid('x'.repeat(49)), false, 'absurdly long');
});

test('keymap: normalize treats different spellings of one chord as the same', () => {
  assert.equal(normalize('ctrl+alt+K'), normalize('Control+Alt+k'));
  assert.equal(normalize('Cmd+Up'), normalize('Control+Up'), 'Cmd is Control');
  assert.equal(normalize('Alt+Control+Up'), normalize('Control+Alt+Up'), 'order does not matter');
  assert.equal(normalize('Option+Up'), 'alt+Up');
  assert.equal(normalize('Up') === normalize('Down'), false);
  assert.equal(normalize('bad chord'), '', 'invalid gives nothing to compare');
});

test('keymap: conflicts names the earlier action that already holds the chord', () => {
  assert.deepEqual(conflicts(DEFAULT_KEYS), {});
  assert.deepEqual(conflicts({ prev: 'x', next: 'X' }), { next: 'prev' }, 'case does not hide a clash');
  assert.deepEqual(conflicts({ next: 'ctrl+Up', prev: 'Control+Up' }), { prev: 'next' }, 'spelling does not hide one');
  assert.deepEqual(conflicts({ prev: 'Up', next: 'Down', open: 'Up', settle: 'Delete' }), { open: 'prev' });
});

test('keymap: label and spoken are what the settings window shows and reads out', () => {
  assert.equal(label('Up'), '↑ Up');
  assert.equal(label('Down'), '↓ Down');
  assert.equal(label('Space'), 'Space');
  assert.equal(label('Control+Alt+4'), 'Ctrl+Alt+4');
  assert.equal(label('Super+a'), 'Win+a');
  assert.equal(label('not a key'), '');
  assert.equal(spoken('Up'), 'Up arrow');
  assert.equal(spoken('Control+Alt+Up'), 'Ctrl Alt Up arrow');
  assert.equal(spoken(''), '');
});

test('keymap: a rebound accelerator is the one that acts, and test commands stay apart', () => {
  const keys = withDefaults({ prev: 'Control+Up' });
  assert.equal(actionFor('Control+Up', keys), 'prev');
  assert.equal(actionFor('Up', keys), null, 'the old binding is gone');
  assert.equal(build(DEFAULT_TEST_KEYS, DEFAULT_TEST_KEYS).get('Control+Alt+4'), 'done');
});
