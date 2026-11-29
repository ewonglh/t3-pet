'use strict';
// The Settings pet list's search filter (#96): a pure function, no Electron needed.
const test = require('node:test');
const assert = require('node:assert/strict');
const { filterPets } = require('../src/shared/pet-filter');

const pets = [
  { key: null, name: 'Pip (built-in)' },
  { key: 'boba', name: 'Boba' },
  { key: 'sprout', name: 'Sprout' },
  { key: 'ember', name: 'Ember' },
];

test('an empty or whitespace-only query returns every pet, in order', () => {
  assert.deepEqual(filterPets(pets, '').map((p) => p.name), pets.map((p) => p.name));
  assert.deepEqual(filterPets(pets, '   ').map((p) => p.name), pets.map((p) => p.name));
  assert.deepEqual(filterPets(pets, null).map((p) => p.name), pets.map((p) => p.name));
  assert.deepEqual(filterPets(pets, undefined).map((p) => p.name), pets.map((p) => p.name));
});

test('filtering is a case-insensitive substring match on the name', () => {
  assert.deepEqual(filterPets(pets, 'bo').map((p) => p.key), ['boba']);
  assert.deepEqual(filterPets(pets, 'BO').map((p) => p.key), ['boba']);
  assert.deepEqual(filterPets(pets, 'pip').map((p) => p.key), [null]);
  assert.deepEqual(filterPets(pets, 'built-in').map((p) => p.key), [null]);
});

test('every word of a multi-word query must match', () => {
  assert.deepEqual(filterPets(pets, 'pip built').map((p) => p.key), [null]);
  assert.deepEqual(filterPets(pets, 'pip nope').map((p) => p.key), []);
});

test('a query that matches nothing returns an empty list', () => {
  assert.deepEqual(filterPets(pets, 'zzz'), []);
});

test('the returned list is a copy, so callers cannot mutate the source', () => {
  const out = filterPets(pets, '');
  out.push({ name: 'extra' });
  assert.equal(pets.length, 4, 'the source list is unchanged');
  assert.notEqual(out, pets);
});

test('a missing or odd pet list never throws', () => {
  assert.deepEqual(filterPets(null, 'x'), []);
  assert.deepEqual(filterPets(undefined, ''), []);
  assert.deepEqual(filterPets([{ name: null }, {}], 'x'), []);
  assert.deepEqual(filterPets([{ name: 'Solo' }], 'sol').map((p) => p.name), ['Solo']);
});
