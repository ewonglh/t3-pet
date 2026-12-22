// T3 desktop pet: one transparent, click-through, always-on-top window that covers only the pet and
// its open UI and moves with it (#189). The renderer lays everything out in the work area of the
// display the pet is on and sends the box around what is visible each frame; this process puts the
// window there. It feeds the renderer the cursor position and T3 Code's status, and owns the tray
// menu and the demo hotkeys.
'use strict';
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { app, BrowserWindow, screen, ipcMain, Tray, Menu, globalShortcut, shell, nativeTheme, safeStorage, net } = require('electron');
const { spawn } = require('node:child_process');
const { DEFAULT_KEYS, DEFAULT_TEST_KEYS, build: buildKeymap, withDefaults, label: keyLabel } = require('./shared/keymap');
const theme = require('./shared/theme');
const { readEnvironmentId } = require('./status/environment');
const { trayImage } = require('./main/icon');
const { buildThreadLink } = require('./main/thread-link');
const { resolvePet, listPets, loadDefaultPet, removePet, petRoots } = require('./main/pets');
const petChoice = require('./shared/pet-choice');
const petRemove = require('./shared/pet-remove');
const { readSettings, writeSettings, SECTIONS, POLL_CHOICES, GAZE_MIN, GAZE_MAX, BUILTIN_FPS_KEY, FPS_MIN, FPS_MAX, fpsKeyFor, readPetFps, petFpsFor, migratePetFps, IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP, readIdleDelay, PET_SCALE_MIN, PET_SCALE_MAX, PET_SCALE_STEP, readPetScale, FOLLOW_UP_CHOICES, readFollowUp, readBrowseKind } = require('./main/settings');
const { overrideFps, DEFAULT_FPS } = require('./shared/sheet-timing');
const { createSettingsWindow } = require('./main/settings-window');
const { createLiveService } = require('./main/live-service');
const { createCardStore } = require('./main/cards');
const { createMenuActions } = require('./main/menu');
const { createPetdex } = require('./main/petdex');
const { foregroundRect, stopForegroundHelper } = require('./main/foreground-window');
const { createUpdater } = require('./main/updater');
const { lockNavigation } = require('./main/lock-navigation');
const updateState = require('./shared/update-state');
const displayFollow = require('./shared/display-follow');
const carry = require('./shared/carry');
const { oneLine: thoughtLine } = require('./shared/thought');
const viewport = require('./shared/viewport');

if (!app.requestSingleInstanceLock()) {
  app.quit();
  process.exit(0);
}

const TEST_KEYS_ENV = process.env.T3PET_TEST_KEYS === '1';
const FORCED_FLASH_MS = 6000; // forced done/error behave like the real thing, then go idle
const STATES = ['idle', 'working', 'waiting', 'done', 'error'];
const LABELS = { idle: 'Idle', working: 'Working', waiting: 'Waiting on you', done: 'Done', error: 'Error' };

let win = null;
let tray = null;
let t3 = null; // the live service: the database poller, plus the optional WebSocket source (#23)
let settingsWin = null;
let ready = false;
let displayId = null;
let workArea = null;
let lastCursor = { x: NaN, y: NaN };
let asleep = false;
let following = false; // follow the cursor: off by default, remembered in settings.json
let displayFollowMode = 'never'; // #62: 'cursor', 'window' or 'never'; 'never' is the default (#140)
let held = false; // #178/#189: the pet is in hand (a drag), so the window follows the pointer's display
let live = null; // status from the DB, or null when there is none
let livePhase = 'off'; // the live socket: 'off' | 'connecting' | 'connected' | 'failed' (#23)
let forced = null; // status forced by a hotkey / tray
let forcedTimer = null;
let lastSent = '';
let lastTraySent = ''; // the status as the tray sees it (thought dropped), to skip needless rebuilds
let cursorTimer = null;
let menuOpen = false; // the overlay's right-click menu owns the pointer and the keyboard while up
let updater = null; // automatic updates (#169): electron-updater behind src/main/updater.js

function send(channel, data) {
  if (win && !win.isDestroyed() && ready) win.webContents.send(channel, data);
}

// ---- window -------------------------------------------------------------------------------
// The window is only as big as what the pet is drawing, and moves with it (#189). It starts hidden,
// as a 1x1 rectangle at the work area's top-left corner: the renderer measures its content in
// work-area coordinates on the assumption that a DOM rect at the window's origin is the work area's
// origin, and that only holds when the window is at (work area + box) with box 0. The renderer's
// first box (applied by applyBox) then sizes and shows it, so there is no full-screen flash.
function startRect() {
  return { x: Math.round(workArea.x), y: Math.round(workArea.y), width: 1, height: 1 };
}
function createWindow() {
  const d = screen.getDisplayNearestPoint(screen.getCursorScreenPoint());
  displayId = d.id;
  workArea = { ...d.workArea };
  win = new BrowserWindow({
    ...startRect(),
    transparent: true,
    backgroundColor: '#00000000',
    frame: false,
    resizable: false,
    movable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    skipTaskbar: true,
    alwaysOnTop: true,
    focusable: false,
    hasShadow: false,
    show: false,
    title: 'T3 Pet',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      backgroundThrottling: false,
      spellcheck: false,
    },
  });
  win.setAlwaysOnTop(true, 'screen-saver');
  win.setIgnoreMouseEvents(true, { forward: true });
  if (process.platform === 'darwin') win.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
  lockNavigation(win.webContents);
  win.loadFile(path.join(__dirname, 'renderer', 'index.html'));
  // The window is not shown until the renderer's first box is applied (applyBox), so there is no
  // empty window and no full-screen flash at start-up (#189).
  win.on('closed', () => { win = null; replyFocus = false; });
  win.on('blur', releaseReplyFocus); // focus went elsewhere: the follow-up bar closes and the window is given back (#137)
  // A dead renderer cannot be holding the pet (#178): forget any drag. The window is hidden until
  // the reloaded renderer applies its first box, rather than showing a stale tile of the old pet.
  win.webContents.on('render-process-gone', () => {
    ready = false; held = false;
    appliedBox = null; windowShown = false;
    if (win) { replyFocus = false; win.setFocusable(false); win.setIgnoreMouseEvents(true, { forward: true }); win.hide(); win.reload(); }
  });
}

// ---- the window's box (#189) ----------------------------------------------------------------
// The window is a viewport onto the work area: the renderer keeps every position in work-area
// coordinates and wraps its content in one element moved by -box.x, -box.y, so this process only
// has to put the window at the work area's origin plus the box. One IPC message per frame whose box
// changed, in screen DIP. Everything here is called from the renderer's frame loop, so a burst of
// messages is applied in order and the last one wins; a frame that repeats an earlier box is skipped.
let windowShown = false;
let appliedBox = null; // the last box applied, in screen DIP

// Put the window where the renderer says. The renderer sends whole DIP; an unchanged rectangle is
// skipped. Windows reports a rectangle back that can be 1 DIP off in size at a fractional scale
// (125% rounds the window's edges to whole device pixels): that is rounding, and retrying cannot fix
// it, so it counts as applied (viewport.matches). A real mismatch is asked for once more, as the
// prototype did. A box with no size is ignored, so a bad message can never make the window vanish.
function applyBox(rect) {
  if (!win || win.isDestroyed() || !rect) return;
  const want = { x: Math.round(rect.x), y: Math.round(rect.y), width: Math.round(rect.width), height: Math.round(rect.height) };
  if (!Number.isFinite(want.x) || !Number.isFinite(want.y) || !(want.width >= 1) || !(want.height >= 1)) return;
  const same = appliedBox && want.x === appliedBox.x && want.y === appliedBox.y && want.width === appliedBox.width && want.height === appliedBox.height;
  if (same) return;
  win.setBounds(want);
  if (!viewport.matches(want, win.getBounds())) win.setBounds(want);
  appliedBox = want;
  // The first box is the first thing drawn: show the window on it. Show inactive, so the overlay
  // keeps the focus it has: it only takes the keyboard for the menu or the follow-up bar (§137).
  if (!windowShown) { windowShown = true; win.showInactive(); }
}

// The pet's layout lives in one work area's coordinates (§ the renderer's root is in DIP from its
// top-left corner). A display change sends the new work area's size and screen origin — the renderer
// needs the origin to turn its box into screen DIP — and the pointer rebased into it, so the pet is
// placed at once even when the pointer itself did not move.
function sendDisplay(reason, cursor) {
  send('display', { x: workArea.x, y: workArea.y, width: workArea.width, height: workArea.height, reason, cursor });
}

