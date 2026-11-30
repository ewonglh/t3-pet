// Which pet to show when one is chosen (#107). A chosen pet is loaded once and shown; Pip, the
// built-in pet, is loaded only when the chosen one could not be, so a switch never loads (and logs)
// Pip straight after the pet the user asked for.
//
// loaders: { load(key) -> info or null, pip() -> info or null }. Both may log; this file decides
// which of them runs and in what order, and nothing else. key is a pet folder name, or null for Pip.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3PetChoice = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // Returns { pet, key }: the info to send to the overlay, and the key to remember. A chosen pet
  // that fails to load falls back to Pip and is remembered as no choice, so the menu ticks Pip.
  function pick(key, { load, pip }) {
    if (!key) return { pet: pip(), key: null };
    const info = load(key);
    return info ? { pet: info, key } : { pet: pip(), key: null };
  }

  return { pick };
});
