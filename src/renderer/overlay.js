// Wires the PetController to the Electron main process (see preload.js).
//
// The window is a viewport onto one display's work area (#189): everything here is laid out in
// work-area coordinates, and #root is sized to the work area and moved by -box, so the window (which
// main puts at the box) shows exactly the visible content. Each frame, after the pet and the shell
// have placed themselves, the box around what is visible is worked out, #root is moved to it and the
// same rectangle is sent to main. Window-local input (clientX/clientY) is turned back into work-area
// coordinates with the box's origin before anything reads it.
(function () {
  'use strict';
  const api = window.petAPI;
  const V = window.T3Viewport;
  const C = window.T3ClickState;
  const body = document.body;
  const root = document.getElementById('root');
  // What the main process was last told about clicks (#196): the rule is in src/shared/click-state.js.
  const clickTrack = C.tracker();
  let shell = null;
  // The display the pet is laid out on, from main's `display` message: the work area's size (its
  // origin is 0,0 here) and its screen origin, which turns the box into screen DIP for setBounds.
  let display = { x: 0, y: 0, width: 0, height: 0 };
  // The box the window shows, in work-area coordinates: the same rectangle #root is moved by.
  let box = { x: 0, y: 0, width: 0, height: 0 };
  let sendBox = false; // a display change moved the work area's screen origin: resend the same box
  let measuring = 0;

  // The window takes clicks while the pointer is over the pet or the open pill and cards.
  function setClickable(on) {
    const send = clickTrack.next(on);
    if (send === undefined) return;
    api.setClickable(send);
  }

  // ---- the window's box (#189) ---------------------------------------------------------
  // A rect from getBoundingClientRect is window-local; the box's origin turns it back into work-area
  // coordinates.
  function toArea(r) {
    return { x: r.left + box.x, y: r.top + box.y, width: r.width, height: r.height };
  }

  // Everything visible this frame: the pet and its shadow, the status dot, the pill, an open card
  // stack (the shell's own box already holds the deck and a reply bar), the edge chips, and the
  // right-click menu or its submenu. Each is a rectangle in work-area coordinates.
  function visibleRects() {
    const rects = [];
    const drawn = pet.drawnBox();
    if (drawn) rects.push(drawn);
    if (shell) for (const r of shell.boxes()) rects.push(toArea(r));
    if (menu.isOpen) {
      rects.push(toArea(menu.el.getBoundingClientRect()));
      const sub = menu.subPanel();
      if (sub) rects.push(toArea(sub.getBoundingClientRect()));
    }
    return rects;
  }

  // Work the box out again, move #root to it and tell main. One call per frame that can have moved
  // anything: the pet's own frame, and any change to the shell or the menu in between. A display
  // change sets `sendBox`, so the same work-area box is sent again from the pet's next frame: the
  // box stays put but the work area's screen origin moved, so the window still has to move, and it
  // moves after the pet has been rebased and drawn rather than a frame earlier.
  function measure() {
    if (!display.width || !display.height) return;
    const next = V.box(visibleRects(), { x: 0, y: 0, width: display.width, height: display.height });
    if (!next) return;
    const same = next.x === box.x && next.y === box.y && next.width === box.width && next.height === box.height;
    if (same && !sendBox) return;
    sendBox = false;
    box = next;
    root.style.transform = `translate(${-box.x}px, ${-box.y}px)`;
    api.setBox(V.toScreen(box, display));
  }

  // Ask for a measure on the next frame, at most once per frame: the shell and the menu change
  // outside the pet's own loop (a hover shows the pill, a menu opens), and the window has to follow.
  // During the pet's own frame the measure comes straight after the shell has placed itself, so the
  // schedule is skipped then.
  let inFrame = false;
  function scheduleMeasure() {
    if (inFrame || measuring) return;
    measuring = requestAnimationFrame(() => { measuring = 0; measure(); });
  }

  function resizeRoot() {
    root.style.width = display.width + 'px';
    root.style.height = display.height + 'px';
  }

  const pet = new window.PetController(root, {
    setClickable(on) {
      body.classList.toggle('grab', on);
      if (shell) shell.petHover(on); else setClickable(on);
    },
    setAsleep(asleep) { api.setAsleep(asleep); },
    // In hand (#178): the main process moves the window to the pointer's display while it is dragged.
    setHeld(held) { api.setHeld(held); },
    frame() {
      inFrame = true;
      try { if (shell) shell.frame(); measure(); } finally { inFrame = false; }
    },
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
    // to click-through, so forget what main was told: the shell recomputes the pointer right after
    // this call (recheck and update) and the value it sends must reach main even if it is the same
    // one as before (#196).
    replyFocus(on) { if (!on) clickTrack.reset(); api.replyFocus(on); },
    // The shell placed itself (the pill, the deck or the dot moved): the window may have to follow.
    placed() { scheduleMeasure(); },
    // The shell reads window-local rects for its own hit test; this turns them into its coordinates.
    origin() { return { x: box.x, y: box.y }; },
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
    close(reason) { api.menuClose(reason); }, // the main process sends `menu { open: false }` back
    // The menu opens and closes at the pointer and is kept inside the display's work area, not the
    // window (#189); the window's box then grows or shrinks to hold it.
    area() { return { width: display.width, height: display.height }; },
    origin() { return { x: box.x, y: box.y }; },
    home() { return root; }, // the menu draws inside the moved work-area root (#189)
    placed() { scheduleMeasure(); },
  });
  api.on('menu', (m) => {
    if (!m) return;
    // The main process put the window back to click-through; forget what it was told and ask the
    // shell again, so a pointer parked on a pill button makes the window clickable at once rather
    // than waiting for it to move (#196).
    if (!m.open) {
      const was = menu.isOpen;
      menu.close('remote');
      clickTrack.reset();
      if (was) scheduleMeasure(); // the window shrinks back (#189)
      if (shell) shell.resendClickable();
      return;
    }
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

  // The display the pet is laid out on has changed, or its work area has (#189). The work area's
  // size is what #root becomes; its screen origin (`x`, `y`) is what turns the box into screen DIP
  // for setBounds. The pointer comes rebased into the new work area in the same message, so a
  // carried pet (`carry`) keeps following it, a switch (`switch`) only rebases where it is (not a
  // pointer move, so it does not wake a sleeping pet), and the pet places itself at once.
  api.on('display', (d) => {
    if (!d) return;
    display = { x: Number(d.x) || 0, y: Number(d.y) || 0, width: d.width, height: d.height };
    resizeRoot();
    // A carried pet follows the pointer (pet.pointer); any other move only rebases it (placeCursor).
    if (d.cursor) {
      if (d.reason === 'carry') { pet.pointer(d.cursor.x, d.cursor.y); shell.pointer(d.cursor.x, d.cursor.y); }
      else { pet.placeCursor(d.cursor.x, d.cursor.y); shell.pointer(d.cursor.x, d.cursor.y); }
    }
    pet.setBounds(d.width, d.height, d.reason);
    // The work area's screen origin moved, so the same box belongs at a new screen point. The pet's
    // next frame recomputes and sends it against the new display, so nothing lands on the old one.
    sendBox = true;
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
  // the menu is up it owns the pointer: nothing here moves the pet or the shell underneath it. The
  // event's clientX/clientY are window-local; the box's origin turns them into work-area
  // coordinates, which is what the pet, the shell and the menu use (#189).
  window.addEventListener('mousemove', (e) => {
    if (menu.isOpen) return;
    const x = e.clientX + box.x, y = e.clientY + box.y;
    pet.pointer(x, y); shell.pointer(x, y);
  });
  // Right-click on the pet or the open shell opens the menu at the pointer (#28).
  window.addEventListener('contextmenu', (e) => {
    if (menu.isOpen) return;
    const onPet = pet.hover;
    const onShell = shell.el.contains(e.target) && shell.view !== 'none';
    if (!onPet && !onShell) return;
    e.preventDefault();
    api.menu(e.clientX + box.x, e.clientY + box.y);
  });
  // Picking the pet up keeps the pill on screen next to it (#60): the shell follows the pet each
  // frame and its buttons take no clicks until it is put down. The press itself may start on the
  // pet, so only the shell's own press (the pill's buttons) is left alone.
  window.addEventListener('mousedown', (e) => {
    if (menu.isOpen) return; // the menu's own press or an outside press is handled separately
    if (e.button !== 0 || shell.el.contains(e.target)) return; // the pill's own buttons
    pet.pointer(e.clientX + box.x, e.clientY + box.y);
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
