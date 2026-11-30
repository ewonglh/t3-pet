// The right-click menu's items and its keyboard rules, shared by the overlay (which draws it, see
// src/renderer/menu.js) and the tests. Items are plain data: the overlay turns each `id` into an
// action against the host it was given, so nothing here names an Electron or DOM API.
//
// "Pause following" toggles the Follow cursor setting (#20, remembered in settings.json). Following
// needs gravity: with gravity off the pet floats and never walks, so that item is left out entirely
// while gravity is off, and "Gravity" turns gravity on or off (#108). "Switch pet" opens a submenu
// of the built-in pet and every installed one. Nothing here is drawn; the submenu is built from the
// pets the main process sends (src/main/menu.js).
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3MenuModel = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // The top level, in the order it is drawn. `sub` says the item opens a submenu instead of acting;
  // `needsGravity` says it is left out while gravity is off.
  const ITEMS = [
    { id: 'open-app', label: 'Open T3 Code', icon: 'external-link' },
    { id: 'mark-all-read', label: 'Mark all read', icon: 'check-check' },
    { sep: true },
    { id: 'pet', label: 'Pet it', icon: 'heart' },
    { id: 'follow', label: 'Pause following', toggle: true, icon: 'pause', needsGravity: true },
    { id: 'gravity', label: 'Turn gravity off', toggle: true, icon: 'arrow-down' },
    { sep: true },
    { id: 'pet-menu', label: 'Switch pet', sub: true, icon: 'arrow-left-right' },
    { sep: true },
    { id: 'settings', label: 'Settings…', icon: 'settings' },
    { id: 'quit', label: 'Quit', icon: 'log-out' },
  ];

  // The item list as drawn, with the items whose text or presence follows state resolved.
  // following: the Follow cursor setting; gravity: the Gravity setting (on by default); unread: how
  // many completed cards are unread (the hint on Mark all read, shown only when there is at least
  // one). Each toggle's label says which way pressing it will go, and the tick is its current value.
  function items({ following = false, gravity = true, unread = 0 } = {}) {
    const rows = ITEMS.filter((it) => !(it.needsGravity && !gravity)).map((it) => {
      if (it.sep) return { sep: true };
      if (it.id === 'follow') {
        return {
          id: it.id, label: following ? 'Resume following' : 'Pause following',
          icon: following ? 'play' : 'pause', toggle: true,
          // The tick lives on the item that turns the setting *on*, so it reads as the current value.
          checked: following,
        };
      }
      if (it.id === 'gravity') {
        return {
          id: it.id, label: gravity ? 'Turn gravity off' : 'Turn gravity on',
          icon: gravity ? 'arrow-down' : 'arrow-up', toggle: true, checked: gravity,
        };
      }
      if (it.id === 'mark-all-read' && unread > 0) return { ...it, hint: unread > 99 ? '99+' : String(unread) };
      return { ...it };
    });
    // Leaving out the Pause item can leave two separators in a row; draw one.
    return rows.filter((r, i) => !(r.sep && rows[i - 1] && rows[i - 1].sep));
  }

  // The submenu under "Switch pet": Pip (the built-in pet) and every installed pet, with the one
  // in use ticked. pets: [{ key, name }] where key is the folder name, or null for Pip.
  function petItems(pets, chosenKey) {
    const list = [{ key: null, name: 'Pip (built-in)' }, ...(Array.isArray(pets) ? pets : [])];
    return list.map((p) => ({ id: p.key === null ? 'pet:builtin' : `pet:${p.key}`, label: p.name, petKey: p.key, checked: (p.key ?? null) === (chosenKey ?? null) }));
  }

  // What pressing a drawn row runs: its own id, plus the pet key for a Switch pet row. A pet row
  // keeps its `pet:<key>` id, because that is what the main process reads as "choose this pet"; the
  // bare 'pet' id is the "Pet it" item and would pet the active pet instead of switching (#107).
  function action(row) {
    if (!row || row.sep || typeof row.id !== 'string') return null;
    return row.id.startsWith('pet:') ? { id: row.id, petKey: row.petKey ?? null } : { id: row.id };
  }

  // Roving focus: where a key moves the highlighted row. items: the rows the keyboard can land on,
  // in order. At the ends Up/Down wrap (a menu with no wrap traps the reader), Home/End jump.
  // Returns the next index, or `cur` unchanged for a key the menu does not handle.
  function move(cur, key, count) {
    if (!count) return 0;
    const at = cur >= 0 && cur < count ? cur : 0;
    switch (key) {
      case 'ArrowDown': return (at + 1) % count;
      case 'ArrowUp': return (at - 1 + count) % count;
      case 'Home': return 0;
      case 'End': return count - 1;
      default: return cur;
    }
  }

  // The row that takes focus when the menu opens: the first item, or the item with `id` if given
  // (coming back from a submenu). rows: the drawn rows, separators included; only real items count.
  function firstRow(rows, id) {
    const isItem = (r) => !!r && !r.sep;
    if (id) {
      const i = rows.findIndex((r) => isItem(r) && r.id === id);
      if (i >= 0) return i;
    }
    return rows.findIndex(isItem);
  }

  return { ITEMS, items, petItems, action, move, firstRow };
});