// Keep the window on the display it should follow (#62): the cursor, the active window, or never
// (stay where it is). The pet's layout is in the work area of one display, so a move to another
// display rebases the pet into the new work area and the next frame's box carries the window there
// (§ #178, #189). `target` is a screen point or rect to follow; for 'window' the caller supplies the
// foreground window's rect (or null when it cannot be read, which leaves the pet on its display).
function syncToDisplay(rect, point, reason) {
  const displays = screen.getAllDisplays();
  // A carried pet (#178): the display the pointer is on, so a drag follows it across a seam.
  const d = held && point ? carry.displayForPoint(displays, point)
    : rect ? displayFollow.pickDisplay(displays, rect) : screen.getDisplayNearestPoint(point);
  if (!d) return;
  const wa = d.workArea;
  const changed = d.id !== displayId;
  const resized = !changed && (wa.x !== workArea.x || wa.y !== workArea.y || wa.width !== workArea.width || wa.height !== workArea.height);
  if (!changed && !resized) return;
  displayId = d.id;
  workArea = { ...wa };
  // The pointer in the new work area, sent with the size. A carried pet follows it (pointer), any
  // other move only rebases it (placeCursor), which is why the reason matters. The next poll sends a
  // carried pet's pointer again even if it did not move, so a drag keeps up across the seam.
  const p = screen.getCursorScreenPoint();
  lastCursor = carry.rebase(p, workArea);
  // The renderer rebases the pet into the new work area (under the pointer for a carry, dropped in
  // for a switch) and the next frame's box moves the window. Nothing is hidden in between, and the
  // window is never resized to the work area: Windows moves it across the seam.
  sendDisplay(carry.reason({ held, changed, fallback: reason }), lastCursor);
  if (held) lastCursor = { x: NaN, y: NaN };
}

// The cursor brings the pet to its display; the active-window mode asks the foreground window's
// display instead, at most every ACTIVE_POLL_MS. 'never' does not move the window at all, except to
// keep it a valid size when the display it is on changes its work area.
//
// The read is a line to a long-lived PowerShell helper (#156), so it costs about a millisecond. It is
// still skipped while the pet sleeps and when there is only one display, where the answer cannot
// change which display the pet is on. A read refused because one is already in flight is not counted
// as this poll: the next cursor tick tries again.
const ACTIVE_POLL_MS = 700;
let activeAt = 0;
let activeRect = null; // the last read foreground rect, or null
function activeReadWanted() {
  return displayFollowMode === 'window' && process.platform === 'win32' && !asleep && screen.getAllDisplays().length > 1;
}
function syncDisplay(point, reason) {
  // A carried pet (#178) follows the pointer's display in every mode, so a drag can cross screens.
  // The foreground window is not read while it is in hand, so a drag cannot launch the PowerShell
  // helper on every cursor tick.
  if (held) { syncToDisplay(null, point, reason); return; }
  if (displayFollowMode === 'never') {
    // Stay on the display it is on. If that display is gone (unplugged), pick the nearest remaining
    // one from the window's last rect, so the pet is never left on a display that no longer exists.
    const here = screen.getAllDisplays().find((x) => x.id === displayId);
    if (here) syncToDisplay(null, { x: here.workArea.x + 1, y: here.workArea.y + 1 }, reason);
    else syncToDisplay(workArea, null, 'switch');
    return;
  }
  if (displayFollowMode === 'window' && process.platform === 'win32') {
    if (activeReadWanted() && Date.now() - activeAt >= ACTIVE_POLL_MS) {
      const asked = foregroundRect((line) => {
        activeRect = displayFollow.parseRect(line);
        if (activeRect && displayFollowMode === 'window' && !held) syncToDisplay(activeRect, null, 'window');
      });
      if (asked) activeAt = Date.now();
    }
    if (activeRect) syncToDisplay(activeRect, null, reason);
    return;
  }
  syncToDisplay(null, point, reason);
}

// The pet is in hand (#178). The poll speeds up at once, so a drag that starts from a sleeping pet
// is followed at 30 Hz, and the window goes to the pointer's display (syncDisplay).
function setHeld(on) {
  on = !!on;
  if (on === held) return;
  held = on;
  if (held && cursorTimer) { clearTimeout(cursorTimer); pollCursor(); }
}

// Poll the cursor: ~30 Hz while awake, 4 Hz while the pet sleeps, and 60 Hz while it is in hand
// (#178), the overlay's drag frame rate, so a held pet keeps up with the pointer and a seam is
// noticed within a frame. Only send when it moved.
const HELD_POLL_MS = 16;
function pollCursor() {
  cursorTimer = null;
  if (!win || win.isDestroyed()) return;
  const p = screen.getCursorScreenPoint();
  syncDisplay(p);
  const x = p.x - workArea.x, y = p.y - workArea.y;
  if (x !== lastCursor.x || y !== lastCursor.y) {
    lastCursor = { x, y };
    send('cursor', lastCursor);
  }
  cursorTimer = setTimeout(pollCursor, held ? HELD_POLL_MS : asleep ? 250 : 33);
}

// ---- status -------------------------------------------------------------------------------
function effectiveStatus() {
  return forced || live || { state: 'idle', title: '', key: 'idle' };
}

// The renderer never gets thread ids. Where it has to tell threads apart (a live card turning into
// that thread's completed card), it gets a token that only this process can map back. The token is
// random, so it cannot be guessed (#239).
const threadTokens = new Map();
const tokenThreads = new Map(); // token -> threadId, for #25's Stop and follow-up
function tokenFor(threadId) {
  if (!threadId) return null;
  if (!threadTokens.has(threadId)) {
    const token = randomUUID();
    threadTokens.set(threadId, token);
    tokenThreads.set(token, threadId);
  }
  return threadTokens.get(threadId);
}
function threadForToken(token) { return tokenThreads.get(String(token)) || null; }

// The live card: the thread working or waiting on you. `threads` holds a token for every thread
// running or waiting, so the renderer can hide their older completed cards. A forced working or
// waiting state has no thread, so its card has no title, opens nothing and hides nothing.
// `thought` (#195) is the agent's latest thought cut to one short line, only while the setting is on
// and the run has a fresh reasoning step; the renderer shows it in place of "Working…".
function liveCard() {
  if (forced) return forced.state === 'working' || forced.state === 'waiting' ? { state: forced.state, title: '', thread: null, more: 0, threads: [] } : null;
  const l = live && live.live;
  if (!l) return null;
  const threads = (l.threadIds || []).map(tokenFor).filter(Boolean);
  const card = { state: l.state, title: l.title || '', thread: tokenFor(l.threadId), more: l.more || 0, subagents: l.subagents || 0, threads };
  const thought = settings.showThought !== false && typeof l.thought === 'string' ? thoughtLine(l.thought) : '';
  if (thought) card.thought = thought;
  return card;
}

// What the renderer sees of the status: no thread ids. `canCommand` (#25) is true only while the
// live socket is connected, which is when the Stop button and the follow-up field may show.
function canCommand() {
  return !!(t3 && t3.canCommand && t3.canCommand());
}
function statusView() {
  const s = effectiveStatus();
  const key = s.threadId ? String(s.key).split(s.threadId).join(tokenFor(s.threadId)) : s.key; // keys can embed the id
  return { state: s.state, title: s.title, key, live: liveCard(), canCommand: canCommand() };
}

function pushStatus() {
  const s = statusView();
  const k = JSON.stringify(s);
  if (k !== lastSent) {
    lastSent = k;
    send('status', s);
    // The tray shows the state and title, not the card's thought, so a change in the thought alone
    // must not rebuild the whole menu (#195): a thought changes about every 10 s per live run. Every
    // other change still does, since it is compared with the thought taken out.
    const t = trayK(s);
    if (t !== lastTraySent) { lastTraySent = t; updateTray(); }
  }
}

// The status as the tray sees it: the live card's thought is not on the menu or in the tooltip, so
// it is dropped before comparing, letting a thought-only change skip the tray rebuild.
function trayK(s) {
  if (!s.live || s.live.thought === undefined) return JSON.stringify(s);
  const { thought, ...live } = s.live;
  return JSON.stringify({ ...s, live });
}

