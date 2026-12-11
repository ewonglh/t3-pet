# Native preview bundle

A CI-built Windows build of the Rust + Rune pet, packaged so it can be shown against synthetic
data without touching the running Electron pet or any of your T3 data. It comes from issue #217.

The Electron app is still the product. This bundle is for checking the native build on Windows; it
is not an installer and does not switch what you run. `.github/workflows/release.yml` is unchanged.

## What is in the bundle

| File | What it is |
| --- | --- |
| `t3pet-app.exe` | The release-profile native build (`cargo build --locked --release -p t3pet-app`). |
| `Start-NativePreview.ps1` | Prepares an isolated profile, and starts the app only when asked to. |
| `seed-preview-fixtures.js`, `preview-profile.js` | Build the synthetic database and the profile's files. |
| `pets/pip/` | Pip's art. The preview profile's pet folders are empty; Pip is built into the app. |
| `LICENSE` | The MIT licence. |
| `manifest.json` | The source commit (`sourceSha`), build time, and a SHA-256 for every file. |
| `README.md` | This checklist. |

`manifest.json` hashes are made after everything else is copied, so they can be checked with
`Get-FileHash <file> -Algorithm SHA256`.

## How it stays isolated

The launcher makes a fresh folder under `%TEMP%`, named `t3pet-native-preview-<guid>`, and writes a
marker (`preview-profile.json`) into it. Everything the app is pointed at lives inside that folder:

- `T3PET_PREVIEW_ROOT` = the folder. The exe sits at `<root>\app\t3pet-app.exe`, so its path names
  the preview.
- `HOME` and `USERPROFILE` = `<root>\home`, `APPDATA` = `<root>\appdata`, `LOCALAPPDATA` =
  `<root>\localappdata`, `TEMP`/`TMP` = `<root>\temp`.
- `T3PET_PETDEX_DIR` = `<root>\pets`, and `T3_STATE_DB` and `T3_ENVIRONMENT_ID_FILE` = synthetic
  files under `<root>\home\.t3\userdata`.
- `T3PET_NO_UPDATE=1` and `T3PET_OPEN_SETTINGS=1`, so the settings window opens for the checklist.

It never reads your T3 database, credentials or installed pets, never writes to `~\.t3`, never
installs anything, never starts at login, and never stops a running process. Those settings apply
only to the child process it starts; your open shell is not changed. It also drops inherited
`T3PET_T3_TOKEN`, `T3PET_T3_URL`, `T3PET_T3_DEBUG`, `T3PET_SCENE`, `T3PET_THEME`, `T3PET_PET`,
`T3PET_TEST_KEYS`, `T3PET_SQLITE`, `T3PET_SCHEME` and `ELECTRON_RUN_AS_NODE` from the child, so a
real token or a forced scene in your environment cannot steer it. A preview profile is left in
place after the app quits, so it can be inspected or reused.

The Rust side of this contract lives in crates/t3pet-app/src/preview.rs. It validates the marker and
refuses an invalid profile before it reads app data, uses a separate instance lock and window title,
and turns off updates, autostart, external links, pairing and the live network. The Petdex
catalogue is replaced by three invented sample pets, installed from bytes inside the exe into the
preview's own pets folder, so install and remove can be tried with no download (#222).
Reply commands are simulated locally. These are application guards, not an OS sandbox.

## Prepare the profile (no native app started)

From a PowerShell 7 window in the bundle folder:

```
pwsh -File .\Start-NativePreview.ps1 -PrepareOnly
```

This checks Node (24 or later, needed for `node:sqlite`) with a clear error if it is missing, then
creates and checks the profile and prints the exact launch command. It does not start the app.

Choose the sample data with `-Scenario`: `idle`, `completed`, `working` (default), `waiting`,
`sleeping`, `woken`, `seen`, or `mixed` (active and finished threads in one file). The generator
seeds times relative to the moment it runs, so a sleeping thread wakes, a woken one shows its chip
and a visited one clears it, all visible to the running preview on its next poll. All titles,
messages and the environment id are synthetic; the only pet art copied in is Pip's, from the
bundle's own `pets/pip`.

## Launch it (owner approval still pending)

A local native run has not been approved yet. When it is, run, from the profile folder the prepare
step printed:

