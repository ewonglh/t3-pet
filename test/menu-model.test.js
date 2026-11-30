'use strict';
// The right-click menu's item list and keyboard rules, with no DOM: the renderer and the main
// process both read src/shared/menu-model.js, and main.js maps its ids to actions.
const test = require('node:test');
const assert = require('node:assert/strict');
const M = require('../src/shared/menu-model');

test('menu: the items in the mockup order, with separators (gravity on)', () => {
  const rows = M.items();
  assert.deepEqual(rows.filter((r) => !r.sep).map((r) => r.id),
    ['open-app', 'mark-all-read', 'pet', 'follow', 'gravity', 'pet-menu', 'settings', 'quit']);
  assert.equal(rows.filter((r) => r.sep).length, 3); // after Mark all read, after Gravity, before Settings/Quit
  assert.deepEqual(rows.map((r) => !!r.sep),
    [false, false, true, false, false, false, true, false, true, false, false]);
});

test('menu: every item has an icon and a label; separators have neither', () => {
  for (const r of M.items()) {
    if (r.sep) { assert.equal(r.id, undefined); assert.equal(r.icon, undefined); continue; }
    assert.ok(r.label && typeof r.label === 'string', `${r.id} label`);
    assert.ok(r.icon && typeof r.icon === 'string', `${r.id} icon`);
  }
});

test('menu: Pause following flips to Resume, its icon and tick follow the setting', () => {
  const off = M.items({ following: false }).find((r) => r.id === 'follow');
  assert.deepEqual([off.label, off.icon, off.checked], ['Pause following', 'pause', false]);
  const on = M.items({ following: true }).find((r) => r.id === 'follow');
  assert.deepEqual([on.label, on.icon, on.checked], ['Resume following', 'play', true]);
});

test('menu: Gravity is on and says which way it will go', () => {
  const on = M.items({ gravity: true }).find((r) => r.id === 'gravity');
  assert.deepEqual([on.label, on.icon, on.checked], ['Turn gravity off', 'arrow-down', true]);
  const off = M.items({ gravity: false }).find((r) => r.id === 'gravity');
  assert.deepEqual([off.label, off.icon, off.checked], ['Turn gravity on', 'arrow-up', false]);
});

test('menu: Pause following is shown only while gravity is on (#108)', () => {
  const ids = (g) => M.items({ gravity: g }).filter((r) => !r.sep).map((r) => r.id);
  assert.ok(ids(true).includes('follow'));
  assert.ok(!ids(false).includes('follow'));
  // Gravity itself stays, so the item can be turned back on from the menu.
  assert.ok(ids(false).includes('gravity'));
  // Leaving follow out must not leave two separators in a row.
  for (const g of [true, false]) {
    const rows = M.items({ gravity: g });
    rows.forEach((r, i) => { if (r.sep) assert.ok(!(rows[i - 1] && rows[i - 1].sep), `double separator at ${i}, gravity ${g}`); });
  }
});

test('menu: Mark all read shows the unread count as a hint, and none at zero', () => {
  assert.equal(M.items({ unread: 0 }).find((r) => r.id === 'mark-all-read').hint, undefined);
  assert.equal(M.items({ unread: 4 }).find((r) => r.id === 'mark-all-read').hint, '4');
  assert.equal(M.items({ unread: 150 }).find((r) => r.id === 'mark-all-read').hint, '99+');
});

test('menu: the Switch pet submenu lists Pip then the installed pets, the current one ticked', () => {
  const pets = [{ key: 'boba', name: 'Boba' }, { key: 'mochi', name: 'Mochi' }];
  const rows = M.petItems(pets, 'mochi');
  assert.deepEqual(rows.map((r) => [r.id, r.label, r.checked]), [
    ['pet:builtin', 'Pip (built-in)', false],
    ['pet:boba', 'Boba', false],
    ['pet:mochi', 'Mochi', true],
  ]);
  // No installed pets: Pip alone, ticked; and with none chosen, none is ticked.
  assert.deepEqual(M.petItems([], null).map((r) => [r.id, r.checked]), [['pet:builtin', true]]);
  assert.deepEqual(M.petItems(undefined, undefined).map((r) => r.checked), [true]);
});

test('menu: rows carry the pet key back out, so the main process can choose a pet', () => {
  const rows = M.petItems([{ key: 'boba', name: 'Boba' }], null);
  assert.equal(rows[0].petKey, null); // Pip
  assert.equal(rows[1].petKey, 'boba');
});

test('menu: pressing a Switch pet row acts on that pet, never on "Pet it" (#107)', () => {
  // A pet row keeps its `pet:<key>` id: the bare 'pet' id is the "Pet it" item.
  const rows = M.petItems([{ key: 'boba', name: 'Boba' }], null);
  assert.deepEqual(M.action(rows[1]), { id: 'pet:boba', petKey: 'boba' });
  assert.deepEqual(M.action(rows[0]), { id: 'pet:builtin', petKey: null }); // Pip
  // A top-level item carries its own id and no pet key.
  assert.deepEqual(M.action(M.items().find((r) => r.id === 'pet')), { id: 'pet' });
  assert.deepEqual(M.action(M.items().find((r) => r.id === 'pet-menu')), { id: 'pet-menu' });
  // A separator or a row with no id runs nothing.
  assert.equal(M.action({ sep: true }), null);
  assert.equal(M.action({}), null);
  assert.equal(M.action(null), null);
});

test('menu: Up and Down move and wrap at the ends, Home and End jump', () => {
  assert.equal(M.move(0, 'ArrowDown', 7), 1);
  assert.equal(M.move(6, 'ArrowDown', 7), 0); // wraps to the first
  assert.equal(M.move(0, 'ArrowUp', 7), 6); // wraps to the last
  assert.equal(M.move(3, 'Home', 7), 0);
  assert.equal(M.move(3, 'End', 7), 6);
  assert.equal(M.move(3, 'Enter', 7), 3); // a key the menu ignores leaves the row alone
  assert.equal(M.move(-1, 'ArrowDown', 7), 1); // nothing focused yet: Down starts at the second
  assert.equal(M.move(0, 'ArrowDown', 0), 0); // an empty menu cannot move
  assert.equal(M.move(9, 'ArrowUp', 7), 6); // an out-of-range row is treated as the first, then wrapped
});

test('menu: opening focuses the first item, or the one we came back from', () => {
  const rows = M.items();
  assert.equal(rows[M.firstRow(rows)].id, 'open-app');
  // Coming back from the Switch pet submenu: "Switch pet" takes focus again, not the first item.
  const i = M.firstRow(rows, 'pet-menu');
  assert.equal(rows[i].id, 'pet-menu');
  assert.equal(M.firstRow(M.petItems([], null)), 0); // a submenu focuses its first row
  assert.equal(rows[M.firstRow(rows, 'gone')].id, 'open-app'); // an id that is not there: the first
});
