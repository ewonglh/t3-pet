'use strict';
// Which pet a switch shows (#107), with no Electron: the loaders are fakes that record call order,
// the way src/main.js wires the real ones (loadPet and loadPip).
const test = require('node:test');
const assert = require('node:assert/strict');
const { pick } = require('../src/shared/pet-choice');

function loaders(available) {
  const calls = [];
  return {
    calls,
    load(key) { calls.push(`load:${key}`); return available.includes(key) ? { name: key } : null; },
    pip() { calls.push('pip'); return { name: 'Pip', builtin: true }; },
  };
}

test('pet choice: a chosen pet is loaded alone and remembered', () => {
  const l = loaders(['keqing']);
  const out = pick('keqing', l);
  assert.deepEqual(out, { pet: { name: 'keqing' }, key: 'keqing' });
  assert.deepEqual(l.calls, ['load:keqing']); // Pip is not loaded
});

test('pet choice: Pip itself is loaded when no key is given', () => {
  const l = loaders([]);
  const out = pick(null, l);
  assert.deepEqual(out, { pet: { name: 'Pip', builtin: true }, key: null });
  assert.deepEqual(l.calls, ['pip']);
});

test('pet choice: a pet that fails falls back to Pip, and the failure is not remembered', () => {
  const l = loaders([]);
  const out = pick('gone', l);
  assert.deepEqual(out, { pet: { name: 'Pip', builtin: true }, key: null });
  assert.deepEqual(l.calls, ['load:gone', 'pip']);
});