```
pwsh -File .\Start-NativePreview.ps1 -Root "<the profile printed earlier>"
```

The launcher copies the bundle's `t3pet-app.exe` into `<profile>\app\t3pet-app.exe` before it starts
it, so the running process's own path names the preview. A launch without `-Root` prepares a fresh
profile and starts it; a launch with `-Root` and no `-Scenario` keeps the data that is already there.
Quit the preview from its own tray menu. Do not stop the Electron pet: the two use separate instance
locks and separate data, and the launcher never touches another process.

Launching the same profile again while it runs is safe. The launcher leaves the running exe alone when
the bundle's copy is identical, and the second copy prints `t3-pet: already running` and exits. If the
bundle has changed and the old exe is still in use, the launcher stops and asks you to quit the preview
from its tray menu first.

## Change the data of a running preview

With the preview open, rewrite its sample data without restarting it. The app picks the change up
on its next poll (about a second):

```
pwsh -File .\Start-NativePreview.ps1 -Root "<the profile printed earlier>" -SetScenario woken
```

The launcher refuses any folder that is not a marked preview profile under `%TEMP%` and any path
that escapes it through a symlink or junction, so this cannot be aimed at real data by accident.

## Windows checklist (about 10 minutes)

Seeded states: `completed`, `working`, `waiting`, `sleeping`, `woken` and `seen`. See them with
`-SetScenario` on the profile printed at prepare time. `completed` is the six-second "done" flash,
as in the app, so set it last and watch straight away; the others stay put.

1. **Window screenshot under the pet.** With the preview running and `working` set, capture only
   the pet's own window (not the whole desktop) and confirm the pet sits inside its window with no
   clipping at the edges. One screenshot, light and dark if the theme is quick to switch.
2. **Mixed-DPI crossing.** With two monitors of different scale (for example 150% and 100%), drag
   the cursor across the seam and watch the pet follow. It should keep its size on screen and not
   jump, squash or lag behind the cursor.
3. **Settings and reply typing.** The settings window opens at start-up. Type in a text field, and
   in the live card's reply bar; confirm focus and the caret behave, and that a reply can be typed
   and cleared. The reply is simulated locally and sends nothing.
4. **Snooze → Woke → acknowledge.** Set `sleeping` and confirm the thread is hidden. Set `woken`
   and confirm its card returns with the "Woke" chip. Visit or dismiss the card and confirm the
   chip clears. This is the sequence the seeded `sleeping`/`woken`/`seen` states reproduce.
5. **Install and remove a pet.** In Settings > Pets, open Browse. Three sample pets (Boba, Mochi,
   Kumo, each wearing Pip's art) are listed. Install one: the button shows progress, a notice says
   it was installed, and a tile for it appears under Installed. Remove it from the small x on its
   tile: a confirmation dialog appears, and confirming removes the tile and its folder under the
   profile's `pets` folder. Nothing is downloaded and nothing outside the profile changes.
6. **Quit from the preview's own tray menu.** Confirm it exits cleanly and the profile folder is
   still there afterwards, with nothing else having stopped.

Note what you saw for each step. A failure is useful evidence for the migration either way.

## What this bundle does not cover

- The installer, updates, autostart and token/pairing migration. Those need a separate rehearsal
  in a disposable Windows VM, not this preview.
- Real live-server RPC. The local reply control simulates a response for typing and focus checks;
  it does not exercise the WebSocket path. The seeded data is a file, not a T3 server.
- A sandbox. The preview is an ordinary process with a throwaway profile, not a security boundary.
  It limits what the app reads and writes; it does not contain code that ignored those paths.

## Rebuilding the bundle

The `native-validation` workflow has a manual `preview` job. Dispatch it on the branch after its
checks pass (`workflow_dispatch` already exists on `main`, so a branch can be dispatched by `--ref`
without merging); it builds the release exe on a disposable `windows-latest` runner and uploads
`native-preview-windows-x64`. No installer, tag or release is created. See `docs/native-ci.md`.

Locally, the packer and the launcher's checks need no native build or run:

```
node --test test/native-preview-profile.test.js test/native-preview-fixtures.test.js test/native-preview-package.test.js
```