function demoTitle() {
  return (t3 && t3.source() && t3.source().titleFor()) || 'Add a T3 Code Screen Pet';
}

function force(state) {
  clearTimeout(forcedTimer);
  if (state == null) {
    forced = null;
  } else {
    forced = { state, title: state === 'idle' ? '' : demoTitle(), key: `forced:${state}:${Date.now()}`, forced: true };
    if (state === 'done' || state === 'error') {
      forcedTimer = setTimeout(() => {
        forced = { state: 'idle', title: '', key: 'forced:idle', forced: true };
        pushStatus();
      }, FORCED_FLASH_MS);
    }
  }
  pushStatus();
}

// ---- tray + hotkeys -----------------------------------------------------------------------
function updateTray() {
  if (!tray) return;
  const s = effectiveStatus();
  const mode = t3 && t3.source() ? t3.source().mode : 'demo';
  const source = forced ? (testKeysOn ? 'Forced state (Ctrl+Alt+0 for live)' : 'Forced state (choose Live T3 status to undo)')
    : livePhase === 'connected' ? 'Live: connected to T3 Code over the WebSocket'
    : mode === 'live' ? 'Live: reading T3 Code state'
    : mode === 'error' ? 'T3 database unreadable, retrying'
    : 'Demo mode: no T3 database found';
  const head = `T3: ${LABELS[s.state] || s.state}${s.title ? ` — ${s.title}` : ''}`;
  tray.setToolTip(head.length > 120 ? head.slice(0, 117) + '…' : head);
  // Automatic updates (#169): only an offered update puts an item at the top; no update, a check in
  // progress and an error leave the menu as it is. Pressing it downloads, or restarts once it has.
  const updateItem = updaterItem();
  const radio = (label, state, command) => ({
    // The shortcut shows only when the test keys are on, as #38 asked. It is the saved binding.
    label: testKeysOn && command ? `${label}\t${keyLabel(settings.test[command]) || ''}`.trimEnd() : label,
    type: 'radio',
    checked: state === null ? !forced : !!forced && forced.state === state,
    click: () => force(state),
  });
  tray.setContextMenu(Menu.buildFromTemplate([
    ...(updateItem ? [updateItem, { type: 'separator' }] : []),
    { label: head.length > 60 ? head.slice(0, 59) + '…' : head, enabled: false },
    { label: source, enabled: false },
    { type: 'separator' },
    { label: 'Settings', click: () => openSettingsWindow({ focus: false }) },
    // Following needs gravity (the pet must walk the floor), so the Follow cursor item is shown only
    // while gravity is on, as in the right-click menu (#108). Gravity is its own checkbox.
    ...(settings.gravity ? [{ label: 'Follow cursor', type: 'checkbox', checked: following, click: (i) => setFollowing(i.checked) }] : []),
    { label: 'Gravity', type: 'checkbox', checked: settings.gravity, click: (i) => setGravity(i.checked) },
    {
      label: 'Display',
      submenu: [
        { label: 'Follow the cursor', type: 'radio', checked: displayFollowMode === 'cursor', click: () => setDisplayFollow('cursor') },
        { label: 'Follow the active window', type: 'radio', checked: displayFollowMode === 'window', click: () => setDisplayFollow('window') },
        { label: 'Stay on one display', type: 'radio', checked: displayFollowMode === 'never', click: () => setDisplayFollow('never') },
      ],
    },
    { label: 'Pet it', click: () => send('command', 'pet') },
    { label: 'Mark all read', enabled: !!cards && cards.unread() > 0, click: () => markAllRead() },
    { label: 'Go to sleep', click: () => send('command', 'sleep') },
    {
      label: 'Pet',
      submenu: [
        { label: 'Pip (built-in)', type: 'radio', checked: !!chosenPet && !!chosenPet.builtin, click: () => choosePet(null) },
        { type: 'separator' },
        ...(installedPets.length
          ? installedPets.map((p) => ({ label: p.name, type: 'radio', checked: chosenKey === p.key, click: () => choosePet(p.key) }))
          : [{ label: 'No pets found in ~/.petdex/pets or ~/.codex/pets', enabled: false }]),
      ],
    },
    {
      label: 'State',
      submenu: [
        radio('Live T3 status', null, 'live'),
        { type: 'separator' },
        ...STATES.map((st) => radio(LABELS[st], st, st)),
      ],
    },
    { type: 'separator' },
    { label: 'Quit', click: () => app.quit() },
  ]));
}

// The tray's update row (#169), from the state machine in src/shared/update-state.js: "Update to
// vX.Y.Z…" while one is offered, "Downloading update… 40%", "Restart to update" once it has
// downloaded, and nothing for the other states. A label is the whole of what the tray says.
function updaterItem() {
  if (!updater) return null;
  const t = updateState.tray(updater.state());
  if (!t) return null;
  return {
    label: t.label,
    enabled: t.enabled,
    click: () => { if (t.action === 'download') updater.download(); else if (t.action === 'restart') updater.restart(); },
  };
}

// Testing aid, off by default: global shortcuts clash with other tools. Turn them on with
// T3PET_TEST_KEYS=1 for a run, or with the switch in Settings > Keyboard (remembered in
// settings.json). The tray State submenu forces states without them. The bindings are editable in
// the same section; defaults are Control+Alt+0 (live) and 1–5 (idle to error).
const STATE_BY_COMMAND = { idle: 'idle', working: 'working', waiting: 'waiting', done: 'done', error: 'error' };
let testKeysOn = false;
const testKeysBound = []; // the accelerators registered for the test commands
function registerTestKeys() {
  for (const key of testKeysBound.splice(0)) globalShortcut.unregister(key);
  if (!testKeysOn) return;
  // One map for every command, so a rebind in settings is what registers, and a clash binds once.
  for (const [key, command] of buildKeymap(settings.test, DEFAULT_TEST_KEYS)) {
    let ok = false;
    try {
      ok = globalShortcut.register(key, () => force(STATE_BY_COMMAND[command] ?? null));
    } catch (err) {
      console.log(`[t3-pet] could not use ${key} for ${command}: ${err.message}`);
    }
    if (ok) testKeysBound.push(key);
    else console.log(`[t3-pet] could not register ${key} for ${command} (in use by another app?)`);
  }
}

// ---- keyboard -----------------------------------------------------------------------------
// The overlay is never focused (focusable: false) and its window is click-through, so it cannot
// receive key events. Instead the card keys are global shortcuts that exist only while the
// renderer says the pointer is over the pet, pill or cards ("keys active"); releasing them on
// leave is what keeps other apps' keys working. See docs/keyboard.md for why this and not focus on
// hover. The opt-in test commands are separate and can be on at the same time; globalShortcut.
// unregisterAll would drop them, so this unregisters only its own keys. Bindings come from
// settings (src/shared/keymap.js): a change in the settings window rebinds at once.
let keysActive = false;
const cardKeys = []; // the accelerators bound while the keys are active
function setKeysActive(on) {
  on = !!on;
  if (on === keysActive) return;
  keysActive = on;
  for (const key of cardKeys.splice(0)) globalShortcut.unregister(key);
  if (!on) return;
  for (const [key, action] of buildKeymap(settings.keys)) {
    let ok = false;
    try {
      ok = globalShortcut.register(key, () => send('key', action));
    } catch (err) {
      console.log(`[t3-pet] could not use the ${key} key for ${action}: ${err.message}`);
    }
    if (ok) cardKeys.push(key);
    else console.log(`[t3-pet] could not register the ${key} key for ${action} (in use by another app?)`);
  }
}

// A keybind changed in the settings window: rebind now (the next hover binds the new card keys).
function rebindKeys() {
  if (keysActive) { keysActive = false; setKeysActive(true); }
  registerTestKeys();
  updateTray();
}

// ---- open thread --------------------------------------------------------------------------
// Opens a thread in the T3 Code desktop app. Thread ids come from our own status or card list,
// never from the renderer (it sends a run id, which is looked up here). Forced (hotkey) statuses
// have none.
const linkScheme = () => process.env.T3PET_SCHEME || 't3code'; // t3code-dev for a dev build of T3 Code

