// The Petdex Browse back end (#163): fetch the catalogue, download one pet into the Petdex install
// folder, and keep small thumbnails in a capped disk cache. Everything that touches the network or
// the file system is here, so the settings renderer only ever names a slug — never a URL or a path.
//
// It is a plain Node module (no Electron) built by a factory, so it runs and is tested with a fake
// fetch and throwaway folders. The Electron layer (src/main.js) wires it to app.getPath('userData')
// and the real fetch. Rules that never bend (owner decision, #163):
//   - fetch only https on assets.petdex.dev / petdex.dev, re-checking every redirect target;
//   - cap every download; never keep or run anything we cannot read back with the normal pet checks;
//   - write to a temporary folder, check it with loadPetFolder, then rename it into place, so a
//     failed or invalid download leaves no half-written pet folder.
'use strict';
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const path = require('node:path');
const { loadPetFolder, petRoots, readImageSize } = require('./pets');
const petdex = require('../shared/petdex');

const CATALOGUE_MAX = 8 * 1024 * 1024;   // the manifest is about 1.9 MB
const JSON_MAX = 64 * 1024;              // a pet.json is tiny; same cap as pets.js
const SHEET_MAX = 16 * 1024 * 1024;      // same cap as pets.js
const CATALOGUE_TTL = 24 * 60 * 60 * 1000; // a day, then the Refresh button refetches
const CACHE_CAP = 200 * 1024 * 1024;     // thumbnails + catalogue in the app data folder
const REDIRECT_MAX = 5;
const CATALOGUE_URL = 'https://' + petdex.HOSTS.assets + petdex.CATALOGUE_PATH;

