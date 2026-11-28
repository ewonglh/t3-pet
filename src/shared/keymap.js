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

  // The order the settings window lists the actions in, with their labels.
  const ACTIONS = [
    { action: 'prev', label: 'Previous card' },
    { action: 'next', label: 'Next card' },
    { action: 'open', label: 'Open thread' },
    { action: 'settle', label: 'Dismiss card' },
  ];

  // The testing aid from #38: force a status without a live T3 task. Separate from the card keys
  // and off by default, because they are global shortcuts that clash with other apps.
  const DEFAULT_TEST_KEYS = {
    live: 'Control+Alt+0',
    idle: 'Control+Alt+1',
    working: 'Control+Alt+2',
    waiting: 'Control+Alt+3',
    done: 'Control+Alt+4',
    error: 'Control+Alt+5',
  };
  const TEST_COMMANDS = [
    { action: 'live', label: 'Live T3 status' },
    { action: 'idle', label: 'Force idle' },
    { action: 'working', label: 'Force working' },
    { action: 'waiting', label: 'Force waiting on you' },
    { action: 'done', label: 'Force done' },
    { action: 'error', label: 'Force error' },
  ];

  // `event.key` -> the accelerator's name for it. Electron knows Up, Down, Enter, Space, Esc, …;
  // anything else printable passes through as typed.
  const KEY_NAMES = {
    ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right',
    ' ': 'Space', Spacebar: 'Space', Enter: 'Enter', Tab: 'Tab', Backspace: 'Backspace',
    Delete: 'Delete', Insert: 'Insert', Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown',
    Escape: 'Escape', Esc: 'Escape', Capslock: 'Capslock', Printscreen: 'PrintScreen',
  };
  // Keys that can never be a binding on their own: they only make up a chord.
  const MODIFIER_KEYS = new Set(['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'OS', 'Super', 'Hyper', 'Fn', 'FnLock', 'Symbol', 'SymbolLock', 'Dead']);

  // An accelerator as Electron wants it: modifiers in a fixed order, then one key, joined by +.
  // Returns '' for a modifier-only key or anything that is not a single key.
  function fromEvent(e) {
    if (!e || typeof e.key !== 'string' || !e.key) return '';
    if (MODIFIER_KEYS.has(e.key)) return '';
    const k = KEY_NAMES[e.key] || e.key;
    if (!singleKey(k)) return '';
    const mods = [];
    if (e.ctrlKey) mods.push('Control');
    if (e.altKey) mods.push('Alt');
    if (e.shiftKey) mods.push('Shift');
    if (e.metaKey) mods.push('Super');
    return [...mods, k].join('+');
  }

  // One key for the last part of a chord: a single character, F1–F24, or a name Electron knows.
  function singleKey(k) {
    return typeof k === 'string' && (k.length === 1 || /^F([1-9]|1\d|2[0-4])$/i.test(k) || Object.values(KEY_NAMES).includes(k));
  }

  // A usable accelerator: no spaces, no empty chord parts, a bounded length.
  function valid(accel) {
    if (typeof accel !== 'string') return false;
    const a = accel.trim();
    if (!a || a.length > 48 || /\s/.test(a)) return false;
    return a.split('+').every((part) => part.length > 0);
  }

  // Modifier names as Electron spells them, so 'Ctrl' and 'Control' are the same chord.
  const MODS = { ctrl: 'control', cmd: 'control', command: 'control', control: 'control', alt: 'alt', option: 'alt', shift: 'shift', meta: 'super', cmdorctrl: 'control', commandorcontrol: 'control', super: 'super', win: 'super' };

  // A comparison form: modifiers in one order, one case. 'ctrl+alt+K' and 'Control+Alt+k' match.
  function normalize(accel) {
    if (!valid(accel)) return '';
    const parts = accel.trim().split('+');
    const key = parts.pop();
    const mods = new Set(parts.map((p) => MODS[p.toLowerCase()] || p.toLowerCase()));
    const order = ['control', 'alt', 'shift', 'super'];
    const head = order.filter((m) => mods.has(m)).concat([...mods].filter((m) => !order.includes(m)).sort());
    // Electron accelerators are case-insensitive, and Shift is its own modifier here, so a letter
    // never carries case: K and k are the same chord.
    const k = key.length === 1 ? key.toLowerCase() : key;
    return [...head, k].join('+');
  }

  // What the reader sees: '↑ Up', 'Ctrl+Alt+4', 'A'.
  const SHOWN = { Up: '↑ Up', Down: '↓ Down', Left: '← Left', Right: '→ Right', Space: 'Space', Escape: 'Esc' };
  const SHOWN_MOD = { control: 'Ctrl', alt: 'Alt', shift: 'Shift', super: 'Win' };
  function label(accel) {
    if (!valid(accel)) return '';
    const parts = accel.trim().split('+');
    const key = parts.pop();
    const mods = [...new Set(parts.map((p) => MODS[p.toLowerCase()] || p.toLowerCase()))];
    const order = ['control', 'alt', 'shift', 'super'].filter((m) => mods.includes(m));
    return [...order.map((m) => SHOWN_MOD[m] || m), SHOWN[key] || key].join('+');
  }

  // A spoken form for aria-labels: 'Ctrl+Alt+4' is fine as is, but arrows read better as words.
  function spoken(accel) {
    if (!valid(accel)) return '';
    const parts = accel.trim().split('+');
    const key = parts.pop();
    const words = { Up: 'Up arrow', Down: 'Down arrow', Left: 'Left arrow', Right: 'Right arrow', Space: 'Space', Escape: 'Escape' };
    const mods = parts.map((p) => SHOWN_MOD[MODS[p.toLowerCase()] || p.toLowerCase()] || p);
    return [...mods, words[key] || key].join(' ');
  }

  // action -> accelerator, with defaults filled in for any action a settings file leaves out.
  function withDefaults(keys, defaults = DEFAULT_KEYS) {
    const out = { ...defaults };
    if (!keys || typeof keys !== 'object') return out;
    for (const action of Object.keys(defaults)) {
      const key = keys[action];
      if (valid(key)) out[action] = key.trim();
    }
    return out;
  }

  // accelerator -> action, for one lookup per keystroke. The first action wins a clash.
  // defaults: DEFAULT_KEYS (the card keys) unless the caller wants the test commands' map.
  function build(keys = DEFAULT_KEYS, defaults = DEFAULT_KEYS) {
    const map = new Map();
    for (const [action, key] of Object.entries(withDefaults(keys, defaults))) {
      if (!map.has(key)) map.set(key, action);
    }
    return map;
  }

  // keys: an action -> accelerator object, defaulting to DEFAULT_KEYS. Returns the action or null.
  function actionFor(key, keys = DEFAULT_KEYS) {
    if (typeof key !== 'string' || !key) return null;
    return build(keys).get(key) || null;
  }

  // action -> the other action already using the same chord (the earlier one in the list wins), so
  // the settings window can refuse a clash before it is saved.
  function conflicts(keys) {
    const seen = new Map();
    const out = {};
    for (const action of Object.keys(keys || {})) {
      const n = normalize(keys[action]);
      if (!n) continue;
      if (seen.has(n)) out[action] = seen.get(n);
      else seen.set(n, action);
    }
    return out;
  }

  return {
    DEFAULT_KEYS, ACTIONS, DEFAULT_TEST_KEYS, TEST_COMMANDS,
    fromEvent, valid, normalize, label, spoken, withDefaults, build, actionFor, conflicts,
  };
});