// Windows only lets the app in the foreground bring another app to the front, and the overlay is
// never focused (focusable: false), so T3 Code would open the thread but stay behind other
// windows. Right after a click on the overlay, take focus for a moment so the foreground passes on
// to T3 Code when it handles the link, then go back to never taking focus.
const LEND_FOCUS_MS = 1500;
let lendTimer = null;
function lendForeground() {
  if (!win || win.isDestroyed() || process.platform !== 'win32') return;
  clearTimeout(lendTimer);
  win.setFocusable(true);
  win.focus();
  lendTimer = setTimeout(() => {
    if (!win || win.isDestroyed()) return;
    if (win.isFocused()) win.blur(); // T3 Code did not take it: do not keep the keyboard
    win.setFocusable(false);
  }, LEND_FOCUS_MS);
}

function openThreadId(threadId) {
  const link = buildThreadLink({ scheme: linkScheme(), environmentId: readEnvironmentId(), threadId });
  if (!link) {
    console.log('[t3-pet] nothing to open: no thread for this status, or no environment id');
    return false;
  }
  lendForeground();
  shell.openExternal(link).catch((err) => console.log(`[t3-pet] could not open the thread link: ${err.message}`));
  return true;
}

function openLive() {
  const l = !forced && live && live.live;
  if (l) openThreadId(l.threadId);
}

// ---- cards --------------------------------------------------------------------------------
// Completed runs shown as cards under the pet. See src/main/cards.js and docs/cards.md.
let cards = null;
let cardsQueued = false;
function sendCards() {
  if (cardsQueued || !cards) return;
  cardsQueued = true; // a burst of runs at start-up goes out as one update
  setImmediate(() => {
    cardsQueued = false;
    send('cards', cards.view().map((c) => ({ ...c, thread: tokenFor((cards.get(c.id) || {}).threadId) })));
  });
}
function openCard(runId) {
  const card = cards && cards.get(runId);
  if (!card) return;
  if (openThreadId(card.threadId) && cards.markRead(runId)) sendCards();
}
function dismissCard(runId) {
  if (cards && cards.dismiss(runId)) sendCards();
}
// Snooze (#111), from the status source: a thread went to sleep, woke, or stopped being snoozed.
// Asleep: its card comes off the stack. A wake: its latest card returns to the front, unread, with
// a "Woke" chip, unless T3 Code was already visited at or after the wake (then it returns quietly
// or stays dismissed). A visit in T3 Code clears the chip of any card woken at or before it.
const isoToMs = (v) => { const t = Date.parse(String(v ?? '')); return Number.isFinite(t) ? t : null; };
function snoozeChanged(e) {
  if (!cards || !e || !e.threadId) return;
  if (e.asleep) { if (cards.hide(e.threadId)) sendCards(); return; }
  visitedSnoozed(e); // a visit to this thread at or after its wake clears its chip
  const wokeAt = isoToMs(e.wokeAt);
  if (wokeAt == null) return; // no longer snoozed: nothing to add or clear
  if (cards.wake(e.threadId, e.run, { wokeAt, seen: e.seen === true })) sendCards();
}
// A visit to the thread in T3 Code clears its Woke chip: the user has already seen it there.
function visitedSnoozed(e) {
  const visited = isoToMs(e && e.lastVisitedAt);
  if (visited != null && cards && cards.markVisited(e.threadId, visited)) sendCards();
}
// Stop the run on a thread (#25): the live card's Stop. The run to stop is whatever the shell says
// is active for that thread; the live source refuses if the connection is down, so nothing is sent.
// The result echoes the opaque token back, so the renderer knows which card it belongs to.
function stopThread(token) {
  const threadId = threadForToken(token);
  if (!threadId) return;
  if (!canCommand()) { send('command-result', { kind: 'stop', token, ok: false, error: 'Not connected to T3 Code.' }); return; }
  t3.interrupt({ threadId }).then(
    () => send('command-result', { kind: 'stop', token, ok: true }),
    (err) => send('command-result', { kind: 'stop', token, ok: false, error: err.message }),
  );
}
// Send a follow-up to a thread (#25). The token is the card's thread token. `mode` is absent for a
// Reply on a completed card (sent as before), or 'queue' or 'steer' for the live card's follow-up
// bar (#125); the live source then needs a run to be active. The result echoes the mode back, so
// the card can say "Queued" or "Steered".
function sendFollowUp(token, text, mode) {
  const threadId = threadForToken(token);
  const body = typeof text === 'string' ? text.trim() : '';
  if (!threadId || !body) return;
  const fail = (error) => send('command-result', { kind: 'send', token, mode, ok: false, error });
  if (mode !== undefined && !FOLLOW_UP_CHOICES.includes(mode)) { fail('That follow-up is not supported.'); return; }
  if (!canCommand()) { fail('Not connected to T3 Code.'); return; }
  if (body.length > 20000) { fail('The message is too long.'); return; }
  t3.dispatch({ threadId, text: body, followUp: mode }).then(
    () => send('command-result', { kind: 'send', token, mode, ok: true }),
    (err) => fail(err.message),
  );
}
// The menu's Mark all read (#28): clear every unread mark at once, then redraw the badges.
function markAllRead() {
  if (cards && cards.markAllRead()) sendCards();
}

// Brings up the T3 Code desktop app (the pill's "Open T3 Code" button) through its own scheme.
// "Open T3 Code" brings the app forward as it is. A bare t3code:// link goes through T3 Code's
// link handler and can change the thread on screen. Starting T3 Code again with no arguments makes
// the running copy reveal its window instead (its second-instance handler), or starts it if it is
// closed. The program is the one Windows has registered for the link scheme.
async function openApp() {
  let exe = '';
  try {
    exe = (await app.getApplicationInfoForProtocol(`${linkScheme()}://`)).path;
  } catch (err) {
    console.log(`[t3-pet] could not find T3 Code: ${err.message}`);
    return;
  }
  if (!exe) return;
  lendForeground();
  try {
    const child = spawn(exe, [], { detached: true, stdio: 'ignore' });
    child.on('error', (err) => console.log(`[t3-pet] could not start T3 Code: ${err.message}`));
    child.unref();
  } catch (err) {
    console.log(`[t3-pet] could not start T3 Code: ${err.message}`);
  }
}

// Rescan for newly installed pets whenever the menu is about to be used.
function rescanPets() { installedPets = listPets(); migrateFps(); updateTray(); }

// The saved frame rates were keyed by folder name before #130. Move any that match an installed pet
// to its name, and save only when something moved. The settings window is told, so its copy of the
// map does not write the old keys back.
function migrateFps() {
  const { petFps, changed } = migratePetFps(settings.petFps, installedPets);
  if (!changed) return;
  settings = { ...settings, petFps };
  saveSettings('frame rates');
  if (settingsWin) settingsWin.sendState();
}

// ---- pet ----------------------------------------------------------------------------------
// A Petdex/Codex pet: picked in the tray Pet menu (remembered in settings.json), or given with
// T3PET_PET (a folder name from ~/.petdex/pets or ~/.codex/pets, or a folder path), which wins at
// start-up. No pet, or an invalid one: Pip, the built-in pet (assets/pets/pip).
function petInfo(pet) {
  console.log(`[t3-pet] pet: ${pet.name} (${pet.rows} rows)`);
  for (const w of pet.warnings) console.log(`[t3-pet] pet.json: ${w}`);
  const info = { name: pet.name, rows: pet.rows, fps: pet.fps, baseFps: pet.fps, dataUrl: `data:${pet.mime};base64,${pet.bytes.toString('base64')}` };
  if (pet.gaze) info.gazeUrl = `data:${pet.gaze.mime};base64,${pet.gaze.bytes.toString('base64')}`;
  return info;
}
function loadPet(spec) {
  if (!spec) return null;
  const pet = resolvePet(spec);
  if (!pet.ok) {
    console.log(`[t3-pet] pet "${spec}" not used: ${pet.reason}; using Pip`);
    return null;
  }
  return petInfo(pet);
}
function loadPip() {
  const pet = loadDefaultPet();
  if (!pet.ok) {
    console.log(`[t3-pet] built-in pet Pip could not be loaded: ${pet.reason}`);
    return null;
  }
  return { ...petInfo(pet), builtin: true };
}
let chosenPet = null;
let chosenKey = null; // folder name of the pet in use, or null for Pip
let petLoadSent = 0; // the load number of the last pet sent, so a stale fallback request is ignored
let installedPets = [];
const settingsFile = () => path.join(app.getPath('userData'), 'settings.json');
let settings = { ...readSettings('') }; // replaced with what settings.json holds, at start-up

