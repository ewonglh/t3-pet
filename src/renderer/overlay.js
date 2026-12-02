// Wires the PetController to the Electron main process (see preload.js).
(function () {
  'use strict';
  const api = window.petAPI;
  const body = document.body;
  const root = document.getElementById('root');
  let clickable = false;
  let shell = null;

  // The window takes clicks while the pointer is over the pet or the open pill and cards.
  function setClickable(on) {
    if (on === clickable) return;
    clickable = on;
    api.setClickable(on);
  }

  const pet = new window.PetController(root, {
    setClickable(on) {
      body.classList.toggle('grab', on);
      if (shell) shell.petHover(on); else setClickable(on);
    },
    setAsleep(asleep) { api.setAsleep(asleep); },
    // In hand (#178): the main process moves the window to the pointer's display while it is dragged.
    setHeld(held) { api.setHeld(held); },
    frame() { if (shell) shell.frame(); },
  });

  shell = new window.T3Shell(root, pet, {
    setClickable,
    setKeysActive(on) { api.setKeysActive(on); },
    onKey(cb) { api.on('key', cb); },
    openApp() { api.openApp(); },
    openMenu() { api.openMenu(); },
    openCard(id) { api.openCard(id); },
    dismissCard(id) { api.dismissCard(id); },
    openLive() { api.openLive(); },
    // Stop a run / send a follow-up (#25): the renderer only sends the card's opaque thread token;
    // the main process maps it to the real id and refuses when the socket is down.
    stopCard(token) { api.stopCard(token); },
    sendFollowUp(token, text, mode) { api.sendFollowUp(token, text, mode); },
    // The follow-up bar (#137) needs the keyboard: the main process makes the window focusable and
    // focused while it is up and puts both back when it goes. Going down also puts the window back
    // to click-through, so forget our clickable state; shell.replyFocus looks at the pointer again.
    replyFocus(on) { if (!on) clickable = false; api.replyFocus(on); },
  });
  window.__pet = pet; // handle for scripted demos and the offscreen harness (see preview.html)

  // The right-click menu (#28). The main process makes the window clickable and focused and sends
  // menu: { open: true, x, y, following, gravity, unread, pets, petKey }; the menu draws itself at
  // (x, y). It closes itself on Escape, an outside click or an item; it reports that back, and the
  // main process takes the pointer and the keyboard back. Menu mouse events go up as the running
  // count, so the main process knows when the pointer leaves the menu's window entirely and closes
  // it. A menu that is already open is rebuilt in place when gravity changes underneath it (#108).
  let reading = { following: false, gravity: true, unread: 0, pets: [], petKey: null };
  const menu = new window.T3Menu({
    reading() { return reading; },
    act(id, petKey) { api.menuPick(id, petKey, reading); },
    close(reason) { api.menuClose(reason); },
  });
  api.on('menu', (m) => {
    if (!m) return;
    // The main process put the window back to click-through; forget our clickable state so the
    // next pointer move under the pet or shell arms it again (setClickable only sends a change).
    if (!m.open) { menu.close('remote'); clickable = false; return; }
    reading = { following: m.following, gravity: m.gravity !== false, unread: m.unread, pets: m.pets || [], petKey: m.petKey };
    // A live refresh (gravity changed while the menu is open) redraws in place; otherwise open it.
    if (m.refresh && menu.isOpen) menu.refresh();
    else menu.openAt(m.x, m.y);
  });
  // The menu is drawn in this window, so it hears its own clicks and keys (menu.js's keydown handler
  // runs on the focused row). Escape reaches that handler; an outside click lands on the transparent
  // overlay behind it and closes the menu here. Losing focus (another app was clicked) closes it too.
  window.addEventListener('mousedown', (e) => { if (menu.isOpen && !menu.el.contains(e.target)) menu.close('outside'); }, true);
  // Losing focus also ends a press or a drag in flight (#106, #178): the pointer left mid-gesture,
  // so it is not a click. A press that never lifted is put back where it stood; a drag puts the pet
  // down, so its window stops following the pointer and it falls or floats in place.
  window.addEventListener('blur', () => {
    if (menu.isOpen) menu.close('blur');
    if (shell && shell.cards.barOn) shell.cards.closeAllReplies(); // clicked into another app: the bar goes (draft kept)
    pet.drop(); body.classList.remove('grabbing'); shell.dragEnd();
  });
  // A pointer cancel (the OS took the pointer away) ends a drag the same way (#178).
  window.addEventListener('pointercancel', () => {
    if (menu.isOpen) return;
    if (pet.drop()) body.classList.remove('grabbing');
  });

  api.on('cards', (list) => shell.setCards(Array.isArray(list) ? list : []));

  // A carried move (#178) brings the pointer in the new display's coordinates in the same message,
  // so the pet is placed from it, not from the last pointer on the old display.
  api.on('display', (d) => {
    // A carry moves the pet with the pointer; any other switch only re-bases where the pointer is,
    // so it does not count as the pointer moving (and wake a sleeping pet).
    if (d.cursor) {
      if (d.reason === 'carry') pet.pointer(d.cursor.x, d.cursor.y); else pet.placeCursor(d.cursor.x, d.cursor.y);
      shell.pointer(d.cursor.x, d.cursor.y);
    }
    pet.setBounds(d.width, d.height, d.reason);
  });
  // Before a carried move (#178): hide the pet, and tell main once a frame without it is drawn.
  api.on('carry-prep', () => {
    pet.hideForCarry();
    requestAnimationFrame(() => requestAnimationFrame(() => api.carryReady()));
  });
  api.on('cursor', (c) => { if (menu.isOpen) return; pet.pointer(c.x, c.y); shell.pointer(c.x, c.y); });
  api.on('status', (s) => { pet.setStatus(s); shell.setLive(s && s.live); shell.setCanCommand(!!(s && s.canCommand)); });
  // The outcome of a Stop or a follow-up (#25): the card clears its busy state, or a failed follow-up
  // reopens its field with the error.
  api.on('command-result', (res) => { if (shell) shell.commandResult(res); });
  // The main process took the window back from the follow-up bar (it lost focus, or the menu opened,
  // or the socket dropped): close the bar here too (#137).
  api.on('reply', (m) => { if (m && m.open === false && shell) shell.cards.closeAllReplies(); });
  api.on('paused', (p) => pet.setPaused(p));
  // The pet to show, from the main process: the chosen pet, or Pip when none is chosen or the
  // main process could not use the chosen one. If the image of a chosen pet cannot be decoded
  // here, ask the main process for the built-in pet, which it loads only then (#107). The main
  // process numbers each pet it sends (`load`), so only the latest choice is drawn and a stale
  // fallback request is ignored.
  let petLoad = 0;
  function showPet(info, mine) {
    window.T3Sheet.load(info).then((sheet) => {
      if (mine !== petLoad) return;
      if (sheet) pet.setSheet(sheet);
      else if (!info.builtin) { console.log('[t3-pet] pet sheet could not be used; asking for Pip'); api.petFallback(mine); }
      else console.log('[t3-pet] pet sheet could not be used');
    });
  }
  api.on('pet', (info) => {
    if (!info) return;
    petLoad = Number.isInteger(info.load) ? info.load : petLoad + 1;
    showPet(info, petLoad);
  });
  // Settings that change how the pet behaves, from the settings window via the main process (#20).
  api.on('settings', (s) => {
    if (!s) return;
    if (s.gazeRadius) pet.setGazeRadius(s.gazeRadius);
    if (typeof s.gravity === 'boolean') pet.setGravity(s.gravity);
    if (Array.isArray(s.fps)) pet.setFps(s.fps);
    if (typeof s.idleDelayMs === 'number') pet.setIdleDelay(s.idleDelayMs);
    if (typeof s.petScale === 'number') pet.setScale(s.petScale);
    if (typeof s.followUp === 'string') shell.cards.setFollowUp(s.followUp);
  });
  // The theme (#19): the main process resolves Light, Dark or Match system and sends 'light' or
  // 'dark'. data-theme on <html> re-themes the pill, cards and menu through design/tokens.css.
  api.on('theme', (t) => {
    if (t === 'light' || t === 'dark') document.documentElement.setAttribute('data-theme', t);
    else document.documentElement.removeAttribute('data-theme');
  });
  api.on('command', (cmd) => {
    if (cmd === 'sleep') pet.sleepNow();
    else if (cmd === 'pet') pet.pet();
  });

  // While click-through, Electron still forwards mouse moves to us, which makes hover snappy. While
  // the menu is up it owns the pointer: nothing here moves the pet or the shell underneath it.
  window.addEventListener('mousemove', (e) => {
    if (menu.isOpen) return;
    pet.pointer(e.clientX, e.clientY); shell.pointer(e.clientX, e.clientY);
  });
  // Right-click on the pet or the open shell opens the menu at the pointer (#28).
  window.addEventListener('contextmenu', (e) => {
    if (menu.isOpen) return;
    const onPet = pet.hover;
    const onShell = shell.el.contains(e.target) && shell.view !== 'none';
    if (!onPet && !onShell) return;
    e.preventDefault();
    api.menu(e.clientX, e.clientY);
  });
  // Picking the pet up keeps the pill on screen next to it (#60): the shell follows the pet each
  // frame and its buttons take no clicks until it is put down. The press itself may start on the
  // pet, so only the shell's own press (the pill's buttons) is left alone.
  window.addEventListener('mousedown', (e) => {
    if (menu.isOpen) return; // the menu's own press or an outside press is handled separately
    if (e.button !== 0 || shell.el.contains(e.target)) return; // the pill's own buttons
    pet.pointer(e.clientX, e.clientY);
    if (pet.pointerDown()) body.classList.add('grabbing');
  });
  window.addEventListener('mouseup', () => {
    if (menu.isOpen) return;
    pet.pointerUp(); body.classList.remove('grabbing');
    shell.dragEnd();
  });
  // If the renderer is torn down mid-drag, let the window stop following the pointer (#178).
  window.addEventListener('pagehide', () => pet.drop());
  api.ready();
})();
