// The keyboard defaults and their lookup, shared by the overlay, the settings window (#17) and the
// tests. Actions are names; the lookup takes a key name, never a KeyboardEvent, so tests can call
// it without a DOM. Settings overwrites the map when keybinds become editable (#17).
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Keymap = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // action -> Electron accelerator, the one key per action the overlay binds while the pointer is
  // over the pet, pill or cards. Electron accepts a bare key name (Up, Down, Enter, Delete); a
  // key name the reader sees as `event.key` (ArrowUp, ...) would not register.
  const DEFAULT_KEYS = {
    prev: 'Up', // newer card to the front
    next: 'Down', // older card to the front
    open: 'Enter', // open the front card's thread, like clicking it
    settle: 'Delete', // dismiss the front card, like its x
  };

  // action -> accelerator, with defaults filled in for any action a settings file leaves out.
  function withDefaults(keys) {
    const out = { ...DEFAULT_KEYS };
    if (!keys || typeof keys !== 'object') return out;
    for (const action of Object.keys(DEFAULT_KEYS)) {
      const key = keys[action];
      if (typeof key === 'string' && key.trim()) out[action] = key.trim();
    }
    return out;
  }

  // accelerator -> action, for one lookup per keystroke. The first action wins a clash.
  function build(keys = DEFAULT_KEYS) {
    const map = new Map();
    for (const [action, key] of Object.entries(withDefaults(keys))) {
      if (!map.has(key)) map.set(key, action);
    }
    return map;
  }

  // keys: an action -> accelerator object, defaulting to DEFAULT_KEYS. Returns the action or null.
  function actionFor(key, keys = DEFAULT_KEYS) {
    if (typeof key !== 'string' || !key) return null;
    return build(keys).get(key) || null;
  }

  return { DEFAULT_KEYS, withDefaults, build, actionFor };
});
