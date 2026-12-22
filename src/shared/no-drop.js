// Nothing in the pet's windows takes a drop, so a dragged link or file is refused before the page
// can act on it (#239). The main process blocks the navigation too (src/main/lock-navigation.js).
'use strict';
for (const type of ['dragover', 'drop']) {
  document.addEventListener(type, (e) => e.preventDefault());
}
