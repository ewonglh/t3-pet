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

  // host: { open(id), dismiss(id), changed() } — changed() after the front card, the count or the
  // stack's size may have moved. The arrows and "n / total" live in the pill (shell.js), which
  // reads `cur`, `length` and `front` and calls `go` or `step`.
  class CardStack {
    constructor(slot, host) {
      this.host = host;
      this.cards = []; // { id, el, data }
      this.cur = 0;
      this.canCommand = false; // the live socket is connected, so Stop and follow-up exist (#25)
      this.pendingStop = new Set(); // thread tokens whose Stop was pressed, waiting for the result
      this.replyOpen = new Set(); // card ids whose reply field is open
      this.replyDraft = new Map(); // card id -> unsent text
      this.replyError = new Map(); // card id -> a failed-send message
      this.replyFocused = new Set(); // card ids whose reply field has taken focus once

      this.root = mk('div', 'stack');
      this.root.setAttribute('role', 'list');
      this.root.setAttribute('aria-label', 'Threads');
      slot.append(this.root);

      this.root.addEventListener('click', (e) => {
        const el = e.target.closest('.card');
        const i = this.cards.findIndex((c) => c.el === el);
        if (i < 0) return;
        if (e.target.closest('.card__dismiss')) this.dismiss(i);
        else if (e.target.closest('.card__stop')) this.stop(i);
        else if (e.target.closest('.card__reply')) this.reply(i);
        else if (e.target.closest('.card__reply-form')) return; // the field's own clicks
        else if (i === this.cur) this.host.open(this.cards[i].id);
        else if (i > this.cur) this.go(i); // a card peeking out behind comes to the front
      });
      setInterval(() => this.tick(), TICK_MS);
    }

    get length() { return this.cards.length; }
    get front() { return this.cards[this.cur] ? this.cards[this.cur].data : null; }

    // Whether the socket is connected (#25): when it changes, the Stop and Reply affordances are
    // added or removed on the cards already shown, and any open reply field is closed (its text is
    // kept in replyDraft, so nothing typed is lost if the socket comes back).
    setCanCommand(on) {
      on = !!on;
      if (on === this.canCommand) return;
      this.canCommand = on;
      if (!on) { this.pendingStop.clear(); for (const id of this.replyOpen) this.replyFocused.delete(id); this.replyOpen.clear(); }
      for (const c of this.cards) this.fill(c.el, c.data);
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
      // Stop (#25): only a live card with a thread, and only while the socket is connected. It goes
      // where the x sits on a completed card.
      if (live && t.thread && this.canCommand) {
        const stop = mk('button', 'card__stop');
        stop.type = 'button';
        stop.setAttribute('aria-label', `Stop ${t.title || 'this thread'}`);
        const stopping = this.pendingStop.has(t.thread);
        stop.append(icon(stopping ? 'loader-circle' : 'square'));
        stop.disabled = stopping;
        if (stopping) stop.classList.add('is-busy');
        li.append(stop);
      }
      // A follow-up (#25): a completed card with a thread, and only while connected. It opens a
      // one-line field laid over the card, so the deck geometry does not change.
      if (!live) {
        if (t.thread && this.canCommand) {
          const reply = mk('button', 'card__reply');
          reply.type = 'button';
          reply.setAttribute('aria-label', `Reply to ${t.title || 'this thread'}`);
          reply.setAttribute('aria-expanded', String(this.replyOpen.has(t.id)));
          reply.append(icon('message-square'));
          li.append(reply);
          if (this.replyOpen.has(t.id)) this.buildReply(li, t);
        }
        const dis = mk('button', 'card__dismiss');
        dis.type = 'button';
        dis.setAttribute('aria-label', `Dismiss ${t.title}`);
        dis.append(icon('x'));
        li.append(dis);
      }
    }

    // The reply field: an input and a Send button over the card. Enter sends, Escape closes.
    buildReply(li, t) {
      const form = mk('form', 'card__reply-form');
      form.setAttribute('aria-label', `Follow-up to ${t.title || 'this thread'}`);
      const err = this.replyError.get(t.id) || '';
      if (err) form.dataset.error = 'true';
      const input = mk('input', 'card__reply-input');
      input.type = 'text';
      input.maxLength = 2000;
      input.placeholder = err || 'Send a follow-up…';
      if (err) input.setAttribute('aria-invalid', 'true');
      input.setAttribute('enterkeyhint', 'send');
      input.value = this.replyDraft.get(t.id) || '';
      const send = mk('button', 'card__reply-send', 'Send');
      send.type = 'submit';
      send.disabled = !input.value.trim();
      input.addEventListener('input', () => {
        this.replyDraft.set(t.id, input.value);
        send.disabled = !input.value.trim();
        if (this.replyError.has(t.id)) { this.replyError.delete(t.id); form.removeAttribute('data-error'); input.removeAttribute('aria-invalid'); input.placeholder = 'Send a follow-up…'; }
      });
      input.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.preventDefault(); this.closeReply(t.id); } });
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        const text = input.value.trim();
        if (text) this.submitReply(t, text);
      });
      form.append(input, send);
      li.append(form);
      // Focus once, when the field first appears, not on every re-render.
      if (!this.replyFocused.has(t.id)) { this.replyFocused.add(t.id); setTimeout(() => { try { input.focus(); } catch {} }, 0); }
    }

    // The user pressed Stop on the front card at index i: tell the main process by thread token.
    stop(i) {
      const c = this.cards[i];
      if (!c || !c.data.thread || !this.canCommand) return;
      this.pendingStop.add(c.data.thread);
      this.fill(c.el, c.data);
      this.host.stop(c.data.thread);
    }

    // The user pressed Reply: open the field (or close it if it is open).
    reply(i) {
      const c = this.cards[i];
      if (!c || !c.data.thread || !this.canCommand) return;
      if (this.replyOpen.has(c.id)) this.closeReply(c.id);
      else { this.replyOpen.add(c.id); this.replyError.delete(c.id); this.fill(c.el, c.data); }
    }

    submitReply(t, text) {
      this.replyError.delete(t.id);
      this.replyDraft.set(t.id, '');
      this.host.send(t.thread, text);
      this.replyOpen.delete(t.id);
      const c = this.cards.find((x) => x.id === t.id);
      if (c) this.fill(c.el, c.data);
    }

    closeReply(id) {
      this.replyOpen.delete(id);
      this.replyError.delete(id);
      this.replyFocused.delete(id);
      const c = this.cards.find((x) => x.id === id);
      if (c) this.fill(c.el, c.data);
    }

    // A command's outcome (#25): clear Stop's busy state; on a failed reply, reopen the field with
    // the message. `res` is { kind: 'stop' | 'send', token, ok, error }, token the card's opaque
    // thread token echoed back from the main process.
    commandResult(res) {
      if (!res || !res.token) return;
      if (res.kind === 'stop') {
        this.pendingStop.delete(res.token);
        const live = this.cards.find((c) => c.data.live && c.data.thread === res.token);
        if (live) this.fill(live.el, live.data);
      } else if (res.kind === 'send' && !res.ok) {
        // Put the field back with the error, on the card for this thread (template text is kept in
        // replyDraft, so what was typed is not lost).
        const c = this.cards.find((x) => !x.data.live && x.data.thread === res.token);
        if (c) { this.replyOpen.add(c.id); this.replyError.set(c.id, res.error || 'Could not send.'); this.fill(c.el, c.data); }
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

    tick() {
      const now = Date.now();
      for (const c of this.cards) {
        if (!c.data.live) c.el.querySelector('.card__time').textContent = V.relTime(c.data.completedAt, now);
      }
    }
  }

  window.T3CardStack = CardStack;
})();
