// The completed-thread card stack, ported from the demo in design/pet-ui.html. Cards are built
// with createElement and textContent only, so thread text is never parsed as HTML. The main
// process owns the list; this draws it and reports clicks by run id.
(function () {
  'use strict';
  const V = window.T3CardView;
  const SVG = 'http://www.w3.org/2000/svg';
  const TICK_MS = 30 * 1000; // how often relative times refresh

  function mk(tag, cls, text) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  }
  function icon(id, cls) {
    const s = document.createElementNS(SVG, 'svg');
    s.setAttribute('class', cls ? `icon ${cls}` : 'icon');
    s.setAttribute('aria-hidden', 'true');
    const u = document.createElementNS(SVG, 'use');
    u.setAttribute('href', `#i-${id}`);
    s.appendChild(u);
    return s;
  }

  // Swipe feel (#58). The thresholds live in card-view.js (SWIPE_DISMISS_PX, SWIPE_FLICK_PX_PER_MS)
  // so the outcome is testable without Electron; here are the feel-only values. The card follows
  // the pointer with a little resistance past the threshold; a short drag springs back.
  const SWIPE_AXIS_PX = 6; // sideways travel before a press counts as a swipe, not a click
  const SWIPE_Y_SLOP = 14; // more vertical travel than sideways, and it is not a sideways swipe
  const SWIPE_RESIST = 0.35; // how much the card still follows past the threshold

  // host: { open(id), dismiss(id), drag(on), changed() } — changed() after the front card, the
  // count or the stack's size may have moved. drag(on) tells the shell a sideways swipe has
  // started or ended, so the window stays clickable and the shell does not close mid-gesture. The
  // arrows and "n / total" live in the browse bar (shell.js), which reads `cur`, `length` and
  // `front` and calls `go` or `step`.
  class CardStack {
    constructor(slot, host) {
      this.host = host;
      this.cards = []; // { id, el, data }
      this.cur = 0;
      this.swipe = null; // { id, el, x0, y0, x, drag } while a card is dragged sideways

      this.root = mk('div', 'stack');
      this.root.setAttribute('role', 'list');
      this.root.setAttribute('aria-label', 'Threads');
      slot.append(this.root);

      this.root.addEventListener('click', (e) => {
        // A swipe that dismissed (or snapped back) a card must not also open it.
        if (this.suppressClick) { this.suppressClick = false; e.stopPropagation(); return; }
        const el = e.target.closest('.card');
        const i = this.cards.findIndex((c) => c.el === el);
        if (i < 0) return;
        if (e.target.closest('.card__dismiss')) this.dismiss(i);
        else if (i === this.cur) this.host.open(this.cards[i].id);
        else if (i > this.cur) this.go(i); // a card peeking out behind comes to the front
      });
      // Swipe (#58): press the front card, drag sideways past a threshold to dismiss it, the same
      // as its x; a short drag snaps it back. Uses pointer events so the mouse works. The drag never
      // moves the pet: the shell keeps the window clickable and the pet is put on hold (Shell.cardDrag).
      this.root.addEventListener('pointerdown', (e) => this.swipeDown(e));
      window.addEventListener('pointermove', (e) => this.swipeMove(e));
      window.addEventListener('pointerup', (e) => this.swipeUp(e));
      window.addEventListener('pointercancel', (e) => this.swipeUp(e));
      setInterval(() => this.tick(), TICK_MS);
    }

    get length() { return this.cards.length; }
    get front() { return this.cards[this.cur] ? this.cards[this.cur].data : null; }

    // list: [{ id, title, status, completedAt, snippet, read, thread }], newest first, with an
    // optional live card in front ({ id: 'live', live: true, state, title, more, thread }; see
    // T3CardView.withLive).
    set(list) {
      const oldIds = this.cards.map((c) => c.id);
      const byId = new Map(this.cards.map((c) => [c.id, c]));
      const first = this.cards.length === 0;
      // The live card turns into its thread's completed card in place: when it goes and a new card
      // for the same thread arrives, that card takes over the live card's element.
      const was = byId.get(V.LIVE_ID);
      if (was && was.data.thread && !list.some((d) => d.id === V.LIVE_ID && d.thread === was.data.thread)) {
        const done = list.find((d) => !d.live && d.thread === was.data.thread && !byId.has(d.id));
        if (done) { byId.delete(V.LIVE_ID); byId.set(done.id, was); was.id = done.id; }
      }
      const next = list.map((data) => {
        const have = byId.get(data.id);
        if (have) {
          byId.delete(data.id);
          if (JSON.stringify(have.data) !== JSON.stringify(data)) this.fill(have.el, data);
          have.data = data;
          return have;
        }
        const el = this.make(data);
        if (!first) el.dataset.d = 'enter';
        return { id: data.id, el, data };
      });
      for (const gone of byId.values()) this.leave(gone.el);
      this.cur = V.keepFront(oldIds, next.map((c) => c.id), this.cur);
      this.cards = next;
      // A new card arriving goes to the front, so it is seen.
      if (next.length && !oldIds.includes(next[0].id) && !first) this.cur = 0;
      for (const c of next) if (!c.el.isConnected) this.root.appendChild(c.el);
      void this.root.offsetWidth; // commit the entering state before animating to the real one
      this.render();
    }

    make(t) {
      const li = mk('div', 'card');
      li.setAttribute('role', 'listitem');
      this.fill(li, t);
      return li;
    }

    // (Re)builds a card's contents, so one element can change from live to completed in place.
    fill(li, t) {
      const live = !!t.live;
      const failed = !live && t.status === 'failed';
      const waiting = live && t.state === 'waiting';
      li.dataset.status = live ? (waiting ? 'waiting' : 'working') : failed ? 'failed' : 'done';
      li.toggleAttribute('data-live', live);
      // A forced state from the tray has no thread: nothing to open.
      if (live && !t.thread) li.setAttribute('aria-disabled', 'true'); else li.removeAttribute('aria-disabled');

      const main = mk('button', 'card__main');
      main.type = 'button';
      const label = live ? (waiting ? 'Needs your input' : 'Working') : failed ? 'Failed' : 'Completed';
      const st = icon(live ? (waiting ? 'circle-alert' : 'loader-circle') : failed ? 'circle-x' : 'circle-check', 'card__status');
      st.setAttribute('aria-hidden', 'true'); // the status is spoken through the hidden span below
      // Screen-reader text (#30): the status icon's aria-label sat on a span with no role, so only
      // "2 / 4" was announced. A hidden span inside the card's button carries the status as a word;
      // the title and snippet are already visible text inside the same button, so they are not
      // repeated here, and the visible status word and "Open" are aria-hidden to avoid saying them
      // twice.
      const sr = mk('span', 'visually-hidden', label);
      const body = mk('span', 'card__body');
      const line = mk('span', 'card__line');
      // Title, then a status word (live) or red label (failed), then the snippet, flowing over up
      // to two lines. Provider and project are not in the data yet, so there is no meta line.
      if (t.title) line.append(mk('span', 'card__title', t.title), document.createTextNode(' '));
      if (live) {
        const word = mk('span', 'is-live', waiting ? 'Needs your input' : 'Working…');
        word.setAttribute('aria-hidden', 'true'); // the hidden span already says it
        line.append(word);
        if (t.subagents) line.append(mk('span', 'is-more', `${t.subagents} subagent${t.subagents === 1 ? '' : 's'}`));
        if (t.more) line.append(mk('span', 'is-more', `+${t.more} more`));
      } else if (failed) {
        const tag = mk('span', 'is-failed', 'Failed');
        tag.setAttribute('aria-hidden', 'true');
        line.append(tag);
      }
      if (!live && t.snippet) line.append(mk('span', 'card__snippet', t.snippet));
      body.append(line);
      const end = mk('span', 'card__end');
      const open = mk('span', 'card__open', 'Open ');
      open.setAttribute('aria-hidden', 'true'); // decorative affordance; the button's text covers it
      open.append(icon('arrow-up-right'));
      end.append(mk('span', 'card__time', live ? '' : V.relTime(t.completedAt, Date.now())), open);
      main.append(sr, st, body, end);
      li.replaceChildren(main);
      if (!live) { // live cards go away by themselves
        const dis = mk('button', 'card__dismiss');
        dis.type = 'button';
        dis.setAttribute('aria-label', `Dismiss ${t.title}`);
        dis.append(icon('x'));
        li.append(dis);
      }
    }

    render() {
      this.cards.forEach((c, i) => {
        c.el.dataset.d = V.depth(i, this.cur);
        const front = i === this.cur;
        c.el.setAttribute('aria-hidden', front ? 'false' : 'true');
        for (const b of c.el.querySelectorAll('button')) b.tabIndex = front ? 0 : -1;
      });
      this.host.changed();
    }

    // Down (d = +1) to the older cards, Up (d = -1) back to newer. The ends stop; see V.stepIndex.
    step(d) { this.go(V.stepIndex(this.cur, d, this.cards.length)); }

    go(i) {
      const n = this.cards.length;
      if (!n) return;
      const to = Math.max(0, Math.min(n - 1, i));
      if (to === this.cur) return;
      this.cur = to;
      this.render();
    }

    // Removed straight away here; the main process confirms with a new list.
    dismiss(i) {
      const [c] = this.cards.splice(i, 1);
      if (!c) return;
      if (i < this.cur) this.cur -= 1;
      this.cur = Math.max(0, Math.min(this.cur, this.cards.length - 1));
      this.leave(c.el);
      this.render();
      this.host.dismiss(c.id);
    }

    leave(el) {
      el.dataset.d = 'leaving';
      el.querySelector('.card__main').tabIndex = -1;
      setTimeout(() => el.remove(), 300);
    }

    // ---- swipe to dismiss (#58) ------------------------------------------------------------
    // Only the front card, and not a live one (it has no x and goes by itself). a press starts a
    // candidate; the first sideways move past SWIPE_AXIS_PX promotes it to a real swipe (and tells
    // the shell so the window stays clickable and the pet is held). Moving the card never moves the
    // pet, and the shell's own drag from the pet never reaches here (this is a pointerdown on a card,
    // and the pet is not under the pointer while the shell is up).
    swipeDown(e) {
      if (this.swipe || e.button !== 0) return;
      this.suppressClick = false; // a fresh press starts clean; a stale flag never eats a real click
      const el = e.target.closest('.card');
      if (!el) return;
      const i = this.cards.findIndex((c) => c.el === el);
      if (i !== this.cur) return; // only the front card; back cards just come forward on click
      const data = this.cards[i].data;
      if (data && data.live) return; // live cards go away by themselves
      if (e.target.closest('.card__dismiss')) return; // the x keeps its own click
      this.swipe = { el, id: this.cards[i].id, x0: e.clientX, y0: e.clientY, x: 0, y: 0, drag: false, lastX: e.clientX, lastT: e.timeStamp, vx: 0 };
    }

    swipeMove(e) {
      const s = this.swipe;
      if (!s) return;
      const dx = e.clientX - s.x0;
      const dy = e.clientY - s.y0;
      if (!s.drag) {
        if (Math.abs(dy) > SWIPE_Y_SLOP && Math.abs(dy) > Math.abs(dx)) { this.swipe = null; return; } // a vertical drag: not ours
        if (Math.abs(dx) < SWIPE_AXIS_PX) return;
        s.drag = true;
        s.lastX = e.clientX; s.lastT = e.timeStamp; s.vx = 0;
        s.el.classList.add('is-swiping');
        s.el.style.setProperty('--swipe-x', '0px');
        this.host.drag(true);
      }
      // Track velocity for a flick, smoothed over the last few moves.
      const dt = e.timeStamp - s.lastT;
      if (dt > 0) s.vx = s.vx * 0.6 + (e.clientX - s.lastX) / dt * 0.4;
      s.lastX = e.clientX; s.lastT = e.timeStamp;
      s.x = dx; s.y = dy;
      // A little resistance past the threshold, so the card does not fly off under the pointer.
      const over = Math.abs(dx) >= V.SWIPE_DISMISS_PX;
      const shown = over ? Math.sign(dx) * (V.SWIPE_DISMISS_PX + (Math.abs(dx) - V.SWIPE_DISMISS_PX) * SWIPE_RESIST) : dx;
      s.el.style.setProperty('--swipe-x', `${Math.round(shown)}px`);
      s.el.classList.toggle('is-armed', over); // past the threshold: the card leans, ready to go
      if (e.cancelable) e.preventDefault(); // no text selection while dragging
    }

    swipeUp() {
      const s = this.swipe;
      if (!s) return;
      this.swipe = null;
      const el = s.el;
      if (!s.drag) return; // a click or a press that never moved: leave it to the click handler
      const dismiss = V.swipeOutcome({ x: s.x, vx: s.vx }) === 'dismiss';
      el.style.removeProperty('--swipe-x');
      el.classList.remove('is-swiping', 'is-armed');
      this.host.drag(false);
      setTimeout(() => { this.suppressClick = false; }, 0); // clear after the click this release may fire
      if (dismiss) this.swipeDismiss(s.id, Math.sign(s.x || s.vx));
      else el.classList.add('is-springing'); // snapped back: a short spring, then settle
      setTimeout(() => el.classList.remove('is-springing'), 260);
    }

    // A swipe past the threshold dismisses like the x, but the card slides off the way it was
    // thrown first. Reduced motion: no slide, just the normal fade-and-lift leave.
    swipeDismiss(id, dir) {
      const i = this.cards.findIndex((c) => c.id === id);
      if (i < 0) return;
      const el = this.cards[i].el;
      if (window.matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.dataset.motion === 'reduce') {
        this.dismiss(i);
        return;
      }
      // Slide fully off sideways, then take the card out; the list splice happens straight away so
      // the count and the cards behind update at once, but the element animates out on its own.
      const [c] = this.cards.splice(i, 1);
      if (i < this.cur) this.cur -= 1;
      this.cur = Math.max(0, Math.min(this.cur, this.cards.length - 1));
      el.dataset.d = 'swiped';
      el.style.setProperty('--swipe-dir', String(dir >= 0 ? 1 : -1));
      el.querySelector('.card__main').tabIndex = -1;
      setTimeout(() => el.remove(), 300);
      this.render();
      this.host.dismiss(c.id);
    }

    tick() {
      const now = Date.now();
      for (const c of this.cards) {
        if (!c.data.live) c.el.querySelector('.card__time').textContent = V.relTime(c.data.completedAt, now);
      }
    }
  }

  window.T3CardStack = CardStack;
})();