function createPetdex(options) {
  const opts = options || {};
  const fetchImpl = opts.fetchImpl || ((...a) => fetch(...a));
  const now = opts.now || (() => Date.now());
  const cacheDir = opts.cacheDir;
  // Installed pets go where the app already looks for them (pets.js petRoots), so a Browse install
  // shows up in the Pet menu and the picker without a second path to keep in step. T3PET_PETDEX_DIR
  // points it at a throwaway folder instead, for tests: it is never saved, and nothing else reads it.
  const petsDir = opts.petsDir || process.env.T3PET_PETDEX_DIR || petRoots()[0];
  if (!cacheDir) throw new Error('createPetdex needs a cacheDir');
  const catFile = path.join(cacheDir, 'catalogue.json');
  const metaFile = path.join(cacheDir, 'catalogue.meta.json');
  const thumbsDir = path.join(cacheDir, 'thumbs');
  const cacheCap = opts.cacheCap || CACHE_CAP; // tests pass a small cap

  let catalogue = null;   // the parsed compact list, kept in memory once loaded
  let loadedAt = 0;       // when the in-memory list was fetched
  let catPromise = null;  // one fetch at a time
  let cacheKnown = null;  // bytes on disk at the last scan plus writes since, or null before one
  let evicting = null;    // the eviction pass in flight, so writes never start a second

  // ---- fetching, capped and re-validated on every hop -----------------------------------------
  // Read a whole response up to capBytes, refusing anything larger by content-length or by the
  // bytes actually streamed. Aborts the body the moment the cap is passed.
  async function readCapped(res, capBytes) {
    const len = Number(res.headers.get('content-length'));
    if (Number.isFinite(len) && len > capBytes) { try { res.body && res.body.cancel(); } catch {} throw new Error('too large'); }
    if (!res.body) {
      const buf = Buffer.from(await res.arrayBuffer());
      if (buf.length > capBytes) throw new Error('too large');
      return buf;
    }
    const reader = res.body.getReader();
    const chunks = [];
    let total = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > capBytes) { try { await reader.cancel(); } catch {} throw new Error('too large'); }
      chunks.push(Buffer.from(value));
    }
    return Buffer.concat(chunks);
  }

  // Fetch a URL, following redirects by hand so each target is re-checked against the allowed
  // hosts. A redirect off Petdex, to another scheme, or with credentials is refused, as is a cycle.
  async function guarded(url, capBytes) {
    let next = petdex.allowedUrl(url);
    if (!next) throw new Error('url not allowed');
    const seen = new Set();
    for (let hop = 0; hop <= REDIRECT_MAX; hop++) {
      const here = next.toString();
      if (seen.has(here)) throw new Error('redirect loop');
      seen.add(here);
      let res;
      try { res = await fetchImpl(here, { redirect: 'manual' }); }
      catch (e) {
        // Electron's net.fetch throws "Redirect was cancelled" for a redirect under 'manual' (#172):
        // that is a refusal, not a network failure, so it must not read as "offline".
        throw new Error(/redirect/i.test(String(e && e.message)) ? 'redirect not allowed' : 'offline');
      }
      if (res.status >= 300 && res.status < 400) {
        const loc = res.headers.get('location');
        try { res.body && res.body.cancel(); } catch {}
        if (!loc) throw new Error('bad redirect');
        next = petdex.allowedUrl(new URL(loc, here).toString());
        if (!next) throw new Error('redirect not allowed');
        continue;
      }
      if (!res.ok) throw new Error('HTTP ' + res.status);
      return readCapped(res, capBytes);
    }
    throw new Error('too many redirects');
  }

  // ---- catalogue --------------------------------------------------------------------------------
  function readCachedCatalogue() {
    try {
      const meta = JSON.parse(fs.readFileSync(metaFile, 'utf8'));
      if (!meta || typeof meta.fetchedAt !== 'number' || now() - meta.fetchedAt > CATALOGUE_TTL) return null;
      if (fs.statSync(catFile).size > CATALOGUE_MAX) return null;
      const parsed = petdex.parseCatalogue(JSON.parse(fs.readFileSync(catFile, 'utf8')));
      if (!parsed.ok) return null;
      catalogue = parsed.pets; loadedAt = meta.fetchedAt;
      return true;
    } catch { return null; }
  }

  function writeCachedCatalogue(rawText, pets) {
    try {
      fs.mkdirSync(cacheDir, { recursive: true });
      fs.writeFileSync(catFile, rawText);
      fs.writeFileSync(metaFile, JSON.stringify({ fetchedAt: now(), count: pets.length }));
    } catch (e) { if (opts.log) opts.log('petdex: could not cache the catalogue: ' + e.message); }
  }

  // The compact list, from memory, else from a fresh-enough disk cache, else from the network.
  // `force` (the Refresh button) skips the cache age. Never throws: a failure gives
  // { ok: false, reason }, and keeps any list already in memory. A good answer also carries
  // `updatedAt` (when the list it holds was fetched) so the footer can say how old it is.
  async function getCatalogue({ force = false } = {}) {
    if (catalogue && !force && now() - loadedAt < CATALOGUE_TTL) return { ok: true, pets: catalogue, cached: true, updatedAt: loadedAt };
    if (!force && readCachedCatalogue()) return { ok: true, pets: catalogue, cached: true, updatedAt: loadedAt };
    if (catPromise) return catPromise;
    catPromise = (async () => {
      try {
        const buf = await guarded(CATALOGUE_URL, CATALOGUE_MAX);
        const parsed = petdex.parseCatalogue(JSON.parse(buf.toString('utf8')));
        if (!parsed.ok) return { ok: false, reason: parsed.reason };
        catalogue = parsed.pets; loadedAt = now();
        writeCachedCatalogue(buf.toString('utf8'), parsed.pets);
        return { ok: true, pets: catalogue, total: parsed.total, fresh: true, updatedAt: loadedAt };
      } catch (e) {
        if (catalogue) return { ok: true, pets: catalogue, cached: true, stale: true, updatedAt: loadedAt };
        return { ok: false, reason: e.message === 'offline' ? 'offline' : e.message };
      } finally {
        catPromise = null;
      }
    })();
    return catPromise;
  }

  // ---- thumbnails (small PNGs, decoded in the renderer, stored here) --------------------------
  function thumbPath(slug) {
    const s = petdex.safeSlug(slug);
    return s ? path.join(thumbsDir, s + '.png') : null;
  }
  async function getThumbnail(slug) {
    const p = thumbPath(slug);
    if (!p) return null;
    try {
      const buf = await fsp.readFile(p);
      if (buf.length > 64 * 1024) return null;
      return 'data:image/png;base64,' + buf.toString('base64');
    } catch { return null; }
  }
  async function putThumbnail(slug, dataUrl) {
    const p = thumbPath(slug);
    const body = petdex.parseThumbDataUrl(dataUrl);
    if (!p || !body) return { ok: false };
    try {
      await fsp.mkdir(thumbsDir, { recursive: true });
      const bytes = Buffer.from(body, 'base64');
      await fsp.writeFile(p, bytes);
      // Count the write instead of scanning the folder for every thumbnail (#177): a scan per write
      // stalled the main process, and with it the mouse, once the cache held a few thousand files.
      // A rewrite of the same slug is counted twice, which only brings the next scan forward.
      if (cacheKnown !== null) cacheKnown += bytes.length;
      if (cacheKnown === null || cacheKnown > cacheCap) evict();
      return { ok: true };
    } catch (e) { return { ok: false, reason: e.message }; }
  }

  // Keep the cache under its cap by deleting the least recently used thumbnails first. One scan per
  // session, then again only once the counted writes pass the cap (#177). The scan is async, so it
  // never blocks the main process, and calls while one runs share it. Over the cap it trims to 90%,
  // so a full cache is not rescanned on every write that follows. Resolves when done.
  function evict() {
    if (!evicting) evicting = evictNow().finally(() => { evicting = null; });
    return evicting;
  }
  async function evictNow() {
    try {
      await fsp.mkdir(thumbsDir, { recursive: true });
      const names = await fsp.readdir(thumbsDir);
      const files = [];
      let total = 0;
      for (const n of names) {
        if (!n.endsWith('.png')) continue;
        const fp = path.join(thumbsDir, n);
        let st; try { st = await fsp.stat(fp); } catch { continue; }
        if (!st.isFile()) continue;
        total += st.size;
        files.push({ path: fp, size: st.size, at: st.mtimeMs });
      }
      // The catalogue file counts toward the same cap.
      let catSize = 0;
      try { catSize = (await fsp.stat(catFile)).size; total += catSize; } catch {}
      if (total > cacheCap) {
        for (const f of petdex.planEviction(files, Math.max(0, Math.floor(cacheCap * 0.9) - catSize))) {
          try { await fsp.rm(f.path); total -= f.size; } catch {}
        }
      }
      cacheKnown = total;
    } catch (e) { if (opts.log) opts.log('petdex: cache eviction skipped: ' + e.message); }
  }

  // The cache's size on disk, in bytes (catalogue + thumbnails), for the footer's "Clear cache
  // (34 MB)". Run when the catalogue is asked for, never on a timer. The folder can hold thousands
  // of thumbnails, so the walk is async: a sync walk blocks the main process and, with it, the
  // mouse (#177). Resolves to 0 for a missing cache.
  async function cacheBytes() {
    let total = 0;
    const add = async (dir) => {
      let names;
      try { names = await fsp.readdir(dir); } catch { return; }
      for (const n of names) {
        const fp = path.join(dir, n);
        let st; try { st = await fsp.stat(fp); } catch { continue; }
        if (st.isDirectory()) await add(fp);
        else if (st.isFile()) total += st.size;
      }
    };
    await add(cacheDir);
    return total;
  }

  // Remove the whole Browse cache (catalogue + thumbnails). The pet folders in ~/.petdex/pets are
  // not touched — installed pets are the user's, not cache.
  function clearCache() {
    catalogue = null; loadedAt = 0; cacheKnown = null;
    try { fs.rmSync(cacheDir, { recursive: true, force: true }); } catch (e) { return { ok: false, reason: e.message }; }
    return { ok: true };
  }

  // The settings window closed (#163): drop the parsed catalogue (~1 MB of objects) from memory. The
  // disk cache keeps it, so the next open is served without a fetch. Any download still running
  // finishes into a promise nobody reads, which is harmless.
  function release() {
    catalogue = null; loadedAt = 0;
  }

  // ---- one sheet, for the animated preview (held in memory only, never written here) ----------
  // The renderer asks by slug; we look the entry up in our own parsed catalogue, take the sheet path
  // from it (never from the renderer), and return the raw bytes to animate. A Buffer crosses IPC as a
  // Uint8Array (structured clone), so the renderer wraps it in a Blob. No base64 step: a 2 MB sheet
  // used to be a 2.7 MB string on the wire and had to be decoded again in the renderer.
  async function getSheet(slug) {
    if (!catalogue) { const r = await getCatalogue(); if (!r.ok) return { ok: false, reason: r.reason }; }
    const entry = catalogue.find((p) => p.slug === slug);
    if (!entry) return { ok: false, reason: 'unknown pet' };
    const url = petdex.assetUrl(entry.sheet);
    if (!url) return { ok: false, reason: 'bad sheet url' };
    try {
      const buf = await guarded(url, SHEET_MAX);
      // The type comes from the bytes: Petdex serves every sheet as "sprite.webp", but some pets are
      // PNGs, and a browser will not draw a PNG that is labelled as WebP.
      const mime = petdex.sniffImage(buf);
      if (!mime) return { ok: false, reason: 'that pet is not a readable image' };
      // The sheet's own size, read from the header only. The renderer decodes one frame, cropped,
      // in a single step rather than the whole sheet and then a copy (that copy is the Grid miss).
      const size = readImageSize(buf);
      return {
        ok: true, bytes: buf, mime,
        width: size ? size.width : 0, height: size ? size.height : 0,
      };
    } catch (e) { return { ok: false, reason: e.message === 'offline' ? 'offline' : e.message }; }
  }

  // ---- install ----------------------------------------------------------------------------------
  // Download a pet's pet.json and sheet, check them the way the loader will, then move the folder
  // into ~/.petdex/pets/<slug>. A failure at any step removes the temporary folder, so nothing
  // half-written is ever visible. Returns { ok, installed } or { ok: false, reason }.
  async function install(rawSlug) {
    const slug = petdex.safeSlug(rawSlug);
    if (!slug) return { ok: false, reason: 'that pet name is not allowed' };
    if (!catalogue) { const r = await getCatalogue(); if (!r.ok) return { ok: false, reason: r.reason }; }
    const entry = catalogue.find((p) => p.slug === slug);
    if (!entry) return { ok: false, reason: 'unknown pet' };
    const jsonUrl = petdex.assetUrl(entry.json);
    const sheetUrl = petdex.assetUrl(entry.sheet);
    if (!jsonUrl || !sheetUrl) return { ok: false, reason: 'bad pet address' };

    const target = path.join(petsDir, slug);
    let jsonBuf, sheetBuf, manifest, sheetName;
    try {
      jsonBuf = await guarded(jsonUrl, JSON_MAX);
      manifest = JSON.parse(jsonBuf.toString('utf8'));
      // The sheet on the server is named "sprite.webp", but the pet's pet.json says the file it
      // expects (usually "spritesheet.webp"). Save under that name so the normal loader finds it.
      sheetName = petdex.safeFileName(manifest && manifest.spritesheetPath);
      if (!sheetName) return { ok: false, reason: 'pet.json has no usable spritesheet name' };
      sheetBuf = await guarded(sheetUrl, SHEET_MAX);
      // The bytes decide the type: some pets' sheets are PNGs served under a .webp name, and a
      // browser will not draw a PNG labelled .webp. Save it under the extension it really has.
      const mime = petdex.sniffImage(sheetBuf);
      if (!mime) return { ok: false, reason: 'the spritesheet is not a PNG or WebP image' };
      const realExt = mime === 'image/png' ? '.png' : '.webp';
      const dot = sheetName.lastIndexOf('.');
      const savedName = sheetName.slice(0, dot) + realExt;
      if (savedName !== sheetName) {
        // Only the naming in pet.json changes; every other field is kept as Petdex served it.
        manifest = { ...manifest, spritesheetPath: savedName };
        jsonBuf = Buffer.from(JSON.stringify(manifest, null, 2), 'utf8');
        if (jsonBuf.length > JSON_MAX) return { ok: false, reason: 'pet.json is too large' };
      }
      sheetName = savedName;
    } catch (e) {
      return { ok: false, reason: e.message === 'offline' ? 'offline' : e.message };
    }

    // Write into a sibling temporary folder, check it, then rename. The pets root may not exist yet.
    let tmp;
    try {
      await fsp.mkdir(petsDir, { recursive: true });
      tmp = path.join(petsDir, '.tmp-' + slug + '-' + Math.random().toString(36).slice(2, 10));
      await fsp.mkdir(tmp, { recursive: true });
      await fsp.writeFile(path.join(tmp, 'pet.json'), jsonBuf);
      await fsp.writeFile(path.join(tmp, sheetName), sheetBuf);
      const check = loadPetFolder(tmp);
      if (!check.ok) return { ok: false, reason: 'that pet did not pass the checks: ' + check.reason };
      // Move into place, replacing any existing folder only after the new one is verified.
      let backup = null;
      try {
        if (fs.existsSync(target)) { backup = target + '.old-' + Math.random().toString(36).slice(2, 8); await fsp.rename(target, backup); }
        await fsp.rename(tmp, target);
        tmp = null;
        if (backup) await fsp.rm(backup, { recursive: true, force: true });
      } catch (e) {
        // Undo the move so the user never loses the pet they already had.
        if (backup && !fs.existsSync(target)) { try { await fsp.rename(backup, target); backup = null; } catch {} }
        if (backup) { try { await fsp.rm(backup, { recursive: true, force: true }); } catch {} }
        return { ok: false, reason: 'could not install the pet: ' + e.message };
      }
      return { ok: true, installed: true, key: slug, name: check.name };
    } catch (e) {
      return { ok: false, reason: e.message === 'offline' ? 'offline' : 'could not install the pet: ' + e.message };
    } finally {
      if (tmp) { try { await fsp.rm(tmp, { recursive: true, force: true }); } catch {} }
    }
  }

  return { getCatalogue, getSheet, install, getThumbnail, putThumbnail, clearCache, release, evict, cacheBytes,
    _state: () => ({ loaded: !!catalogue, loadedAt, count: catalogue ? catalogue.length : 0 }) };
}

module.exports = { createPetdex, CATALOGUE_URL, CATALOGUE_MAX, JSON_MAX, SHEET_MAX, CATALOGUE_TTL, CACHE_CAP };
