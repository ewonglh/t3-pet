// Petdex Browse (#163): the parts that run without Electron — parsing the catalogue into a compact
// form, the slug and URL checks that keep every download on Petdex, the search and kind filter, and
// the disk-cache eviction plan. Used by src/main/petdex.js, src/main/settings-window.js and the
// settings window; tested in test/petdex.test.js.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Petdex = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // The only two hosts anything here may ever talk to (owner decision, #163).
  const HOSTS = { assets: 'assets.petdex.dev', site: 'petdex.dev' };
  const CATALOGUE_PATH = '/manifests/petdex-v1.json';
  const TAKEDOWN_URL = 'https://' + HOSTS.site + '/legal/takedown';
  const KINDS = ['character', 'creature', 'object'];
  const MAX_PETS = 20000; // the catalogue holds about 5,400 today; this is the parse-time guard
  const NAME_MAX = 120;
  const BY_MAX = 80;

  // A Petdex slug becomes a folder name under ~/.petdex/pets, so it must hold no path separators
  // and no ".." walk. Letters, digits, dot, dash and underscore, starting with a letter or digit.
  const SLUG = /^[a-zA-Z0-9][\w.-]{0,79}$/;
  function safeSlug(v) {
    if (typeof v !== 'string' || !SLUG.test(v) || v.includes('..')) return null;
    return v;
  }

  // An address may only be https on one of the two hosts, with no port and no userinfo. Returns the
  // parsed URL, or null. Every URL — from the catalogue, or from a redirect — is re-checked here.
  function allowedUrl(v) {
    let u;
    try { u = new URL(String(v)); } catch { return null; }
    if (u.protocol !== 'https:' || u.port || u.username || u.password) return null;
    if (u.hostname !== HOSTS.assets && u.hostname !== HOSTS.site) return null;
    return u;
  }

  // A catalogue entry's asset path turned back into a CDN URL. We never take a URL from the
  // renderer; this takes the path from our own parsed catalogue and re-checks the result.
  function assetUrl(pathname) {
    if (typeof pathname !== 'string' || !pathname.startsWith('/') || pathname.includes('\\') || pathname.includes('?')) return null;
    const url = 'https://' + HOSTS.assets + pathname.split('/').map(encodeURIComponent).join('/');
    return allowedUrl(url) ? url : null;
  }

  // A pet's page on Petdex, for the credit link. null for anything that is not a safe slug.
  function petPageUrl(slug) {
    const s = safeSlug(slug);
    return s ? 'https://' + HOSTS.site + '/pets/' + encodeURIComponent(s) : null;
  }

  // A file name a pet.json asks us to save its sheet under: a plain name, no folder, no walk, and
  // an extension the loader can draw. Returns the name, or null.
  const FILE_NAME = /^[a-zA-Z0-9][\w.-]{0,79}$/;
  function safeFileName(v) {
    if (typeof v !== 'string' || !FILE_NAME.test(v) || v.includes('..')) return null;
    const dot = v.lastIndexOf('.');
    if (dot < 1) return null;
    const ext = v.slice(dot).toLowerCase();
    return ext === '.webp' || ext === '.png' ? v : null;
  }

  // The image type from the bytes themselves, not from the name they came with: Petdex serves the
  // sheet as "sprite.webp" while pet.json may name it something else, and a browser will not draw a
  // PNG that is labelled .webp. Returns 'image/png', 'image/webp', or null for anything else. Nothing
  // downloaded is ever decoded here; this reads the signature only.
  function sniffImage(buf) {
    if (!buf || typeof buf.length !== 'number' || buf.length < 16) return null;
    if (buf.length >= 24 && buf.readUInt32BE(0) === 0x89504e47 && buf.toString('ascii', 12, 16) === 'IHDR') return 'image/png';
    if (buf.toString('ascii', 0, 4) === 'RIFF' && buf.toString('ascii', 8, 12) === 'WEBP') return 'image/webp';
    return null;
  }

  function text(v, max) { return typeof v === 'string' ? v.trim().slice(0, max) : ''; }

  // The raw catalogue ({generatedAt, total, pets[]}, about 1.9 MB) parsed once into a compact form:
  // what the list draws (slug, name, kind, submitter) and what an install needs (the two asset
  // paths, not full URLs). Entries missing a safe slug or a usable Petdex URL are dropped. The
  // order is Petdex's own — the owner's choice for the list (#163).
  function parseCatalogue(raw) {
    if (!raw || typeof raw !== 'object' || !Array.isArray(raw.pets)) return { ok: false, reason: 'the catalogue is not a Petdex manifest' };
    const pets = [];
    const seen = new Set();
    for (const p of raw.pets) {
      if (!p || typeof p !== 'object') continue;
      const slug = safeSlug(p.slug);
      if (!slug || seen.has(slug)) continue;
      const sheet = allowedUrl(p.spritesheetUrl);
      const json = allowedUrl(p.petJsonUrl);
      if (!sheet || !json || sheet.hostname !== HOSTS.assets || json.hostname !== HOSTS.assets) continue;
      seen.add(slug);
      pets.push({
        slug,
        name: text(p.displayName, NAME_MAX) || slug,
        kind: KINDS.includes(p.kind) ? p.kind : 'other',
        by: text(p.submittedBy, BY_MAX),
        sheet: sheet.pathname,
        json: json.pathname,
      });
      if (pets.length >= MAX_PETS) break;
    }
    if (!pets.length) return { ok: false, reason: 'the catalogue holds no usable pets' };
    return { ok: true, pets, total: Number.isInteger(raw.total) ? raw.total : pets.length };
  }

  // Search and the kind filter (#163): a pet matches when every word of the query appears in its
  // name or its submitter, case-insensitively, and its kind passes. Order is kept. An empty query
  // and no kind return the list itself (callers treat it as read-only).
  function filterPets(pets, query, kind) {
    const list = Array.isArray(pets) ? pets : [];
    const k = KINDS.includes(kind) ? kind : null;
    const words = String(query == null ? '' : query).toLowerCase().split(/\s+/).filter(Boolean);
    if (!k && !words.length) return list;
    return list.filter((p) => {
      if (k && (!p || p.kind !== k)) return false;
      if (!words.length) return true;
      const hay = (text(p && p.name, NAME_MAX) + ' ' + text(p && p.by, BY_MAX)).toLowerCase();
      return words.every((w) => hay.indexOf(w) > -1);
    });
  }

  // The disk cache's cap (#163): which files to delete, least recently used first, until the total
  // is under capBytes. files is [{ path, size, at }]; `at` is a time in ms (mtime). Returns the
  // files to delete; an under-cap cache deletes nothing.
  function planEviction(files, capBytes) {
    const list = (Array.isArray(files) ? files : []).filter((f) => f && typeof f.path === 'string' && Number.isFinite(f.size));
    let total = list.reduce((n, f) => n + Math.max(0, f.size), 0);
    if (total <= capBytes) return [];
    const out = [];
    for (const f of list.slice().sort((a, b) => (a.at || 0) - (b.at || 0))) {
      if (total <= capBytes) break;
      out.push(f);
      total -= Math.max(0, f.size);
    }
    return out;
  }

  // A thumbnail coming back from the renderer for the disk cache: a small PNG data URL, and nothing
  // else. Returns the base64 body, or null. (The cap is generous for a 64 px sprite frame.)
  const THUMB_MAX_BYTES = 64 * 1024;
  function parseThumbDataUrl(v) {
    const m = /^data:image\/png;base64,([A-Za-z0-9+/=]{8,})$/.exec(String(v));
    if (!m) return null;
    const bytes = Math.floor(m[1].length * 3 / 4);
    if (bytes > THUMB_MAX_BYTES) return null;
    return m[1];
  }

  // The cache size for the footer's "Clear cache (34 MB)": whole MB above 10 MB, one decimal below
  // it, and nothing at all for an empty cache. Pure, so the wording is tested without a window.
  function formatCacheSize(bytes) {
    if (!Number.isFinite(bytes) || bytes <= 0) return '';
    const mb = bytes / (1024 * 1024);
    if (mb >= 10) return Math.round(mb) + ' MB';
    if (mb >= 0.1) return mb.toFixed(1) + ' MB';
    return Math.max(1, Math.round(bytes / 1024)) + ' KB';
  }

  return { HOSTS, CATALOGUE_PATH, TAKEDOWN_URL, KINDS, safeSlug, safeFileName, sniffImage, allowedUrl, assetUrl, petPageUrl, parseCatalogue, filterPets, planEviction, parseThumbDataUrl, formatCacheSize };
});
