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

  function available(info) {
    return {
      kind: 'available',
      version: cleanVersion(info && info.version),
      notes: notesText(info && info.releaseNotes),
      percent: null,
      message: '',
    };
  }

  function none() {
    return { kind: 'none', version: '', notes: '', percent: null, message: '' };
  }

  function downloading(prev) {
    const p = prev || initial();
    return { kind: 'downloading', version: cleanVersion(p.version), notes: p.notes || '', percent: 0, message: '' };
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
    const base = { kind: s.kind, version: s.version || '', notes: s.notes || '', percent: null, message: '', primary: null, canCheck: idleish, tone: '' };
    if (!enabled) return { ...base, kind: 'idle', notes: '', message: offMessage || 'Updates are off.', canCheck: false };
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
    tray,
    about,
    shouldCheck,
  };
});
