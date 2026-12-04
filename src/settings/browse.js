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
  root.createBrowse = factory(window.T3Petdex, window.T3VList, window.T3ThumbQueue);
})(typeof self !== 'undefined' ? self : this, function (P, V, TQ) {
  'use strict';

  const THUMB_CONCURRENT = 4;   // owner's example cap (#163)
  const ROW_H = 44;             // list row height, px
  const TILE_H = 122;           // grid row height (64 px thumb + names + gaps), px
  const TILE_W = 116;           // grid tile width incl. gap, px

  const KIND_LABEL = { '': 'All kinds', character: 'Character', creature: 'Creature', object: 'Object' };

  // deps: { api: settingsAPI, mount, installed(): pet keys, usePet(key),
  //         onInstalled(pets): after an install refreshed the list,
  //         onKind(kind): the remembered kind filter, saved by the caller}
  function create(deps) {
    const api = deps.api;
    const $ = (id) => deps.mount.querySelector('#' + id);
    let open = false;              // is Browse the shown sub-tab right now
    let pets = [];                 // the compact catalogue, as parsed by the main process
    let installed = new Set();     // slugs already installed (folder name === slug)
    let selected = null;           // the pet shown in the detail panel
    let view = 'list';             // 'list' | 'grid', remembered by the caller
    let loading = false;
    let query = '', kind = '';     // kind '' is All kinds; otherwise one of P.KINDS
    let shown = pets;              // the filtered list the list/grid draws
    let updatedAt = 0;             // when the saved catalogue was fetched, ms (0: not known)
    let cacheSize = '';            // "34 MB" for the footer, or '' when main cannot say

    const statusEl = $('browse-status');
    const detail = $('browse-detail');
    const listWrap = $('browse-list');
    const listScroll = $('browse-scroll');
    const gridScroll = $('browse-grid-scroll');
    const installBtn = $('browse-install');
    const useBtn = $('browse-use');
    const pageLink = $('browse-page');
    const previewWrap = $('browse-preview');
    const previewImg = $('browse-preview-img');

    const thumbCache = new Map();  // slug -> small png data URL (kept small; sheets are dropped)
    let paused = false; // the window is hidden or minimised: no new thumbnail work (#163)

    function setStatus(text, tone) {
      statusEl.textContent = text || '';
      statusEl.dataset.tone = tone || '';
    }

    // The footer's count, after a load or a filter change: "5,413 pets" when nothing is filtered
    // out, "37 of 5,413 pets" when a search or a kind hides some, then the catalogue's age. The
    // Refresh and Clear cache buttons follow it in the markup (owner decision, #163).
    function countText() {
      const total = pets.length.toLocaleString('en-GB');
      const many = shown.length === pets.length ? total + ' pets' : shown.length.toLocaleString('en-GB') + ' of ' + total + ' pets';
      return many + (updatedAt ? ' · updated ' + timeAgo(updatedAt) : '');
    }
    function countStatus() {
      if (!pets.length) return;
      $('browse-count').textContent = countText();
      $('browse-cache').textContent = cacheSize ? 'Clear cache (' + cacheSize + ')' : 'Clear cache';
    }
    // "2 h ago": coarse on purpose — the footer is a hint, not a clock, and a minute-accurate
    // label would mean a timer, which Browse must not run while it is closed.
    function timeAgo(ms) {
      const mins = Math.max(0, Math.round((Date.now() - ms) / 60000));
      if (mins < 1) return 'just now';
      if (mins < 60) return mins + ' min ago';
      const hours = Math.round(mins / 60);
      if (hours < 24) return hours + ' h ago';
      const days = Math.round(hours / 24);
      return days === 1 ? 'yesterday' : days + ' days ago';
    }

    function filter() { shown = P.filterPets(pets, query, kind); }

    // A new search or kind starts the list at the top; otherwise the viewport stays where it was,
    // halfway down a list that no longer has that many rows.
    function resetScroll() {
      listScroll.scrollTop = 0;
      gridScroll.scrollTop = 0;
    }

    // ---- the list view (virtualised) ------------------------------------------------------------
    const vlist = V.create({
      viewport: listScroll, height: ROW_H, overscan: 5,
      count: () => shown.length,
      create() {
        const b = document.createElement('button');
        b.type = 'button'; b.className = 'brow';
        b.setAttribute('role', 'option');
        b.setAttribute('aria-selected', 'false');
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
        el.setAttribute('aria-selected', String(!!p && p.slug === selected));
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
            t.setAttribute('role', 'option');
            t.setAttribute('aria-selected', 'false');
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
          t.setAttribute('aria-selected', String(p.slug === selected));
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
    // The map is capped: a full scroll through the grid would otherwise keep every 64 px PNG it
    // ever drew (a few MB in all), and the disk cache is what makes a second look cheap anyway.
    const THUMB_KEEP = 600;
    function rememberThumb(slug, png) {
      thumbCache.set(slug, png);
      if (thumbCache.size > THUMB_KEEP) {
        const oldest = thumbCache.keys().next().value; // Map keeps insertion order
        thumbCache.delete(oldest);
      }
    }
    // Only tiles that are on screen (plus the vlist's overscan rows) get a thumbnail, and the ones
    // on screen now go first: scroll past 300 pets and the 300 rows you passed are skipped, not
    // fetched (#177). src/shared/thumb-queue.js holds the order and the skipping.
    const thumbs = TQ.create({
      limit: THUMB_CONCURRENT,
      run: (slug) => makeThumb(slug),
      have: (slug) => thumbCache.has(slug),
      canRun: () => open && !paused && view === 'grid',
      visible: () => visibleGridSlugs(),
    });
    // The slugs the grid is showing right now: the rows the vlist paints, [start, end), times the
    // columns, read from the catalogue rather than the DOM, so a paint in progress cannot skew it.
    function visibleGridSlugs() {
      const c = lastCols;
      if (!c) return null; // not laid out yet: prune nothing rather than everything
      const r = grid.range();
      const set = new Set();
      const to = Math.min(shown.length, r.end * c);
      for (let i = r.start * c; i < to; i++) set.add(shown[i].slug);
      return set;
    }
    function queueThumb(slug) { thumbs.add(slug); }
    function dropQueue() { thumbs.drop(); }
    function pump() { thumbs.pump(); }
    // The main process sends a sheet's raw bytes (over IPC as a Uint8Array); a Blob takes them as they
    // are, with no base64 step and no atob() copy in this process.
    function sheetBlob(res) {
      return new Blob([res.bytes], { type: res.mime });
    }
    async function makeThumb(slug) {
      if (!open) return;
      const stored = await api.browseThumbGet(slug);
      if (stored) { rememberThumb(slug, stored); paintThumb(slug, stored); return; }
      const res = await api.browseSheet(slug);
      if (!res || !res.ok || !open) return;
      // Decode ONE FRAME, cropped and scaled, in a single step. createImageBitmap() takes the crop
      // rectangle and the output size together, so the full 1536x1872 sheet is never decoded: an
      // <img> plus a canvas copy decodes the whole thing (about 11 MB a sheet) and Chromium keeps
      // those decoded images, which put the Grid view about 170 MB over the settings baseline.
      // (The spike confirmed createImageBitmap in this renderer; nativeImage cannot do WebP.)
      let bmp = null;
      try {
        const blob = sheetBlob(res);
        const iw = res.width || 1536, ih = res.height || 1872;
        // The usual sheet is 1536x1872: eight 192x208 frames across. A rotated one is 1872x1536.
        const upright = iw >= 1536 && ih >= 1872;
        const fw = upright ? 192 : 208, fh = upright ? 208 : 192;
        bmp = await createImageBitmap(blob, 0, 0, fw, fh, { resizeWidth: 64, resizeHeight: 69, resizeQuality: 'pixelated' });
        const cv = document.createElement('canvas'); cv.width = 64; cv.height = 69;
        cv.getContext('2d').drawImage(bmp, 0, 0);
        bmp.close(); bmp = null;
        const png = cv.toDataURL('image/png');
        rememberThumb(slug, png);
        paintThumb(slug, png);
        api.browseThumbPut(slug, png); // fire and forget; a refused put only costs a re-decode
      } catch { /* a sheet we cannot decode just keeps its blank tile */ }
      if (bmp) bmp.close();
    }
    function paintThumb(slug, png) {
      document.querySelectorAll('img.btile__img[data-slug="' + CSS.escape(slug) + '"]').forEach((img) => {
        img.src = png;
      });
    }

    // ---- selection and the animated preview ------------------------------------------------------
    let previewSeq = 0;
    // The preview holds one object URL at a time: the sheet as a Blob, shown by the <img>. It is
    // revoked when it is replaced (a new choice), when Browse closes, and when a load that finished
    // too late lost its race (a newer choice, or a close), so no sheet outlives the picture.
    let previewUrl = '';
    function releasePreviewUrl(url) {
      const u = url === undefined ? previewUrl : url;
      if (!u) return;
      if (u === previewUrl) previewUrl = '';
      URL.revokeObjectURL(u);
    }
    async function select(slug, { keepScroll } = {}) {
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
      if (!keepScroll) { vlist.refresh(true); grid.refresh(true); }
      const seq = ++previewSeq;
      releasePreviewUrl(); // the previous pet's sheet is no longer the picture
      previewImg.classList.remove('is-anim'); previewImg.removeAttribute('src');
      previewWrap.dataset.state = 'loading';
      let res = null;
      try { res = await api.browseSheet(p.slug); } catch { res = { ok: false }; }
      if (seq !== previewSeq || !open) return; // a newer selection, or Browse closed while loading
      if (!res || !res.ok) { previewWrap.dataset.state = 'error'; return; }
      const blobUrl = URL.createObjectURL(sheetBlob(res));
      previewUrl = blobUrl;
      previewImg.src = blobUrl;
      // Play only the frames the idle row really paints: many sheets pad it with empty cells, and
      // walking all eight showed blank frames, a flash at the end of every loop.
      const frames = await idleFrames(previewImg);
      if (seq !== previewSeq || !open) { releasePreviewUrl(blobUrl); return; }
      previewImg.style.setProperty('--frames', String(frames));
      previewImg.style.animationTimingFunction = 'steps(' + frames + ', end)';
      previewImg.style.animationDuration = (frames / 8) + 's'; // eight frames a second, as before
      previewWrap.dataset.state = 'ready';
      // The class always goes on; settings.css decides whether it runs (prefers-reduced-motion,
      // and the data-motion override in design/tokens.css).
      previewImg.classList.add('is-anim');
    }
    // How many frames the idle row (row 0) paints, 1-8. Only that one row is read back, about
    // 1.3 MB for a moment, and dropped at once. Any failure plays all eight, as before.
    async function idleFrames(img) {
      const G = window.T3SheetGrid;
      try {
        await img.decode();
        const w = img.naturalWidth, h = G.FRAME_H;
        if (!G || w < G.FRAME_W * G.COLS || img.naturalHeight < h) return 8;
        const cv = new OffscreenCanvas(w, h);
        const cx = cv.getContext('2d', { willReadFrequently: true });
        cx.drawImage(img, 0, 0, w, h, 0, 0, w, h);
        const n = G.scanSheet(cx.getImageData(0, 0, w, h).data, w, h, 1).framesPerRow[0];
        cv.width = cv.height = 0;
        return n >= 1 && n <= 8 ? n : 8;
      } catch { return 8; }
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
      let res = null;
      try {
        res = await api.browseCatalogue(force);
      } catch (e) {
        // An IPC that never answered counts as "could not be reached", not as a hung "Loading…".
        res = { ok: false, reason: e && e.message ? e.message : 'error' };
      } finally {
        loading = false;
      }
      installBtn.disabled = false;
      if (!open) return; // the tab closed while we waited; nothing left to paint
      if (!res || !res.ok) {
        setStatus(res && res.reason === 'offline'
          ? 'You are offline. Petdex could not be reached. Pets already installed still work.'
          : 'Petdex could not be reached (' + ((res && res.reason) || 'error') + ').', 'warn');
        return;
      }
      pets = res.pets || [];
      updatedAt = Number.isFinite(res.updatedAt) ? res.updatedAt : 0;
      cacheSize = typeof res.cacheSize === 'string' ? res.cacheSize : '';
      filter();
      installed = new Set(deps.installed().filter(Boolean));
      // A stale list is still the whole list; say so plainly. The footer keeps the count and age.
      if (res.stale) setStatus('Showing the saved list. Petdex could not be reached.', 'warn');
      else setStatus('');
      lastCols = view === 'grid' ? cols() : lastCols;
      resetScroll();
      repaint();
      pump();
    }
    // The empty state is one line: the query in curly quotes, then a link button that clears the
    // search and keeps the kind (owner decision, #163). Built with textContent: a query is the
    // user's own typing and must never be read as markup.
    function renderEmpty() {
      const box = $('browse-empty');
      const searching = !!query;
      const none = pets.length > 0 && shown.length === 0;
      box.hidden = !none;
      if (!none) return;
      const words = document.createElement('span');
      words.className = 'browse-empty__text';
      words.textContent = searching ? 'No pets match ‘' + query + '’' : 'No pets match this kind';
      const clear = document.createElement('button');
      clear.type = 'button';
      clear.className = 'browse-empty__clear';
      clear.id = 'browse-empty-clear';
      clear.textContent = 'Clear search';
      clear.hidden = !searching;
      clear.addEventListener('click', () => { $('browse-q').value = ''; query = ''; onQuery(); $('browse-q').focus(); });
      box.replaceChildren(words, clear);
    }
    function repaint() {
      // While Browse is closed its rows are not on screen: an installed-list change is only recorded,
      // and setOpen paints it when the tab is next shown (#163: no work while closed).
      if (!open) return;
      if (view === 'list') vlist.refresh(true); else { lastCols = cols(); grid.refresh(true); }
      // The scroll boxes are the list; with no rows they step aside for the empty line. An
      // attribute, not their own `hidden`, because setView owns that.
      listWrap.dataset.empty = String(shown.length === 0);
      renderEmpty();
      countStatus();
    }
    function refreshInstalled() {
      installed = new Set(deps.installed().filter(Boolean));
      if (selected) markButtons(selected);
      repaint();
    }

    // ---- open / close (no work, no memory, while closed) ----------------------------------------
    // Browse fills the Pet pane, so while it is up the shared options below it (Follow, Display,
    // Gravity, Size, Hover radius) step aside. They are not inside either sub-tab's panel, so nothing
    // else hides them. (They sit beside `mount`, so document is asked, not the mount.)
    const optionsGroup = document.getElementById('ps-pet-options');
    function setOpen(on) {
      if (on === open) return;
      open = on;
      deps.mount.dataset.open = String(on);
      if (optionsGroup) optionsGroup.hidden = on;
      if (on) {
        if (!pets.length && !loading) load(false);
        // Browse came back to a pet that was already chosen: the detail is still up, so bring its
        // animation back (stopping it is what closing the tab did).
        else if (selected) select(selected, { keepScroll: true });
        else { repaint(); pump(); }
      } else {
        stopPreview();
        dropQueue(); // drop queued thumbnail work; running decodes finish and are ignored
      }
    }
    function stopPreview() {
      previewSeq += 1;
      previewImg.classList.remove('is-anim');
      previewImg.removeAttribute('src'); // free the sheet the preview was holding
      releasePreviewUrl();
      previewWrap.dataset.state = 'idle';
      detail.hidden = !selected;
    }
    // Window hidden or minimised: freeze the preview until it is back (settings.css pauses the
    // animation while the mount says data-paused). Queued thumbnail work is not started either.
    function setPaused(on) {
      paused = !!on;
      deps.mount.dataset.paused = String(paused);
      if (!paused) pump();
    }

    // ---- controls -------------------------------------------------------------------------------
    // One path for a new search or kind: refilter, back to the top, repaint (which also rewrites the
    // footer and the empty state). The kind's own handler and the search's both call it, so the two
    // can never drift apart (the "asdd + Creature" report; see test/petdex.test.js).
    function onQuery() {
      filter(); resetScroll(); repaint();
      $('browse-q-clear').hidden = !query;
    }
    $('browse-q').addEventListener('input', (e) => { query = e.target.value; onQuery(); });
    $('browse-q').addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && e.target.value) { e.preventDefault(); e.stopPropagation(); e.target.value = ''; query = ''; onQuery(); }
    });
    $('browse-q-clear').addEventListener('click', () => { $('browse-q').value = ''; query = ''; onQuery(); $('browse-q').focus(); });
    // The kind filter is a native select (#163): keyboard and screen-reader behaviour come for free,
    // and its open list follows the theme through color-scheme in settings.css.
    $('browse-kind').addEventListener('change', (e) => {
      kind = P.KINDS.includes(e.target.value) ? e.target.value : '';
      if (deps.onKind) deps.onKind(kind);
      onQuery();
    });
    $('browse-refresh').addEventListener('click', () => load(true));
    $('browse-cache').addEventListener('click', async () => {
      const res = await api.browseClearCache();
      thumbCache.clear();
      // Every tile on screen asks for its thumbnail again: the next look re-downloads and re-decodes
      // it, which is exactly what "Clear cache" should cost.
      document.querySelectorAll('img.btile__img').forEach((img) => { img.removeAttribute('src'); img.dataset.slug = ''; });
      cacheSize = ''; // the cache is empty now; main answers with a fresh size on the next load
      setStatus(res && res.ok ? 'Cache cleared.' : 'The cache could not be cleared.', res && res.ok ? 'ok' : 'error');
      repaint();
      pump();
    });
    installBtn.addEventListener('click', async () => {
      const slug = selected;
      if (!slug || installBtn.disabled) return;
      installBtn.disabled = true;
      installBtn.dataset.busy = 'true';
      let res = null;
      try {
        res = await api.browseInstall(slug);
      } catch (e) {
        res = { ok: false, reason: e && e.message ? e.message : 'unknown error' };
      }
      installBtn.disabled = false;
      installBtn.dataset.busy = 'false';
      if (res && res.ok) {
        if (Array.isArray(res.pets)) deps.onInstalled(res.pets);
        refreshInstalled();
        setStatus('Installed ' + ((res.name && res.name) || slug) + '. Pick it below, or press Use.', 'ok');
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
      (view === 'list' ? vlist : grid).scrollTo(view === 'grid' ? Math.floor(next / Math.max(1, lastCols)) : next);
    });

    // The window being hidden or shown freezes and resumes the preview and the thumbnail queue
    // (#163: no work while hidden). document.visibilityState follows the window here, because the
    // settings page is shown only by its BrowserWindow. The preview's sheet is kept while paused, so
    // coming back only resumes the CSS animation; stopping it is what closing or a new choice does.
    document.addEventListener('visibilitychange', () => setPaused(document.hidden));
    let resizeTimer = 0;
    window.addEventListener('resize', () => {
      if (!open || view !== 'grid') return;
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => { const c = cols(); if (c !== lastCols) { lastCols = c; grid.refresh(true); pump(); } }, 150);
    });

    // The Grid-downloads note is shown only while Grid is the view (owner decision, #163).
    function syncNote() { $('browse-note').hidden = view !== 'grid'; }

    return {
      setOpen,
      refreshInstalled,
      setView(v) {
        const next = v === 'grid' ? 'grid' : 'list';
        if (next === view) { // still sync the buttons: the remembered choice may have just arrived
          $('browse-view').querySelectorAll('[role="radio"]').forEach((o) => o.setAttribute('aria-checked', String(o.dataset.view === view)));
          syncNote();
          return;
        }
        view = next;
        $('browse-scroll').hidden = view !== 'list';
        $('browse-grid-scroll').hidden = view !== 'grid';
        $('browse-view').querySelectorAll('[role="radio"]').forEach((o) => o.setAttribute('aria-checked', String(o.dataset.view === view)));
        syncNote();
        if (view !== 'grid') dropQueue(); // no tiles on screen: nothing to download for them
        lastCols = view === 'grid' ? cols() : lastCols;
        if (open) { repaint(); pump(); }
      },
      // The remembered kind (owner decision, #163): applied before the first load, so the first
      // paint is already filtered. The search box is never remembered and starts empty.
      setKind(v) {
        kind = P.KINDS.includes(v) ? v : '';
        $('browse-kind').value = kind;
      },
      view: () => view,
      kind: () => kind,
    };
  }
  return create;
});
