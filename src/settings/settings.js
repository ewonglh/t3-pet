// The settings window renderer. Plain JS, no framework, createElement only. It asks the main process
// for the current state (src/main/settings-window.js), renders it, and sends changes back; the main
// process is the one that validates and saves, and answers with the new state, so the window never
// drifts from settings.json. Sections follow T3's settings sidebar (design/settings.html).
(function () {
  'use strict';
  const api = window.settingsAPI;
  const root = document.documentElement;
  const state = { section: 'general', theme: 'auto', gravity: false, display: 'never', petFps: {}, update: null, showThought: true };
  let browse = null; // the Petdex Browse tab, built the first time it is opened (#163)

  const $ = (id) => document.getElementById(id);

  // ---- sections -----------------------------------------------------------------------------
  const tabs = Array.prototype.slice.call(document.querySelectorAll('#side [role="tab"]'));
  function show(tab, focus) {
    tabs.forEach((t) => {
      const on = t === tab;
      t.setAttribute('aria-selected', String(on));
      t.tabIndex = on ? 0 : -1;
      $(t.getAttribute('aria-controls')).hidden = !on;
    });
    if (focus) tab.focus();
    const id = tab.id.replace(/^t-/, '');
    // Leaving the Pet pane puts its sub-tabs back to Installed, so the next visit starts where a
    // fresh one would rather than on the last Browse view.
    if (id !== 'pets' && document.getElementById('st-browse').getAttribute('aria-selected') === 'true') {
      petSubtab(document.getElementById('st-installed'), false);
    }
    // Browse talks to the network only while it is the open tab in the open pane (#163): leaving
    // the Pet pane (or the window closing) stops it.
    if (browse) browse.setOpen(id === 'pets' && $('st-browse').getAttribute('aria-selected') === 'true');
    if (state.section !== id) {
      state.section = id;
      api.update({ section: id });
      // A section change is a UI preference, not a setting: no toast, no flash.
    }
  }
  function tabFor(section) {
    return $('t-' + section) || $('t-general');
  }
  tabs.forEach((t, i) => {
    t.addEventListener('click', () => show(t, false));
    t.addEventListener('keydown', (e) => {
      let d = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (e.key === 'Home') d = -i; else if (e.key === 'End') d = tabs.length - 1 - i;
      if (d === undefined) return;
      e.preventDefault();
      const next = tabs[Math.max(0, Math.min(tabs.length - 1, i + d))];
      show(next, true);
    });
  });

  // ---- search -------------------------------------------------------------------------------
  const q = $('q'), clearBtn = $('clear'), slash = $('slash');
  const tabsBox = $('side'), resultsEl = $('results'), emptyEl = $('empty');
  const index = [];
  document.querySelectorAll('.pane').forEach((p) => {
    const sec = p.querySelector('h2').textContent;
    const tab = document.querySelector('[aria-controls="' + p.id + '"]');
    p.querySelectorAll('.row').forEach((row) => {
      const l = row.querySelector('.row__label');
      if (!l) return;
      const hint = row.querySelector('.row__hint');
      index.push({ el: row, tab, title: l.textContent.trim(), hint: hint ? hint.textContent : '', section: sec });
    });
  });
  index.push({ el: $('pet-picker') || $('p-pets'), tab: $('t-pets'), title: 'Choose your pet', hint: 'pip pets folder', section: 'Pet' });

  function esc(x) { const d = document.createElement('div'); d.textContent = x; return d.innerHTML; }
  function mark(text, words) {
    const parts = words.slice().sort((a, b) => b.length - a.length).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
    const re = new RegExp('(' + parts.join('|') + ')', 'ig');
    return text.split(re).map((piece, i) => (i % 2 ? '<mark>' + esc(piece) + '</mark>' : esc(piece))).join('');
  }
  function clearHits() { document.querySelectorAll('.is-hit').forEach((n) => n.classList.remove('is-hit')); }
  function go(item) {
    clearHits(); show(item.tab, false); item.el.classList.add('is-hit'); item.el.scrollIntoView({ block: 'nearest' });
  }
  let hits = [], active = 0;
  function renderResults() {
    const words = q.value.trim().toLowerCase().split(/\s+/).filter(Boolean), searching = words.length > 0;
    clearBtn.hidden = !searching; slash.hidden = searching; tabsBox.hidden = searching;
    if (!searching) { resultsEl.hidden = true; emptyEl.hidden = true; q.setAttribute('aria-expanded', 'false'); q.removeAttribute('aria-activedescendant'); clearHits(); return; }
    hits = index.filter((it) => {
      const hay = (it.title + ' ' + it.hint + ' ' + it.section).toLowerCase();
      return words.every((w) => hay.indexOf(w) > -1);
    });
    active = Math.min(active, Math.max(hits.length - 1, 0));
    emptyEl.hidden = hits.length > 0; resultsEl.hidden = hits.length === 0;
    q.setAttribute('aria-expanded', String(hits.length > 0));
    resultsEl.innerHTML = '';
    hits.forEach((it, i) => {
      const li = document.createElement('li'); li.setAttribute('role', 'presentation');
      const b = document.createElement('button'); b.type = 'button';
      b.className = 'nav-item' + (i === active ? ' is-active' : ''); b.id = 'res-' + i;
      b.setAttribute('role', 'option'); b.setAttribute('aria-selected', String(i === active)); b.tabIndex = -1;
      const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      svg.setAttribute('class', 'icon'); svg.setAttribute('aria-hidden', 'true');
      const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
      use.setAttribute('href', it.tab.querySelector('use').getAttribute('href'));
      svg.appendChild(use);
      const text = document.createElement('span'); text.className = 'nav-item__text';
      const title = document.createElement('span'); title.className = 'nav-item__title'; title.innerHTML = mark(it.title, words);
      const sec = document.createElement('span'); sec.className = 'nav-item__sec'; sec.textContent = it.section;
      text.append(title, sec); b.append(svg, text);
      b.addEventListener('mousemove', () => { active = i; refreshActive(); });
      b.addEventListener('click', () => go(it));
      li.appendChild(b); resultsEl.appendChild(li);
    });
    if (hits[active]) q.setAttribute('aria-activedescendant', 'res-' + active);
  }
  function refreshActive() {
    Array.prototype.forEach.call(resultsEl.querySelectorAll('.nav-item'), (b, i) => {
      b.classList.toggle('is-active', i === active); b.setAttribute('aria-selected', String(i === active));
    });
    q.setAttribute('aria-activedescendant', 'res-' + active);
  }
  q.addEventListener('input', () => { active = 0; renderResults(); });
  q.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && q.value) { e.preventDefault(); q.value = ''; renderResults(); return; }
    if (!hits.length) return;
    if (e.key === 'ArrowDown') { e.preventDefault(); active = (active + 1) % hits.length; refreshActive(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); active = (active - 1 + hits.length) % hits.length; refreshActive(); }
    else if (e.key === 'Enter') { e.preventDefault(); go(hits[active]); }
  });
  clearBtn.addEventListener('click', () => { q.value = ''; renderResults(); q.focus(); });
  document.addEventListener('keydown', (e) => {
    const tag = (document.activeElement && document.activeElement.tagName) || '';
    if (e.key === '/' && !/INPUT|SELECT|TEXTAREA/.test(tag)) { e.preventDefault(); q.focus(); }
  });

  // ---- radio groups -------------------------------------------------------------------------
  function radios(group, onPick) {
    const items = Array.prototype.slice.call(group.querySelectorAll('[role="radio"]'));
    const sync = () => items.forEach((o) => { o.tabIndex = o.getAttribute('aria-checked') === 'true' ? 0 : -1; });
    const pick = (t, focus) => {
      if (group.getAttribute('aria-disabled') === 'true') return;
      items.forEach((o) => o.setAttribute('aria-checked', String(o === t)));
      sync(); if (focus) t.focus(); if (onPick) onPick(t);
    };
    items.forEach((t, i) => {
      t.addEventListener('click', () => pick(t, false));
      t.addEventListener('keydown', (e) => {
        const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key]; if (!d) return;
        e.preventDefault(); pick(items[(i + d + items.length) % items.length], true);
      });
    });
    sync();
    return { items, sync };
  }

  // ---- controls that really change something -------------------------------------------------
  // Only settings that exist today (or that this chain adds) are wired. Everything else in the
  // window is disabled and says what is coming in its hint, so nothing looks like it works.
  function disableUnbuilt() {
    document.querySelectorAll('.row[data-unbuilt]').forEach((row) => {
      row.classList.add('is-unbuilt');
      const hint = row.querySelector('.row__hint');
      if (hint) hint.textContent = `${hint.textContent} ${row.dataset.unbuilt.replace(/\.?$/, '.')}`;
      row.querySelectorAll('button, input, select').forEach((c) => {
        c.disabled = true;
        if (c.tagName === 'BUTTON') c.tabIndex = -1;
      });
      const group = row.querySelector('[role="radiogroup"], [role="group"]');
      if (group) group.setAttribute('aria-disabled', 'true');
    });
  }

  function apply(next) {
    if (!next) return;
    state.follow = next.follow === true;
    $('follow').setAttribute('aria-checked', String(state.follow));
    if (next.aboutVersion) $('about-version').textContent = next.aboutVersion;
    if (Array.isArray(next.pets)) {
      renderPets(next.pets, next.pet);
      const current = next.pets.find((p) => (p.key || null) === (next.pet || null)) || next.pets[0];
      showRadiusPet(current);
      if (browse) browse.refreshInstalled();
    }
    if (typeof next.browseView === 'string') state.browseView = next.browseView;
    if (typeof next.browseKind === 'string') state.browseKind = next.browseKind;
    if (next.petFps && typeof next.petFps === 'object') {
      state.petFps = { ...next.petFps };
    }
    if (typeof next.fpsKey === 'string') state.fpsKey = next.fpsKey;
    if (Number.isInteger(next.fpsDefault)) state.fpsDefault = next.fpsDefault;
    renderFps();
    if (Number.isFinite(next.idleDelayMs)) renderIdlePause(next.idleDelayMs);
    if (Number.isFinite(next.petScale)) renderSize(next.petScale);
    if (next.keys) keys.render(next.keys);
    const off = next.testKeys === false;
    if ('testKeys' in next) { setTestKeys(!off); if (next.test) testKeys.render(next.test); }
    if ('launchAtLogin' in next) {
      state.login = next.launchAtLogin === true;
      $('login').setAttribute('aria-checked', String(state.login));
    }
    if (Number.isFinite(next.pollMs)) renderPoll(next.pollMs);
    if ('gazeRadius' in next) {
      state.gaze = next.gazeRadius;
      renderRadius(next.gazeRadius);
    }
    if ('theme' in next) renderThemeChoice(next.theme);
    if ('gravity' in next) {
      state.gravity = next.gravity !== false;
      $('gravity').setAttribute('aria-checked', String(state.gravity));
      // Following needs gravity: with gravity off the pet floats and never walks (#108). The switch
      // is greyed with a short hint, and the saved follow value is left as it is.
      renderFollowEnabled(state.gravity);
    }
    if ('showThought' in next) setThought(next.showThought !== false);
    if ('display' in next) renderDisplay(next.display);
    if ('followUp' in next) renderFollowUp(next.followUp);
    if ('pairing' in next) renderPairing(next.pairing);
    if ('capabilities' in next) renderCapabilities(next.capabilities);
    if ('update' in next) renderUpdate(next.update);
    // The resolved palette, so the window is right on its first paint and does not wait for the
    // settings:theme push (which follows whenever the choice or the OS theme changes).
    if (next.themeResolved) paintTheme(next.themeResolved);
  }

  // ---- cards: polling interval (launch at login and theme live in General) --------------------
  // The three intervals the owner chose. The buttons are already in the HTML (1 s, 5 s, 30 s); the
  // main process sends which one applies, so this only reflects the saved choice and sends a new one.
  function renderPoll(ms) {
    const box = $('poll');
    state.pollMs = ms;
    const items = [...box.querySelectorAll('[role="radio"]')];
    items.forEach((b) => b.setAttribute('aria-checked', String(Number(b.dataset.ms) === ms)));
    pollRadios.sync();
  }
  const pollRadios = radios($('poll'), (b) => {
    api.update({ pollMs: Number(b.dataset.ms) });
  });

  // Display (#62): which screen the pet follows. Cursor is the default; Active window follows the
  // foreground window; Never keeps the pet on its screen until it is dragged. The main process
  // moves the window; this only reflects and sends the choice.
  function renderDisplay(mode) {
    state.display = ['cursor', 'window', 'never'].includes(mode) ? mode : 'cursor';
    $('display-seg').querySelectorAll('[role="radio"]').forEach((b) => {
      b.setAttribute('aria-checked', String(b.dataset.display === state.display));
    });
    displayRadios.sync();
  }
  const displayRadios = radios($('display-seg'), (b) => {
    renderDisplay(b.dataset.display);
    update({ display: b.dataset.display });
  });

  // ---- keyboard: follow-up behaviour (#125) -----------------------------------------------------
  // What Enter does in a running thread's message field: Queue or Steer, Queue by default. The main
  // process saves it and tells the overlay; Ctrl+Enter does the other one.
  function renderFollowUp(v) {
    state.followUp = v === 'steer' ? 'steer' : 'queue';
    $('followup-seg').querySelectorAll('[role="radio"]').forEach((b) => {
      b.setAttribute('aria-checked', String(b.dataset.followup === state.followUp));
    });
    followUpRadios.sync();
  }
  const followUpRadios = radios($('followup-seg'), (b) => {
    renderFollowUp(b.dataset.followup);
    update({ followUp: b.dataset.followup });
  });

  $('login').addEventListener('click', () => {
    state.login = !state.login;
    $('login').setAttribute('aria-checked', String(state.login));
    api.update({ launchAtLogin: state.login });
  });

  function update(patch) {
    const next = api.update(patch);
    // The section is kept here as well, so a section change made in this window is not lost while
    // the main process is still answering; the returned state is the record.
    if (patch.section) state.section = patch.section;
    apply(next);
    return next;
  }

  // Following needs gravity (#108). With gravity off the Follow switch is disabled and greyed (the
  // `button:disabled` rule dims it), and its hint says why in a short, plain sentence. The saved
  // value is not touched: the switch keeps showing it, so turning gravity back on restores the choice.
  const FOLLOW_HINT = 'The pet walks to the pointer.';
  const FOLLOW_NEEDS_GRAVITY = 'Needs gravity.';
  function renderFollowEnabled(gravity) {
    const box = $('follow');
    box.disabled = !gravity;
    box.setAttribute('aria-disabled', String(!gravity));
    const hint = $('follow-hint');
    if (hint) hint.textContent = gravity ? FOLLOW_HINT : `${FOLLOW_HINT} ${FOLLOW_NEEDS_GRAVITY}`;
  }

  function setFollow(on) {
    state.follow = !!on;
    $('follow').setAttribute('aria-checked', String(state.follow));
    api.update({ follow: state.follow });
  }
  $('follow').addEventListener('click', () => setFollow(!state.follow));
  // Enter and Space on a role="switch" go through click, so only the click handler is needed.

  // The live card's thought (#195), in the Cards pane. On shows the agent's latest line in place of
  // "Working…"; off keeps the plain status word. Applies at once (the main process resends the
  // status), so there is nothing to restart.
  function setThought(on) {
    state.showThought = !!on;
    $('thought').setAttribute('aria-checked', String(state.showThought));
  }
  $('thought').addEventListener('click', () => {
    setThought(!state.showThought);
    api.update({ showThought: state.showThought });
  });

  // Gravity (#37), in the Pet pane. On walks and falls; off floats. Applies at once, and greys out
  // the Follow switch while it is off (#108).
  $('gravity').addEventListener('click', () => {
    state.gravity = !state.gravity;
    $('gravity').setAttribute('aria-checked', String(state.gravity));
    renderFollowEnabled(state.gravity);
    api.update({ gravity: state.gravity });
  });

  // ---- keybinds -----------------------------------------------------------------------------
  // One group of rows per action, shared by the card keys and the test commands. A row is a label,
  // a reset arrow (when the binding differs from its default) and a key button. Clicking the button
  // starts a capture: the next key press becomes the binding, Escape cancels, a chord that another
  // action already holds is refused with a message, and the change is saved as soon as it is taken.
  const K = window.T3Keymap;

  function makeKeyGroup({ mount, actions, defaults, listen = true, onChange }) {
    const values = { ...defaults };
    const rows = new Map(); // action -> { row, btn, reset, msg, label }
    const messages = () => [...rows.values()];

    function build() {
      for (const { action, label } of actions) {
        const row = document.createElement('div');
        row.className = 'row';
        row.dataset.keyRow = action;
        const text = document.createElement('div');
        text.className = 'row__text';
        const name = document.createElement('div');
        name.className = 'row__label';
        name.textContent = label;
        text.appendChild(name);
        const ctl = document.createElement('div');
        ctl.className = 'row__ctl';
        const reset = document.createElement('button');
        reset.type = 'button'; reset.className = 'reset'; reset.hidden = true;
        reset.innerHTML = '<svg class="icon" style="width:15px;height:15px"><use href="#i-rotate-ccw"/></svg>';
        reset.setAttribute('aria-label', `Reset ${label} to its default`);
        const btn = document.createElement('button');
        btn.type = 'button'; btn.className = 'key'; btn.disabled = !listen;
        ctl.append(reset, btn);
        row.append(text, ctl);
        const msg = document.createElement('p');
        msg.className = 'conflict'; msg.setAttribute('role', 'alert');
        mount.append(row, msg);
        const r = { row, btn, reset, msg, label, action };
        rows.set(action, r);
        wire(r);
        show(r);
      }
    }

    function show(r) {
      const v = values[r.action];
      r.btn.textContent = r.listening ? 'Press a key…' : K.label(v) || v;
      r.btn.dataset.listening = String(!!r.listening);
      r.btn.setAttribute('aria-label', r.listening ? `${r.label}: press a key, or Escape to cancel`
        : `${r.label} shortcut, ${K.spoken(v) || v}. Press to change.`);
      r.reset.hidden = !listen || v === defaults[r.action];
      const clash = K.conflicts(values)[r.action];
      r.btn.dataset.conflict = String(!!clash && !r.listening);
    }

    function wire(r) {
      r.btn.addEventListener('click', () => {
        if (!listen) return;
        for (const o of rows.values()) if (o !== r) o.listening = false, show(o); // one capture at a time
        r.listening = true;
        r.msg.dataset.show = 'false';
        show(r);
      });
      r.btn.addEventListener('keydown', (e) => {
        if (!r.listening) return;
        // The capture owns every key while it is listening: Escape cancels it here and must not
        // also reach the window-wide Escape-to-close handler.
        e.stopPropagation();
        if (e.key === 'Escape') { e.preventDefault(); r.listening = false; show(r); return; }
        if (e.key === 'Tab') { r.listening = false; show(r); return; } // let Tab keep moving focus
        const accel = K.fromEvent(e);
        if (!accel) return; // a modifier on its own: wait for the key it modifies
        e.preventDefault();
        r.listening = false;
        const clash = findClash(r.action, accel);
        if (clash) {
          r.msg.textContent = `${K.label(accel)} is taken by "${clash.label}". Pick another key.`;
          r.msg.dataset.show = 'true';
          r.btn.dataset.conflict = 'true';
          show(r);
          return;
        }
        r.msg.dataset.show = 'false';
        r.btn.dataset.conflict = 'false';
        values[r.action] = accel;
        show(r);
        onChange({ ...values });
      });
      r.btn.addEventListener('blur', () => { if (r.listening) { r.listening = false; show(r); } });
      r.reset.addEventListener('click', () => {
        r.listening = false;
        r.msg.dataset.show = 'false';
        values[r.action] = defaults[r.action];
        for (const o of rows.values()) show(o);
        onChange({ ...values });
      });
    }

    function findClash(action, accel) {
      const n = K.normalize(accel);
      for (const [other, v] of Object.entries(values)) {
        if (other !== action && K.normalize(v) === n) return rows.get(other);
      }
      return null;
    }

    build();
    return {
      render(next) {
        for (const [action, v] of Object.entries(next || {})) if (action in values) values[action] = v;
        for (const r of rows.values()) { r.listening = false; show(r); }
      },
      setEnabled(on) {
        for (const r of rows.values()) { r.btn.disabled = !on; }
      },
    };
  }

  const keys = makeKeyGroup({
    mount: $('keys'),
    actions: K.ACTIONS,
    defaults: K.DEFAULT_KEYS,
    onChange: (next) => api.update({ keys: next }),
  });

  const testKeys = makeKeyGroup({
    mount: $('test-keys'),
    actions: K.TEST_COMMANDS,
    defaults: K.DEFAULT_TEST_KEYS,
    onChange: (next) => api.update({ test: next }),
  });

  // The Test commands switch. Off by default; off, the shortcuts are released and their rows are
  // disabled, so a global key is not held by an unused testing aid.
  function setTestKeys(on) {
    const box = $('test-keys');
    box.dataset.off = String(!on);
    $('testkeys').setAttribute('aria-checked', String(on));
    box.setAttribute('aria-disabled', String(!on));
    testKeys.setEnabled(!!on);
  }
  $('testkeys').addEventListener('click', () => {
    const on = $('testkeys').getAttribute('aria-checked') !== 'true';
    setTestKeys(on);
    api.update({ testKeys: on });
  });

  // ---- pets ---------------------------------------------------------------------------------
  function petVisual(p) {
    const wrap = document.createElement('span');
    wrap.className = 'pet-wrap';
    if (p && p.dataUrl) {
      const img = document.createElement('img');
      img.className = 'pet'; img.alt = ''; img.src = p.dataUrl;
      wrap.appendChild(img);
    } else {
      wrap.classList.add('is-blob');
      const blob = document.createElement('span'); blob.className = 'pet-blob'; wrap.appendChild(blob);
    }
    return wrap;
  }

  // The chosen pet in the hover-radius picture, so the preview is the pet the user actually has.
  function showRadiusPet(p) {
    const wrap = $('radius-wrap');
    const img = $('radius-pet');
    if (p && p.dataUrl) {
      wrap.classList.remove('is-blob'); img.src = p.dataUrl; img.hidden = false;
    } else {
      wrap.classList.add('is-blob'); img.removeAttribute('src'); img.hidden = true;
    }
  }

  // The pet list (#96): a search field filters the tiles by name as you type, and a Refresh button
  // rescans the pet folders through the main process (rescanPets) without reopening the window. The
  // full list is kept here; paintPets() draws whatever the current search matches, so the chosen
  // tile and the selection survive a filter or a rescan.
  const petFilter = window.T3PetFilter;
  const petQ = $('pet-q'), petQClear = $('pet-q-clear'), petRefresh = $('pet-refresh');

  function updatePetSearchChrome() {
    const searching = !!petQ.value.trim();
    petQClear.hidden = !searching;
  }

  const SOURCE_ICON = { petdex: 'i-petdex', codex: 'i-openai' };
  const SOURCE_LABEL = { petdex: 'Petdex pet', codex: 'Codex pet', builtin: 'built in' };
  function paintPets() {
    const all = state.pets || [];
    const shown = petFilter.filterPets(all, petQ.value);
    const box = $('pet-picker');
    box.innerHTML = '';
    updatePetSearchChrome();
    // "No pets found" is only when there are none at all; "No pets match" when a search hides them.
    $('pets-empty').hidden = all.length > 0;
    $('pets-nomatch').hidden = !(all.length > 0 && shown.length === 0);
    if (!shown.length) { box.hidden = true; return; }
    box.hidden = false;
    const chosen = state.pet || null;
    shown.forEach((p) => {
      // A removable pet (#164, #165) is a button that also carries a small Remove control beside it,
      // so the tile keeps choosing the pet and the Remove acts on it. Both Petdex and Codex pets
      // have Remove; Pip does not.
      const removable = p.removable === true && typeof p.key === 'string' && p.key;
      const wrap = document.createElement('div');
      wrap.className = 'pet-item';
      const b = document.createElement('button');
      b.type = 'button'; b.className = 'pet-tile'; b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', String((p.key || null) === chosen));
      // Where it comes from (#164): a small icon before the name, and said in words for a screen reader.
      const src = SOURCE_LABEL[p.source] || '';
      b.setAttribute('aria-label', src ? p.name + ', ' + src : p.name);
      const name = document.createElement('span');
      name.className = 'pet-tile__name';
      if (SOURCE_ICON[p.source]) {
        const ns = 'http://www.w3.org/2000/svg';
        const icon = document.createElementNS(ns, 'svg');
        icon.setAttribute('class', 'icon pet-src pet-src--' + p.source);
        icon.setAttribute('aria-hidden', 'true');
        const use = document.createElementNS(ns, 'use');
        use.setAttribute('href', '#' + SOURCE_ICON[p.source]);
        icon.appendChild(use);
        name.title = src;
        name.appendChild(icon);
      }
      const label = document.createElement('span');
      label.className = 'pet-tile__label';
      label.textContent = p.name;
      name.appendChild(label);
      b.append(petVisual(p), name);
      wrap.appendChild(b);
      if (removable) {
        const rm = document.createElement('button');
        rm.type = 'button'; rm.className = 'pet-remove'; rm.dataset.remove = p.key;
        rm.setAttribute('aria-label', 'Remove ' + p.name);
        rm.title = 'Remove ' + p.name;
        rm.innerHTML = '<svg class="icon" aria-hidden="true"><use href="#i-x"/></svg>';
        rm.addEventListener('click', () => askRemove(p));
        wrap.appendChild(rm);
      }
      box.appendChild(wrap);
    });
    const r = radios(box, (t) => {
      const tiles = Array.prototype.slice.call(box.querySelectorAll('.pet-tile'));
      const pet = shown[tiles.indexOf(t)];
      if (pet) {
        state.pet = pet.key || null;
        state.fpsKey = pet.fpsKey;
        state.fpsDefault = pet.defaultFps;
        renderFps();
        update({ pet: pet.key || null });
      }
    });
    // One Tab stop: the chosen tile if it is shown, else the first one.
    const chosenIndex = Math.max(0, shown.findIndex((p) => (p.key || null) === chosen));
    r.items.forEach((t, i) => { t.tabIndex = i === chosenIndex ? 0 : -1; });
  }

  // Removing a pet (#164, #165) asks first, in a modal dialog in T3 Code's style: it names the pet,
  // says which folder is deleted. A Codex pet is also removed from Codex, which shares ~/.codex/pets,
  // so that case gets a warning above the buttons; Petdex keeps the plain sentence. Nothing is sent
  // until Remove is pressed, and the main process checks the folder again before deleting it, using
  // the source it listed the pet under. The answer carries the new tiles, so the picker, Browse and
  // the tray all agree at once. One dialog, reused; a state push repainting the tiles behind it
  // leaves it alone.
  const removeDlg = $('pet-remove-dialog');
  let removing = null; // the pet the dialog is asking about
  function askRemove(p) {
    if (!removeDlg || removeDlg.open) return;
    removing = p;
    $('prd-title').textContent = 'Remove ' + p.name + '?';
    const warn = $('prd-warn');
    if (p.source === 'codex') {
      $('prd-body').textContent = "This deletes its folder from Codex's pets folder (~/.codex/pets).";
      warn.textContent = 'Codex uses this folder too, so the pet is removed from Codex as well.';
      warn.hidden = false;
    } else {
      $('prd-body').textContent = 'This deletes its folder from the Petdex pets folder. You can install it again from Browse.';
      warn.textContent = '';
      warn.hidden = true;
    }
    const err = $('prd-error'); err.hidden = true; err.textContent = '';
    $('prd-go').disabled = false; $('prd-cancel').disabled = false;
    removeDlg.showModal();
    $('prd-cancel').focus(); // the safe choice has focus, as in T3 Code
  }
  if (removeDlg) {
    $('prd-cancel').addEventListener('click', () => removeDlg.close());
    // A click on the backdrop (the dialog element itself, outside its content) cancels too.
    removeDlg.addEventListener('click', (e) => { if (e.target === removeDlg && !$('prd-go').disabled) removeDlg.close(); });
    removeDlg.addEventListener('cancel', (e) => { if ($('prd-go').disabled) e.preventDefault(); }); // no Escape mid-delete
    removeDlg.addEventListener('close', () => { removing = null; });
    $('prd-go').addEventListener('click', async () => {
      const p = removing;
      if (!p) return;
      $('prd-go').disabled = true; $('prd-cancel').disabled = true;
      let res = null;
      try { res = await api.removePet(p.key); } catch (e) { res = { ok: false, reason: e && e.message ? e.message : 'unknown error' }; }
      if (res && res.ok) {
        if (Array.isArray(res.pets)) {
          renderPets(res.pets, res.pet);
          const current = res.pets.find((x) => (x.key || null) === (res.pet || null)) || res.pets[0];
          showRadiusPet(current);
          renderFps();
        }
        if (browse) browse.refreshInstalled();
        removeDlg.close();
        // The removed tile is gone, so focus would fall to the page: put it on the pet picker.
        const tile = $('pet-picker').querySelector('.pet-tile[tabindex="0"]');
        if (tile) tile.focus();
      } else {
        $('prd-go').disabled = false; $('prd-cancel').disabled = false;
        const err = $('prd-error');
        err.textContent = (res && res.reason) || 'Could not remove that pet.';
        err.hidden = false;
      }
    });
  }

  // The state carries the full list and the chosen key; remember both and repaint through the filter.
  function renderPets(pets, current) {
    state.pets = Array.isArray(pets) ? pets : [];
    state.pet = current || null;
    paintPets();
  }

  petQ.addEventListener('input', paintPets);
  petQ.addEventListener('keydown', (e) => { if (e.key === 'Escape' && petQ.value) { e.preventDefault(); petQ.value = ''; paintPets(); } });
  petQClear.addEventListener('click', () => { petQ.value = ''; paintPets(); petQ.focus(); });

  // Refresh rescans ~/.petdex/pets and ~/.codex/pets via the main process and keeps the selection.
  petRefresh.addEventListener('click', async () => {
    if (petRefresh.disabled) return;
    petRefresh.disabled = true;
    petRefresh.setAttribute('aria-busy', 'true');
    try {
      const res = await api.rescanPets();
      if (res && Array.isArray(res.pets)) {
        renderPets(res.pets, res.pet);
        const current = res.pets.find((p) => (p.key || null) === (res.pet || null)) || res.pets[0];
        showRadiusPet(current);
        renderFps();
      }
    } finally {
      petRefresh.disabled = false;
      petRefresh.removeAttribute('aria-busy');
    }
  });

  // ---- Petdex Browse (#163) ---------------------------------------------------------------------
  // The Installed / Browse switch in the Pet pane. Browse is built once, lazily: nothing is created
  // and no request is sent until the tab is first opened, and the tab says nothing about Petdex
  // until then (owner decision, #163). The view choice (list/grid) is remembered in settings.json.
  const petSubtabs = Array.prototype.slice.call(document.querySelectorAll('#pet-subtabs [role="tab"]'));
  function petSubtab(tab, focus) {
    petSubtabs.forEach((t) => {
      const on = t === tab;
      t.setAttribute('aria-selected', String(on));
      t.tabIndex = on ? 0 : -1;
      $(t.getAttribute('aria-controls')).hidden = !on;
    });
    if (focus) tab.focus();
    const browsing = tab.id === 'st-browse';
    if (browsing && !browse && window.createBrowse) {
      browse = window.createBrowse({
        api,
        mount: $('browse'),
        // Browse installs into ~/.petdex/pets, so only pets there count as installed for it (#164):
        // a Codex-only copy with the same name shows Install, not a tick.
        installed: () => (state.pets || []).filter((p) => p.source === 'petdex').map((p) => p.key).filter(Boolean),
        usePet: (key) => { state.pet = key; update({ pet: key }); },
        onInstalled: (pets) => { renderPets(pets, state.pet); },
        onKind: (kind) => { state.browseKind = kind; api.update({ browseKind: kind }); },
      });
      browse.setView(state.browseView || 'list');
      browse.setKind(state.browseKind || '');
    }
    if (browse) browse.setOpen(browsing);
  }
  petSubtabs.forEach((t, i) => {
    t.addEventListener('click', () => petSubtab(t, false));
    t.addEventListener('keydown', (e) => {
      let d = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (e.key === 'Home') d = -i; else if (e.key === 'End') d = petSubtabs.length - 1 - i;
      if (d === undefined) return;
      e.preventDefault();
      petSubtab(petSubtabs[Math.max(0, Math.min(petSubtabs.length - 1, i + d))], true);
    });
  });
  // View switch inside Browse; the choice is remembered. The kind filter saves its own choice
  // through browse's onKind (see src/settings/browse.js).
  $('browse-view').querySelectorAll('[role="radio"]').forEach((b) => b.addEventListener('click', () => {
    if (!browse) return;
    browse.setView(b.dataset.view);
    state.browseView = browse.view();
    api.update({ browseView: state.browseView });
  }));

  // Frame rate (#117): per-pet frames per second slider.
  // Saved by the pet's name, not its folder (#130). The main process says which key the pet in use
  // saves under (state.fpsKey) and its own default rate (state.fpsDefault), so a pet loaded from a path
  // works too. Choosing a tile sets both from the tile at once, before the main process answers.
  function currentFpsKey() {
    return typeof state.fpsKey === 'string' && state.fpsKey ? state.fpsKey : ':builtin';
  }
  function currentPetDefaultFps() {
    return Number.isInteger(state.fpsDefault) ? state.fpsDefault : 8;
  }
  function ownFps(key) {
    return state.petFps && Object.hasOwn(state.petFps, key) ? state.petFps[key] : undefined;
  }

  function renderFps() {
    const key = currentFpsKey();
    const defaultFps = currentPetDefaultFps();
    const custom = ownFps(key);
    const v = Number.isInteger(custom) ? custom : defaultFps;
    const slider = $('fps');
    if (slider) {
      slider.value = String(v);
      slider.setAttribute('aria-valuetext', `${v} frames per second`);
    }
    const val = $('fps-val');
    if (val) val.textContent = `${v} fps`;
    const reset = $('fps-reset');
    if (reset) reset.hidden = !Number.isInteger(custom);
  }

  (function () {
    const slider = $('fps');
    const reset = $('fps-reset');
    if (!slider) return;
    let saveTimer = 0;
    const save = () => {
      clearTimeout(saveTimer);
      api.update({ petFps: { ...state.petFps } });
    };
    slider.addEventListener('input', () => {
      const key = currentFpsKey();
      const v = +slider.value;
      if (!state.petFps) state.petFps = {};
      state.petFps[key] = v;
      renderFps();
      clearTimeout(saveTimer);
      saveTimer = setTimeout(save, 150);
    });
    slider.addEventListener('change', () => {
      clearTimeout(saveTimer);
      save();
    });
    if (reset) {
      reset.addEventListener('click', () => {
        clearTimeout(saveTimer);
        const key = currentFpsKey();
        if (ownFps(key) !== undefined) {
          const next = { ...state.petFps };
          delete next[key];
          state.petFps = next;
          renderFps();
          api.update({ petFps: next });
        }
      });
    }
  })();

  // Animation pause (#118, #139): one global slider, 0 s to 10 s in half-second steps. 0 s means no pause. The
  // reset button shows only when the value is not the default (2.5 s).
  const IDLE_DEFAULT_MS = 2500;
  function renderIdlePause(ms) {
    state.idleDelayMs = ms;
    const slider = $('idle-pause');
    if (!slider) return;
    const secs = ms / 1000;
    slider.value = String(ms);
    slider.setAttribute('aria-valuetext', `${secs} ${secs === 1 ? 'second' : 'seconds'}`);
    $('idle-pause-val').textContent = `${secs} s`;
    $('idle-pause-reset').hidden = ms === IDLE_DEFAULT_MS;
  }
  (function () {
    const slider = $('idle-pause');
    const reset = $('idle-pause-reset');
    if (!slider) return;
    let saveTimer = 0;
    const save = () => { clearTimeout(saveTimer); api.update({ idleDelayMs: state.idleDelayMs }); };
    slider.addEventListener('input', () => {
      renderIdlePause(+slider.value);
      clearTimeout(saveTimer);
      saveTimer = setTimeout(save, 150);
    });
    slider.addEventListener('change', save);
    reset.addEventListener('click', () => {
      renderIdlePause(IDLE_DEFAULT_MS);
      save();
    });
  })();

  // Size (#142): one global slider, 50% to 200% in 25% steps, applied live. The setting is saved as
  // a multiplier (`petScale`, 0.5 to 2); the slider works in whole percent. The reset button shows
  // only when the value is not 100%.
  const SIZE_DEFAULT_PCT = 100;
  function renderSize(scale) {
    const pct = Math.round(scale * 100);
    state.petScale = scale;
    const slider = $('size');
    if (!slider) return;
    slider.value = String(pct);
    slider.setAttribute('aria-valuetext', `${pct} percent`);
    $('size-val').textContent = `${pct}%`;
    $('size-reset').hidden = pct === SIZE_DEFAULT_PCT;
  }
  (function () {
    const slider = $('size');
    const reset = $('size-reset');
    if (!slider) return;
    let saveTimer = 0;
    const save = () => { clearTimeout(saveTimer); api.update({ petScale: state.petScale }); };
    slider.addEventListener('input', () => {
      renderSize(+slider.value / 100);
      clearTimeout(saveTimer);
      saveTimer = setTimeout(save, 150);
    });
    slider.addEventListener('change', save);
    reset.addEventListener('click', () => {
      renderSize(SIZE_DEFAULT_PCT / 100);
      save();
    });
  })();

  // The hover-radius setting: a range with a live preview. Dragging moves the ring at once and saves
  // on release (and on every step for the arrow keys), so the overlay follows without a round trip
  // per pixel. The value is CFG.gazeRadius: CSS px at 3x, the unit the pet's gaze already uses.
  function renderRadius(px) {
    state.gaze = px;
    const r = $('radius');
    r.value = String(px);
    paintRadius();
  }
  function paintRadius() {
    const r = $('radius'), ring = $('ring'), tag = $('radius-tag');
    const v = +r.value;
    ring.style.width = ring.style.height = Math.min(v, 330) * 0.78 + 'px';
    tag.textContent = v + ' px';
    r.setAttribute('aria-valuetext', v + ' pixels');
  }
  (function () {
    const r = $('radius');
    let saveTimer = 0;
    const save = () => { clearTimeout(saveTimer); api.update({ gazeRadius: +r.value }); };
    r.addEventListener('input', () => {
      paintRadius();
      clearTimeout(saveTimer);
      saveTimer = setTimeout(save, 150);
    });
    r.addEventListener('change', save);
    paintRadius();
  })();

  // ---- theme --------------------------------------------------------------------------------
  // Light, Dark or Match system (#19), saved in settings.json. The main process resolves the choice
  // (Match system follows the OS) and pushes the answer on settings:theme; this window and the
  // overlay both set data-theme from it, so the pill, cards, menu and this window always agree.
  // design/tokens.css holds the two palettes; nothing here invents a colour.
  function paintTheme(t) {
    if (t === 'light') root.setAttribute('data-theme', 'light');
    else if (t === 'dark') root.setAttribute('data-theme', 'dark');
  }
  function renderThemeChoice(v) {
    state.theme = v === 'light' || v === 'dark' ? v : 'auto';
    const items = $('theme-seg').querySelectorAll('[role="radio"]');
    items.forEach((b) => b.setAttribute('aria-checked', String(b.dataset.themeSet === state.theme)));
    themeRadios.sync();
  }
  const themeRadios = radios($('theme-seg'), (b) => {
    const v = b.dataset.themeSet;
    renderThemeChoice(v);
    update({ theme: v });
  });
  api.onTheme(paintTheme);

  // ---- live data (#23) ----------------------------------------------------------------------
  // The optional WebSocket source. This pane only ever sees the pairing state, never the token: the
  // token is entered here, handed to the main process and forgotten (the field is cleared), and the
  // main process answers with the state, not the token. See src/main/live-service.js.
  const PHASE = {
    'not paired': { text: 'Not paired', icon: 'circle-dashed', hint: 'Not paired. In T3 Code, open Settings → Sharing & access. Turn on Network access and create a pairing link. Or run t3 auth pairing create --token-live.' },
    off: { text: 'Not paired', icon: 'circle-dashed', hint: 'Not paired. In T3 Code, open Settings → Sharing & access. Turn on Network access and create a pairing link. Or run t3 auth pairing create --token-live.' },
    connecting: { text: 'Connecting…', icon: 'circle-dashed', hint: 'Trying to reach T3 Code.' },
    connected: { text: 'Connected', icon: 'circle-check', hint: 'Connected. Cards update live.' },
    failed: { text: 'Connection failed', icon: 'circle-alert', hint: 'Could not connect. Check the token. Make sure T3 Code runs.' },
  };

  function renderPairing(p) {
    if (!p) return;
    const known = PHASE[p.phase] || PHASE.off;
    const chip = $('pair-state');
    chip.dataset.phase = p.phase;
    chip.querySelector('use').setAttribute('href', `#i-${p.paired ? known.icon : 'circle-dashed'}`);
    $('pair-state-text').textContent = p.paired ? known.text : 'Not paired';
    $('pair-hint').textContent = p.viaEnv
      ? 'Paired for this run only.'
      : known.hint;
    // The form shows when not paired; once paired, the replace and unpair buttons do.
    $('pair-form').hidden = p.paired;
    $('pair-actions').hidden = !p.paired;
    state.paired = !!p.paired;
    paintPairMessage('');
  }

  let pairBusy = false;
  function paintPairMessage(text, ok) {
    const msg = $('pair-msg');
    msg.textContent = text || '';
    msg.dataset.show = text ? 'true' : 'false';
    msg.dataset.tone = ok ? 'ok' : 'error';
  }

  function showPairForm(open) {
    // Cancelling a replace is only possible when a token is already paired; pairing the first
    // time has nowhere to go back to.
    const replacing = open && state.paired;
    $('pair-form').hidden = !open;
    $('pair-actions').hidden = open;
    $('pair-cancel').hidden = !replacing;
    if (open) { $('pair-token').value = ''; $('pair-token').focus(); }
  }

  $('pair-save').addEventListener('click', async () => {
    if (pairBusy) return;
    const token = $('pair-token').value.trim();
    if (!token) { paintPairMessage('Enter a token first.'); return; }
    $('pair-token').value = ''; // never kept in this window beyond the hand-off
    pairBusy = true;
    $('pair-save').disabled = true;
    try {
      const res = await api.pair(token);
      if (res && res.saved) {
        paintPairMessage('Token saved. Connecting…', true);
        renderPairing(res.state);
      } else {
        paintPairMessage((res && res.error) || 'Could not save the token.');
        showPairForm(true);
      }
    } finally {
      pairBusy = false;
      $('pair-save').disabled = false;
    }
  });
  $('pair-token').addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); $('pair-save').click(); } });
  $('pair-replace').addEventListener('click', () => showPairForm(true));
  $('pair-cancel').addEventListener('click', () => { showPairForm(false); paintPairMessage(''); });
  $('pair-unpair').addEventListener('click', async () => {
    const res = await api.unpair();
    renderPairing(res && res.state);
    showPairForm(false);
    paintPairMessage('Unpaired.', true);
  });

  // What the connection makes possible (#25). 'yes' when the socket is up, else 'no'.
  function renderCapabilities(c) {
    const yes = 'Available while connected';
    const no = 'Needs the connection';
    $('pair-cap-stop').textContent = c && c.interrupt ? yes : no;
    $('pair-cap-send').textContent = c && c.dispatch ? yes : no;
  }

  // ---- automatic updates (#169) ---------------------------------------------------------------
  // Settings > About shows the updater's state: a plain line, the release notes as text while an
  // update is offered, and at most one button beyond "Check for updates" ("Update", then
  // "Restart now"). The main process builds the words (src/shared/update-state.js); nothing here
  // ever puts text in as HTML, so a release note cannot become markup.
  function renderUpdate(u) {
    if (!u) return;
    state.update = u;
    const msg = $('update-message');
    msg.textContent = u.message || '';
    msg.classList.toggle('is-error', u.tone === 'error');
    const check = $('update-check');
    check.disabled = !u.canCheck;
    const busy = u.kind === 'checking' || u.kind === 'downloading';
    if (busy) check.setAttribute('aria-busy', 'true'); else check.removeAttribute('aria-busy');
    const primary = $('update-primary');
    if (u.primary && u.primary.label) {
      primary.hidden = false;
      primary.textContent = u.primary.label;
      primary.dataset.action = u.primary.action;
      primary.disabled = false;
    } else {
      primary.hidden = true;
      primary.removeAttribute('data-action');
    }
    // The notes while an update is offered or on its way. The main process has already read them
    // into blocks of text (#190); they are built here with createElement and textContent only, so a
    // release note is shown as written and never parsed as markup.
    const notes = u.notes || '';
    const blocks = u.blocks || [];
    const host = $('update-notes');
    host.hidden = (!notes && !blocks.length) || (u.kind !== 'available' && u.kind !== 'downloading');
    // A download's progress repaints About often; the notes only change with a different update.
    const key = JSON.stringify(blocks);
    if (host.dataset.blocks !== key) {
      host.dataset.blocks = key;
      renderNotes(host, blocks);
    }
  }

  // Release-note blocks (#190) as real elements: an h4 for a heading, a p for a paragraph, and one
  // ul per run of items, nested by depth so screen readers get real lists. A bold run is a strong
  // and a code run a code; the text goes in with textContent and nothing else.
  function renderNotes(host, blocks) {
    host.textContent = '';
    const open = []; // the lists in progress, outermost first: { depth, ul, li }
    function closeTo(depth) {
      while (open.length && open[open.length - 1].depth >= depth) open.pop();
    }
    blocks.forEach((b) => {
      if (b.kind === 'item') {
        const depth = Math.max(0, b.depth | 0);
        closeTo(depth + 1);
        if (!open.length || open[open.length - 1].depth !== depth) {
          const ul = document.createElement('ul');
          ul.className = 'update-notes__list';
          const parent = open[open.length - 1];
          (parent && parent.li ? parent.li : host).appendChild(ul);
          open.push({ depth, ul, li: null });
        }
        const list = open[open.length - 1];
        const li = document.createElement('li');
        list.li = li;
        list.ul.appendChild(li);
        appendRuns(li, b.runs);
        return;
      }
      // A paragraph after a nested list inside an item stays in that item; anything else ends the lists.
      const depth = b.kind === 'paragraph' ? Math.max(0, b.depth | 0) : -1;
      closeTo(depth + 1);
      const owner = depth >= 0 && open.length && open[open.length - 1].depth === depth ? open[open.length - 1].li : null;
      if (!owner) closeTo(0);
      const el = document.createElement(b.kind === 'heading' ? 'h4' : 'p');
      el.className = b.kind === 'heading' ? 'update-notes__heading' : 'update-notes__para';
      appendRuns(el, b.runs);
      (owner || host).appendChild(el);
    });
  }

  function appendRuns(el, runs) {
    (runs || []).forEach((r) => {
      if (!r || !r.text) return;
      let node = document.createTextNode(r.text);
      if (r.code) {
        const code = document.createElement('code');
        code.appendChild(node);
        node = code;
      }
      if (r.bold) {
        const strong = document.createElement('strong');
        strong.appendChild(node);
        node = strong;
      }
      el.appendChild(node);
    });
  }

  // Each button answers with the About view right after the action, so the pane moves at once; the
  // main process pushes later changes (progress, an error, the download finishing) on settings:state.
  async function updateAction(fn) {
    const primary = $('update-primary');
    const check = $('update-check');
    primary.disabled = true;
    check.disabled = true;
    const next = await fn().catch(() => null);
    renderUpdate(next || state.update); // the state right after the action, or the one already shown
  }
  $('update-check').addEventListener('click', () => updateAction(() => api.updateCheck()));
  $('update-primary').addEventListener('click', () => {
    const fn = $('update-primary').dataset.action === 'restart' ? api.updateRestart : api.updateDownload;
    updateAction(() => fn());
  });

  // ---- window controls ----------------------------------------------------------------------
  $('wc-min').addEventListener('click', () => api.minimize());
  $('wc-max').addEventListener('click', () => api.maximize());
  $('wc-close').addEventListener('click', () => api.close());
  document.addEventListener('keydown', (e) => {
    // Never close while a key capture is waiting for a key: Escape there means "cancel the capture".
    if (e.key === 'Escape' && document.activeElement !== q && !q.value && document.activeElement.dataset.listening !== 'true') api.close();
  });

  // ---- start --------------------------------------------------------------------------------
  disableUnbuilt();
  setTestKeys(false); // matches the HTML; the saved value arrives with the first state
  renderPoll(state.pollMs || 1000);
  api.get().then((next) => {
    if (!next) return;
    apply(next);
    if (next.section) { state.section = next.section; show(tabFor(next.section), false); }
  });
  api.onState((next) => apply(next));
})();
