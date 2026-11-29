'use strict';
// The token field takes a bare token or a pairing link. tokenFromInput picks the token out.
const test = require('node:test');
const assert = require('node:assert/strict');
const { tokenFromInput } = require('../src/main/live-service');

test('a bare token is returned as it is', () => {
  assert.equal(tokenFromInput('abc123'), 'abc123');
});

test('a token in the fragment of a https link is used', () => {
  assert.equal(tokenFromInput('https://host/pair#token=abc'), 'abc');
});

test('a token in the query of a t3code link is used', () => {
  assert.equal(tokenFromInput('t3code://pair?token=abc'), 'abc');
});

test('the token value is URL-decoded', () => {
  assert.equal(tokenFromInput('t3code://pair?token=a%2Bb%3D'), 'a+b=');
});

test('surrounding whitespace is trimmed from a bare token and from a link', () => {
  assert.equal(tokenFromInput('  abc123\r\n'), 'abc123');
  assert.equal(tokenFromInput('  https://host/pair#token=abc  '), 'abc');
});

test('empty input, or a link with an empty token, gives an empty string', () => {
  assert.equal(tokenFromInput(''), '');
  assert.equal(tokenFromInput('   '), '');
  assert.equal(tokenFromInput(undefined), '');
  assert.equal(tokenFromInput('https://host/pair#token='), '');
});

test('a link without a token parameter is not mistaken for a token', () => {
  assert.equal(tokenFromInput('https://host/pair#other=abc'), 'https://host/pair#other=abc');
});
