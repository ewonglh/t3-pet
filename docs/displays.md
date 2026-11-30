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
