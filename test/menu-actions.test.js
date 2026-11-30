'use strict';
// The right-click menu's items, mapped onto the actions (src/main/menu.js). No Electron and no DOM:
// the fake actions count calls, the same way main.js wires the real ones.
const test = require('node:test');
const assert = require('node:assert/strict');
const { createMenuActions } = require('../src/main/menu');

function fake() {
  const calls = [];
  const rec = (name) => (...args) => calls.push([name, ...args]);
  return {
    calls,
    pick: createMenuActions({
      openApp: rec('openApp'),
      setFollowing: rec('setFollowing'),
      setGravity: rec('setGravity'),
      pet: rec('pet'),
      markAllRead: rec('markAllRead'),
      choosePet: rec('choosePet'),
      openSettings: rec('openSettings'),
      quit: rec('quit'),
    }),
  };
}

test('menu actions: each item calls its one action', () => {
  const f = fake();
  assert.equal(f.pick('open-app'), true);
  assert.equal(f.pick('pet'), true);
  assert.equal(f.pick('mark-all-read'), true);
  assert.equal(f.pick('settings'), true);
  assert.equal(f.pick('quit'), true);
  assert.deepEqual(f.calls, [['openApp'], ['pet'], ['markAllRead'], ['openSettings', true], ['quit']]);
});

test('menu actions: Pause following toggles the setting, the other way when it is on', () => {
  const f = fake();
  f.pick('follow', undefined, { following: false });
  f.pick('follow', undefined, { following: true });
  assert.deepEqual(f.calls, [['setFollowing', true], ['setFollowing', false]]);
});

test('menu actions: Gravity toggles the setting, the other way when it is on (#108)', () => {
  const f = fake();
  f.pick('gravity', undefined, { gravity: true });
  f.pick('gravity', undefined, { gravity: false });
  assert.deepEqual(f.calls, [['setGravity', false], ['setGravity', true]]);
});

test('menu actions: a pet row chooses that pet, with null for the built-in', () => {
  const f = fake();
  f.pick('pet:boba', 'boba');
  f.pick('pet:builtin', null);
  assert.deepEqual(f.calls, [['choosePet', 'boba'], ['choosePet', null]]);
});

test('menu actions: an unknown or malformed id does nothing', () => {
  const f = fake();
  assert.equal(f.pick('nope'), false);
  assert.equal(f.pick(null), false);
  assert.equal(f.pick(42), false);
  assert.deepEqual(f.calls, []);
});
