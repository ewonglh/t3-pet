# t3-pet

> **Unofficial.** t3-pet is an independent fan project. It is not affiliated with, endorsed by or
> sponsored by T3 Tools, Inc. "T3" and "T3 Code" belong to their owners.

t3-pet is a desktop pet for [T3 Code](https://github.com/pingdotgg/t3code). It sits on top of your
windows, walks after your pointer if you ask it to, and turns your finished agent threads into a
stack of frosted-glass cards you can open, swipe away or read at a glance.

This is the Rust and [Rune](https://github.com/anomalyco/rune) rewrite of
[kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet) (MIT), the Electron original. It
is the same pet, card stack and settings window, drawn by Rune as one native Windows binary instead
of Electron and Node.

![Pip, the pill and an open stack of cards](assets/overlay.png)

![Pip in the preview playground, stepping through its states](assets/demo.gif)

## Install

Download `t3pet-app_<version>_x64-setup.exe` from the
[releases page](https://github.com/ewonglh/t3-pet/releases) and run it. It installs for the current
user in `%LOCALAPPDATA%\t3-pet`, so Windows does not ask for an administrator password, and it needs
no Node, no build step and no account.

The installer is not code-signed yet, so SmartScreen shows an "unknown publisher" warning on the
first run. Choose **More info**, then **Run anyway**, and only trust a file that came from this
repo's releases page.

There is no window to open: the pet is the app, with the settings window when you ask for it. It
also sits in the tray, where it can be quit.

To uninstall, open **Settings > Apps > Installed apps**, find **t3-pet** and choose **Uninstall**.
Your settings and card marks live in `%APPDATA%\t3-pet`; delete that folder as well if you want them
gone. The app never writes to T3 Code's own data.

### Updates

An installed copy updates itself; a copy started with `cargo run` or built by hand does not (see
[Environment flags](#environment-flags)). Open **Settings > About** and choose **Check for
updates**: it reads the latest published release from GitHub, shows what is new, and downloads only
when you choose **Update**. Once it has, **Restart now** quits the pet and starts the new copy. There
is no timer, so an idle pet makes no requests.

Updates come from the release's `t3pet-app-x86_64-pc-windows-msvc.zip`, which holds
`t3pet-app.exe` at its root. That name has to keep the full target triple: the updater picks the
asset whose name contains it. See [docs/release.md](docs/release.md#updates).

### Run from source

You need:

- Windows 11 (x64). The app is Windows-only: Win32 windows, the tray, DX12 and the MSVC target.
- A Rust toolchain through [rustup](https://rustup.rs). `rust-toolchain.toml` pins
  `stable-x86_64-pc-windows-msvc`, so `rustup` installs it on the first build.
- The Visual Studio C++ build tools ("Desktop development with C++"): wgpu's DX12 backend and the
  bundled SQLite in `rusqlite` build through them.

There is no Node, npm or bundler. From a checkout:

```
git clone https://github.com/ewonglh/t3-pet
cd t3-pet
cargo run -p t3pet-app
```

A debug build keeps its console for the log lines; a release build is a desktop pet with no console
window behind it.

Checks, the same ones CI runs:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -File scripts/snap-scenes.ps1
```

The last one (or `powershell -File scripts/snap-scenes.ps1` without PowerShell 7) renders every
headless scene in dark and light into `target/snaps`, without a desktop, and exits non-zero if a
scene fails to draw. CI (`.github/workflows/ci.yml`) runs all four on `windows-latest` and keeps the
snapshots as a workflow artifact.

### The installer

`cargo-packager` builds the per-user NSIS installer from `[package.metadata.packager]` in
`crates/t3pet-app/Cargo.toml`:

```
cargo install cargo-packager --locked --version 0.11.8
cargo packager -p t3pet-app --release
```

The result is `dist\t3pet-app_<version>_x64-setup.exe`, which installs into
`%LOCALAPPDATA%\t3-pet`. `build.rs` draws `build\icon.ico` from Pip's spritesheet on the way and
embeds it in the exe. See [docs/release.md](docs/release.md).

## What the pet does

### The pill and its bell

A small glass pill hangs off the pet with three buttons: Open T3 Code, the bell, and the gear for
Settings. Open T3 Code brings the app forward as it is and does not change the thread on screen.

While a thread is running or waiting on you, or a card is unread, the pill stays up without
hovering, and its bell becomes the status light: a spinner while a thread works, an amber alert
while one waits on you, and the unread count on it either way. With nothing running and nothing
unread the pet stands alone. Hovering the pet shows the pill; only the bell opens the cards.

### The cards

Each thread whose latest turn finished gets a card: a green tick or a red cross, the title, the
start of the answer and how long ago it finished. A thread that is working or waiting on you leads
the stack with a live card, "Working…" or "Needs your input". Subagents belong to the thread that
started them, so that thread stays working while any of them runs and its card says how many.

Threads you have settled in T3 Code get no card, so the stack is recent work you have not cleared
away rather than a log of every run. It holds the 20 most recent threads, and draws the newest four:
one in front with three peeking out behind, stepped through with the two chips on the front card's
edge, the wheel or the keys. Clicking a card opens that thread in T3 Code.

When the live connection is up, the live card also has Stop (and a message button while the thread
is working), and a completed card has Reply. Either opens the follow-up bar under the stack: a
Reply starts a new turn on a finished thread, while Queue waits behind the running turn and Steer
feeds it. Enter sends the primary action, Ctrl+Enter the other, and Escape closes the bar. The bar
takes the keyboard only while it is open, and the pet's hover keys step aside until it closes.

Dismiss the front card with its x, or swipe it sideways: past about 96 px, or a quick flick, the
card goes, and a short drag springs back. Dismissing hides the card and keeps it hidden, but it does
not settle the thread in T3 Code (see [Limits](#limits)).

![Pip's nine rows](assets/animations.png)

### The right-click menu

Right-click the pet or the pill for Open T3 Code, Mark all read, Pet it, Pause or Resume following
(while gravity is on), Turn gravity on or off, Switch pet, Settings… and Quit. It works from the
keyboard with Up, Down, Enter and Escape, and Switch pet opens a submenu of Pip and every pet you
have installed.

### Hover keys

While the pointer is over the open stack, Up and Down step through the cards and stop at the ends,
Enter opens the front card and Delete dismisses it, exactly like clicking. The keys exist only while
the pointer is over the pet, pill or cards, so every other app keeps them. The edge chips and their
n / total count take an accent outline while they are live. All four are rebindable in Settings >
Keyboard.

### Gaze

A pet with gaze frames looks at your pointer while it stands still, inside a hover radius (220 px by
default, adjustable in Settings > Pets). Walking, asleep or in the air, it looks where it is going
instead. Pip has gaze frames, and so does a Petdex v2 pet (a sheet with 11 rows), which turns in 16
directions; most other Petdex pets do not (see [Pets](#pets)).

### Gravity

Off by default, the pet floats in the middle of the screen, drifting and bobbing, never landing, so
it never falls or gets hurt, and it keeps looking at your pointer while it drifts.

With gravity on, the pet stands on the bottom edge of the screen, walks after the pointer (if Follow
cursor is on) and falls when dropped. Throw it hard into an edge, or drop it from high up, and it is
hurt and plays its failed row; five quick clicks knock it out.

### Display following

The pet lives on one screen at a time, always whole. Settings > Pets > Display, or the tray's
Display submenu, picks which: stay on one display until you drag it (the default), the screen your
pointer is on, or the screen of the active window. The active-window option asks Windows for the
foreground window, so it is Windows only.

## Settings

Open Settings from the gear in the pill, the right-click menu or the tray. The sidebar search finds
a setting by name, and `/` jumps to the search field.

- **General:** launch at login; and the theme (Match system, Light or Dark), applied at once to the
  pill, cards, menu and the settings window itself.
- **Pets:** the Installed and Browse tabs (see [Pets](#pets)); head and eyes follow the pointer; the
  display; gravity; the pet's size; its frame rate; how long an idle animation holds still; and the
  hover radius for gaze.
- **Cards:** how often to check T3 for finished runs (1 s, 5 s or 30 s), and whether the live card
  shows the agent's latest thought in place of the status word.
- **Connection:** live updates from T3 Code, once a bearer session token is pasted. Current T3 Code
  issues one with `t3 auth session issue --token-only --ttl 30d --scope orchestration:read --scope
  orchestration:operate`; the token is accepted directly. T3 0.1.14 and later refuse the older
  `/pair` links and their token exchange. The pane shows Not paired, Connecting, Connected or Failed,
  with Replace and Unpair once paired. Pairing is optional: the database poller works without it,
  and the token is stored encrypted beside `settings.json`, never in it.
- **Keyboard:** the four card keys, rebindable in a capture field that refuses clashes; and the
  opt-in test commands that force a status, off by default because they are global shortcuts.
- **About:** version, pet format, icon credits, and the updater.

## Pets

The default pet is Pip, a small robot with a screen for a face. Pip is original work for this
repository, MIT-licensed like the code, and lives in `assets/pets/pip/` as a Petdex-format pet. It
is compiled into the app and used when you have not chosen one, and when the chosen pet cannot be
loaded.

To use another pet, open Settings > Pets > Browse, search the Petdex catalogue and choose
**Install**; the pet is downloaded into `~/.petdex/pets` and becomes selectable in the Installed
tab at once. You can also install a pet with the Petdex CLI, or copy a Codex pet folder you already
have into `~/.petdex/pets` or `~/.codex/pets`, then pick it in Settings > Pets or the tray's Pet
menu. The choice is remembered. Pets are read from those two folders, one folder each with a
`pet.json` and a spritesheet; community pets keep their creators' own terms and are not included
here.

Gaze frames are a t3-pet extension: the Petdex format has no looking around, so a pet may name an
optional `gazePath` in `pet.json`, a 3 by 3 image of 192 by 208 px frames (576 by 624 px in all)
that differ from idle only in where the head and eyes point. Pip ships with one. A Petdex v2 sheet
needs no `gazePath`: its rows 9 and 10 are 16 look directions, used as the gaze, and `gazePath` wins
if both are present. See `docs/pets.md`.

## Environment flags

Set these before starting the app. The pet also reads and writes `%APPDATA%\t3-pet\settings.json`;
the flags below never change what is saved.

| Flag | What it does |
| --- | --- |
| `T3PET_PET` | A pet folder name from `~/.petdex/pets` or `~/.codex/pets`, or a full folder path, used instead of the saved choice for this run. An invalid one falls back to Pip. |
| `T3PET_SCENE` | The headless scene to render with `--snap`, for example `settings-about`. |
| `T3PET_THEME` | `dark` (the snapshot default) or `light`, for the headless scene. |
| `T3PET_OPEN_SETTINGS` | `1` opens the settings window at start-up, for checking it without the tray. |
| `T3PET_SCHEME` | The URL scheme for thread links: `t3code` (default) or `t3code-dev` for a T3 Code dev build. |
| `T3PET_TEST_KEYS` | `1` turns on the six `Control+Alt+0` to `5` shortcuts that force a status, without saving the setting. |
| `T3PET_NO_UPDATE` | `1` turns the updater off for this run. |
| `T3PET_PETDEX_DIR` | Reads pets from this folder instead of `~/.petdex/pets`; for tests, never saved. |
| `T3PET_T3_TOKEN` | A bearer session token (or an older pairing link) for this run only, never saved. |
| `T3PET_T3_URL` | T3 Code's HTTP base for the run, such as `http://127.0.0.1:3773`. |

For one snapshot:

```
New-Item -ItemType Directory -Force target\snaps | Out-Null
$env:T3PET_SCENE='settings-about'; $env:T3PET_THEME='light'
cargo run -p t3pet-app -- --snap target\snaps\about.png
```

## Limits

- **Tiling window managers.** T3 Code switches to a linked thread only once its own window becomes
  the active window. A tiling window manager such as GlazeWM can refuse or delay that, so clicking
  a card brings T3 Code forward but can leave it on the old thread. With one turned off, every card
  opens its thread (#55).
- **Live data needs pairing.** The pet reads T3 Code's local database, `~/.t3/userdata/statev2.sqlite`,
  on a short interval, read-only, and only runs `SELECT` queries. Live updates from T3 Code's own
  server need a one-time bearer session token in Settings > Connection; while it is not connected
  the database poller is the source, and a connection failure never puts the pet in error. Stop and
  follow-up from the pet, and settling a thread from the pet, still wait for the next milestone.
- **Windows only, tested.** Everything was built and checked on Windows 11. macOS and Linux are
  untried. The active-window display option and opening a thread both lean on Windows behaviour.

## Layout

- `crates/t3pet-app/`: the binary. The overlay window, the tray, the settings window, the updater
  and the status poll loop are wired together here.
- `crates/t3pet-core/`: the logic with no window and no OS call: the card stack and its marks, the
  settings, the pet model, the physics and the thread links. Most tests live here.
- `crates/t3pet-status/`: reads T3's SQLite state. Every table and column T3 uses stays in this
  crate, behind one interface, so a T3 update breaks it in one place.
- `crates/t3pet-petdex/`: the Petdex catalogue, the safe download and the pet thumbnails.
- `crates/t3pet-platform/`: the Win32 and platform glue: the tray, the cursor, the displays, the
  single-instance lock and the theme.
- `crates/t3pet-ui/`: the Rune views for the overlay and the settings window, the icons, the sprite
  drawing and the theme tokens.
- `assets/pets/pip/`: Pip, the built-in pet (a Petdex-format folder, compiled into the exe).
- `design/`: design tokens and mockups. `design/tokens.css` is the source of truth for colours,
  radii, blur and spacing; `crates/t3pet-ui/src/tokens.rs` mirrors it and a test keeps them equal.
- `scripts/`: `snap-scenes.ps1` (the headless snapshots) plus the measurement and spritesheet tools.
- `docs/`: spec, decisions, data sources, animations, pets, cards, displays, keyboard, performance,
  theme and release notes.

The pre-rewrite Electron sources (`src/`, `test/`, `package.json`, `preview.html`,
`build/installer.nsh`) are still in the tree for reference while the Rust build is checked.
`cargo run` does not use them, and they go once the owner signs off on the rewrite.

## Credits

- [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet), the original project, MIT.
- [Rune](https://github.com/anomalyco/rune), the UI toolkit this rewrite draws with.
- [Lucide](https://lucide.dev) icons, ISC licence.
- Pip, the built-in pet, original work for this repository, MIT.
- Pets you install from Petdex belong to their creators. Petdex and Codex are their owners'
  projects; this one is not affiliated with either.

## License

MIT, including Pip. Community pets you install keep their creators' own terms. See `LICENSE`.
