// The Petdex Browse tab inside Settings → Pet (#163). Opened from the Installed/Browse switch, it
// is the only place in the app that talks to Petdex, and it does so only while it is open: no
// timers, no background calls, nothing fetched until Browse is shown.
//
// The renderer never names a URL or a path. It asks the main process (src/main/settings-window.js,
// hooks.petdex in src/main/petdex.js) by slug: the catalogue, one sheet for the preview, a stored
// thumbnail, an install, a cleared cache. The rows come from src/shared/vlist.js, so 5,400 pets
// cost the same as the twenty-odd rows on screen.
//
// Thumbnails: Petdex has no small images — a sheet is about 2 MB WebP, and Electron's nativeImage
// cannot even decode WebP (spike, #163). So the renderer decodes each sheet once (createImageBitmap
// runs in this process, where Chromium can), keeps only a 64 px first-frame PNG (memory + a disk
// copy through the main process), and drops the full sheet at once. No more than four sheets are
// downloading at a time, and only for tiles on screen.
(function (root, factory) {
  root.createBrowse = factory(window.T3Petdex, window.T3VList);
})(typeof self !== 'undefined' ? self : this, function (P, V) {
  'use strict';

  const THUMB_CONCURRENT = 4;   // owner's example cap (#163)
  const ROW_H = 44;             // list row height, px
  const TILE_H = 122;           // grid row height (64 px thumb + names + gaps), px
  const TILE_W = 116;           // grid tile width incl. gap, px
  const PREVIEW_FPS = 8;        // the Petdex default frame rate

  const KIND_LABEL = { '': 'All', character: 'Character', creature: 'Creature', object: 'Object' };

  // deps: { api: settingsAPI, mount, rowRoot, gridRoot, installed(): pet keys, usePet(key),
  //         onInstalled(pets): after an install refreshed the list, takedown() }
  function create(deps) {
    const api = deps.api;
    const $ = (id) => deps.mount.querySelector('#' + id);
    let open = false;              // is Browse the shown sub-tab right now
    let pets = [];                 // the compact catalogue, as parsed by the main process
    let installed = new Set();     // slugs already installed (folder name === slug)
    let selected = null;           // the pet shown in the detail panel
    let view = 'list';             // 'list' | 'grid', remembered by the caller
    let loading = false;
    let query = '', kind = '';
    let shown = pets;              // the filtered list the list/grid draws

    const statusEl = $('browse-status');
    const detail = $('browse-detail');
    const listScroll = $('browse-scroll');
    const gridScroll = $('browse-grid-scroll');
    const installBtn = $('browse-install');
    const useBtn = $('browse-use');
    const pageLink = $('browse-page');
    const previewWrap = $('browse-preview');
    const previewImg = $('browse-preview-img');

    const thumbCache = new Map();  // slug -> small png data URL (kept small; sheets are dropped)
    const pending = new Set();     // slugs decoding or downloading right now
    const queue = [];              // slugs waiting for a slot
    let running = 0;
    let paused = false; // the window is hidden or minimised: no new thumbnail work (#163)

    function setStatus(text, tone) {
      statusEl.textContent = text || '';
      statusEl.dataset.tone = tone || '';
    }

    function filter() { shown = P.filterPets(pets, query, kind); }

    // ---- the list view (virtualised) ------------------------------------------------------------
    const vlist = V.create({
      viewport: listScroll, height: ROW_H, overscan: 5,
      count: () => shown.length,
      create() {
        const b = document.createElement('button');
        b.type = 'button'; b.className = 'brow';
        const name = document.createElement('span'); name.className = 'brow__name';
        const by = document.createElement('span'); by.className = 'brow__by';
        const kd = document.createElement('span'); kd.className = 'brow__kind';
        b.append(name, by, kd);
        b.addEventListener('click', () => select(b.dataset.slug));
        return b;
      },
      update(el, index) {
        const p = shown[index];
        el.dataset.slug = p ? p.slug : '';
        el.querySelector('.brow__name').textContent = p ? p.name : '';
        el.querySelector('.brow__by').textContent = p && p.by ? p.by : '';
        el.querySelector('.brow__kind').textContent = p ? KIND_LABEL[p.kind] || p.kind : '';
        el.classList.toggle('is-selected', !!p && p.slug === selected);
        el.classList.toggle('is-installed', !!p && installed.has(p.slug));
      },
    });

    // ---- the grid view (also row-virtualised; each vlist row is a line of tiles) ---------------
    function cols() {
      const w = gridScroll.clientWidth || 600;
      return Math.max(2, Math.floor((w - 8) / TILE_W));
    }
    let lastCols = 0;
    const grid = V.create({
      viewport: gridScroll, height: TILE_H, overscan: 2,
      count: () => Math.ceil(shown.length / (lastCols || 1)),
      create() {
        const row = document.createElement('div');
        row.className = 'btiles';
        return row;
      },
      update(row, index) {
        const c = lastCols;
        const from = index * c, to = Math.min(shown.length, from + c);
        if (row.children.length !== c) {
          row.innerHTML = '';
          for (let i = 0; i < c; i++) {
            const t = document.createElement('button');
            t.type = 'button'; t.className = 'btile';
            const img = document.createElement('img'); img.className = 'btile__img'; img.alt = ''; img.decoding = 'async';
            const name = document.createElement('span'); name.className = 'btile__name';
            t.append(img, name);
            t.addEventListener('click', () => select(t.dataset.slug));
            row.appendChild(t);
          }
        }
        for (let i = 0; i < c; i++) {
          const t = row.children[i];
          const p = shown[from + i];
          if (!p) { t.hidden = true; continue; }
          t.hidden = false;
          t.dataset.slug = p.slug;
          t.querySelector('.btile__name').textContent = p.name;
          t.classList.toggle('is-selected', p.slug === selected);
          t.classList.toggle('is-installed', installed.has(p.slug));
          const img = t.querySelector('.btile__img');
          const cached = thumbCache.get(p.slug);
          if (cached) { if (img.dataset.slug !== p.slug) { img.dataset.slug = p.slug; img.src = cached; } }
          else if (img.dataset.slug !== p.slug || !img.src) { img.dataset.slug = p.slug; img.removeAttribute('src'); queueThumb(p.slug); }
        }
      },
    });

    // ---- thumbnails: queue of 4, decode in this process, then drop the sheet ---------------------
    function queueThumb(slug) {
      if (pending.has(slug) || thumbCache.has(slug)) return;
      pending.add(slug);
      queue.push(slug);
      pump();
    }
    function pump() {
      while (running < THUMB_CONCURRENT && queue.length && open && !paused && view === 'grid') {
        const slug = queue.shift();
        running += 1;
        makeThumb(slug).finally(() => { running -= 1; pending.delete(slug); pump(); });
      }
    }
    async function makeThumb(slug) {
      if (!open) return;
      const stored = await api.browseThumbGet(slug);
      if (stored) { thumbCache.set(slug, stored); paintThumb(slug, stored); return; }
      const res = await api.browseSheet(slug);
      if (!res || !res.ok || !open) return;
      // Decode through an <img> (img-src allows data:) rather than fetch: the page's CSP keeps
      // connect-src on 'self'. Drawing a data: image does not taint the canvas.
      const img = new Image();
      img.decoding = 'async';
      try {
        await new Promise((resolve, reject) => { img.onload = resolve; img.onerror = reject; img.src = res.dataUrl; });
        const w = 64, h = Math.max(1, Math.round(64 * (208 / 192)));
        const cv = document.createElement('canvas'); cv.width = w; cv.height = h;
        cv.getContext('2d').drawImage(img, 0, 0, 192, 208, 0, 0, w, h); // first frame of row 0
        const png = cv.toDataURL('image/png');
        thumbCache.set(slug, png);
        paintThumb(slug, png);
        api.browseThumbPut(slug, png); // fire and forget; a refused put only costs a re-decode
      } catch { /* a sheet we cannot decode just keeps its blank tile */ }
      img.src = ''; // drop the decoded sheet at once
    }
    function paintThumb(slug, png) {
      document.querySelectorAll('img.btile__img[data-slug="' + CSS.escape(slug) + '"]').forEach((img) => {
        img.src = png;
      });
    }

    // ---- selection and the animated preview ------------------------------------------------------
    let previewSeq = 0;
    async function select(slug) {
      if (!slug) return;
      selected = slug;
      const p = pets.find((x) => x.slug === slug);
      if (!p) return;
      detail.hidden = false;
      $('browse-dl-name').textContent = p.name;
      $('browse-dl-by').textContent = p.by ? 'by ' + p.by : '';
      $('browse-dl-kind').textContent = KIND_LABEL[p.kind] || p.kind;
      const url = P.petPageUrl(p.slug);
      pageLink.hidden = !url;
      pageLink.dataset.url = url || '';
      markButtons(p.slug);
      // force: the selected class changed, but the window range usually did not, and paint()
      // would otherwise skip the row updates.
      vlist.refresh(true); grid.refresh(true);
      const seq = ++previewSeq;
      previewImg.classList.remove('is-anim'); previewImg.removeAttribute('src');
      previewWrap.dataset.state = 'loading';
      const res = await api.browseSheet(p.slug);
      if (seq !== previewSeq || !open) return; // a newer selection, or Browse closed while loading
      if (!res || !res.ok) { previewWrap.dataset.state = 'error'; return; }
      previewImg.src = res.dataUrl;
      previewWrap.dataset.state = 'ready';
      // The class always goes on; settings.css decides whether it runs (prefers-reduced-motion,
      // and the data-motion override in design/tokens.css).
      previewImg.classList.add('is-anim');
    }
    function markButtons(slug) {
      const have = installed.has(slug);
      installBtn.hidden = have;
      useBtn.hidden = !have;
    }

    // ---- data -----------------------------------------------------------------------------------
    async function load(force) {
      if (loading) return;
      loading = true;
      installBtn.disabled = true;
      setStatus(force ? 'Refreshing…' : 'Loading Petdex…');
      const res = await api.browseCatalogue(force);
      loading = false;
      installBtn.disabled = false;
      if (!open) return; // the tab closed while we waited; nothing left to paint
      if (!res || !res.ok) {
        setStatus(res && res.reason === 'offline'
          ? 'You are offline. Petdex could not be reached. Pets already installed still work.'
          : 'Petdex could not be reached (' + ((res && res.reason) || 'error') + ').');
        return;
      }
      pets = res.pets || [];
      filter();
      installed = new Set(deps.installed().filter(Boolean));
      setStatus(res.stale ? 'Showing the saved list. Petdex could not be reached.'
        : (shown.length === pets.length ? pets.length + ' pets on Petdex' : shown.length + ' of ' + pets.length + ' pets'),
        res.stale ? 'warn' : '');
      lastCols = view === 'grid' ? cols() : lastCols;
      listScroll.scrollTop = 0; gridScroll.scrollTop = 0;
      repaint();
      pump();
    }
    function repaint() {
      if (view === 'list') vlist.refresh(true); else { lastCols = cols(); grid.refresh(true); }
      $('browse-empty').hidden = !(pets.length && shown.length === 0);
    }
    function refreshInstalled() {
      installed = new Set(deps.installed().filter(Boolean));
      if (selected) markButtons(selected);
      repaint();
    }

    // ---- open / close (no work, no memory, while closed) ----------------------------------------
    function setOpen(on) {
      if (on === open) return;
      open = on;
      if (on) {
        if (!pets.length && !loading) load(false);
        else { setStatus(shown.length + ' pets'); repaint(); pump(); }
      } else {
        stopPreview();
        queue.length = 0; // drop queued thumbnail work; running decodes finish and are ignored
      }
    }
    function stopPreview() {
      previewSeq += 1;
      previewImg.classList.remove('is-anim');
      previewImg.removeAttribute('src'); // free the sheet the preview was holding
      previewWrap.dataset.state = 'idle';
      detail.hidden = !selected;
    }
    // Window hidden or minimised: freeze the preview until it is back (settings.css pauses the
    // animation while the mount says data-paused). Queued thumbnail work is not started either.
    function setPaused(paused) {
      deps.mount.dataset.paused = String(!!paused);
    }

    // ---- controls -------------------------------------------------------------------------------
    $('browse-q').addEventListener('input', (e) => { query = e.target.value; filter(); $('browse-q-clear').hidden = !query; repaint(); setStatus(shown.length === pets.length ? '' : shown.length + ' of ' + pets.length + ' pets'); });
    $('browse-q').addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && e.target.value) { e.preventDefault(); e.stopPropagation(); e.target.value = ''; query = ''; filter(); $('browse-q-clear').hidden = true; repaint(); }
    });
    $('browse-q-clear').addEventListener('click', () => { $('browse-q').value = ''; query = ''; filter(); $('browse-q-clear').hidden = true; repaint(); $('browse-q').focus(); });
    $('browse-kind').querySelectorAll('[role="radio"]').forEach((b) => b.addEventListener('click', () => {
      $('browse-kind').querySelectorAll('[role="radio"]').forEach((o) => o.setAttribute('aria-checked', String(o === b)));
      kind = b.dataset.kind || '';
      filter(); repaint();
    }));
    $('browse-refresh').addEventListener('click', () => load(true));
    $('browse-clear-cache').addEventListener('click', async () => {
      const res = await api.browseClearCache();
      thumbCache.clear();
      document.querySelectorAll('img.btile__img').forEach((img) => { img.removeAttribute('src'); img.dataset.slug = ''; });
      setStatus(res && res.ok ? 'Cache cleared.' : 'The cache could not be cleared.');
      pump();
    });
    installBtn.addEventListener('click', async () => {
      if (!selected || installBtn.disabled) return;
      installBtn.disabled = true;
      installBtn.dataset.busy = 'true';
      const res = await api.browseInstall(selected);
      installBtn.disabled = false;
      installBtn.dataset.busy = 'false';
      if (res && res.ok) {
        if (Array.isArray(res.pets)) deps.onInstalled(res.pets);
        refreshInstalled();
        setStatus('Installed ' + ((res.name && res.name) || selected) + '. Pick it below, or press Use.', 'ok');
      } else {
        setStatus('Could not install that pet: ' + ((res && res.reason) || 'unknown error') + '.', 'error');
      }
    });
    useBtn.addEventListener('click', () => { if (selected) deps.usePet(selected); });
    pageLink.addEventListener('click', (e) => { e.preventDefault(); if (pageLink.dataset.url) api.browseOpen(pageLink.dataset.url); });
    $('browse-takedown').addEventListener('click', (e) => { e.preventDefault(); api.browseOpen(P.TAKEDOWN_URL); });

    // Keyboard: Up/Down move the selection through the filtered list.
    deps.mount.addEventListener('keydown', (e) => {
      if ((e.key !== 'ArrowDown' && e.key !== 'ArrowUp') || !shown.length) return;
      const tag = (document.activeElement && document.activeElement.tagName) || '';
      if (tag === 'INPUT') return;
      const at = selected ? shown.findIndex((p) => p.slug === selected) : -1;
      const next = Math.max(0, Math.min(shown.length - 1, at + (e.key === 'ArrowDown' ? 1 : -1)));
      e.preventDefault();
      select(shown[next].slug);
      (view === 'list' ? vlist : grid).scrollTo(view === 'grid' ? Math.floor(next / lastCols) : next);
    });

    document.addEventListener('visibilitychange', () => setPaused(document.hidden));
    let resizeTimer = 0;
    window.addEventListener('resize', () => {
      if (!open || view !== 'grid') return;
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => { const c = cols(); if (c !== lastCols) { lastCols = c; grid.refresh(true); pump(); } }, 150);
    });

    return {
      setOpen,
      refreshInstalled,
      setView(v) {
        view = v === 'grid' ? 'grid' : 'list';
        $('browse-scroll').hidden = view !== 'list';
        $('browse-grid-scroll').hidden = view !== 'grid';
        $('browse-view').querySelectorAll('[role="radio"]').forEach((o) => o.setAttribute('aria-checked', String(o.dataset.view === view)));
        lastCols = view === 'grid' ? cols() : lastCols;
        if (open) { repaint(); pump(); }
      },
      setViewOnly(v) { view = v === 'grid' ? 'grid' : 'list'; }, // before the first paint, no work
      view: () => view,
    };
  }
  return create;
});
