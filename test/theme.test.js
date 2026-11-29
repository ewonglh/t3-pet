'use strict';
// The theme choice (#19): Light, Dark or Match system, saved in settings.json. Colours live in
// design/tokens.css; these are the rules that pick a palette.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const theme = require('../src/shared/theme');
const { readSettings, writeSettings, DEFAULTS } = require('../src/main/settings');

test('theme choices are auto, light and dark only', () => {
  assert.deepEqual(theme.CHOICES, ['auto', 'light', 'dark']);
  assert.equal(theme.DEFAULT, 'auto');
});

test('a fixed choice wins over the OS', () => {
  assert.equal(theme.resolve('light', true), 'light');
  assert.equal(theme.resolve('dark', false), 'dark');
});

test('Match system follows the OS', () => {
  assert.equal(theme.resolve('auto', true), 'dark');
  assert.equal(theme.resolve('auto', false), 'light');
});

test('an unknown choice falls back to Match system', () => {
  assert.equal(theme.read('solarized'), 'auto');
  assert.equal(theme.read(undefined), 'auto');
  assert.equal(theme.resolve('solarized', true), 'dark');
});

test('the theme is written to settings.json and read back', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-theme-'));
  const file = path.join(dir, 'settings.json');
  try {
    const saved = { ...DEFAULTS, theme: 'dark' };
    assert.equal(writeSettings(file, saved), true);
    assert.equal(readSettings(file).theme, 'dark');
    // A saved file from before this setting existed has no theme: Match system.
    fs.writeFileSync(file, JSON.stringify({ follow: true }));
    assert.equal(readSettings(file).theme, 'auto');
    // A bad value is not carried through.
    fs.writeFileSync(file, JSON.stringify({ theme: 7 }));
    assert.equal(readSettings(file).theme, 'auto');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
