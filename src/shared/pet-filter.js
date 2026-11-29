// The Settings pet list's search filter (#96). Kept apart from the renderer so it runs without
// Electron and is tested as a pure function. A pet matches when every whitespace-separated word of
// the query appears in its name, case-insensitively, so "bo ba" and "BOBA" both find "Boba".
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3PetFilter = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // pets: [{ name, key?, ... }]; query: the raw search text. Returns the pets that match, in order;
  // an empty or whitespace-only query returns every pet unchanged.
  function filterPets(pets, query) {
    const list = Array.isArray(pets) ? pets : [];
    const words = String(query == null ? '' : query).toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length) return list.slice();
    return list.filter((p) => {
      const hay = String(p && p.name != null ? p.name : '').toLowerCase();
      return words.every((w) => hay.indexOf(w) > -1);
    });
  }

  return { filterPets };
});
