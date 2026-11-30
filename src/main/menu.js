// What the overlay's right-click menu items do (#28). One function per item, shared by the tray
// menu and the in-overlay menu, so "Pet it", "Pause following", "Gravity", a new pet, Settings and
// Quit all behave the same wherever they are pressed. The overlay only sends an item id (plus a pet
// key for Switch pet); the main process looks it up here, so the renderer cannot name an action of
// its own.
'use strict';

// actions: {
//   openApp()            — bring the T3 Code desktop app forward,
//   setFollowing(on)     — the Follow cursor setting (remembered in settings.json),
//   setGravity(on)       — the Gravity setting (#108); off means the pet floats,
//   pet()                — send('command','pet'),
//   markAllRead()        — the card store, then sendCards(),
//   choosePet(key)       — key is a pet folder name, or null for Pip,
//   openSettings(focus)  — the settings window (opened from the pill: it takes focus),
//   quit()               — app.quit(),
// }
function createMenuActions(actions) {
  const run = {
    'open-app': () => actions.openApp(),
    // Pause following toggles the setting: the label already says which way it will go.
    follow: ({ following }) => actions.setFollowing(!following),
    // Gravity toggles the setting the same way: its label says which way it will go.
    gravity: ({ gravity }) => actions.setGravity(!gravity),
    pet: () => actions.pet(),
    'mark-all-read': () => actions.markAllRead(),
    settings: () => actions.openSettings(true),
    quit: () => actions.quit(),
  };
  // Run one item id. `state` is what the renderer read when it opened the menu ({ following,
  // gravity }), used by the toggles so a click lands on the value the reader saw. Unknown ids do
  // nothing. A Switch pet row keeps its `pet:<key>` id and chooses that pet (#107).
  return function pick(id, petKey, state = {}) {
    if (typeof id !== 'string') return false;
    if (id.startsWith('pet:')) { actions.choosePet(petKey === undefined ? null : petKey); return true; }
    const fn = run[id];
    if (!fn) return false;
    fn({ following: !!(state && state.following), gravity: !(state && state.gravity === false) });
    return true;
  };
}

module.exports = { createMenuActions };
