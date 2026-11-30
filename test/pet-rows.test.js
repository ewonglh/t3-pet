'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { ROW, ROW_FOR, ANIM_KIND, isIdleAnim, rowFor } = require('../src/shared/pet-rows');

const ANIMS = ['idle', 'walk', 'run', 'sleep', 'working', 'waiting', 'done', 'error', 'picked', 'fall', 'land', 'petted', 'hurt', 'dizzy', 'ouch', 'wake'];

test('every built-in animation has an entry and every entry names a real row', () => {
  for (const a of ANIMS) assert.ok(ROW_FOR[a], `no row for ${a}`);
  for (const [a, r] of Object.entries(ROW_FOR)) assert.ok(r in ROW, `${a} -> unknown row ${r}`);
  assert.deepEqual(Object.keys(ROW_FOR).sort(), [...ANIMS].sort());
});

test('T3 activity maps to the contract rows', () => {
  assert.equal(rowFor('working'), ROW.running);
  assert.equal(rowFor('waiting'), ROW.waiting);
  assert.equal(rowFor('error'), ROW.failed);
  assert.equal(rowFor('idle'), ROW.idle);
  assert.equal(rowFor('sleep'), ROW.idle);
  assert.equal(rowFor('done'), ROW.waving);
});

test('moving follows the direction of travel', () => {
  assert.equal(rowFor('walk', { facing: 1 }), ROW['running-right']);
  assert.equal(rowFor('walk', { facing: -1 }), ROW['running-left']);
  assert.equal(rowFor('run', { facing: -1 }), ROW['running-left']);
  assert.equal(rowFor('run', {}), ROW['running-right']);
});

test('vertical motion jumps; petted and woken wave; hurt defaults to failed', () => {
  for (const a of ['picked', 'fall']) assert.equal(rowFor(a), ROW.jumping);
  for (const a of ['petted', 'wake']) assert.equal(rowFor(a), ROW.waving);
  for (const a of ['hurt', 'dizzy', 'ouch']) assert.equal(rowFor(a), ROW.failed);
});

test('unknown animations play idle', () => {
  assert.equal(rowFor('nonsense'), ROW.idle);
});

test('every animation has exactly one kind: idle, move or oneshot (#118, #139)', () => {
  assert.deepEqual(Object.keys(ANIM_KIND).sort(), Object.keys(ROW_FOR).sort(), 'ANIM_KIND and ROW_FOR cover the same names');
  for (const [a, k] of Object.entries(ANIM_KIND)) assert.ok(['idle', 'move', 'oneshot'].includes(k), `${a} has kind ${k}`);
  assert.equal(Object.keys(ANIM_KIND).length, 16);
});

test('stationary loops are idle, movement is move, bounded reactions are oneshot (#118, #139)', () => {
  const kinds = (k) => Object.keys(ANIM_KIND).filter((a) => ANIM_KIND[a] === k).sort();
  assert.deepEqual(kinds('idle'), ['error', 'idle', 'sleep', 'waiting', 'working']);
  assert.deepEqual(kinds('move'), ['fall', 'picked', 'run', 'walk']);
  assert.deepEqual(kinds('oneshot'), ['dizzy', 'done', 'hurt', 'land', 'ouch', 'petted', 'wake']);
});

test('isIdleAnim is true for every stationary loop, and false for movement, one-shots and unknown names (#118, #139)', () => {
  const stationary = ['idle', 'sleep', 'working', 'waiting', 'error'];
  for (const a of Object.keys(ANIM_KIND)) assert.equal(isIdleAnim(a), stationary.includes(a), a);
  for (const busy of ['working', 'waiting', 'error']) assert.equal(isIdleAnim(busy), true, busy);
  for (const bad of ['nonsense', '', undefined, null, 'toString', '__proto__']) assert.equal(isIdleAnim(bad), false, String(bad));
});