function saveSettings(what) {
  if (!writeSettings(settingsFile(), settings)) console.log(`[t3-pet] could not save the ${what}; it lasts until you quit`);
}

// The key a pet's frame rate is saved under: its display name, or ':builtin' for Pip (#130). Not the
// folder name, so it survives a rename, and a pet loaded from a path (T3PET_PET) has its own.
function petFpsKey(pet) {
  return fpsKeyFor(pet && !pet.builtin ? pet.name : null);
}

// Send a pet to the overlay, numbering it. The number comes back with a pet-fallback request, so a
// failure for an older pet cannot replace a newer choice with Pip.
function sendPet(pet) {
  if (!pet) return;
  petLoadSent += 1;
  const fps = overrideFps(pet.baseFps || pet.fps, pet.rows, petFpsFor(settings.petFps, petFpsKey(pet)));
  send('pet', { name: pet.name, rows: pet.rows, fps, dataUrl: pet.dataUrl, gazeUrl: pet.gazeUrl, builtin: pet.builtin, load: petLoadSent });
}

function choosePet(key) {
  // Pip is loaded only when the chosen pet is absent or failed, so a switch no longer logs Pip
  // straight after the pet the user asked for (#107). The renderer asks for Pip itself if the sheet
  // it was sent cannot be decoded (see the pet-fallback handler), so the second load waits until it
  // is needed.
  const picked = petChoice.pick(key, { load: loadPet, pip: loadPip });
  chosenPet = picked.pet;
  chosenKey = picked.key;
  settings = { ...settings, pet: chosenKey };
  saveSettings('pet choice');
  sendPet(chosenPet);
  updateTray();
  if (settingsWin) settingsWin.sendState(); // the picker and frame-rate slider follow the new pet
}

// Remove an installed pet (#164, #165). The window names the pet key; the folder is found again in
// the source folder the app listed it from and checked there (removePet), never taken as a source or
// a path from the renderer. For a Codex pet that folder is ~/.codex/pets, which Codex uses too, so
// the pet leaves Codex as well; the dialog says so. The chosen pet goes back to Pip first, so the
// overlay is never left drawing a folder that no longer exists, then its saved frame rate is cleared
// unless another installed pet shares the name (#130), and the lists rescan. Returns
// { ok, key, pets, pet } or { ok: false, reason }, so the row can say what happened.
function removeInstalledPet(key) {
  if (typeof key !== 'string') return { ok: false, reason: 'No pet chosen.' };
  // Both Petdex and Codex pets may go (#165). The list is the record of where each pet came from, and
  // its `source` is what picks the folder; a pet that does not load is not listed, so it is refused
  // too. A folder added since the last rescan is picked up with one rescan rather than refused.
  let doomed = installedPets.find((p) => p.key === key) || null;
  if (!doomed) { installedPets = listPets(); doomed = installedPets.find((p) => p.key === key) || null; }
  if (!doomed) return { ok: false, reason: 'That pet is not installed.' };
  if (doomed.source !== 'petdex' && doomed.source !== 'codex') return { ok: false, reason: 'That pet has no known folder.' };
  // Plan before deleting: whose name it was, and whether it was in use.
  const fpsKey = fpsKeyFor(doomed.name);
  const otherFpsKeys = installedPets.filter((p) => p.key !== key).map((p) => fpsKeyFor(p.name));
  const plan = petRemove.planRemoval({ current: chosenKey, key, fpsKey, otherFpsKeys, petFps: settings.petFps });
  if (plan.switchToPip) choosePet(null); // Pip, the built-in pet, before the folder goes
  const res = removePet(key, petRoots(), { source: doomed.source });
  if (!res.ok) {
    if (plan.switchToPip) choosePet(key); // the folder is still there: put the pet back
    return { ok: false, reason: res.reason };
  }
  // A frame rate saved under the old folder-name key (#130) went with the pet, not to its name.
  const migrated = migratePetFps(plan.petFps, installedPets, { exclude: key });
  if (plan.cleared || migrated.changed) {
    settings = { ...settings, petFps: migrated.petFps };
    saveSettings('frame rates');
  }
  rescanPets(); // the installed list and the tray's Pet menu, at once
  if (settingsWin) settingsWin.sendState();
  return { ok: true, key, name: res.name, pets: petTiles(), pet: chosenKey };
}

function setFollowing(on) {
  following = !!on;
  settings = { ...settings, follow: following };
  saveSettings('follow cursor choice');
  send('paused', !following);
  updateTray();
  if (settingsWin) settingsWin.sendState();
}

// Gravity (#37, and the menu item in #108). On, the pet walks the floor and can follow the cursor;
// off, it floats and following does nothing. Applies at once without a restart: the renderer
// switches to floating or back. The saved follow value is left alone, so turning gravity back on
// restores the follow choice the user had. The tray, the overlay menu and the settings window all
// come here. It sets the value rather than flipping it, so every caller passes what it means; the
// settings patch assigns the same value to `settings` first, so this may see no change.
function setGravity(on) {
  settings = { ...settings, gravity: !!on };
  send('settings', { gravity: settings.gravity });
  saveSettings('gravity choice');
  updateTray();
  if (settingsWin) settingsWin.sendState();
  refreshOverlayMenu();
}

// ---- theme --------------------------------------------------------------------------------
// Light, Dark or Match system (#19), chosen in settings (Appearance). Colours live in
// design/tokens.css; this process resolves the choice (Match system follows Electron's
// nativeTheme) and hands both windows a plain 'light' or 'dark', so the pill, cards, menu and the
// settings window always agree. T3 Code's own theme is not read: its database has no theme
// setting (checked against statev2.sqlite on 29/11/2026), and reading T3's config elsewhere is
// outside what AGENTS.md allows, so there is no "follow T3 Code" option.
function themeResolved() {
  return theme.resolve(settings.theme, nativeTheme.shouldUseDarkColors);
}
function pushTheme() {
  const t = themeResolved();
  send('theme', t);
  if (settingsWin) settingsWin.setTheme(t);
}

// Which display the pet follows (#62). Applies at once: on a change, re-sync so the pet moves to
// its new display (or stays) without a restart. The tray menu and the settings window both call it.
function setDisplayFollow(mode) {
  const m = displayFollow.read(mode);
  if (m === displayFollowMode) { updateTray(); return; }
  displayFollowMode = m;
  settings = { ...settings, display: m };
  saveSettings('display to follow');
  activeAt = 0; activeRect = null;
  if (m !== 'window') stopForegroundHelper(); // #156: no powershell.exe left behind by the mode
  if (win) syncDisplay(screen.getCursorScreenPoint(), held ? 'carry' : 'switch');
  updateTray();
  if (settingsWin) settingsWin.sendState();
}

// ---- settings window ----------------------------------------------------------------------
// Everything the settings window can read and change. It goes through one path, so settings.json
// stays the single record and the tray, the overlay and the window agree on it.
function settingsState() {
  return {
    pet: chosenKey,
    follow: following,
    keys: settings.keys,
    testKeys: testKeysOn,
    test: settings.test,
    launchAtLogin: settings.launchAtLogin,
    pollMs: settings.pollMs,
    gazeRadius: settings.gazeRadius,
    petFps: settings.petFps,
    fpsKey: petFpsKey(chosenPet), // the key the Frame rate slider saves under, for the pet in use
    fpsDefault: petDefaultFps(chosenPet),
    fpsRange: [FPS_MIN, FPS_MAX],
    idleDelayMs: settings.idleDelayMs,
    idleDelayRange: [IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP],
    petScale: settings.petScale,
    petScaleRange: [PET_SCALE_MIN, PET_SCALE_MAX, PET_SCALE_STEP],
    followUp: settings.followUp,
    browseView: settings.browseView,
    browseKind: settings.browseKind,
    showThought: settings.showThought !== false,
    pollChoices: POLL_CHOICES,
    gazeRange: [GAZE_MIN, GAZE_MAX],
    section: settings.section,
    theme: settings.theme,
    themeResolved: themeResolved(),
    gravity: settings.gravity,
    display: settings.display,
    // Live data (#23): the pairing state only, never the token.
    pairing: t3 ? t3.state() : { paired: false, phase: 'off', viaEnv: false },
    capabilities: { interrupt: canCommand(), dispatch: canCommand() },
    aboutVersion: app.getVersion(),
    // Automatic updates (#169): the About banner's text and its one button, from the state machine.
    // In a dev run, and when T3PET_NO_UPDATE=1, it says so and offers nothing.
    update: updateState.about(updater ? updater.state() : updateState.initial(), updateOff()),
  };
}

