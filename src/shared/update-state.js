// Automatic updates (#169), as a plain state machine and the text it shows, so every rule can be
// tested without Electron. src/main/updater.js feeds it electron-updater's events; the tray
// (src/main.js) and Settings > About read the labels from here.
//
// States: idle (not checked yet) -> checking -> available(version, notes) -> downloading(percent)
// -> downloaded. A check that finds nothing goes to none; any failure goes to error. Nothing here
// touches Electron or the network: the transitions take plain data and return the next state.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3UpdateState = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const MAX_NOTES = 2000; // characters of release notes kept, so the banner stays readable
  const MAX_ERROR = 200; // characters of an error line

  function initial() {
    return { kind: 'idle', version: '', notes: '', percent: null, message: '' };
  }

  function checking() {
    return { kind: 'checking', version: '', notes: '', percent: null, message: '' };
  }

  function cleanVersion(v) {
    return String(v == null ? '' : v).trim().replace(/^v/i, '');
  }

  // Release notes as plain text. GitHub hands them over as HTML, or as a list of { version, note }
  // when several releases are involved. Tags are dropped rather than rendered, so the About pane can
  // put the result in with textContent and nothing in a release note becomes markup.
  function notesText(releaseNotes) {
    let raw = releaseNotes;
    if (Array.isArray(raw)) raw = raw.map((r) => (r && (r.note != null ? r.note : r.releaseNotes)) || '').join('\n\n');
    let text = String(raw == null ? '' : raw);
    text = text
      .replace(/<(script|style)\b[\s\S]*?<\/\1>/gi, ' ')
      .replace(/<br\s*\/?>/gi, '\n')
      .replace(/<li\b[^>]*>/gi, '- ')
      .replace(/<\/(p|div|li|h[1-6]|tr)>/gi, '\n')
      .replace(/<[^>]*>/g, '')
      .replace(/&nbsp;/gi, ' ')
      .replace(/&lt;/gi, '<')
      .replace(/&gt;/gi, '>')
      .replace(/&quot;/gi, '"')
      .replace(/&#0*39;|&apos;/gi, "'")
      .replace(/&amp;/gi, '&');
    text = text.replace(/[ \t\f\v]+/g, ' ').replace(/ *\n */g, '\n').replace(/\n{3,}/g, '\n\n').trim();
    if (text.length > MAX_NOTES) text = text.slice(0, MAX_NOTES - 1).trimEnd() + '…';
    return text;
  }

  // ---- release notes as blocks (#190) --------------------------------------------------------
  // GitHub serves a release's notes as the HTML its Markdown rendered to. About can show headings,
  // paragraphs and nested lists only if it knows what each piece is, and it must never parse the
  // notes as HTML itself. So the notes are read here, in main, into plain blocks of already-decoded
  // text: { kind: 'heading' | 'paragraph' | 'item', level, depth, runs }, where a run is
  // { text, bold, code }. Any other tag contributes its text only, so a link keeps its words and
  // loses its href, and nothing in a note can become markup. No DOM is used, so this also runs
  // under `node --test`.

  const HEADING_TAG = /^h([1-6])$/;
  // Tags that end the block they sit in. Void tags end one too: an image is never inline text here.
  const BLOCK_TAGS = new Set([
    'address', 'article', 'aside', 'blockquote', 'dd', 'div', 'dl', 'dt', 'fieldset', 'figcaption',
    'figure', 'footer', 'form', 'header', 'hr', 'img', 'input', 'main', 'nav', 'p', 'pre', 'section',
    'table', 'tbody', 'td', 'tfoot', 'th', 'thead', 'tr',
  ]);

  function decodeCodePoint(code) {
    if (!Number.isFinite(code) || code <= 0 || code > 0x10ffff) return '';
    try {
      return String.fromCodePoint(code);
    } catch (e) {
      return '';
    }
  }

  // The common entities, decoded once and after tags are gone, so a note's text can never turn
  // back into markup. `&amp;` goes last, so `&amp;lt;` stays as the text `&lt;`.
  function decodeEntities(s) {
    return String(s)
      .replace(/&#x([0-9a-f]+);/gi, (m, h) => decodeCodePoint(parseInt(h, 16)))
      .replace(/&#(\d+);/g, (m, d) => decodeCodePoint(parseInt(d, 10)))
      .replace(/&nbsp;/gi, ' ')
      .replace(/&quot;/gi, '"')
      .replace(/&apos;/gi, "'")
      .replace(/&lt;/gi, '<')
      .replace(/&gt;/gi, '>')
      .replace(/&amp;/gi, '&');
  }

  // One pass over the HTML, handing back text and tags in order. script and style blocks are
  // dropped whole, comments are skipped, and a '<' that starts no tag is kept as text.
  function scan(html, onText, onTag) {
    const s = String(html == null ? '' : html);
    let i = 0;
    while (i < s.length) {
      const lt = s.indexOf('<', i);
      if (lt < 0) {
        onText(s.slice(i));
        return;
      }
      if (lt > i) onText(s.slice(i, lt));
      const next = s.charAt(lt + 1);
      if (next === '!') {
        if (s.startsWith('<!--', lt)) {
          const close = s.indexOf('-->', lt + 4);
          i = close < 0 ? s.length : close + 3;
        } else {
          const close = s.indexOf('>', lt);
          i = close < 0 ? s.length : close + 1;
        }
        continue;
      }
      if (next !== '/' && !/[a-z]/i.test(next)) {
        onText('<');
        i = lt + 1;
        continue;
      }
      const gt = s.indexOf('>', lt + 1);
      if (gt < 0) {
        // An unclosed tag is not a tag: the rest is text, shown as written.
        onText(s.slice(lt));
        return;
      }
      const raw = s.slice(lt + 1, gt);
      const closing = raw.charAt(0) === '/';
      const name = (closing ? raw.slice(1) : raw).trim().split(/\s/)[0].toLowerCase().replace(/\/$/, '');
      if (!closing && (name === 'script' || name === 'style')) {
        const close = new RegExp('</' + name + '\\s*>', 'i').exec(s.slice(gt + 1));
        i = close ? gt + 1 + close.index + close[0].length : s.length;
        continue;
      }
      onTag(name, closing);
      i = gt + 1;
    }
  }

  // The notes of one release as blocks, appended to `out`. `cap` holds the characters of text still
  // allowed across every release; the last block is cut with an ellipsis when it runs out.
  function parseNotes(html, out, cap) {
    const lis = []; // the open <li>s, innermost last: { depth, used }
    let lists = 0; // how many <ul>/<ol> are open
    let bold = 0;
    let code = 0;
    let cur = null; // the block being filled: { kind, level, depth, runs }

    function append(text, block) {
      const runs = block.runs;
      const last = runs[runs.length - 1];
      // A space at a tag boundary joins the space before it, the way HTML shows them as one.
      let t = text;
      if (t.charAt(0) === ' ' && last && (last.text.charAt(last.text.length - 1) === ' ' || !last.text)) t = t.slice(1);
      if (!t) return;
      if (last && last.bold === (bold > 0) && last.code === (code > 0)) last.text += t;
      else runs.push({ text: t, bold: bold > 0, code: code > 0 });
    }

    function flush() {
      const b = cur;
      cur = null;
      if (!b) return;
      const runs = b.runs.filter((r) => r.text);
      if (!runs.length) return;
      runs[0].text = runs[0].text.replace(/^\s+/, '');
      runs[runs.length - 1].text = runs[runs.length - 1].text.replace(/\s+$/, '');
      const kept = runs.filter((r) => r.text);
      if (!kept.length || cap.left <= 0) return;
      const text = kept.map((r) => r.text).join('');
      if (text.length > cap.left) {
        let room = cap.left - 1;
        const cut = [];
        for (const r of kept) {
          if (room <= 0) break;
          if (r.text.length <= room) {
            cut.push(r);
            room -= r.text.length;
          } else {
            cut.push({ text: r.text.slice(0, room), bold: r.bold, code: r.code });
            room = 0;
          }
        }
        if (!cut.length) return;
        const last = cut[cut.length - 1];
        last.text = last.text.replace(/\s+$/, '') + '…';
        cap.left = 0;
        out.push({ kind: b.kind, level: b.level, depth: b.depth, runs: cut });
        return;
      }
      cap.left -= text.length;
      out.push({ kind: b.kind, level: b.level, depth: b.depth, runs: kept });
    }

    function start(kind, level, depth) {
      flush();
      if (cap.left <= 0) return;
      cur = { kind, level: level || 0, depth: depth || 0, runs: [] };
    }

    // Text with no block open continues the item it sits in, or becomes a paragraph after that
    // item's nested list, or a plain paragraph outside any list.
    function ensure() {
      if (cur) return cur;
      if (cap.left <= 0) return null;
      const li = lis[lis.length - 1];
      if (li && !li.used) {
        li.used = true;
        cur = { kind: 'item', level: 0, depth: li.depth, runs: [] };
      } else if (li) {
        cur = { kind: 'paragraph', level: 0, depth: li.depth, runs: [] };
      } else {
        cur = { kind: 'paragraph', level: 0, depth: 0, runs: [] };
      }
      return cur;
    }

    function onText(raw) {
      // HTML collapses runs of whitespace, so newlines between tags make nothing and add nothing.
      const text = decodeEntities(raw).replace(/\s+/g, ' ');
      if (!text) return;
      if (!cur && !text.trim()) return;
      const block = ensure();
      if (block) append(text, block);
    }

    function onTag(name, closing) {
      const h = HEADING_TAG.exec(name);
      if (h) {
        if (closing) flush();
        else start('heading', Number(h[1]), 0);
        return;
      }
      if (name === 'ul' || name === 'ol') {
        flush();
        if (closing) {
          if (lists > 0) lists -= 1;
          while (lis.length && lis[lis.length - 1].depth >= lists) lis.pop();
        } else {
          // The item this list sits in has had its text: anything after the list is a paragraph.
          const top = lis[lis.length - 1];
          if (top && top.depth === lists - 1) top.used = true;
          lists += 1;
        }
        return;
      }
      if (name === 'li') {
        flush();
        if (closing) {
          if (lis.length) lis.pop();
          return;
        }
        while (lis.length && lis[lis.length - 1].depth >= lists - 1) lis.pop();
        lis.push({ depth: Math.max(0, lists - 1), used: false });
        return;
      }
      if (name === 'br') {
        if (cur) append(' ', cur);
        return;
      }
      if (name === 'strong' || name === 'b') {
        bold = Math.max(0, bold + (closing ? -1 : 1));
        return;
      }
      if (name === 'code' || name === 'kbd' || name === 'samp' || name === 'pre') {
        code = Math.max(0, code + (closing ? -1 : 1));
        if (name === 'pre') flush();
        return;
      }
      if (BLOCK_TAGS.has(name)) {
        flush();
        return;
      }
      // Every other tag (a, em, span, ...) contributes its text only: no href, no attributes.
    }

    scan(html, onText, onTag);
    flush();
  }

  function noteBlocks(releaseNotes) {
    const sources = [];
    if (Array.isArray(releaseNotes)) {
      releaseNotes.forEach((r) => {
        if (!r) return;
        sources.push({ version: cleanVersion(r.version), html: r.note != null ? r.note : r.releaseNotes });
      });
    } else if (releaseNotes != null && String(releaseNotes).trim()) {
      sources.push({ version: '', html: releaseNotes });
    }
    const out = [];
    const cap = { left: MAX_NOTES };
    sources.forEach((src) => {
      if (cap.left <= 0) return;
      if (src.version) {
        // Each release of the array form opens with its version, so a run of notes stays readable.
        const text = `Version ${src.version}`;
        const room = Math.max(1, cap.left - 1);
        const cut = text.length > cap.left;
        const runs = [{ text: cut ? text.slice(0, room).trimEnd() + '…' : text, bold: false, code: false }];
        cap.left = cut ? 0 : cap.left - text.length;
        out.push({ kind: 'heading', level: 2, depth: 0, runs });
        if (cut) return;
      }
      parseNotes(src.html, out, cap);
    });
    return out;
  }

  function available(info) {
    return {
      kind: 'available',
      version: cleanVersion(info && info.version),
      notes: notesText(info && info.releaseNotes),
      blocks: noteBlocks(info && info.releaseNotes),
      percent: null,
      message: '',
    };
  }

  function none() {
    return { kind: 'none', version: '', notes: '', percent: null, message: '' };
  }

  function downloading(prev) {
    const p = prev || initial();
    return {
      kind: 'downloading',
      version: cleanVersion(p.version),
      notes: p.notes || '',
      blocks: p.blocks || [],
      percent: 0,
      message: '',
    };
  }

  function clampPercent(v) {
    const n = Math.round(Number(v));
    if (!Number.isFinite(n)) return null;
    return Math.max(0, Math.min(100, n));
  }

  // A progress event only moves a download that is under way, and only when the whole percent
  // changed, so a burst of events does not repaint the tray for nothing.
  function progress(prev, p) {
    if (!prev) return initial();
    if (prev.kind !== 'downloading') return prev;
    const pct = clampPercent(p && p.percent);
    if (pct === null || pct === prev.percent) return prev;
    return { ...prev, percent: pct };
  }

  function downloaded(prev, info) {
    const p = prev || initial();
    return {
      kind: 'downloaded',
      version: cleanVersion(info && info.version) || cleanVersion(p.version),
      notes: '',
      percent: null,
      message: '',
    };
  }

  function errorLine(err) {
    // An Error with no message prints as "Error"; that says nothing, so it falls back instead.
    const raw = (err && err.message) || (err && typeof err === 'string' ? err : '') || '';
    let line = String(raw).split(/\r?\n/)[0].trim();
    if (line.length > MAX_ERROR) line = line.slice(0, MAX_ERROR - 1) + '…';
    return line || 'Could not check for updates.';
  }

  // The error event and the rejected promise both report a failure; an identical one makes no change.
  function failed(prev, err) {
    const message = errorLine(err);
    if (prev && prev.kind === 'error' && prev.message === message) return prev;
    return { kind: 'error', version: '', notes: '', percent: null, message };
  }

  // The item at the top of the tray menu: one while an update is offered, while it downloads, and
  // once it is ready. No update, no check running and no error leave the tray alone (null).
  function tray(state) {
    const s = state || initial();
    if (s.kind === 'available') {
      return { label: s.version ? `Update to v${s.version}…` : 'Update available…', enabled: true, action: 'download' };
    }
    if (s.kind === 'downloading') {
      return { label: `Downloading update… ${s.percent || 0}%`, enabled: false, action: null };
    }
    if (s.kind === 'downloaded') return { label: 'Restart to update', enabled: true, action: 'restart' };
    return null;
  }

  // The About pane's view of a state. `enabled` is false when this run cannot check at all (a dev
  // run, or T3PET_NO_UPDATE=1): nothing is offered then, and `offMessage` says which. `primary` is
  // the one button the banner carries, and `canCheck` says whether "Check for updates" may be
  // pressed: only when nothing is running and no update is waiting, so a press cannot take an offer
  // away.
  function about(state, { enabled = true, offMessage = 'Updates are off.' } = {}) {
    const s = state || initial();
    const idleish = s.kind === 'idle' || s.kind === 'none' || s.kind === 'error';
    const base = { kind: s.kind, version: s.version || '', notes: s.notes || '', blocks: s.blocks || [], percent: null, message: '', primary: null, canCheck: idleish, tone: '' };
    if (!enabled) return { ...base, kind: 'idle', notes: '', blocks: [], message: offMessage || 'Updates are off.', canCheck: false };
    switch (s.kind) {
      case 'checking':
        return { ...base, message: 'Checking for updates…' };
      case 'available':
        return {
          ...base,
          message: base.version ? `Version ${base.version} is available.` : 'An update is available.',
          primary: { action: 'download', label: 'Update' },
        };
      case 'downloading': {
        const pct = s.percent || 0;
        return {
          ...base,
          percent: pct,
          message: base.version ? `Downloading version ${base.version}… ${pct}%` : `Downloading the update… ${pct}%`,
        };
      }
      case 'downloaded':
        return {
          ...base,
          message: base.version
            ? `Version ${base.version} will install the next time t3-pet quits.`
            : 'The update will install the next time t3-pet quits.',
          primary: { action: 'restart', label: 'Restart now' },
        };
      case 'none':
        return { ...base, message: "You're up to date." };
      case 'error':
        return { ...base, message: s.message || 'Could not check for updates.', tone: 'error' };
      default:
        return base;
    }
  }

  // Whether this run may check at all: only an installed build, and not when T3PET_NO_UPDATE=1 is
  // set, a one-run switch for testing an older copy.
  function shouldCheck({ packaged = false, env = {} } = {}) {
    if (!packaged) return false;
    return !(env && env.T3PET_NO_UPDATE === '1');
  }

  return {
    MAX_NOTES,
    initial,
    checking,
    available,
    none,
    downloading,
    progress,
    downloaded,
    failed,
    notesText,
    noteBlocks,
    tray,
    about,
    shouldCheck,
  };
});
