// Drives a t3-pet instance that was started with --inspect=<port>, for scripts/measure-resources.ps1.
// It evaluates a few fixed snippets in the main process (through the Node inspector) so a state can
// be forced without the tray menu, the global hotkeys or the real T3 database. It never reads or
// writes anything outside the running app, and it only talks to 127.0.0.1.
//
// Usage: node scripts/measure-inject.mjs <port> <action>
// Actions: info | instrument | counters | state | sleep | working | move | stop-move | settings |
// settings-close | browse-open | browse-grid | browse-close | browse-listscroll | browse-probe |
// browse-thumb-check | browse-select | browse-detail-state | browse-install-now
'use strict';

const [, , portArg, action] = process.argv;
const port = Number(portArg);
if (!Number.isInteger(port) || !action) {
  console.error('usage: node scripts/measure-inject.mjs <port> <action>');
  process.exit(2);
}

// Each snippet is an async function body run in the main process. `ov()` is the overlay window.
const PRE = `
  const { BrowserWindow, ipcMain, screen } = process.mainModule.require('electron');
  const ov = () => BrowserWindow.getAllWindows().find((w) => !w.isDestroyed() && w.getTitle() === 'T3 Pet');
  const st = () => BrowserWindow.getAllWindows().find((w) => !w.isDestroyed() && w.getTitle() === 'T3 Pet settings');
  const run = (code) => ov().webContents.executeJavaScript(code);
`;