// Why updates are off in this run, for Settings > About: the env switch, or a build from source.
function updateOff() {
  if (updater) return { enabled: true };
  if (process.env.T3PET_NO_UPDATE === '1') return { enabled: false, offMessage: 'Updates are off for this run (T3PET_NO_UPDATE=1).' };
  return { enabled: false, offMessage: 'Updates only run in an installed build.' };
}

// Login item: it is a Windows setting, kept in settings.json so the window shows what was asked
// for, and applied with the OS each time. The app registers itself, started with --hidden so it
// comes up in the tray rather than with the settings window open.
function applyLoginItem(on) {
  try {
    app.setLoginItemSettings({ openAtLogin: !!on, args: ['--hidden'] });
  } catch (err) {
    console.log(`[t3-pet] could not change the login item: ${err.message}`);
  }
}

// Merge a patch from the settings window over the current settings and save. Unknown keys are
// dropped by writeSettings; the return value is what the window draws next.
function updateSettings(patch) {
  const next = { ...settings };
  let fpsChanged = false;
  let activeFps = null;
  if ('petFps' in patch && patch.petFps && typeof patch.petFps === 'object') {
    next.petFps = readPetFps(patch.petFps);
    if (chosenPet) {
      const activeKey = petFpsKey(chosenPet);
      const oldFps = overrideFps(chosenPet.baseFps || chosenPet.fps, chosenPet.rows, petFpsFor(settings.petFps, activeKey));
      const newFps = overrideFps(chosenPet.baseFps || chosenPet.fps, chosenPet.rows, petFpsFor(next.petFps, activeKey));
      if (oldFps.some((v, i) => v !== newFps[i])) {
        fpsChanged = true;
        activeFps = newFps;
      }
    }
    settings = { ...settings, petFps: next.petFps };
  }
  if ('pet' in patch) {
    if (patch.pet === null || typeof patch.pet === 'string') choosePet(patch.pet);
    next.pet = chosenKey;
  }
  if ('follow' in patch && typeof patch.follow === 'boolean') { following = patch.follow; next.follow = following; send('paused', !following); }
  if (typeof patch.section === 'string' && SECTIONS.includes(patch.section)) next.section = patch.section;
  if ('window' in patch) next.window = patch.window;
  let rebind = false;
  if ('keys' in patch && patch.keys && typeof patch.keys === 'object') {
    next.keys = withDefaults(patch.keys, DEFAULT_KEYS);
    rebind = true;
  }
  if ('testKeys' in patch && typeof patch.testKeys === 'boolean') { testKeysOn = patch.testKeys; next.testKeys = testKeysOn; rebind = true; }
  if ('test' in patch && patch.test && typeof patch.test === 'object') {
    next.test = withDefaults(patch.test, DEFAULT_TEST_KEYS);
    rebind = true;
  }
  let retheme = false;
  let displayChanged = false;
  // The three #20 settings take effect without a restart.
  if ('launchAtLogin' in patch && typeof patch.launchAtLogin === 'boolean') {
    next.launchAtLogin = patch.launchAtLogin;
    applyLoginItem(next.launchAtLogin);
  }
  if ('pollMs' in patch && POLL_CHOICES.includes(patch.pollMs) && patch.pollMs !== next.pollMs) {
    next.pollMs = patch.pollMs;
    if (t3) t3.setInterval(next.pollMs);
  }
  if ('gazeRadius' in patch && Number.isFinite(patch.gazeRadius)) {
    next.gazeRadius = Math.max(GAZE_MIN, Math.min(GAZE_MAX, Math.round(patch.gazeRadius)));
    send('settings', { gazeRadius: next.gazeRadius });
  }
  // The idle pause (#118) applies at once. Only a number counts; it is clamped and rounded to a step.
  if ('idleDelayMs' in patch && typeof patch.idleDelayMs === 'number' && Number.isFinite(patch.idleDelayMs)) {
    const ms = readIdleDelay(patch.idleDelayMs);
    if (ms !== next.idleDelayMs) {
      next.idleDelayMs = ms;
      send('settings', { idleDelayMs: ms });
    }
  }
  // The pet's size (#142) applies at once. Only a number counts; it is clamped and rounded to a step.
  if ('petScale' in patch && typeof patch.petScale === 'number' && Number.isFinite(patch.petScale)) {
    const scale = readPetScale(patch.petScale);
    if (scale !== next.petScale) {
      next.petScale = scale;
      send('settings', { petScale: scale });
    }
  }
  // What Enter does in the live card's follow-up bar (#125) applies at once. Only the two known
  // choices count.
  if ('followUp' in patch && FOLLOW_UP_CHOICES.includes(patch.followUp) && patch.followUp !== next.followUp) {
    next.followUp = readFollowUp(patch.followUp);
    send('settings', { followUp: next.followUp });
  }
  // The Browse view (#163) is a remembered UI choice: saved, nothing else happens. The kind filter
  // is remembered the same way; only the four offered values count.
  if (patch.browseView === 'list' || patch.browseView === 'grid') next.browseView = patch.browseView;
  if ('browseKind' in patch) next.browseKind = readBrowseKind(patch.browseKind);
  // The live card's thought (#195) applies at once: the next status push carries it or drops it.
  // Only a boolean counts, so a stray value leaves the setting as it is.
  let thoughtChanged = false;
  if ('showThought' in patch && typeof patch.showThought === 'boolean' && patch.showThought !== next.showThought) {
    next.showThought = patch.showThought;
    thoughtChanged = true;
  }
  // The theme (#19) applies at once, to both windows, without a restart.
  if ('theme' in patch && theme.CHOICES.includes(patch.theme) && patch.theme !== next.theme) {
    next.theme = patch.theme;
    retheme = true;
  }
  // Gravity (#37, #108) applies at once, without a restart: the renderer switches to floating or
  // back, and an open right-click menu drops or restores its Pause item. Only call the setter when
  // the value really changed, so saving an unrelated setting does not resend it.
  const gravityChanged = 'gravity' in patch && typeof patch.gravity === 'boolean' && patch.gravity !== settings.gravity;
  // The display to follow (#62) applies at once.
  if ('display' in patch && displayFollow.MODES.includes(patch.display) && patch.display !== next.display) {
    next.display = patch.display;
    displayChanged = true;
  }
  // Gravity is applied by setGravity below (after the save), so `next` carries it through for the
  // settings window's own state and the saved file.
  if ('gravity' in patch && typeof patch.gravity === 'boolean') next.gravity = patch.gravity;
  settings = next;
  saveSettings('settings');
  if (fpsChanged && !('pet' in patch)) {
    send('settings', { fps: activeFps });
  }
  // Gravity goes through the one setter the tray and the overlay menu use, so all three agree.
  if (gravityChanged) setGravity(next.gravity);
  if (displayChanged) setDisplayFollow(next.display);
  if (retheme) pushTheme();
  if (rebind) rebindKeys(); else updateTray();
  if (thoughtChanged) { lastSent = ''; pushStatus(); } // resend the status so the card changes at once
  return settingsState();
}

// A pet tile's picture: Pip, and installed pets for their spritesheet frame, read through the same
// loader the overlay uses. Failure gives no picture, and the tile falls back to a plain block.
// `removable` (#164, #165): a Petdex or Codex pet shows Remove, and the dialog says which folder goes
// (a Codex pet is also removed from Codex, which uses ~/.codex/pets). Pip is built in, so it never
// shows Remove.
function petTiles() {
  const pip = loadDefaultPet();
  const pipFps = Math.max(FPS_MIN, Math.min(FPS_MAX, Math.round((pip && pip.ok && pip.fps && pip.fps[0]) || DEFAULT_FPS)));
  const tiles = [{ key: null, name: 'Pip (built-in)', dataUrl: petPicture(pip), defaultFps: pipFps, fpsKey: fpsKeyFor(null), source: 'builtin', removable: false }];
  for (const p of installedPets) {
    const loaded = resolvePet(p.key);
    const defaultFps = Math.max(FPS_MIN, Math.min(FPS_MAX, Math.round((loaded && loaded.ok && loaded.fps && loaded.fps[0]) || DEFAULT_FPS)));
    tiles.push({ key: p.key, name: p.name, dataUrl: petPicture(loaded), defaultFps, fpsKey: fpsKeyFor(p.name),
      source: p.source, removable: (p.source === 'petdex' || p.source === 'codex') });
  }
  return tiles;
}
// The pet's own default frame rate (before any override), for the Frame rate slider.
function petDefaultFps(pet) {
  const base = pet && (pet.baseFps || pet.fps);
  return Math.max(FPS_MIN, Math.min(FPS_MAX, Math.round((Array.isArray(base) && base[0]) || DEFAULT_FPS)));
}
function petPicture(pet) {
  if (!pet || !pet.ok) return null;
  return `data:${pet.mime};base64,${pet.bytes.toString('base64')}`;
}

