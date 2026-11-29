// The settings window renderer. Plain JS, no framework, createElement only. It asks the main process
// for the current state (src/main/settings-window.js), renders it, and sends changes back; the main
// process is the one that validates and saves, and answers with the new state, so the window never
// drifts from settings.json. Sections follow T3's settings sidebar (design/settings.html).
(function () {
  'use strict';
  const api = window.settingsAPI;
  const root = document.documentElement;
  const state = { section: 'general', theme: 'auto' };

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
  index.push({ el: $('pet-picker') || $('p-pets'), tab: $('t-pets'), title: 'Choose your pet', hint: 'pip pets folder', section: 'Pets' });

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
    }
  }

  function update(patch) {
    const next = api.update(patch);
    // The section is kept here as well, so a section change made in this window is not lost while
    // the main process is still answering; the returned state is the record.
    if (patch.section) state.section = patch.section;
    apply(next);
    return next;
  }

  function setFollow(on) {
    state.follow = !!on;
    $('follow').setAttribute('aria-checked', String(state.follow));
    api.update({ follow: state.follow });
  }
  $('follow').addEventListener('click', () => setFollow(!state.follow));
  // Enter and Space on a role="switch" go through click, so only the click handler is needed.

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

  function renderPets(pets, current) {
    const box = $('pet-picker');
    box.innerHTML = '';
    $('pets-empty').hidden = pets.length > 0;
    if (!pets.length) return;
    const chosen = current || null;
    pets.forEach((p) => {
      const b = document.createElement('button');
      b.type = 'button'; b.className = 'pet-tile'; b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', String((p.key || null) === chosen));
      b.setAttribute('aria-label', p.name);
      const name = document.createElement('span');
      name.className = 'pet-tile__name';
      name.textContent = p.name;
      b.append(petVisual(p), name);
      box.appendChild(b);
    });
    const r = radios(box, (t) => {
      const i = Array.prototype.indexOf.call(box.children, t);
      const pet = pets[i];
      if (pet) update({ pet: pet.key || null });
    });
    // One Tab stop: the chosen tile, or the first one.
    const chosenIndex = Math.max(0, pets.findIndex((p) => (p.key || null) === chosen));
    r.items.forEach((t, i) => { t.tabIndex = i === chosenIndex ? 0 : -1; });
  }

  // The hover-radius preview, shown but disabled until the radius becomes a setting.
  (function () {
    const r = $('radius'), ring = $('ring'), tag = $('radius-tag');
    function setR() {
      const v = +r.value;
      ring.style.width = ring.style.height = Math.min(v, 330) * 0.78 + 'px';
      tag.textContent = v + ' px';
      r.setAttribute('aria-valuetext', v + ' pixels');
    }
    r.addEventListener('input', setR);
    setR();
  })();

  // ---- theme --------------------------------------------------------------------------------
  // The window follows the OS through tokens.css. Until a saved theme setting exists, Light and
  // Dark are a local preview of this window only; Match system is the saved behaviour.
  const media = window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null;
  const reportBackground = () => {
    const dark = state.theme === 'dark' || (state.theme === 'auto' && !!media && media.matches);
    api.setTheme(dark ? 'dark' : 'light');
  };
  radios($('theme-seg'), (b) => {
    const v = b.dataset.themeSet;
    state.theme = v;
    if (v === 'auto') root.removeAttribute('data-theme'); else root.setAttribute('data-theme', v);
    reportBackground();
  });

  // ---- window controls ----------------------------------------------------------------------
  $('wc-min').addEventListener('click', () => api.minimize());
  $('wc-max').addEventListener('click', () => api.maximize());
  $('wc-close').addEventListener('click', () => api.close());
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && document.activeElement !== q && !q.value) api.close();
  });

  // ---- start --------------------------------------------------------------------------------
  disableUnbuilt();
  api.get().then((next) => {
    if (!next) return;
    apply(next);
    if (next.section) { state.section = next.section; show(tabFor(next.section), false); }
    reportBackground();
  });
  api.onState((next) => apply(next));
})();
