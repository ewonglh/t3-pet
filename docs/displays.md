# Displays

The pet lives in one always-on-top window, sized to exactly one display's work area, so the pet and
the pill are never split across two screens. Issue #62: which display it follows.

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

`src/main/foreground-window.js` runs a short PowerShell script that calls `GetForegroundWindow`
and `GetWindowRect` in `user32.dll` and prints the rectangle (`left,top,right,bottom`, physical px),
or `none`. PowerShell ships with Windows, so there is no native build step and nothing is added to
`package.json`. A `koffi` addon would drag in a `.node` binary per ABI and platform, and the pure-JS
Electron options do not call `user32` either; that is why PowerShell wins here.

- It is asked at most every 700 ms (`ACTIVE_POLL_MS`), only when the setting is `window`, and only
  on Windows. A launch per cursor tick (30 Hz) would be far too much.
- Only the rectangle is returned — never a title, process, or path.
- The window is in physical px; `screen.getDisplayNearestPoint` and the display `bounds` are too, so
  they compare directly.

## Two displays

`src/shared/display-follow.js` holds the rules, tested against a fake two-display layout in
`test/display-follow.test.js` because this machine has one screen:

- A window that overlaps two displays goes to the one it covers most of.
- A window touching no display (mostly off-screen) goes to the display whose centre is nearest.
- Displays added or removed: `screen.on('display-added' / 'display-removed' /
  'display-metrics-changed')` re-runs the sync. With `never`, if the display the pet is on is gone,
  the pet moves to the nearest remaining one rather than staying on a display that no longer exists.
## Dragging the pet to another display (#178)

The window is one display's work area, so a drag that takes the pet past a seam has to move the
window to the other display. That happens in every Display mode, because the pet is in your hand:

- The renderer says when the pet is picked up and put down (`pet-held`, a boolean, via preload).
  Every way a drag can end sends the "down": the release, a pointer cancel, the window losing focus,
  and a renderer reload or crash (main clears it too, so a dead renderer cannot leave the window
  following the pointer).
- While held, main polls the pointer at 60 Hz (the drag frame rate) and sends the window to the
  display the pointer is on, in every mode. The foreground window is not read while the pet is
  held, so a drag does not launch the PowerShell helper on every tick.
- The move is a short hand-off, because moving the window first would show the pet for a frame at
  its old place on the new display (worst on screens of different sizes). Every move to another
  display uses it, not only a drag: Active window, Follow the cursor, and a display unplugged. For
  those the reason is `switch`, and the pet drops in on the new display before it is shown:
  1. main sends `carry-prep`; the overlay hides the pet and its shadow and answers `carry-ready`
     after two animation frames (or main goes ahead after 120 ms);
  2. main moves the window and sends `display` with the reason `carry` and the pointer in the new
     work area's coordinates, in one message;
  3. `setBounds(..., 'carry')` in `src/renderer/pet.js` keeps the drag going (no drop-in, no mode
     change), places the pet under that pointer, and draws on the next display frame, when the
     pet is shown again. It is off screen for a few frames at the seam.
- One window can't span both screens instead: it draws at one scale factor, and screens can differ
  (125% and 100%, for example).
- After the drop: gravity on falls to that display's floor, gravity off floats there. **Never** stays
  on the new display; **Follow the cursor** is already there; **Follow the active window** returns to
  the active window's display on its next poll.

Which display a point is on, and the `carry` reason, are in `src/shared/carry.js`, tested in
`test/carry.test.js` against a fake two-display layout. A point on a seam belongs to the display that
lists it first, so a drag landing exactly on the edge does not flap.