// The pill's gear and the tray both come here. From the tray the window shows without taking focus,
// so the overlay is not interrupted; from the pill it takes focus, because the user just clicked.
// Before the window exists (until app.whenReady), the tray's own menu is the fallback.
function openSettingsWindow({ focus = true } = {}) {
  if (settingsWin) settingsWin.open({ focus });
  else if (tray) tray.popUpContextMenu();
}

// ---- right-click menu -----------------------------------------------------------------------
// The overlay draws its own menu (src/renderer/menu.js); this process runs what an item does, so the
// tray and the in-overlay menu share one implementation (src/main/menu.js maps the item ids onto
// these). It also gives the menu the pointer and the keyboard while it is up: the overlay is
// click-through and focusable: false, so the window is made clickable and focusable on open and put
// back on close. A click on the overlay is the input event Windows needs to give it the keyboard,
// the same reason lendForeground works. The menu has its own window-level Escape and outside-click
// handling; this only restores the window state and tells the renderer to take the menu down.
const menuActions = createMenuActions({
  openApp,
  setFollowing,
  setGravity,
  pet: () => send('command', 'pet'),
  markAllRead,
  choosePet,
  openSettings: (focus) => openSettingsWindow({ focus }),
  quit: () => app.quit(),
});

// The renderer reads these when it opens the menu: the items whose text or presence follows the
// state (following and gravity), and the pets for the Switch pet submenu. Nothing secret: names and
// keys only, as the tray shows them.
function menuReading() {
  return { following, gravity: settings.gravity, unread: cards ? cards.unread() : 0, pets: installedPets.map((p) => ({ key: p.key, name: p.name })), petKey: chosenKey };
}
// Gravity can change while the overlay menu is open (from it, or from Settings): rebuild the open
// menu in place so the Pause item and the Gravity label appear or disappear at once (#108).
function refreshOverlayMenu() {
  if (!menuOpen) return;
  send('menu', { open: true, refresh: true, ...menuReading() });
}
function openOverlayMenu(at) {
  if (!win || win.isDestroyed()) return;
  rescanPets();
  releaseReplyFocus(); // the menu takes the keyboard from the follow-up bar
  menuOpen = true;
  win.setIgnoreMouseEvents(false); // the menu needs the pointer
  win.setFocusable(true);
  win.focus();
  setKeysActive(false); // the menu's own keys take over; the card keys step aside
  send('menu', { open: true, x: at.x, y: at.y, ...menuReading() });
}
function closeOverlayMenu(reason) {
  if (!menuOpen) return;
  menuOpen = false;
  if (win && !win.isDestroyed()) {
    win.setIgnoreMouseEvents(true, { forward: true });
    if (win.isFocused()) win.blur(); // hand the keyboard back to whatever had it
    win.setFocusable(false);
  }
  send('menu', { open: false, reason });
}

// ---- follow-up bar focus (#137) -------------------------------------------------------------
// The follow-up bar has a text input, and the overlay is click-through and focusable: false, so it
// would never get a key. Same pattern as the menu: while the bar is up the window is made clickable,
// focusable and focused (the click on Reply is the input event Windows needs to give it the
// keyboard), and every way out of the bar puts all three back. The renderer asks with `reply-focus`
// (on or off) from one place, and only shows the bar while the socket is connected (the status it
// gets carries canCommand), but this process does not trust it alone: it also gives the window
// back when the window loses focus, when the menu opens, when the live socket drops and when the
// renderer reloads, and tells the renderer to close its bar. A window left focusable or clickable
// would block the desktop.
let replyFocus = false;
function setReplyFocus(on) {
  on = !!on;
  if (!win || win.isDestroyed() || on === replyFocus) return;
  if (on && menuOpen) { send('reply', { open: false }); return; } // the menu owns the keyboard: the bar must not stay up
  replyFocus = on;
  if (on) {
    clearTimeout(lendTimer); // a pending lendForeground would make the window unfocusable again
    win.setIgnoreMouseEvents(false); // the bar needs the pointer
    win.setFocusable(true);
    win.focus();
    setKeysActive(false); // Enter, Delete and the arrows are for the input, not the card shortcuts
  } else {
    win.setIgnoreMouseEvents(true, { forward: true });
    if (win.isFocused()) win.blur(); // hand the keyboard back to whatever had it
    win.setFocusable(false);
    // blur() does not always take the foreground off the overlay on Windows, and keys would then go
    // to a window with nothing to type into until the next click. If it is still the focused window a
    // moment later, hide and show it again without activating it, which passes the foreground on.
    setTimeout(() => {
      if (!win || win.isDestroyed() || replyFocus || menuOpen || !win.isFocused()) return;
      win.blur();
      if (win.isFocused()) { win.hide(); win.showInactive(); }
    }, 120);
  }
}
// Take the window back and tell the renderer to close its bar.
function releaseReplyFocus() {
  if (!replyFocus) return;
  setReplyFocus(false);
  send('reply', { open: false });
}

// ---- ipc ----------------------------------------------------------------------------------
ipcMain.on('reply-focus', (e, on) => {
  if (win && e.sender === win.webContents) setReplyFocus(on === true);
});
ipcMain.on('live-open', (e) => {
  if (win && e.sender === win.webContents) openLive();
});
// Stop a run (#25): the renderer sends the live card's opaque thread token; this process maps it
// back to the thread and its current active run, and only works while the socket is connected. The
// renderer never sees a thread or run id.
ipcMain.on('card-stop', (e, token) => {
  if (!win || e.sender !== win.webContents || typeof token !== 'string') return;
  stopThread(token);
});
// A follow-up on a completed card (#25): the renderer sends the card's thread token and the text;
// this process maps the token back and dispatches through the live source. Nothing is sent unless
// the socket is connected.
ipcMain.on('card-send', (e, msg) => {
  if (!win || e.sender !== win.webContents || !msg || typeof msg.token !== 'string') return;
  sendFollowUp(msg.token, msg.text, msg.mode === 'queue' || msg.mode === 'steer' ? msg.mode : undefined);
});
ipcMain.on('card-open', (e, runId) => {
  if (win && e.sender === win.webContents && typeof runId === 'string') openCard(runId);
});
ipcMain.on('card-dismiss', (e, runId) => {
  if (win && e.sender === win.webContents && typeof runId === 'string') dismissCard(runId);
});
ipcMain.on('open-app', (e) => {
  if (win && e.sender === win.webContents) openApp();
});
// The pill's gear opens the settings window. Keep this channel name: a right-click menu built
// elsewhere calls the same thing. From the tray the window opens without taking focus.
ipcMain.on('open-menu', (e) => {
  if (!win || e.sender !== win.webContents) return;
  openSettingsWindow({ focus: true });
});
// The overlay's right-click menu (#28): it asks for one at the pointer (over the pet or the shell),
// chooses an item, or closes. Over an item the pointer is ours; anywhere else the click lands on the
// overlay and the renderer closes the menu as "outside". The main process makes the window clickable
// and focusable while it is up and puts both back afterwards.
ipcMain.on('menu-open', (e, at) => {
  if (!win || e.sender !== win.webContents || menuOpen) return;
  if (!at || !Number.isFinite(at.x) || !Number.isFinite(at.y)) return;
  openOverlayMenu(at);
});
ipcMain.on('menu-pick', (e, msg) => {
  if (!win || e.sender !== win.webContents || !msg) return;
  // The toggle state the renderer read when it drew the row, so a click flips what the reader saw.
  const state = { following: msg.state ? msg.state.following === true : following, gravity: msg.state ? msg.state.gravity !== false : settings.gravity };
  closeOverlayMenu('pick'); // take the menu down before the action opens a window or quits
  menuActions(msg.id, msg.petKey, state);
});
ipcMain.on('menu-close', (e, reason) => {
  if (win && e.sender === win.webContents) closeOverlayMenu(String(reason || 'close'));
});
// The chosen pet's sheet failed to decode in the overlay (#107): load Pip now and send it, but only
// if the renderer is still on the same load, so a newer choice is not replaced by an older failure.
ipcMain.on('pet-fallback', (e, mine) => {
  if (!win || e.sender !== win.webContents) return;
  if (mine !== petLoadSent) return;
  sendPet(loadPip()); // Pip, built-in; only now is it loaded
});
ipcMain.on('clickable', (e, on) => {
  // While the menu is open it owns the pointer; the overlay's own hover code cannot make the window
  // click-through underneath it.
  if (win && e.sender === win.webContents && !menuOpen) win.setIgnoreMouseEvents(!on, { forward: true });
});
// The renderer says whether the pointer is on the pet, pill or cards: the card keys live only then.
ipcMain.on('keys-active', (e, on) => {
  if (win && e.sender === win.webContents) setKeysActive(on);
});
ipcMain.on('asleep', (e, v) => {
  if (!win || e.sender !== win.webContents) return;
  asleep = !!v;
  if (!asleep && cursorTimer) { clearTimeout(cursorTimer); pollCursor(); }
});
// A carried pet (#178): true from pick-up to release, so the window follows the pointer's display
// while it is dragged. The renderer sends false on every way a drag can end, and this process also
// clears it when the renderer reloads or goes away.
ipcMain.on('pet-held', (e, on) => {
  if (!win || e.sender !== win.webContents) return;
  setHeld(on === true);
});
// The renderer's every-frame box: the window's rectangle in screen DIP (#189), one message for a
// frame whose box changed. Whole DIP is applied here, and a repeat is skipped.
ipcMain.on('box', (e, rect) => {
  if (!win || e.sender !== win.webContents || !rect) return;
  applyBox(rect);
});
ipcMain.on('ready', (e) => {
  if (!win || e.sender !== win.webContents) return;
  ready = true;
  held = false; // a reloaded renderer has dropped any drag it was in
  if (replyFocus) setReplyFocus(false); // a reloaded renderer starts with no bar up
  lastSent = '';
  lastTraySent = '';
  lastCursor = { x: NaN, y: NaN };
  sendDisplay('init');
  send('paused', !following);
  // hover radius, gravity, idle pause and size: a restarted overlay gets the saved values
  send('settings', { gazeRadius: settings.gazeRadius, gravity: settings.gravity, idleDelayMs: settings.idleDelayMs, petScale: settings.petScale, followUp: settings.followUp });
  send('theme', themeResolved());
  if (chosenPet) sendPet(chosenPet);
  pushStatus();
  sendCards();
});

