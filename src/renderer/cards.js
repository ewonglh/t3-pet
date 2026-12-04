// The completed-thread card stack, ported from the demo in design/pet-ui.html. Cards are built
// with createElement and textContent only, so thread text is never parsed as HTML. The main
// process owns the list; this draws it and reports clicks by run id.
(function () {
  'use strict';
  const V = window.T3CardView;
  const F = window.T3FollowUp;
  const S = window.T3SpinPhase;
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
      this.followUp = F.DEFAULT; // what Enter does in the live card's bar (#125); Ctrl+Enter does the other
      this.notice = new Map(); // thread token -> { word, timer }: "Queued" or "Steered" on its live card for a moment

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
        else if (e.target.closest('.card__reply, .card__follow')) this.reply(i);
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
    get barPhase() { return this.bar.pres.phase; } // 'gone', 'in' or 'out' (a fading bar takes no pointer)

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

    // What Enter does in the live card's follow-up bar (Settings → Keyboard → Follow-up behaviour,
    // #125). Only the bar's tooltips and placeholder depend on it; the keys read it when pressed.
    setFollowUp(v) {
      this.followUp = F.read(v);
      this.paintBar();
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
        if (done) {
          byId.delete(V.LIVE_ID); byId.set(done.id, was); was.id = done.id;
          // A message typed for the run that has just ended stays as the draft of its completed
          // card's Reply, so it is not lost; the bar itself closes (the next sync).
          const draft = this.replyDraft.get(V.LIVE_ID);
          if (draft && !this.replyDraft.get(done.id)) this.replyDraft.set(done.id, draft);
          this.replyDraft.delete(V.LIVE_ID);
        }
      }
      // The live card now shows another thread: what was typed or refused for the old one is not for it.
      if (was && was.data.thread && list.some((d) => d.id === V.LIVE_ID && d.thread !== was.data.thread)) {
        this.replyOpen.delete(V.LIVE_ID); this.replyDraft.delete(V.LIVE_ID); this.replyError.delete(V.LIVE_ID);
      }
      const next = list.map((data) => {
        const have = byId.get(data.id);
        if (have) {
          byId.delete(data.id);
          // A live card that starts waiting on you loses its message button, so its bar goes with it.
          if (data.live && !V.followable(data)) this.replyOpen.delete(data.id);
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
      // The live card's message button (#125): a working thread only, and only while connected.
      const followable = live && this.canCommand && V.followable(t);
      if (followable) li.dataset.followable = 'true'; else delete li.dataset.followable;
      // A forced state from the tray has no thread: nothing to open.
      if (live && !t.thread) li.setAttribute('aria-disabled', 'true'); else li.removeAttribute('aria-disabled');

      const main = mk('button', 'card__main');
      main.type = 'button';
      const label = live ? (waiting ? 'Needs your input' : 'Working') : failed ? 'Failed' : 'Completed';
      const st = icon(live ? (waiting ? 'circle-alert' : 'loader-circle') : failed ? 'circle-x' : 'circle-check', 'card__status');
      // #197: this icon is new on every fill, and the CSS spin would start it at 0° again, so a
      // live card that updates often looks static. Start it mid-turn instead (src/shared/spin-phase.js).
      if (live && !waiting) st.style.animationDelay = S.delay(performance.now());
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
        // After a Queue or Steer the status word reads "Queued" or "Steered" for a moment (#125).
        const notice = t.thread ? this.notice.get(t.thread) : null;
        // A working thread shows the agent's latest thought in place of "Working…" (#195) when there
        // is one; a waiting thread, or one with no fresh thought, keeps its status word. A Queue or
        // Steer notice always wins for its moment. Set with textContent (mk does that), never HTML.
        const thinking = !notice && !waiting && typeof t.thought === 'string' && t.thought;
        const word = mk('span', 'is-live', notice ? notice.word : waiting ? 'Needs your input' : thinking ? t.thought : 'Working…');
        if (notice) { word.classList.add('is-notice'); word.setAttribute('role', 'status'); } // spoken, unlike the plain status word
        else word.setAttribute('aria-hidden', 'true'); // the hidden span already says it
        line.append(word);
        if (t.subagents) line.append(mk('span', 'is-more', `${t.subagents} subagent${t.subagents === 1 ? '' : 's'}`));
        if (t.more) line.append(mk('span', 'is-more', `+${t.more} more`));
      } else if (failed) {
        const tag = mk('span', 'is-failed', 'Failed');
        tag.setAttribute('aria-hidden', 'true');
        line.append(tag);
      }
      // A woken card (#111): a small alarm clock and "Woke" say the thread came back from a snooze, not a
      // new turn. The clock is decorative; the word is read with the card's other text.
      if (!live && t.wokeAt) {
        const woke = mk('span', 'is-woke');
        woke.append(icon('alarm-clock'), mk('span', 'is-woke__word', 'Woke'));
        line.append(woke);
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
      // Message (#125): the same round button as Reply on a completed card, opening the same bar. It
      // sits left of Stop, so the order on the right edge is [message] [Stop]. Not for a thread that
      // waits on you: Stop stays and clicking the card opens T3 Code.
      if (followable) {
        const follow = mk('button', 'card__follow round-btn');
        follow.type = 'button';
        follow.setAttribute('aria-label', `Message ${t.title || 'this thread'}`);
        follow.title = 'Message';
        follow.setAttribute('aria-expanded', String(this.replyOpen.has(t.id)));
        follow.append(icon('message-square'));
        li.append(follow);
      }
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
    // On the live card (#125) Send gives way to a round Queue and a round Steer button: Enter does
    // the Settings → Keyboard "Follow-up behaviour" choice and Ctrl+Enter does the other.
    // The window is click-through and focusable: false, so while the bar is up the main process is
    // asked (host.replyFocus) to make it focusable and focused; syncBar is the one place that asks,
    // and it gives the window back whenever the bar is no longer wanted, whatever closed it.
    buildBar(slot) {
      const form = mk('form', 'reply-bar');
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
      const queue = mk('button', 'reply-bar__queue round-btn');
      queue.type = 'button';
      queue.setAttribute('aria-label', 'Queue message');
      queue.append(icon('list-end'));
      const steer = mk('button', 'reply-bar__steer round-btn');
      steer.type = 'button';
      steer.setAttribute('aria-label', 'Steer run with message');
      steer.append(icon('navigation'));
      queue.hidden = true;
      steer.hidden = true;
      const close = mk('button', 'reply-bar__close round-btn');
      close.type = 'button';
      close.setAttribute('aria-label', 'Close follow-up');
      close.title = 'Close';
      close.append(icon('x'));
      form.append(input, err, send, queue, steer, close);
      slot.append(form);
      // The bar fades in and out (#150): data-phase is gone, in or out (src/shared/presence.js). It is
      // 'gone' (display: none) until it is first wanted. When it leaves the layout the stack is placed
      // again (host.changed), as a shell above the pet is placed by its height.
      this.bar = { form, input, err, send, queue, steer, close, id: null, pres: new window.T3Presenter(form, () => this.host.changed()) };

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
      // The live card's bar: Enter does the saved choice, Ctrl+Enter the other (#125). Handled here
      // rather than left to the form, so the keys never depend on which button is the default one.
      // An IME's Enter (picking a candidate) is not a send.
      input.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
        const c = this.cards.find((x) => x.id === this.bar.id);
        if (!c || V.barKind(c.data) !== 'live') return; // a Reply's Enter submits the form, as before
        e.preventDefault();
        this.submitLive(F.forKey(this.followUp, e.ctrlKey));
      });
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        const c = this.cards.find((x) => x.id === this.bar.id);
        const text = input.value.trim();
        if (c && text && V.barKind(c.data) === 'reply') this.submitReply(c.data, text);
      });
      queue.addEventListener('click', () => this.submitLive('queue'));
      steer.addEventListener('click', () => this.submitLive('steer'));
      close.addEventListener('click', () => { if (this.bar.id != null) this.closeReply(this.bar.id); });
      // The window can take focus a moment after the bar appears; put the caret in when it does.
      window.addEventListener('focus', () => { if (this.barOn) this.focusInput(); });
    }

    // The bar's text, error and send buttons, from the front card's draft and error. A completed
    // card's bar has Send; the live card's has Queue and Steer (#125), each named with its key.
    paintBar() {
      const b = this.bar;
      const id = b.id;
      const e = id == null ? '' : this.replyError.get(id) || '';
      b.form.toggleAttribute('data-error', !!e);
      b.err.hidden = !e;
      b.err.textContent = e;
      b.err.title = e;
      if (e) b.input.setAttribute('aria-invalid', 'true'); else b.input.removeAttribute('aria-invalid');
      const card = this.cards.find((x) => x.id === id);
      const live = !!card && V.barKind(card.data) === 'live';
      b.form.dataset.kind = live ? 'live' : 'reply';
      const empty = !b.input.value.trim();
      b.send.hidden = live;
      b.queue.hidden = !live;
      b.steer.hidden = !live;
      b.send.disabled = b.queue.disabled = b.steer.disabled = empty;
      if (!live) { b.input.placeholder = 'Send a follow-up…'; return; }
      const key = (kind) => (F.forKey(this.followUp, false) === kind ? 'Enter' : 'Ctrl+Enter');
      b.input.placeholder = F.forKey(this.followUp, false) === 'queue' ? 'Enter queues, Ctrl+Enter steers' : 'Enter steers, Ctrl+Enter queues';
      b.queue.title = `Queue: send when the run ends (${key('queue')})`;
      b.steer.title = `Steer: send into the run now (${key('steer')})`;
      b.queue.setAttribute('aria-keyshortcuts', key('queue'));
      b.steer.setAttribute('aria-keyshortcuts', key('steer'));
    }

    // Show, move or hide the bar so it matches the front card. Called after every change that can
    // matter: a card or the front changing, Reply, close, send, the stack folding, the socket going.
    syncBar() {
      const b = this.bar;
      const c = this.cards[this.cur];
      const want = V.replyBarWanted({ front: c && c.data, open: !!c && this.replyOpen.has(c.id), shown: this.shown, canCommand: this.canCommand });
      if (!want) {
        b.id = null;
        // It fades out where it is, and takes no pointer from here (#150). Focus is not part of the
        // animation: the input lets go and the window is given back at once (setBarOn).
        b.pres.set(false);
        if (document.activeElement === b.input) b.input.blur();
        this.setBarOn(false);
        return;
      }
      if (b.id !== c.id) {
        b.id = c.id;
        b.input.value = this.replyDraft.get(c.id) || '';
      }
      b.form.setAttribute('aria-label', `${c.data.live ? 'Message to' : 'Follow-up to'} ${c.data.title || 'this thread'}`);
      // Reopening mid-fade reverses from where it is. A bar that enters the layout grows the shell, so
      // it is placed again at once: above the pet, the shell's top moves with its height, and waiting
      // for the next pet frame would show the pill and cards 19px low for a moment.
      const entered = b.pres.set(true);
      this.paintBar();
      this.setBarOn(true);
      if (entered) this.host.changed();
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

    // The Reply and message buttons say whether their card's bar is open (aria-expanded).
    refreshReplyButtons() {
      for (const c of this.cards) {
        const b = c.el.querySelector('.card__reply, .card__follow');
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

    // The user pressed Reply, or the live card's message button: open the bar (or close it if it is
    // open). A live card that waits on you has no such button (V.followable).
    reply(i) {
      const c = this.cards[i];
      if (!c || !V.followable(c.data) || !this.canCommand) return;
      if (this.replyOpen.has(c.id)) { this.closeReply(c.id); return; }
      this.replyOpen.add(c.id);
      this.replyError.delete(c.id);
      this.refreshReplyButtons();
      this.syncBar();
    }

    // Sending closes the bar at once and puts the window back; the text is held until the result, so
    // a refused send can bring it back (commandResult).
    // `mode` is 'queue' or 'steer' from the live card's bar (#125), and absent for a Reply.
    submitReply(t, text, mode) {
      this.replyError.delete(t.id);
      this.replyPending.set(t.thread, { id: t.id, text, mode });
      this.replyDraft.set(t.id, '');
      this.replyOpen.delete(t.id);
      this.refreshReplyButtons();
      this.syncBar();
      this.host.send(t.thread, text, mode);
    }

    // The live card's bar sends the typed text as `mode` ('queue' or 'steer'); nothing for empty text.
    submitLive(mode) {
      const c = this.cards.find((x) => x.id === this.bar.id);
      const text = this.bar.input.value.trim();
      if (!c || !text || V.barKind(c.data) !== 'live' || !c.data.thread) return;
      this.submitReply(c.data, text, F.read(mode));
    }

    // "Queued" or "Steered" in place of "Working…" on a thread's live card for about 2 s (#125).
    flash(token, word) {
      const old = this.notice.get(token);
      if (old) clearTimeout(old.timer);
      const timer = setTimeout(() => { this.notice.delete(token); this.refillLive(token); }, F.NOTICE_MS);
      this.notice.set(token, { word, timer });
      this.refillLive(token);
    }

    refillLive(token) {
      const c = this.cards.find((x) => x.data.live && x.data.thread === token);
      if (c) this.fill(c.el, c.data);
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
    // { kind: 'stop' | 'send', token, ok, error, mode }, token the card's opaque thread token echoed
    // back from the main process, mode 'queue' or 'steer' for a send from the live card (#125).
    commandResult(res) {
      if (!res || !res.token) return;
      if (res.kind === 'stop') {
        this.pendingStop.delete(res.token);
        const live = this.cards.find((c) => c.data.live && c.data.thread === res.token);
        if (live) this.fill(live.el, live.data);
      } else if (res.kind === 'send') {
        const pending = this.replyPending.get(res.token);
        this.replyPending.delete(res.token);
        // A queued or steered message was accepted: say so on the live card for a moment (#125).
        if (res.ok) { if (res.mode && F.NOTICE[res.mode]) this.flash(res.token, F.NOTICE[res.mode]); return; }
        // A Reply came from a completed card. A queue or steer came from the live card, but that run
        // may have ended since: then the refusal lands on the thread's completed card, whose bar is a
        // Reply, so the text can still be sent.
        let i = this.cards.findIndex((x) => x.data.thread === res.token && !!x.data.live === !!res.mode);
        if (i < 0 && res.mode) i = this.cards.findIndex((x) => x.data.thread === res.token);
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
        // Grabbing a card that is still springing back (#102) starts from where it is, not from 0:
        // read its on-screen offset before the transition is switched off.
        s.base = this.visualX(s.el);
        s.el.classList.remove('is-springing');
        s.el.classList.add('is-swiping');
        s.el.style.setProperty('--swipe-x', `${Math.round(s.base)}px`);
        this.host.drag(true);
      }
      // Track velocity for a flick, smoothed over the last few moves.
      const dt = e.timeStamp - s.lastT;
      if (dt > 0) s.vx = s.vx * 0.6 + (e.clientX - s.lastX) / dt * 0.4;
      s.lastX = e.clientX; s.lastT = e.timeStamp;
      const x = (s.base || 0) + dx; // the card's own offset: where it was grabbed, plus the drag
      s.x = x; s.y = dy;
      // A little resistance past the threshold, so the card does not fly off under the pointer.
      const over = Math.abs(x) >= V.SWIPE_DISMISS_PX;
      const shown = over ? Math.sign(x) * (V.SWIPE_DISMISS_PX + (Math.abs(x) - V.SWIPE_DISMISS_PX) * SWIPE_RESIST) : x;
      s.el.style.setProperty('--swipe-x', `${Math.round(shown)}px`);
      s.el.classList.toggle('is-armed', over); // past the threshold: the card leans, ready to go
      if (e.cancelable) e.preventDefault(); // no text selection while dragging
    }

    // The card's current sideways offset on screen, mid-transition included.
    visualX(el) {
      try { return new DOMMatrixReadOnly(getComputedStyle(el).transform).m41 || 0; } catch { return 0; }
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
