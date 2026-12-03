'use strict';
// The live card's thought line (#195): a pure function, synthetic fixtures only. No T3 data, no
// Electron. It takes a reasoning text and gives one short line, or nothing.
const test = require('node:test');
const assert = require('node:assert/strict');
const T = require('../src/shared/thought');

test('thought: the first line is used, later paragraphs dropped', () => {
  assert.equal(T.oneLine('Looking at the file first.\nThen the tests.'), 'Looking at the file first.');
});

test('thought: a fenced code block is skipped, the prose after it is kept', () => {
  assert.equal(T.oneLine('```js\nconst x = 1;\n```\nReading the config next'), 'Reading the config next');
});

test('thought: a fence left open (the text was cut inside a code block) hides everything after it', () => {
  assert.equal(T.oneLine('```js\nconst token = readSecret();\nmore code'), '');
  assert.equal(T.oneLine('\n```\nconst token = 1;'), '');
  assert.equal(T.oneLine('```\na\n```\n```py\nsecret = 1'), '');
});

test('thought: markdown marks are removed and links keep their text', () => {
  assert.equal(T.oneLine('**Checking** the [login flow](http://x/y) now'), 'Checking the login flow now');
  assert.equal(T.oneLine('## Plan\n- one\n- two'), 'Plan');
});

test('thought: whitespace is collapsed and the ends trimmed', () => {
  assert.equal(T.oneLine('  lots   of\t\tspace  '), 'lots of space');
  assert.equal(T.oneLine('first line\r\nsecond'), 'first line');
});

test('thought: cut to about 60 characters with an ellipsis', () => {
  const out = T.oneLine('a'.repeat(200));
  assert.equal(out.length, T.MAX);
  assert.ok(out.endsWith('…'));
  assert.equal(T.oneLine('short'), 'short');
  assert.equal(T.oneLine('x'.repeat(T.MAX)).length, T.MAX, 'exactly the cap is kept, no ellipsis');
});

test('thought: nothing to show gives an empty string', () => {
  for (const v of ['', '   ', '\n\n', '```\nabc\n```', null, undefined, 42, {}]) {
    assert.equal(T.oneLine(v), '', String(v));
  }
});
