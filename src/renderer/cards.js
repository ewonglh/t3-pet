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
      this.canCommand = false; // the live socket is connected, so Stop and follow-up exist (#25)
      this.pendingStop = new Set(); // thread tokens whose Stop was pressed, waiting for the result
      this.replyOpen = new Set(); // card ids whose follow-up bar is open (only the front card's shows)
      this.replyDraft = new Map(); // card id -> unsent text
      this.replyError = new Map(); // card id -> a failed-send message
      this.replyPending = new Map(); // thread token -> { id, text } of a follow-up sent, awaiting its result
      this.shown = false; // the deck is on screen; a folded stack closes the bar (setShown)
      this.barOn = false; // the bar is up, so the window has been made focusable (host.replyFocus)

      this.root = mk('div', 'stack');
      this.root.setAttribute('role', 'list');
      this.root.setAttribute('aria-label', 'Threads');
      slot.append(this.root);
      this.buildBar(slot);

      this.root.addEventListener('click', (e) => {
        // A swipe that dismissed (or snapped back) a card must not also open it.
        if (this.suppressClick) { this.suppressClick = false; e.stopPropagation(); return; }
        const el = e.target.closest('.card');
        const i = this.cards.findIndex((c) => c.el === el);
        if (i < 0) return;
        if (e.target.closest('.card__dismiss')) this.dismiss(i);
        else if (e.target.closest('.card__stop')) this.stop(i);
        else if (e.target.closest('.card__reply')) this.reply(i);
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

    // Whether the socket is connected (#25): when it changes, the Stop and Reply affordances are
    // added or removed on the cards already shown, and the follow-up bar is closed (its text is
    // kept in replyDraft, so nothing typed is lost if the socket comes back).
    setCanCommand(on) {
      on = !!on;
      if (on === this.canCommand) return;
      this.canCommand = on;
      if (!on) { this.pendingStop.clear(); this.replyOpen.clear(); this.replyError.clear(); }
      for (const c of this.cards) this.fill(c.el, c.data);
      this.syncBar();
    }

    // The deck was shown or folded (shell.js). Folding the stack closes the bar, so the window is
    // given back; the draft stays for next time.
    setShown(on) {
      on = !!on;
      if (on === this.shown) return;
      this.shown = on;
      if (!on) this.closeAllReplies();
      else this.syncBar();
    }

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
      for (const id of [...this.replyOpen]) if (!next.some((c) => c.id === id)) { this.replyOpen.delete(id); this.replyError.delete(id); }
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
      if (live && t.thread && this.canCommand) li.dataset.stoppable = 'true'; else delete li.dataset.stoppable;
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
      main.append(sr, st, body);
      // The whole card opens the thread, so there is no separate "Open" control (#136).
      if (!live) {
        const end = mk('span', 'card__end');
        end.append(mk('span', 'card__time', V.relTime(t.completedAt, Date.now())));
        main.append(end);
      }
      li.replaceChildren(main);
      // Stop (#25, #119): only a live card with a thread, and only while the socket is connected.
      // Sits on the right side inside the card.
      if (live && t.thread && this.canCommand) {
        const stop = mk('button', 'card__stop round-btn');
        stop.type = 'button';
        const stopping = this.pendingStop.has(t.thread);
        stop.setAttribute('aria-label', `${stopping ? 'Stopping' : 'Stop'} ${t.title || 'this thread'}`);
        stop.title = stopping ? 'Stopping…' : 'Stop';
        stop.append(icon(stopping ? 'loader-circle' : 'square'));
        stop.disabled = stopping;
        if (stopping) stop.classList.add('is-busy');
        li.append(stop);
      }
      // A follow-up (#25): a completed card with a thread, and only while connected. Reply opens
      // the follow-up bar beside the front card (#137), so the card itself does not change.
      if (!live) {
        if (t.thread && this.canCommand) {
          const reply = mk('button', 'card__reply round-btn');
          reply.type = 'button';
          reply.setAttribute('aria-label', `Reply to ${t.title || 'this thread'}`);
          reply.title = 'Reply';
          reply.setAttribute('aria-expanded', String(this.replyOpen.has(t.id)));
          reply.append(icon('message-square'));
          li.append(reply);
        }
        const dis = mk('button', 'card__dismiss round-btn');
        dis.type = 'button';
        dis.setAttribute('aria-label', `Dismiss ${t.title}`);
        dis.title = 'Dismiss';
        dis.append(icon('x'));
        li.append(dis);
      }
    }

    // The follow-up bar (#137): its own pill below the front card (above it when the deck is above
    // the pet), not a field laid over the card. Built once and reused for whichever card is in front:
    // an input, a round Send button and a round close button. Enter sends, Escape and the X close.
    // The window is click-through and focusable: false, so while the bar is up the main process is
    // asked (host.replyFocus) to make it focusable and focused; syncBar is the one place that asks,
    // and it gives the window back whenever the bar is no longer wanted, whatever closed it.
    buildBar(slot) {
      const form = mk('form', 'reply-bar');
      form.hidden = true;
      form.setAttribute('role', 'group');
      const input = mk('input', 'reply-bar__input');
      input.type = 'text';
      input.maxLength = 2000;
      input.placeholder = 'Send a follow-up…';
      input.setAttribute('enterkeyhint', 'send');
      input.setAttribute('aria-label', 'Follow-up message');
      input.autocomplete = 'off';
      input.spellcheck = false;
      const err = mk('span', 'reply-bar__error');
      err.setAttribute('role', 'alert');
      err.hidden = true;
      const send = mk('button', 'reply-bar__send round-btn');
      send.type = 'submit';
      send.setAttribute('aria-label', 'Send follow-up');
      send.title = 'Send';
      send.append(icon('arrow-up'));
      const close = mk('button', 'reply-bar__close round-btn');
      close.type = 'button';
      close.setAttribute('aria-label', 'Close follow-up');
      close.title = 'Close';
      close.append(icon('x'));
      form.append(input, err, send, close);
      slot.append(form);
      this.bar = { form, input, err, send, close, id: null };

      input.addEventListener('input', () => {
        const id = this.bar.id;
        if (id == null) return;
        this.replyDraft.set(id, input.value);
        if (this.replyError.has(id)) this.replyError.delete(id);
        this.paintBar();
      });
      form.addEventListener('keydown', (e) => {
        if (e.key === 'Escape' && this.bar.id != null) { e.preventDefault(); e.stopPropagation(); this.closeReply(this.bar.id); }
      });
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        const c = this.cards.find((x) => x.id === this.bar.id);
        const text = input.value.trim();
        if (c && text) this.submitReply(c.data, text);
      });
      close.addEventListener('click', () => { if (this.bar.id != null) this.closeReply(this.bar.id); });
      // The window can take focus a moment after the bar appears; put the caret in when it does.
      window.addEventListener('focus', () => { if (this.barOn) this.focusInput(); });
    }

    // The bar's text, error and Send state, from the front card's draft and error.
    paintBar() {
      const b = this.bar;
      const id = b.id;
      const e = id == null ? '' : this.replyError.get(id) || '';
      b.form.toggleAttribute('data-error', !!e);
      b.err.hidden = !e;
      b.err.textContent = e;
      b.err.title = e;
      if (e) b.input.setAttribute('aria-invalid', 'true'); else b.input.removeAttribute('aria-invalid');
      b.send.disabled = !b.input.value.trim();
    }

    // Show, move or hide the bar so it matches the front card. Called after every change that can
    // matter: a card or the front changing, Reply, close, send, the stack folding, the socket going.
    syncBar() {
      const b = this.bar;
      const c = this.cards[this.cur];
      const want = V.replyBarWanted({ front: c && c.data, open: !!c && this.replyOpen.has(c.id), shown: this.shown, canCommand: this.canCommand });
      if (!want) {
        b.id = null;
        b.form.hidden = true;
        this.setBarOn(false);
        return;
      }
      if (b.id !== c.id) {
        b.id = c.id;
        b.input.value = this.replyDraft.get(c.id) || '';
        b.form.setAttribute('aria-label', `Follow-up to ${c.data.title || 'this thread'}`);
      }
      b.form.hidden = false;
      this.paintBar();
      this.setBarOn(true);
    }

    // Tell the host the bar went up or down; going up also takes the caret.
    setBarOn(on) {
      if (on === this.barOn) return;
      this.barOn = on;
      this.host.replyFocus(on);
      if (on) this.focusInput();
    }

    // The window takes focus a little after the bar appears (the main process asks Windows for it),
    // and a focus() before that can be lost, so try again a few times until the input has it.
    focusInput() {
      for (const ms of [0, 60, 200, 600]) {
        setTimeout(() => {
          if (!this.barOn || document.activeElement === this.bar.input) return;
          try { this.bar.input.focus(); } catch {}
        }, ms);
      }
    }

    // The Reply buttons say whether their card's bar is open (aria-expanded).
    refreshReplyButtons() {
      for (const c of this.cards) {
        const b = c.el.querySelector('.card__reply');
        if (b) b.setAttribute('aria-expanded', String(this.replyOpen.has(c.id)));
      }
    }

    // The user pressed Stop on the front card at index i: tell the main process by thread token.
    stop(i) {
      const c = this.cards[i];
      if (!c || !c.data.thread || !this.canCommand) return;
      this.pendingStop.add(c.data.thread);
      this.fill(c.el, c.data);
      this.host.stop(c.data.thread);
    }

    // The user pressed Reply: open the bar (or close it if it is open).
    reply(i) {
      const c = this.cards[i];
      if (!c || !c.data.thread || !this.canCommand) return;
      if (this.replyOpen.has(c.id)) { this.closeReply(c.id); return; }
      this.replyOpen.add(c.id);
      this.replyError.delete(c.id);
      this.refreshReplyButtons();
      this.syncBar();
    }

    // Sending closes the bar at once and puts the window back; the text is held until the result, so
    // a refused send can bring it back (commandResult).
    submitReply(t, text) {
      this.replyError.delete(t.id);
      this.replyPending.set(t.thread, { id: t.id, text });
      this.replyDraft.set(t.id, '');
      this.replyOpen.delete(t.id);
      this.refreshReplyButtons();
      this.syncBar();
      this.host.send(t.thread, text);
    }

    closeReply(id) {
      this.replyOpen.delete(id);
      this.replyError.delete(id);
      this.refreshReplyButtons();
      this.syncBar();
    }

    // Every bar closed, drafts kept: the stack folded, the window lost focus, or the main process
    // took the window back.
    closeAllReplies() {
      this.replyOpen.clear();
      this.replyError.clear();
      this.refreshReplyButtons();
      this.syncBar();
    }

    // A command's outcome (#25): clear Stop's busy state; on a refused follow-up, put its text back
    // as the draft and reopen the bar on that card with the message. `res` is
    // { kind: 'stop' | 'send', token, ok, error }, token the card's opaque thread token echoed back
    // from the main process.
    commandResult(res) {
      if (!res || !res.token) return;
      if (res.kind === 'stop') {
        this.pendingStop.delete(res.token);
        const live = this.cards.find((c) => c.data.live && c.data.thread === res.token);
        if (live) this.fill(live.el, live.data);
      } else if (res.kind === 'send') {
        const pending = this.replyPending.get(res.token);
        this.replyPending.delete(res.token);
        if (res.ok) return;
        const i = this.cards.findIndex((x) => !x.data.live && x.data.thread === res.token);
        if (i < 0) return;
        const c = this.cards[i];
        if (pending && !this.replyDraft.get(c.id)) this.replyDraft.set(c.id, pending.text);
        this.replyOpen.add(c.id);
        this.replyError.set(c.id, res.error || 'Could not send.');
        this.cur = i; // the bar belongs to the front card
        this.refreshReplyButtons();
        this.render();
      }
    }

    render() {
      this.cards.forEach((c, i) => {
        c.el.dataset.d = V.depth(i, this.cur);
        const front = i === this.cur;
        c.el.setAttribute('aria-hidden', front ? 'false' : 'true');
        for (const b of c.el.querySelectorAll('button')) b.tabIndex = front ? 0 : -1;
      });
      this.syncBar();
      this.host.changed();
    }

    // Bring a card to the front by id (#101: an important update opens the stack on it). A null id,
    // or one that is not in the deck, goes to the first card, which is the live one.
    focus(id) {
      const at = id == null ? 0 : this.cards.findIndex((c) => c.id === id);
      this.cur = at < 0 ? 0 : at;
      this.render();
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
        const tm = c.el.querySelector('.card__time');
        if (tm) tm.textContent = V.relTime(c.data.completedAt, now);
      }
    }
  }

  window.T3CardStack = CardStack;
})();
