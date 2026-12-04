// The pill and card stack that hang off the pet (see src/shared/overlay-shell.js for the states
// and placement, and design/ for the look). Built with createElement only, never innerHTML.
// The stack slot holds the cards (cards.js), or a short note when there are none. The pill sits
// next to the pet and the stack grows beyond it. The pill shows on hover and while the stack is open;
// at rest only a small status dot near the pet says that a thread is running, waiting or unread
// (#141). Once the pill is up, its bell shows the state: a spinner while working, an amber alert
// while a thread waits on you. That replaces the speech bubble the pet used to draw.
(function () {
  'use strict';
  const L = window.T3OverlayShell;
  const V = window.T3CardView;
  const P = window.T3Presence;
  const C = window.T3ClickState;
  const SVG = 'http://www.w3.org/2000/svg';

  function icon(id) {
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('class', 'icon');
    svg.setAttribute('aria-hidden', 'true');
    const use = document.createElementNS(SVG, 'use');
    use.setAttribute('href', `#i-${id}`);
    svg.appendChild(use);
    return svg;
  }

  function button(label, iconId) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'pill__btn';
    b.setAttribute('aria-label', label);
    b.title = label;
    b.appendChild(icon(iconId));
    return b;
  }

  // A round chip for the deck's edge (design/pet.css): an arrow hint, so the chips read as part of
  // the deck rather than a second pill.
  function chip(label, iconId) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'edge-chip round-btn';
    b.setAttribute('aria-label', label);
    b.title = label;
    b.appendChild(icon(iconId));
    return b;
  }

  const sep = () => {
    const s = document.createElement('span');
    s.className = 'pill__sep';
    s.setAttribute('aria-hidden', 'true');
    return s;
  };

  // Restarts a CSS animation class on an element: remove it, force a style flush, add it back.
  // Re-adding a class does not replay an animation on its own when it is already there.
  function restartAnimation(el, cls) {
    el.classList.remove(cls);
    void el.offsetWidth;
    el.classList.add(cls);
  }

  // Swaps the bell's two stacked icons to a new glyph, cross-fading them (#49). The hidden icon
  // takes the new glyph, then data-flip on the button brings it forward and sends the other back
  // (CSS fades both). Same glyph: both just take it, with no fade.
  function setGlyph(btn, id, state) {
    const href = `#i-${id}`;
    const a = btn.querySelector('.icon:not(.icon--b)');
    const b = btn.querySelector('.icon--b');
    if (!b) { a.querySelector('use').setAttribute('href', href); return; }
    if (state.id === id) { a.querySelector('use').setAttribute('href', href); b.querySelector('use').setAttribute('href', href); return; }
    const back = state.flipped ? a : b;
    back.querySelector('use').setAttribute('href', href);
    const flip = !state.flipped;
    btn.toggleAttribute('data-flip', flip);
    state.id = id; state.flipped = flip;
  }

  const HANDOFF_MS = 2500; // how long a finished live card waits for its completed card
  const HIT_PAD = 8; // the shell's hit box grows by this, so -7px corner badges stay clickable

  // host: { setClickable(on), openApp(), openMenu(), openCard(id), dismissCard(id), openLive(),
  //         stopCard(token), sendFollowUp(token, text, mode), replyFocus(on), placed(),
  //         origin() }. mode is 'queue' or 'steer' from the live card's bar (#125), and absent for a
  //         Reply. `origin()` is the window's box in work-area coordinates: DOM rects are window-local
  //         and the pointer/placement here are work-area coordinates (#189). `placed()` says the
  //         shell moved, so the window's box (which covers the shell) has to be worked out again.
  // pet: the PetController.
  class Shell {
    constructor(root, pet, host) {
      this.pet = pet;
      this.host = host;
      this.state = 'idle';
      this.overPet = false;
      this.overShell = false;
      this.overStack = false; // the pointer is over the pet, pill or cards while the stack is open
      this.keysOn = false; // the card keys are bound right now (updateKeys)
      this.placeTrack = C.placement(); // where place() last put the shell: a move under a parked pointer (#196)
      this.cardSwiping = false; // a card is being dragged sideways (#58)
      this.leaveTimer = 0;
      this.unread = 0;
      this.view = 'none';
      // #101: the cards the shell already had, and when it started watching them. The first list is
      // the baseline, so the runs replayed at start-up never open the stack. `since` is set when the
      // first list arrives: a run that has just finished carries a completedAt after it.
      this.seen = null;
      this.since = 0;
      // #101: the first status is the baseline too. A thread already waiting when the pet starts
      // was not a new event, so it must not open the stack.
      this.statusSeen = false;
      this.list = []; // completed cards from the main process
      this.live = null; // the live card, or null
      this.ending = null; // { live, ids, timer }: a live card waiting to turn into its completed card
      this.held = new Map(); // thread -> { ids, timer }: a finished thread's old cards, hidden until its new one arrives

      this.el = document.createElement('div');
      this.el.className = 't3-shell';
      this.el.dataset.state = 'idle';
      this.el.dataset.view = 'none';
      // The shell fades in and out as one (#150): data-phase is gone, in or out (src/shared/presence.js).
      this.presence = new window.T3Presenter(this.el);

      this.pill = document.createElement('div');
      this.pill.className = 'pill';
      this.pill.setAttribute('role', 'toolbar');
      this.pill.setAttribute('aria-label', 'Pet actions');
      this.openBtn = button('Open T3 Code', 'external-link');
      this.bellBtn = button('Show completed threads', 'bell');
      this.bellBtn.setAttribute('aria-expanded', 'false');
      // A second, stacked icon for the bell, so a status change cross-fades rather than snaps
      // (#49). labelBell swaps their hrefs and which one is shown; CSS fades between them.
      this.bellBtn.setAttribute('data-crossfade', ''); // a second icon is stacked over the first
      this.bellBtn.appendChild(icon('bell')).classList.add('icon--b');
      this.bellState = { id: 'bell', flipped: false };
      this.badge = document.createElement('span');
      this.badge.className = 'pill__badge';
      this.badge.setAttribute('aria-hidden', 'true');
      this.badge.hidden = true;
      this.bellBtn.appendChild(this.badge);
      this.gearBtn = button('Settings', 'settings');
      this.pill.append(this.openBtn, sep(), this.bellBtn, sep(), this.gearBtn);

      // Card arrows and "n / total" hang off the front card's edge in two round chips, never in the
      // pill (#61): the pill keeps one width, so the bell stays exactly where it was with the stack
      // open or closed. The chips are vertically centred on the front card's right edge, or its
      // left when the screen edge leaves no room there (chipSide). Hidden for fewer than two cards.
      this.chips = document.createElement('div');
      this.chips.className = 'edge';
      this.chips.setAttribute('role', 'group');
      this.chips.setAttribute('aria-label', 'Browse completed threads');
      this.prevBtn = chip('Previous card', 'arrow-up');
      this.keysLive = document.createElement('span');
      this.keysLive.className = 'edge__live';
      this.keysLive.setAttribute('aria-hidden', 'true');
      this.count = document.createElement('span');
      this.count.className = 'edge__count';
      this.count.setAttribute('aria-live', 'polite');
      this.nextBtn = chip('Next card', 'arrow-down');
      this.chips.append(this.prevBtn, this.keysLive, this.count, this.nextBtn);
      this.chips.hidden = true;

      this.stack = document.createElement('div');
      this.stack.className = 't3-shell__stack';
      this.empty = document.createElement('p');
      this.empty.className = 't3-shell__empty';
      this.empty.textContent = 'No completed threads yet';
      this.stack.appendChild(this.empty);
      this.stack.dataset.empty = '';
      this.cards = new window.T3CardStack(this.stack, {
        open: (id) => {
          if (id !== V.LIVE_ID) this.host.openCard(id);
          else if (this.cards.front && this.cards.front.thread) this.host.openLive();
        },
        dismiss: (id) => this.host.dismissCard(id),
        stop: (token) => this.host.stopCard(token),
        send: (token, text, mode) => this.host.sendFollowUp(token, text, mode),
        // The follow-up bar went up or down (#137): the window must be focusable while it is up.
        replyFocus: (on) => this.replyFocus(on),
        // A card being swiped (#58) can take the pointer past the shell's edge; while it is, the
        // window stays clickable so the release still reaches it (see pointer()).
        drag: (on) => this.cardDrag(on),
        changed: () => {
          const empty = this.cards.length === 0;
          this.empty.hidden = !empty;
          this.stack.toggleAttribute('data-empty', empty);
          this.renderNav();
          this.place();
        },
      });

      // The deck is one animated row (#49) that holds the cards and the chips that hang off the
      // deck's edge (#61): display: none while closed, so it takes no layout, and shell.css fades
      // and lifts it in and out with transform and opacity only. `.stack` is the cards' box (its
      // width is the card width); `.edge` is positioned just beyond it, vertically centred.
      this.deck = document.createElement('div');
      this.deck.className = 't3-shell__deck';
      this.deck.append(this.stack, this.chips);

      // The pill sits in a wrapper that fades and scales (#150): the pill's own transform is the sideways
      // placement written each frame (pillShift), so the animation lives one element out.
      this.pillWrap = document.createElement('div');
      this.pillWrap.className = 't3-shell__pill';
      this.pillWrap.appendChild(this.pill);
      // The deck fades in and out the same way (#102). It is display: none only once it has finished
      // fading, so the shell is placed again then (above the pet its top follows its height).
      this.deckPres = new window.T3Presenter(this.deck, () => this.place());
      this.el.append(this.pillWrap, this.deck); // pill first: next to the pet (column-reverse above it)
      root.appendChild(this.el);

      // The status dot (#141): what shows at rest instead of the pill. It lives in the root, not in
      // the shell, because the shell is display: none at rest. It takes no pointer events and is
      // hidden from assistive tech (aria-hidden): its meaning is the stage's aria-label.
      this.dot = document.createElement('span');
      this.dot.className = 't3-dot';
      this.dot.setAttribute('aria-hidden', 'true');
      root.appendChild(this.dot);
      this.dotKey = ''; // kind and pulse as last drawn, so a frame that changes nothing writes nothing
      this.dotOn = false;
      this.stageLabel = '';

      this.openBtn.addEventListener('click', () => this.host.openApp());
      this.bellBtn.addEventListener('click', () => this.set('toggle'));
      this.gearBtn.addEventListener('click', () => this.host.openMenu());
      this.prevBtn.addEventListener('click', () => this.cards.step(-1));
      this.nextBtn.addEventListener('click', () => this.cards.step(1));
      // Keys arrive from the main process only while the pointer is over the open shell (see
      // setKeys), so they cannot reach another app. They act on the front card, like its x and
      // its body. The key-to-action map lives in src/shared/keymap.js; nothing here names a key.
      this.host.onKey((action) => this.key(action));
      // Scrolling anywhere over the open shell steps through the cards; down goes to older ones.
      const wheel = V.wheelStepper();
      this.el.addEventListener('wheel', (e) => {
        if (this.state !== 'expanded' || this.cards.length < 2) return;
        const d = wheel(e.deltaY, e.deltaMode, e.timeStamp);
        if (d) this.cards.step(d);
      }, { passive: true });
    }

    // ---- inputs ------------------------------------------------------------------------
    petHover(on) { this.overPet = !!on; this.update(); }

    pointer(x, y) {
      this.lastPt = { x, y }; // so recheck() can ask again without the pointer moving
      // A swipe can carry the pointer off the shell; the window must stay clickable for the
      // release, so the shell keeps the leave timer from firing and does not close mid-drag (#58).
      if (this.cardSwiping) return;
      if (!this.presence.takesPointer) { this.overShell = false; this.overStack = false; this.updateKeys(); return; }
      const over = this.overShellAt(x, y);
      if (over !== this.overShell) { this.overShell = over; this.update(); }
      // The keys are live only over the open stack (pet, pill or cards), never over the bare pill.
      const overStack = this.state === 'expanded' && (this.overShell || this.overPet);
      if (overStack !== this.overStack) { this.overStack = overStack; this.updateKeys(); }
    }

    // The pointer has not moved, but something under it has just started to hide, which the pointer
    // alone would not report until it next moved (the cursor poll only sends changes). Ask again, so a
    // fading element stops taking the pointer from the moment it starts to hide (#150).
    recheck() {
      if (this.lastPt) this.pointer(this.lastPt.x, this.lastPt.y);
    }

    // The rule for what the window should take: the pointer over the pet, or over the shell while
    // the shell takes the pointer at all (src/shared/click-state.js, shared with the tests).
    clickWant() {
      return C.wanted({ overPet: this.overPet, overShell: this.overShell, takesPointer: this.presence.takesPointer });
    }

    // Ask again whether the window should take clicks and tell the host whatever the answer is
    // (#196). The main process puts the window back to click-through on its own when the menu closes
    // or the follow-up bar goes, and the pointer does not move then, so a pointer resting on a pill
    // button used to leave the window click-through: hover and tooltips worked, clicks fell through.
    // The pet's hover is recomputed too, since it has the same send-only-on-change guard.
    resendClickable() {
      if (this.lastPt) this.overShell = this.overShellAt(this.lastPt.x, this.lastPt.y);
      if (this.pet.resendHover) this.overPet = this.pet.resendHover();
      this.update(); // the state, the hold and the click flag, from the pointer as it stands
    }

    // A card is being dragged sideways (#58). While it is, the window stays clickable (the pointer
    // can leave the shell) and the shell does not time out and close: the pet never starts chasing.
    cardDrag(on) {
      if (on === this.cardSwiping) return;
      this.cardSwiping = !!on;
      // CSS: while a card is dragged, the edge chips take no pointer, so a right swipe released over
      // a chip does not click it and a card dragged under a chip is not mistaken for the chip (#58).
      this.el.dataset.swiping = on ? 'on' : 'off';
      if (on) {
        clearTimeout(this.leaveTimer); this.leaveTimer = 0;
        this.syncHold();
        this.overStack = false; this.updateKeys(); // the keys step cards; not while one is dragged
        this.host.setClickable(true);
      } else {
        this.syncHold();
        this.overStack = this.state === 'expanded' && (this.overPet || this.overShell);
        this.updateKeys();
        this.host.setClickable(this.clickWant());
      }
    }

    // Tell the main process whether the card keys should exist right now. It binds them as global
    // shortcuts while they are on and releases them off, which is what keeps other apps' keys.
    updateKeys() {
      // Not while the follow-up bar is up: Enter, Delete and the arrows must reach its input, not be
      // taken as global shortcuts (#137).
      const on = this.overStack && !this.pet.drag && !this.cards.barOn;
      if (on === this.keysOn) return;
      this.keysOn = on;
      this.el.dataset.keys = on ? 'on' : 'off';
      this.host.setKeysActive(on);
    }

    // One of the shared actions (src/shared/keymap.js), from a key while it is live. Up and Down
    // move; open and settle act on the front card, and card-view.js keyEffect decides what that
    // means (open the thread, or dismiss like the x), so the keyspace matches clicking.
    key(action) {
      if (!this.keysOn) return;
      if (action === 'prev') return this.cards.step(-1);
      if (action === 'next') return this.cards.step(1);
      const effect = V.keyEffect(action, this.cards.front);
      if (effect === 'live') this.host.openLive();
      else if (effect === 'open') this.cards.host.open(this.cards.front.id);
      else if (effect === 'settle') this.cards.dismiss(this.cards.cur);
    }

    // The follow-up bar went up or down (#137). Up: the main process makes the window focusable and
    // focused and the card keys step aside. Down: it gives both back, and the pointer is looked at
    // again so the window is clickable only if the pointer is over the pet or the shell.
    replyFocus(on) {
      this.host.replyFocus(on);
      this.recheck(); // a bar that is fading out no longer counts as under the pointer (#150)
      this.updateKeys();
      this.syncHold(); // typing with the pointer elsewhere must not let the pet walk off with the bar
      if (!on) this.update();
    }

    // Whether the live socket is connected (#25): Stop and the follow-up bar exist only then.
    setCanCommand(on) { this.cards.setCanCommand(on); }

    // A command's outcome (#25), from the main process: clear Stop's busy state, or put a failed
    // follow-up bar back with its error.
    commandResult(res) { this.cards.commandResult(res); }

    // list: cards from the main process, newest first. The badge counts the unread ones.
    setCards(list) {
      this.list = list;
      const e = this.ending;
      if (e && list.some((c) => c.thread === e.live.thread && !e.ids.has(c.id))) this.endHandoff(); // it arrived
      for (const [thread, h] of this.held) {
        if (list.some((c) => c.thread === thread && !h.ids.has(c.id))) this.release(thread);
      }
      this.setUnread(list.filter((c) => !c.read).length);
      // #101: a thread that has just completed or failed opens the stack, with its card in front.
      // The first list is only the baseline: what was there at start-up is not news.
      const fresh = this.seen ? L.newCardId(this.seen, list, this.since) : null;
      this.seen = new Set(list.map((c) => c.id));
      if (!this.since) this.since = Date.now();
      this.refresh();
      if (fresh) this.wake(fresh);
    }

    // #101: open the stack on an important update, with the card `id` at the front (null: the live
    // card, which leads the deck). The user can still close it with the bell, and it stays closed
    // until the next such update.
    wake(id) {
      this.cards.focus(id);
      this.set('wake');
      this.update();
    }

    // live: { state, title, more, thread } or null, from the status.
    setLive(live) {
      const prev = this.live;
      this.live = live || null;
      // A thread that stopped running keeps its old card hidden until its new card arrives, so the
      // previous turn does not flash back in between (the status usually lands before the card).
      const now = new Set(this.live ? [this.live.thread, ...(this.live.threads || [])] : []);
      for (const t of prev ? [prev.thread, ...(prev.threads || [])] : []) {
        if (!t || now.has(t) || this.held.has(t)) continue;
        const ids = new Set(this.list.filter((c) => c.thread === t).map((c) => c.id));
        if (ids.size) this.held.set(t, { ids, timer: setTimeout(() => { this.release(t); this.refresh(); }, HANDOFF_MS) });
      }
      for (const t of now) this.release(t); // running again: hidden as an active thread instead
      if (this.live) this.endHandoff();
      else if (prev && prev.thread && !this.ending) {
        // The run finished: keep its card up until the completed card arrives, so one turns into
        // the other in place (cards.js) rather than one leaving and another arriving.
        const ids = new Set(this.list.filter((c) => c.thread === prev.thread).map((c) => c.id));
        this.ending = { live: prev, ids, timer: setTimeout(() => { this.ending = null; this.refresh(); }, HANDOFF_MS) };
      }
      this.labelBell();
      this.refresh();
      // #101: a thread that has just started waiting on you opens the stack; a working one never
      // does. The first status is the baseline: a thread already waiting at start-up is not news.
      if (this.statusSeen && L.liveStartedWaiting(prev, this.live)) this.wake(null);
      this.statusSeen = true;
    }

    endHandoff() {
      if (!this.ending) return;
      clearTimeout(this.ending.timer);
      this.ending = null;
    }

    release(thread) {
      const h = this.held.get(thread);
      if (!h) return;
      clearTimeout(h.timer);
      this.held.delete(thread);
    }

    refresh() {
      // While a finished live card waits for its completed card, only its own thread stays hidden.
      const live = this.live || (this.ending && { ...this.ending.live, threads: [] });
      const held = new Set();
      for (const h of this.held.values()) for (const id of h.ids) held.add(id);
      this.cards.set(V.withLive(this.list, live, held));
      this.updateView();
    }

    // The badge appears and disappears on its own (pet.css animates the scale and fade off its
    // hidden attribute, #49). A count change while it is up replays a small pop, so a new
    // completion is noticed without the number quietly changing.
    setUnread(n) {
      const before = this.unread;
      this.unread = Math.max(0, n | 0);
      this.badge.textContent = this.unread > 99 ? '99+' : String(this.unread);
      this.badge.hidden = this.unread === 0;
      if (this.unread && before) restartAnimation(this.badge, 'is-bumping');
      this.labelBell();
    }

    // The pet calls this after each frame it draws, so the shell follows it while it settles.
    frame() {
      this.updateView();
      // A fading pill still follows the pet until it is gone (#150), and the dot that takes over
      // follows it from its first frame, so neither lags while the other fades.
      if (this.presence.rendered) this.place();
      if (this.dotOn) this.placeDot();
    }

    // The shell's own boxes, for the window's box (#189), in window-local rects (overlay.js turns
    // them back into work-area coordinates with the box's origin). Only what is painted counts: the
    // pill while shown, the deck (with a reply bar) while laid out, the chips while they hang off
    // it, and the dot while on. The shell is display: none at rest, so a gone element adds nothing.
    boxes() {
      const out = [];
      if (this.presence.rendered) {
        out.push(this.el.getBoundingClientRect());
        // The chips are placed outside the deck's box (they never widen it, #61), so the shell's own
        // rectangle does not hold them.
        if (this.view === 'deck' && !this.chips.hidden) out.push(this.chips.getBoundingClientRect());
      }
      if (this.dotOn) out.push(this.dot.getBoundingClientRect());
      return out;
    }

    // ---- internals ---------------------------------------------------------------------
    // The pointer decides only the pill's hover and whether the shell takes clicks (#101). It never
    // opens or closes the stack: see nextState. While the stack is open the pet is on hold, so it
    // neither moves away under the pointer nor chases the cursor.
    update() {
      const over = this.overPet || this.overShell;
      if (this.pet.drag) {
        // Being carried (#60): the stack folds to the pill while the pet is in the air, and comes
        // back as it was when it is put down. The state is left alone (view() shows only the pill
        // while carrying), so an open stack is still open afterwards. No keys while carried.
        this.overStack = false; this.updateKeys();
      } else if (over) {
        clearTimeout(this.leaveTimer); this.leaveTimer = 0;
        this.set('enter');
      } else if (this.leaveTimer || this.state === 'hovered') {
        // Leaving folds a hovered pill away, after a grace period so the pointer can cross the gap
        // between the pet and the pill. An open stack stays open: the user opened it, so only the
        // bell (or an important update's own state) changes that (#101).
        if (!this.leaveTimer) this.leaveTimer = setTimeout(() => { this.leaveTimer = 0; this.set('leave'); }, L.LEAVE_MS);
      }
      this.host.setClickable(this.clickWant());
      this.syncHold();
    }

    // The pet stands still for the pill and stack only while the user is on them (#138); see
    // holdsPet. An open stack with the pointer elsewhere leaves the pet free to follow the cursor.
    syncHold() {
      const hold = L.holdsPet({ state: this.state, overPet: this.overPet, overShell: this.overShell, swiping: this.cardSwiping, replying: this.cards.barOn });
      if (hold !== this.pet.hold) this.pet.setHold(hold);
    }

    // What the status dot (and the stage's aria-label) should say: from the live card's state, which
    // is still 'working' during the short handoff after a run ends, and the unread count.
    dotModel() {
      const live = this.live ? this.live.state : this.ending ? 'working' : '';
      return L.restDot({ live, unread: this.unread });
    }

    set(event) {
      const next = L.nextState(this.state, event);
      if (next === this.state) return;
      this.state = next;
      if (next === 'idle') {
        this.overShell = false;
        clearTimeout(this.leaveTimer); this.leaveTimer = 0;
      }
      this.el.dataset.state = next;
      this.bellBtn.setAttribute('aria-expanded', String(next === 'expanded'));
      this.labelBell();
      this.syncHold();
      this.updateView();
      this.place();
      // Opening or closing the stack, or hiding the shell, changes whether keys are live: the
      // pointer has to be over the open stack, not the bare pill.
      this.overStack = next === 'expanded' && (this.overPet || this.overShell);
      this.updateKeys();
    }

    // What shows follows from the state and dragging; at rest only the status dot shows (#141).
    // The deck (the cards, with the chips beside them) is one row; shell.css fades and lifts it in
    // and out with transform and opacity only (#49). The pill fades and scales from the pet (#150),
    // and takes the pointer from the moment it is up and loses it from the moment it starts to hide.
    updateView() {
      const drag = !!this.pet.drag;
      const view = L.view(this.state, { drag });
      this.el.dataset.drag = drag ? 'on' : 'off'; // CSS: the pill takes no clicks while carried
      this.syncDot(view);
      if (view === this.view) return;
      this.view = view;
      this.el.dataset.view = view;
      this.cards.setShown(view === 'deck'); // folding the stack closes the follow-up bar (#137)
      // Fade the shell in or out (#150). From this line a hiding shell takes no pointer, so what is
      // only fading out never blocks click-through; it is still placed (frame) until it is gone.
      this.presence.set(view !== 'none');
      this.deckPres.set(view === 'deck');
      if (view === 'none') { this.overShell = false; this.overStack = false; this.updateKeys(); }
      this.host.setClickable(this.clickWant());
      this.place();
      this.recheck(); // a deck that has just started to close no longer counts as under a parked pointer (#102)
    }

    // The status dot (#141): shown only at rest (no pill, no deck) and only when there is something
    // to say. The stage carries the meaning in its aria-label, at rest or not, so a screen reader
    // can always ask the pet how things stand. Writes only when something changed: this runs per frame.
    syncDot(view) {
      const m = this.dotModel();
      const label = m ? m.label : '';
      if (label !== this.stageLabel) {
        this.stageLabel = label;
        if (label) { this.pet.stage.setAttribute('role', 'img'); this.pet.stage.setAttribute('aria-label', `T3 Pet: ${label}`); }
        else { this.pet.stage.removeAttribute('role'); this.pet.stage.removeAttribute('aria-label'); }
      }
      const on = !!m && view === 'none';
      const key = on ? `${m.kind}${m.pulse ? ' pulse' : ''}` : '';
      if (on !== this.dotOn) {
        this.dotOn = on;
        this.dot.dataset.on = on ? 'true' : 'false';
        if (on) this.placeDot();
        this.host.placed && this.host.placed(); // the dot appeared or went: the box changes (#189)
      }
      if (key === this.dotKey) return;
      this.dotKey = key;
      if (on) { this.dot.dataset.kind = m.kind; this.dot.dataset.pulse = m.pulse ? 'on' : 'off'; }
    }

    // Just above the pet's head, centred on it, and never off the top of the work area. It follows
    // the pet's steady box, so it does not jump while the pet hops in an animation.
    placeDot() {
      const b = this.pet.petBox(true);
      const size = this.dot.offsetWidth || 10;
      const x = (b.l + b.r) / 2 - size / 2;
      const y = Math.max(2, b.t - size - 6);
      this.dot.style.transform = `translate3d(${Math.round(x)}px,${Math.round(y)}px,0)`;
    }

    // The pet was put down (#60). The state was left alone while it was carried, so an open stack
    // is still open (view() shows it again); a hovered pill comes back if the pointer is still on
    // the pet, and the pointer away otherwise starts the normal leave timer.
    dragEnd() { this.update(); }

    // The bell doubles as the status light: an amber alert while a thread waits on you, a spinner
    // while one is working, else the bell. Open, it is a chevron. The unread badge stays on top.
    // The icon cross-fades to the new one (#49): whichever is showing goes to the back, gets the
    // new glyph, and fades in over the other.
    labelBell() {
      const open = this.state === 'expanded';
      const live = this.live ? this.live.state : '';
      const unread = this.unread ? `${this.unread} unread` : '';
      const about = this.live && this.live.title ? `: ${this.live.title}` : '';
      const label = open ? 'Hide threads'
        : live === 'waiting' ? `Needs your input${about}${unread ? `. ${unread}` : ''}`
        : live === 'working' ? `Working${about}${unread ? `. ${unread}` : ''}`
        : this.unread ? `Show ${this.unread} completed thread${this.unread === 1 ? '' : 's'}` : 'Show completed threads';
      this.bellBtn.setAttribute('aria-label', label);
      this.bellBtn.title = label;
      this.bellBtn.dataset.live = open ? '' : live;
      // The chevron points the way the stack folds: towards the pill.
      const id = open ? (this.el.dataset.side === 'above' ? 'chevron-down' : 'chevron-up')
        : live === 'waiting' ? 'circle-alert' : live === 'working' ? 'loader-circle' : 'bell';
      setGlyph(this.bellBtn, id, this.bellState);
    }

    renderNav() {
      const n = this.cards.length;
      const cur = this.cards.cur;
      const front = this.cards.front;
      this.chips.hidden = n < 2;
      this.count.textContent = `${cur + 1} / ${n}`;
      const what = front && (front.live ? (front.state === 'waiting' ? 'needs your input' : 'working') : front.status);
      if (front) this.count.setAttribute('aria-label', `Card ${cur + 1} of ${n}: ${front.title || 'untitled'}, ${what}`);
      this.prevBtn.disabled = cur <= 0;
      this.nextBtn.disabled = cur >= n - 1;
    }

    place() {
      if (!this.presence.rendered) return;
      const box = this.pet.petBox(true);
      const width = this.el.offsetWidth;
      const height = this.el.offsetHeight;
      const p = L.place({
        box, w: this.pet.w, h: this.pet.h,
        width, height, reserve: this.reserve(),
      });
      if (this.el.dataset.side !== p.side) { this.el.dataset.side = p.side; this.labelBell(); }
      // The follow-up bar goes on the outer side of the front card (#137).
      const barEdge = L.replyBarEdge(p.side);
      if (this.stack.dataset.bar !== barEdge) this.stack.dataset.bar = barEdge;
      this.el.style.transform = `translate3d(${Math.round(p.left)}px,${Math.round(p.top)}px,0)`;
      // Keep the pill where its own placement puts it, however wide the deck makes the shell, so
      // opening the stack never moves its buttons, even at a screen edge (#61).
      const shift = L.pillShift({ box, w: this.pet.w, left: p.left, width, pillWidth: this.pill.offsetWidth });
      this.pill.style.transform = shift ? `translate3d(${Math.round(shift)}px,0,0)` : '';
      // The chips hang off the deck's right edge, or its left when the screen edge leaves no room,
      // so they stay on screen near either edge (#61). They sit outside the deck's box, so they add
      // nothing to the shell's size and the placement above stands; only their side is chosen here.
      // `foot` is the group's own width plus its gap to the deck: a two-digit count is wider than a
      // chip, and the group then needs that much more room than a bare chip would.
      const foot = this.chips.hidden ? L.CHIP : this.chips.offsetWidth + L.GAP_CHIP;
      const side = L.chipSide({ left: p.left, width, w: this.pet.w, chip: foot });
      if (this.chips.dataset.side !== side) this.chips.dataset.side = side;
      // The shell moved (with the pet, or on its own): the window's box has to cover it (#189).
      this.host.placed && this.host.placed();
      // The shell can move under a pointer that stands still, and an open stack stays open while the
      // pet walks away, so the pointer can end up off the shell (or on it) with no pointer move to
      // say so (#196; the window now moves with the shell since #189, so this matters more). Only a
      // move is looked at, and the test uses the rectangle just computed: no extra layout read.
      const at = { left: Math.round(p.left), top: Math.round(p.top), width, height };
      if (this.placeTrack.moved(at) && this.lastPt && !this.cardSwiping) {
        const rect = { left: at.left, top: at.top, right: at.left + width, bottom: at.top + height };
        const near = this.presence.takesPointer && L.contains(rect, this.lastPt.x, this.lastPt.y, HIT_PAD);
        if (near !== this.overShell) this.recheck(); // the full test (chips included) has the last word
      }
    }

    // The pointer is over the shell when it is over the shell's box (pad 8 so -7px corner badges
    // like dismiss and reply stay clickable) or, while the stack is open, over the chips, which
    // hang outside that box (#61, #119). The pointer is in work-area coordinates, and a DOM rect is
    // window-local, so the box's origin is added back (#189).
    overShellAt(x, y) {
      const o = this.host.origin ? this.host.origin() : { x: 0, y: 0 };
      const at = (r) => ({ left: r.left + o.x, right: r.right + o.x, top: r.top + o.y, bottom: r.bottom + o.y });
      // A deck or a follow-up bar that is fading out is still laid out but takes no pointer (#102,
      // #150), so the box shrinks back to what is left while it goes (see P.hitBox).
      const deckPhase = this.deckPres.phase, barPhase = this.cards.barPhase;
      const fading = deckPhase === 'out' || barPhase === 'out';
      const rect = P.hitBox({
        shell: at(this.el.getBoundingClientRect()),
        pill: fading ? at(this.pill.getBoundingClientRect()) : null,
        stack: barPhase === 'out' ? at(this.cards.root.getBoundingClientRect()) : null,
        deckPhase, barPhase, edge: this.stack.dataset.bar,
      });
      if (L.contains(rect, x, y, HIT_PAD)) return true;
      return this.view === 'deck' && !this.chips.hidden && L.contains(at(this.chips.getBoundingClientRect()), x, y, 4);
    }

    // Height when expanded: the pill, one gap, then the deck (front card plus the peeking edges
    // behind it, or the follow-up bar if that is taller, which is always reserved so opening it
    // does not move anything, #137). The chips sit beside the front card, inside its height, so
    // they add nothing (#61).
    reserve() {
      const css = getComputedStyle(this.el);
      const num = (name, fallback) => parseFloat(css.getPropertyValue(name)) || fallback;
      const gap = parseFloat(css.rowGap) || 4;
      return L.reserveHeight({
        pill: num('--pill-height', 38),
        gap,
        card: num('--card-height', 64),
        step: num('--stack-step-y', 7),
        bar: num('--reply-bar-height', 36),
      });
    }
  }

  window.T3Shell = Shell;
})();