// ---- app ----------------------------------------------------------------------------------
app.on('second-instance', () => send('command', 'pet'));

app.whenReady().then(() => {
  if (process.platform === 'win32') app.setAppUserModelId('dev.t3.pet');
  if (process.platform === 'darwin' && app.dock) app.dock.hide();

  settings = readSettings(settingsFile());
  following = settings.follow;
  displayFollowMode = displayFollow.read(settings.display); // #62: read before the window is made
  testKeysOn = settings.testKeys || TEST_KEYS_ENV; // the env var still turns them on for one run
  if (settings.launchAtLogin) applyLoginItem(true); // keep Windows in step with the saved choice
  const spec = process.env.T3PET_PET || settings.pet;
  // T3PET_PET wins for this run but is not saved, so it is not the remembered key.
  const picked = petChoice.pick(spec, { load: loadPet, pip: loadPip });
  chosenPet = picked.pet;
  chosenKey = picked.key && /^[\w.-]+$/.test(spec) ? spec : null; // a folder path is not in the menu
  installedPets = listPets();
  migrateFps(); // #130: saved frame rates move from folder names to pet names
  cards = createCardStore({ file: path.join(app.getPath('userData'), 'cards.json') });
  // Petdex Browse (#163). Building the service starts no timers and makes no calls — the renderer
  // only uses it when the Browse tab is open, so nothing happens until then. The cache lives under
  // userData (never under ~/.t3); installed pets go to ~/.petdex/pets, where listPets already looks.
  const petdex = createPetdex({
    cacheDir: path.join(app.getPath('userData'), 'petdex-cache'),
    log: (m) => console.log(`[t3-pet] ${m}`),
    // Electron's net.fetch, not Node's fetch (#172): the network work then runs in Chromium's network
    // service, and the main process gives its memory back when Settings closes. With Node's fetch
    // (undici) about 26 MB of native memory stayed in main after Browse, untouched by a forced GC.
    // net.fetch cancels a redirect under redirect: 'manual' rather than returning it, so a redirect
    // now fails closed; Petdex serves its catalogue and assets without redirects.
    fetchImpl: (url, init) => net.fetch(url, init),
  });
  settingsWin = createSettingsWindow({
    settings: () => settings,
    state: settingsState,
    update: updateSettings,
    pets: petTiles,
    refresh: rescanPets,
    removePet: removeInstalledPet, // #164: Settings → Pet's Remove
    petdex,
    // Live data (#23): the token is saved encrypted by the service and never returned.
    pair: (token) => (t3 ? t3.pair(token) : { saved: false, error: 'The status source is not ready.' }),
    unpair: () => (t3 ? t3.unpair() : { saved: false }),
    // Automatic updates (#169): the About pane's Check, Update and Restart now buttons. A getter,
    // because the updater is made after this window; it is null in a dev run and when
    // T3PET_NO_UPDATE=1, so About says updates are off.
    updater: () => updater,
  });
  createWindow();
  tray = new Tray(trayImage());
  tray.on('click', () => { rescanPets(); tray.popUpContextMenu(); });
  tray.on('right-click', rescanPets);
  registerTestKeys();

  t3 = createLiveService({ userDataPath: app.getPath('userData'), safeStorage, log: (m) => console.log(m), pollMs: settings.pollMs });
  t3.onActivityChange((s) => { live = s && s.state !== 'idle' ? s : null; pushStatus(); });
  t3.onRunCompleted((run) => { if (cards.add(run)) sendCards(); });
  t3.onSnoozeChange((e) => snoozeChanged(e));
  t3.onModeChange(() => { updateTray(); if (!canCommand()) releaseReplyFocus(); });
  // The pairing state (#23): the socket connecting, connected or failed. The settings window shows
  // it; the overlay needs it too, because Stop and the follow-up field exist only while connected
  // (#25). Nothing here ever carries the token.
  const onPairing = () => { livePhase = t3.state().phase; pushStatus(); updateTray(); if (settingsWin) settingsWin.sendState(); };
  t3.onSourceChange(onPairing);
  t3.onPairingChange(onPairing);
  t3.start();
  livePhase = t3.state().phase;
  updateTray();

  // Automatic updates (#169): one check about five seconds after start-up, and again only when the
  // user presses "Check for updates" in Settings > About; never a timer. An installed build is the
  // only one that checks, and T3PET_NO_UPDATE=1 turns it off for one run. electron-updater is
  // required only here, so a dev run does not load it at all.
  if (updateState.shouldCheck({ packaged: app.isPackaged, env: process.env })) {
    updater = createUpdater({
      autoUpdater: require('electron-updater').autoUpdater,
      packaged: app.isPackaged,
      env: process.env,
      log: (m) => console.log(`[t3-pet] ${m}`),
      // Every change repaints the tray's update row and the About banner; nothing else shows it.
      onChange: () => { updateTray(); if (settingsWin) settingsWin.sendState(); },
    });
    updater.start();
  }

  const resync = () => { if (win) syncDisplay(screen.getCursorScreenPoint(), held ? 'carry' : 'resize'); };
  screen.on('display-metrics-changed', resync);
  screen.on('display-added', resync);
  screen.on('display-removed', resync);

  // Match system follows the OS: when Windows switches light or dark, both windows follow at once.
  // nativeTheme.updated also fires on a fixed Light/Dark choice, where nothing changes; pushTheme
  // only sends a theme that differs from what the renderers already have.
  nativeTheme.on('updated', pushTheme);

  pollCursor();
});

app.on('will-quit', () => {
  globalShortcut.unregisterAll();
  stopForegroundHelper(); // #156: end the helper's stdin, so it exits rather than lingering
  if (t3) t3.stop();
  if (updater) updater.stop();
});
app.on('window-all-closed', () => app.quit());