const ACTIONS = {
  // Which OS process hosts which window, so the script can tell the overlay renderer from the settings one.
  info: `
    const o = ov(), s = st();
    return { overlay: o ? o.webContents.getOSProcessId() : null, settings: s ? s.webContents.getOSProcessId() : null,
             bounds: o ? o.getBounds() : null, displays: screen.getAllDisplays().length };
  `,
  // Count requestAnimationFrame calls and pet.loop() calls in the overlay, so the frame rate is known.
  instrument: `
    return run(\`(() => {
      if (window.__m) return 'already';
      const m = (window.__m = { loops: 0, raf: 0 });
      const raf = window.requestAnimationFrame.bind(window);
      window.requestAnimationFrame = (cb) => { m.raf += 1; return raf(cb); };
      const p = window.__pet, loop = p.loop.bind(p);
      p.loop = (n) => { m.loops += 1; return loop(n); };
      // Mute the real pointer: on a machine in use it moves, wakes the pet and kicks the loop, which
      // makes the states unrepeatable. Only the 'move' action below reaches the pet (m.allow).
      const pointer = p.pointer.bind(p);
      m.allow = false;
      p.pointer = (x, y) => { if (m.allow) pointer(x, y); };
      m.pointer = pointer;
      return 'ok';
    })()\`);
  `,
  counters: `return run('JSON.stringify(window.__m || null)').then((s) => JSON.parse(s));`,
  state: `
    return run(\`(() => { const p = window.__pet; return { asleep: p.asleep, mode: p.mode, gravity: p.gravity, status: p.status.state,
      hold: p.hold, paused: p.paused, chasing: p.chasing, hover: p.hover, raf: !!p.raf, timer: !!p.timer, moving: p.moving() }; })()\`);
  `,
  sleep: `ov().webContents.send('command', 'sleep'); return 'sent';`,
  // The same payload shape main.js's statusView() sends for a working thread with a live card.
  working: `
    ov().webContents.send('status', { state: 'working', title: 'Add a T3 Code Screen Pet', key: 'measure:working',
      live: { state: 'working', title: 'Add a T3 Code Screen Pet', thread: null, more: 0, subagents: 0, threads: [] }, canCommand: false });
    return 'sent';
  `,
  // A pointer that keeps moving, at the same ~30 Hz as pollCursor, straight into the pet's pointer()
  // (the real pointer is muted by 'instrument'). It stays in the upper half of the window, away from
  // the pet, so the pill does not open.
  move: `
    if (globalThis.__moveTimer) clearInterval(globalThis.__moveTimer);
    const o = ov(), b = o.getBounds(), t0 = Date.now();
    globalThis.__moveTimer = setInterval(() => {
      const t = (Date.now() - t0) / 1000;
      const x = Math.round(b.width / 2 + (b.width / 2 - 200) * Math.sin(t / 3));
      const y = Math.round(b.height * 0.4 + 80 * Math.sin(t / 1.7));
      if (!o.isDestroyed()) o.webContents.executeJavaScript('(() => { const m = window.__m; m.allow = true; window.__pet.pointer(' + x + ', ' + y + '); m.allow = false; })()').catch(() => {});
    }, 33);
    return 'moving';
  `,
  'stop-move': `if (globalThis.__moveTimer) clearInterval(globalThis.__moveTimer); globalThis.__moveTimer = null; return 'stopped';`,
  // Keeps the pet asleep for the whole run: the real pointer wakes it on any movement, so the sleep
  // command is sent again every second. It costs one IPC message a second.
  'keep-asleep': `
    if (globalThis.__sleepTimer) clearInterval(globalThis.__sleepTimer);
    const o = ov();
    globalThis.__sleepTimer = setInterval(() => { if (!o.isDestroyed()) o.webContents.send('command', 'sleep'); }, 1000);
    o.webContents.send('command', 'sleep');
    return 'keeping asleep';
  `,
  // EXPERIMENTS, applied at run time only (nothing in src/ changes): the overlay loop on a timer at
  // 60 or 30 frames a second instead of requestAnimationFrame at the display's rate. Used to size
  // the fix in docs/performance.md.
  cap60: `return run(\`(() => { const p = window.__pet; p.schedule = function () { if (this.raf || this.timer) return; this.timer = setTimeout(() => this.loop(performance.now()), 1000 / 60); }; p.kick(); return 'cap60'; })()\`);`,
  cap30: `return run(\`(() => { const p = window.__pet; p.schedule = function () { if (this.raf || this.timer) return; this.timer = setTimeout(() => this.loop(performance.now()), 1000 / 30); }; p.kick(); return 'cap30'; })()\`);`,
  // Closes the settings window the way its close button does, to see what is left running.
  'settings-close': `ipcMain.emit('settings:close', { sender: st().webContents }); return 'closing';`,
  // Opens the settings window the way the pill's gear does. focus() is made a no-op first, so the
  // window cannot take the keyboard from whatever the person is doing.
  settings: `
    BrowserWindow.prototype.focus = function () {};
    ipcMain.emit('open-menu', { sender: ov().webContents });
    return 'opening';
  `,
  // ---- Petdex Browse (#163) ---------------------------------------------------------------------
  // Drives the settings renderer directly (executeJavaScript), the same way a person clicks. The
  // measurement is about the settings window's own processes, so opening Browse through the real UI
  // is the honest path. Nothing here talks to Petdex from the main process.
  'browse-open': `
    const s = st();
    await s.webContents.executeJavaScript("(document.getElementById('st-browse') || { click(){ throw new Error('no Browse tab'); } }).click(); 'clicked'");
    // Wait for the list to paint (or the offline message), up to 30 s.
    for (let i = 0; i < 60; i++) {
      const n = await s.webContents.executeJavaScript("document.querySelectorAll('#browse-scroll .brow').length");
      const msg = await s.webContents.executeJavaScript("document.getElementById('browse-status') ? document.getElementById('browse-status').textContent : ''");
      if (n > 0 || /offline|could not/i.test(msg)) return { rows: n, status: msg };
      await new Promise((r) => setTimeout(r, 500));
    }
    return { rows: 0, status: 'timeout' };
  `,
  'browse-grid': `
    const s = st();
    await s.webContents.executeJavaScript("(document.querySelector('#browse-view [data-view=grid]') || { click(){ throw new Error('no grid button'); } }).click(); 'clicked'");
    // Let thumbnails stream for a while, then scroll about 100 pets past and wait again, so the
    // numbers cover a grid that has actually built thumbnails and recycled tiles.
    await new Promise((r) => setTimeout(r, 20000));
    await s.webContents.executeJavaScript("(() => { const el = document.getElementById('browse-grid-scroll'); const rows = Math.ceil(100 / 8); for (let y = 0; y <= rows * 122; y += 122 * 4) { el.scrollTop = y; } return el.scrollTop; })()");
    await new Promise((r) => setTimeout(r, 20000));
    const tiles = await s.webContents.executeJavaScript("document.querySelectorAll('.btile').length");
    const withImg = await s.webContents.executeJavaScript("document.querySelectorAll('.btile__img[src]').length");
    return { tiles, withImg };
  `,
  'browse-close': `
    const s = st();
    await s.webContents.executeJavaScript("(document.getElementById('st-installed') || { click(){} }).click(); 'back'");
    return 'browse closed';
  `,
  // Scroll the list the way a person flicks through it: a few hundred rows past, so the pool has
  // been recycled and the category labels re-rendered many times over.
  'browse-listscroll': `
    const s = st();
    const n = await s.webContents.executeJavaScript(\`(async () => {
      const el = document.getElementById('browse-scroll');
      for (let i = 0; i < 60; i++) {
        el.scrollTop += 44 * 12;
        await new Promise((r) => requestAnimationFrame(r));
        await new Promise((r) => setTimeout(r, 16));
      }
      return el.scrollTop;
    })()\`);
    return { scrolledTo: n };
  `,
  // What Browse is holding, for explaining the numbers: the settings renderer's own heaps, how many
  // rows it built, and what the main process keeps for the catalogue. Read-only.
  'browse-probe': `
    const s = st();
    const page = await s.webContents.executeJavaScript(\`(() => {
      const m = performance.memory || {};
      return {
        heapUsedMB: m.usedJSHeapSize ? m.usedJSHeapSize / 1048576 : null,
        heapTotalMB: m.totalJSHeapSize ? m.totalJSHeapSize / 1048576 : null,
        rows: document.querySelectorAll('#browse-scroll .brow').length,
        tiles: document.querySelectorAll('.btile').length,
        thumbs: document.querySelectorAll('.btile__img[src]').length,
        status: (document.getElementById('browse-status') || {}).textContent || '',
        cacheOn: !!(document.getElementById('browse-scroll') && document.getElementById('browse-scroll').offsetHeight),
      };
    })()\`);
    return { page, mainHeapMB: +(process.memoryUsage().heapUsed / 1048576).toFixed(1) };
  `,
  // What the grid's tiles actually hold. A thumbnail that is blank (or a crop of empty sheet) has one
  // colour in it, so the number of distinct colours per tile says whether the crop found the art.
  'browse-thumb-check': `
    const s = st();
    return s.webContents.executeJavaScript(\`(() => {
      const out = [];
      for (const im of [...document.querySelectorAll('.btile__img[src]')].slice(0, 8)) {
        const c = document.createElement('canvas');
        c.width = im.naturalWidth || 1; c.height = im.naturalHeight || 1;
        const ctx = c.getContext('2d');
        try { ctx.drawImage(im, 0, 0); } catch { out.push({ slug: im.dataset.slug, err: 'draw' }); continue; }
        const d = ctx.getImageData(0, 0, c.width, c.height).data;
        const seen = new Set();
        for (let i = 0; i < d.length; i += 4) seen.add(d[i] + ',' + d[i + 1] + ',' + d[i + 2] + ',' + d[i + 3]);
        out.push({ slug: im.dataset.slug, w: c.width, h: c.height, colours: seen.size });
      }
      return out;
    })()\`);
  `,
  // Pick the third row the way a person clicks it, then read what the detail panel shows: the name,
  // the maker, the credit link and whether the preview image is up and animating.
  'browse-select': `
    const s = st();
    return s.webContents.executeJavaScript(\`(() => {
      const rows = document.querySelectorAll('#browse-scroll .brow');
      const row = rows[2];
      if (!row) return 'no rows';
      row.click();
      return row.dataset.slug;
    })()\`);
  `,
  'browse-detail-state': `
    const s = st();
    return s.webContents.executeJavaScript(\`(() => {
      const img = document.getElementById('browse-preview-img');
      const w = document.getElementById('browse-preview');
      return {
        detailHidden: document.getElementById('browse-detail').hidden,
        name: document.getElementById('browse-dl-name').textContent,
        by: document.getElementById('browse-dl-by').textContent,
        kind: document.getElementById('browse-dl-kind').textContent,
        page: document.getElementById('browse-page').hidden ? null : document.getElementById('browse-page').dataset.url,
        installShown: !document.getElementById('browse-install').hidden,
        useShown: !document.getElementById('browse-use').hidden,
        state: w.dataset.state,
        animating: img.classList.contains('is-anim'),
        imgW: img.naturalWidth, imgH: img.naturalHeight,
        animName: getComputedStyle(img).animationName,
      };
    })()\`);
  `,
  // What the pane looks like around Browse: the shared options below it are hidden while Browse is
  // up, and going back to Installed (or leaving the pane) restores them.
  'browse-pane-state': `
    const s = st();
    return s.webContents.executeJavaScript(\`(() => ({
      optionsHidden: document.getElementById('ps-pet-options').hidden,
      browseSelected: document.getElementById('st-browse').getAttribute('aria-selected'),
      installedPanelHidden: document.getElementById('ps-installed').hidden,
      browsePanelHidden: document.getElementById('ps-browse').hidden,
      petPaneHidden: document.getElementById('p-pets').hidden,
    }))()\`);
  `,
  'browse-left-pane': `
    const s = st();
    await s.webContents.executeJavaScript("document.getElementById('t-general').click(); 'x'");
    return 'left';
  `,
  // Press the real Install button (the probe points T3PET_PETDEX_DIR at a throwaway pet folder, so
  // an install check never touches the pets the owner has).
  'browse-install-now': `
    const s = st();
    return s.webContents.executeJavaScript(\`(() => {
      const b = document.getElementById('browse-install');
      if (!b || b.hidden) return 'no Install button';
      b.click();
      return 'clicked';
    })()\`);
  `,
};

if (!(action in ACTIONS)) {
  console.error(`unknown action "${action}"`);
  process.exit(2);
}

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const ws = new WebSocket(targets[0].webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = () => reject(new Error('inspector connection failed')); });
const expression = `(async () => { ${PRE} ${ACTIONS[action]} })()`;
ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } }));
const reply = await new Promise((resolve) => { ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id === 1) resolve(d); }; });
ws.close();
if (reply.result && reply.result.exceptionDetails) {
  console.error(JSON.stringify(reply.result.exceptionDetails.exception || reply.result.exceptionDetails));
  process.exit(1);
}
console.log(JSON.stringify(reply.result.result.value));
