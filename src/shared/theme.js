// The theme choice: Light, Dark or Match system (no custom themes, decided on #18). Colours live in
// design/tokens.css, which has a light and a dark block; this only says which of the two applies.
// Pure and shared: the main process resolves the choice against the OS (nativeTheme) and hands the
// renderers a plain 'light' or 'dark'; the settings window shows the three choices.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Theme = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const CHOICES = ['auto', 'light', 'dark']; // 'auto' is Match system
  const DEFAULT = 'auto';
  const RESOLVED = ['light', 'dark'];

  function read(v) {
    return CHOICES.includes(v) ? v : DEFAULT;
  }

  // The theme to draw: a fixed choice wins, 'auto' follows the OS (systemDark is the second value
  // of Electron's nativeTheme.shouldUseDarkColors, or a matchMedia result).
  function resolve(choice, systemDark) {
    const c = read(choice);
    if (c !== 'auto') return c;
    return systemDark ? 'dark' : 'light';
  }

  return { CHOICES, DEFAULT, RESOLVED, read, resolve };
});
