# t3-pet

A desktop pet that lives on your screen, follows your cursor and shows what your
[T3 Code](https://github.com/pingdotgg/t3code) agents are doing. The default pet is Pip, a small robot with a
screen for a face. Pip gets to work while an agent runs, shows a question mark when it needs you, and waves when it's done.
You can also pick Pip up, pet it, and (please don't) throw it into the wall.

![t3-pet demo](assets/demo.gif)

> **Unofficial.** t3-pet is an independent fan project. It is not affiliated with, endorsed by or sponsored
> by T3 Tools, Inc. "T3" and "T3 Code" belong to their owners.

Forked from [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet) (MIT). Thanks to the original author.

## Install

Download `t3-pet Setup <version>.exe` from the [releases page](https://github.com/ewonglh/t3-pet/releases)
and run it. It installs for the current user, so Windows does not ask for an administrator password.
There is no automatic updater: a new version means a new installer.

The installer is not code-signed yet, so Windows SmartScreen shows an "unknown publisher" warning on
first run. Choose **More info**, then **Run anyway**. Only trust the file if you got it from this
repo's releases page.

## Uninstall

Open **Settings > Apps > Installed apps**, find **t3-pet**, then choose **Uninstall**. To also remove
your saved pet choice, Follow cursor setting, keybinds, window size and read/dismissed card marks,
delete the folder `%APPDATA%\t3-pet` afterwards. The app never touches T3 Code's own data.

## Run it

```
git clone https://github.com/kausthubh-coder/t3-pet
cd t3-pet
npm install
npm start
```

It's an Electron app in plain JavaScript with no build step. Tested on Windows 11. macOS and Linux should
work but haven't been tried. Quit from the tray icon.

To build the Windows installer yourself, see `docs/release.md` (`npm run dist`).

To look at the art without Electron, serve the folder (for example `npx http-server .`) and open
`preview.html`. It shows each of Pip's rows and a playground that runs the same pet code as the app.

## What Pip does

![Pip's nine rows](assets/animations.png)

- Pip lives in a transparent, click-through window on top of everything, on whichever monitor your cursor
  is on. Clicks only stop at the pet itself.
- With Follow cursor on, Pip walks after your cursor, or runs if it's far away. It stands on the bottom
  edge of the screen.
  After 30 seconds without cursor movement it falls asleep. Moving the mouse wakes it.
- Click Pip for a wave. Drag it and let go to drop it.
- Throw Pip hard into a screen edge, or drop it from high up, and it plays its "failed" row. Three quick
  clicks do the same.
- The tray menu has Follow cursor (off at first; your choice is remembered), Pet it, Go to sleep, a pet
  picker, a state picker and Quit.

## Pets

Pip is the built-in pet. It is a Petdex/Codex-format pet (nine rows of 192 by 208 px frames) in
`assets/pets/pip/`, original work for this repo and MIT-licensed like the code. t3-pet shows Pip when you
haven't chosen a pet, or when the pet you chose can't be loaded.

To use another pet, install it with the Petdex CLI (or copy a Codex pet folder into `~/.petdex/pets` or
`~/.codex/pets`) and choose it in the tray menu under Pet. Community pets belong to their creators and are not
included here. See `docs/pets.md`.

## How he knows what your agent is doing

Once a second the app reads T3 Code's local database, `~/.t3/userdata/statev2.sqlite`. It opens the
file read-only and only runs `SELECT` queries (`src/status/queries.js`), so it can't change anything in
T3 Code.

| Pet shows | When |
|---|---|
| waiting ("?") | a run is still going and has a request waiting on you |
| error | a run failed in the last 6 seconds |
| done | a run completed in the last 6 seconds |
| working | a run is going |
| idle | none of the above |

The checks run in that order. The app ignores runs on archived or deleted threads, and "running" rows
more than 6 hours old, which a crash can leave behind. While a thread is working or waiting on you,
the pill stays up next to the pet and its bell turns into a spinner or an amber alert (see `docs/cards.md`).

If Electron can't load `node:sqlite`, the app runs `src/status/poll-child.js` with your system `node`
instead. If the database doesn't exist, the pet still runs and you can set his mood with the hotkeys.

Overrides: `T3_STATE_DB` sets the database path, `T3PET_SQLITE=child` forces the fallback poller and
`T3PET_NODE` points it at a specific node binary.

## Hotkeys

These force a mood, which is handy for recording a demo.

| Keys | Mood |
|---|---|
| Ctrl+Alt+1 | idle |
| Ctrl+Alt+2 | working |
| Ctrl+Alt+3 | waiting on you |
| Ctrl+Alt+4 | done (about 6 seconds) |
| Ctrl+Alt+5 | error (about 6 seconds) |
| Ctrl+Alt+0 | back to live T3 status |

## Scripts

- `scripts/peek-status.mjs` prints the status the pet would show right now, from your real T3 database.
- `scripts/make-sheet.mjs` regenerates `assets/animations.png` from Pip's sheet.
- `scripts/make-ico.mjs` regenerates `build/icon.ico`, the app icon, from Pip's sheet (`npm run icon`).
- `scripts/demo-drive.js` drives the `preview.html` playground for screen recordings (it made the GIF above).
  Serve the folder over http, open `preview.html` and evaluate the script in the page.
- `scripts/start.js` is what `npm start` runs. It clears `ELECTRON_RUN_AS_NODE` first, because terminals
  opened from T3 Code set it and Electron would otherwise start as plain Node.

## License

MIT. That includes Pip, the built-in pet, which is original work for this repo. Community pets you install
keep their creators' own terms.
