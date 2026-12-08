# Displays

The pet lives in one always-on-top window that covers only the pet and its open UI, and moves with
it (#189). The window is a viewport onto one display's work area: the renderer lays the pet, the pill
and the cards out in work-area coordinates, and only the box around what is visible is shown. Issue
#62: which display it follows.

## Always on top

The overlay is a topmost, layered, non-activating tool window (`OverlayLevel::AboveOverlays`). Another
topmost window, such as Task Manager or another overlay, can still appear above it, so the cursor
thread re-asserts the pet's topmost position about every two seconds. That keeps the pet above normal
and maximised windows and other topmost windows. An exclusive-fullscreen game cannot be overridden:
Windows draws it above every topmost window, so the pet stays behind it.

## The choice

Settings > Pet > **Display**, and the tray's **Display** submenu. Saved as `display` in
`settings.json` (`src/shared/display-follow.js`).

| Value | The pet moves to | |
|---|---|---|
| `cursor` | the display the pointer is on | the behaviour before the setting existed |
| `window` | the display of the foreground window | Windows, one monitor |
| `never` | nowhere; it stays until dragged | the default for new installs (#140); it still re-fits if its own display changes |

**Default is `never`** (owner decision, 30/11/2026, #140): a new install keeps the pet where it starts,
with no background process. A `settings.json` that already has a `display` value keeps it; only a file
with no `display` key, or an unknown value, gets `never`.

## How the active window is found

`src/main/foreground-window.js` starts one long-lived `powershell.exe` that calls `GetForegroundWindow`
and `GetWindowRect` in `user32.dll`. It compiles the C# wrapper once, then answers one line per line
read on its stdin: the rectangle (`left,top,right,bottom`, physical px), or `none`. Before #156 each
poll was a new process that recompiled the wrapper, which cost about 0.7 CPU seconds a poll
(`docs/performance.md`); one helper costs about 1% of a core. PowerShell ships with Windows, so there
is no native build step and nothing is added to `package.json`. A `koffi` addon would drag in a
`.node` binary per ABI and platform, and the pure-JS Electron options do not call `user32` either;
that is why PowerShell wins here.

- The helper starts on the first read, not at launch. It is stopped when the mode leaves `window` and
  on quit, so no `powershell.exe` is left behind.
- At most one request is in flight. A read refused because one is still running is a missed poll; the
  next cursor tick tries again.
- A request with no answer within 2 s calls back null and drops the helper. A helper that dies or
  cannot start is answered by the old one-shot `execFile` for that read, and is not started again for
  a minute, so a broken PowerShell costs one fallback a minute rather than a spawn a poll.
- It is asked at most every 700 ms (`ACTIVE_POLL_MS`), only when the setting is `window`, only on
  Windows, and not while the pet sleeps or when there is only one display: with one display the
  answer cannot move the pet anywhere.
- Only the rectangle is returned — never a title, process, or path.
- The window is in physical px; `screen.getDisplayNearestPoint` and the display `bounds` are too, so
  they compare directly.
- The loop, the in-flight guard and the restart back-off are in `src/main/foreground-helper.js`, with
  no PowerShell in them, so `test/foreground-helper.test.js` runs them against a fake child.

## Two displays

`src/shared/display-follow.js` holds the rules, tested against a fake two-display layout in
`test/display-follow.test.js` because this machine has one screen:

- A window that overlaps two displays goes to the one it covers most of.
- A window touching no display (mostly off-screen) goes to the display whose centre is nearest.
- Displays added or removed: `screen.on('display-added' / 'display-removed' /
  'display-metrics-changed')` re-runs the sync. With `never`, if the display the pet is on is gone,
  the pet moves to the nearest remaining one rather than staying on a display that no longer exists.

## The window (#189)

The overlay used to be one transparent window the size of a display's whole work area. Window-mode
screenshots (Win+Shift+S → Window) then picked that invisible window instead of the app under the
pointer, which broke per-window captures while the pet was running.

Now the window is only as big as what the pet is drawing, and moves with it:

- The renderer keeps every position in work-area coordinates, as it always did. `#root` is sized to
  the work area and moved by `translate(-box.x, -box.y)`, so the content stays where it was while
  the window shows only the box (#189).
- Each frame, after the pet and the shell have placed themselves, the box around everything visible
  is worked out: the pet's drawn box (including its shadow), the status dot, the pill, an open card
  stack, the right-click menu and the reply bar. The box gets 8 DIP of padding, is clamped to the
  work area and rounded to whole DIP. The maths is in `src/shared/viewport.js`, tested in
  `test/viewport.test.js`.
- When the box changes, the renderer sends it to main in screen DIP (the work area's origin plus the
  box). Main applies it with `win.setBounds`: integer x/y, skipping an unchanged rectangle. A size
  1 DIP off what Windows reports at a fractional scale (125%) is rounding, not a failure, and is not
  retried.
- The window is shown only once the first box has been applied, so there is no full-screen flash at
  start-up.
- Click-through is unchanged: `setIgnoreMouseEvents(true, { forward: true })`, made clickable over
  the pet and open UI (`clickable`), and the menu or reply bar make the window clickable and
  focusable while they are up.

## Dragging the pet to another display (#178)

The window is the size of the pet, so Windows moves it across a seam on its own; the hide-move-show
hand-off from #178 is gone. What is left is which display the pet is laid out on:

- The renderer says when the pet is picked up and put down (`pet-held`, a boolean, via preload).
  Every way a drag can end sends the "down": the release, a pointer cancel, the window losing focus,
  and a renderer reload or crash (main clears it too, so a dead renderer cannot leave the window
  following the pointer).
- While held, main polls the pointer at 60 Hz and follows the display the pointer is on, in every
  mode. The foreground window is not read while the pet is held, so a drag does not launch the
  PowerShell helper on every tick.
- When the display changes, main sends `display` with the new work area's size and screen origin and
  the pointer rebased into it. It no longer resizes the window to the work area, and never hides or
  shows it. The renderer rebases the pet into the new work area — under the pointer for a carry
  (`reason: 'carry'`), dropped in for a switch (`reason: 'switch'`) — and the next frame's box moves
  the window.
- After the drop: gravity on falls to that display's floor, gravity off floats there. **Never** stays
  on the new display; **Follow the cursor** is already there; **Follow the active window** returns to
  the active window's display on its next poll.

Which display a point is on, the `carry`/`switch` reason, and the pointer rebased into the work area
are in `src/shared/carry.js`, tested in `test/carry.test.js` against a fake two-display layout. A
point on a seam belongs to the display that lists it first, so a drag landing exactly on the edge
does not flap.
