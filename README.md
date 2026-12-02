# t3-pet

> **Unofficial.** t3-pet is an independent fan project. It is not affiliated with, endorsed by or
> sponsored by T3 Tools, Inc. "T3" and "T3 Code" belong to their owners.

t3-pet is a desktop pet for [T3 Code](https://github.com/pingdotgg/t3code). It sits on top of your
windows, walks after your pointer if you ask it to, and turns your finished agent threads into a
stack of frosted-glass cards you can open, swipe away or read at a glance.

This is a fork of [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet) (MIT), rebuilt
around the cards, settings, theme and pets in this repository.

![Pip, the pill and an open stack of cards](assets/overlay.png)

![Pip in the preview playground, stepping through its states](assets/demo.gif)

## Install

Download `t3-pet Setup <version>.exe` from the [releases page](https://github.com/ewonglh/t3-pet/releases)
and run it. It installs for the current user, so Windows does not ask for an administrator password,
and it needs no Node, no build step and no account. It then updates itself: it checks once after
start-up and again from Settings → About, shows what is new, downloads only when you ask, and
installs when you quit. See [docs/release.md](docs/release.md#updates).

The installer is not code-signed yet, so SmartScreen shows an "unknown publisher" warning on the
first run. Choose **More info**, then **Run anyway**, and only trust a file that came from this
repo's releases page.

There is no window to open: the pet is the app, with the settings window when you ask for it. It
also sits in the tray, where it can be quit.

To uninstall, open **Settings > Apps > Installed apps**, find **t3-pet** and choose **Uninstall**.
Your settings and card marks live in `%APPDATA%\t3-pet`; delete that folder as well if you want them
gone. The app never writes to T3 Code's own data.

### Run from source

Node 24 or later (the app uses the built-in `node:sqlite`):

```
git clone https://github.com/ewonglh/t3-pet
cd t3-pet
npm install
npm start
```

It is an Electron app in plain JavaScript with no build step. `npm test` runs the tests. To look at
Pip's animations without the overlay, serve the folder over http (for example `npx http-server .`)
and open `preview.html`, the playground that made `assets/demo.gif`. To build the installer yourself,
see `docs/release.md`.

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

Dismiss the front card with its x, or swipe it sideways: past about 96 px, or a quick flick, the
card goes, and a short drag springs back. Dismissing hides the card and keeps it hidden, but it does
not settle the thread in T3 Code (see [Limits](#limits)).

![Pip's nine rows](assets/animations.png)

### The right-click menu

Right-click the pet or the pill for Open T3 Code, Mark all read, Pet it, Pause or Resume following,
Switch pet, Settings… and Quit. It works from the keyboard with Up, Down, Enter and Escape, and
Switch pet opens a submenu of Pip and every pet you have installed.

### Hover keys

While the pointer is over the open stack, Up and Down step through the cards and stop at the ends,
Enter opens the front card and Delete dismisses it, exactly like clicking. The keys exist only while
the pointer is over the pet, pill or cards, so every other app keeps them. The edge chips and their
n / total count take an accent outline while they are live. All four are rebindable in Settings > Keyboard.

### Gaze

A pet with gaze frames looks at your pointer while it stands still, inside a hover radius (220 px by
default, 80 to 400 in Settings > Pets). Walking, asleep or in the air, it looks where it is going
instead. Pip has gaze frames, and so does a Petdex v2 pet (a sheet with 11 rows), which turns in 16
directions; most other Petdex pets do not (see [Pets](#pets)).

### Gravity

Off by default, the pet floats in the middle of the screen, drifting and bobbing, never landing, so
it never falls or gets hurt, and it keeps looking at your pointer while it drifts.

With gravity on, the pet stands on the bottom edge of the screen, walks after the pointer (if
Follow cursor is on) and falls when dropped. Throw it hard into an edge, or drop it from high up,
and it is hurt and plays its failed row; five quick clicks knock it out.

### Display following

The pet lives on one screen at a time, always whole. Settings > General > Display, or the tray's
Display submenu, picks which: never move until you drag it (the default), the screen your pointer is on, or
the screen of the active window. The active-window option asks Windows for the foreground
window, so it is Windows only.

## Settings

Open Settings from the gear in the pill, the right-click menu or the tray.

- **General:** follow the pointer; display; how often to check T3 for finished runs (1 s, 5 s or
  30 s); launch at login; and a read-only note that cards open in the T3 Code desktop app.
- **Pets:** choose a pet; the hover radius for gaze, with a live preview; gravity.
- **Cards:** card options are not wired up yet, so the switches for failed runs, provider and
  project, and stack size are shown disabled.
- **Keyboard:** the four card keys, rebindable in a capture field that refuses clashes; and the
  opt-in test commands that force a status, off by default because they are global shortcuts.
- **Appearance:** Match system, Light or Dark, applied at once to the pill, cards, menu and the
  settings window itself.
- **About:** version, pet format and the icon licence.

## Pets

The default pet is Pip, a small robot with a screen for a face. Pip is original work for this
repository, MIT-licensed like the code, and lives in `assets/pets/pip/` as a Petdex-format pet. It
is used when you have not chosen one, and when the chosen pet cannot be loaded.

To use another pet, install it with the Petdex CLI (or copy a Codex pet folder you already have into
`~/.petdex/pets` or `~/.codex/pets`) and pick it in Settings > Pets or the tray's Pet menu. The
choice is remembered. Pets are read from `~/.petdex/pets` and `~/.codex/pets`, one folder each with
a `pet.json` and a spritesheet; community pets keep their creators' own terms and are not included
here.

Gaze frames are a t3-pet extension: the Petdex format has no looking around, so a pet may name an
optional `gazePath` in `pet.json`, a 3 by 3 image of 192 by 208 px frames (576 by 624 px in all)
that differ from idle only in where the head and eyes point. Pip ships with one. A Petdex v2 sheet
needs no `gazePath`: its rows 9 and 10 are 16 look directions, used as the gaze, and `gazePath` wins
if both are present. See `docs/pets.md`.

## Limits

- **Tiling window managers.** T3 Code switches to a linked thread only once its own window becomes
  the active window. A tiling window manager such as GlazeWM can refuse or delay that, so clicking
  a card brings T3 Code forward but can leave it on the old thread. With one turned off, every card
  opens its thread (#55).
- **Live data needs pairing.** The pet reads T3 Code's local database, `~/.t3/userdata/statev2.sqlite`,
  on a short interval, read-only, and only runs `SELECT` queries. Reading T3 Code's server instead,
  to push updates, settle threads from the pet or stop a run and send a follow-up, needs a one-time
  pairing step, and those changes are blocked on it (#23, #25). Until then, dismissing a card is
  local, and a thread is settled in T3 Code itself.
- **Windows only, tested.** Everything was built and checked on Windows 11. macOS and Linux are
  untried. The active-window display option and opening a thread both lean on Windows behaviour.

## Credits

- [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet), the original project, MIT.
- [Lucide](https://lucide.dev) icons, ISC licence.
- The Petdex mark (`public/brand/petdex-mark.svg`), from [crafter-station/petdex](https://github.com/crafter-station/petdex), MIT, © 2026 Crafter Station, unaltered. It marks pets that come from Petdex.
- The OpenAI logo, from [OpenAI's brand page](https://openai.com/brand/), unaltered, in black or white. It marks pets from Codex's folder. OpenAI, Codex and the OpenAI logo are OpenAI's; this project is not affiliated with OpenAI or Petdex.
- Pip, the built-in pet, original work for this repository, MIT.

## License

MIT, including Pip. Community pets you install keep their creators' own terms. See `LICENSE`.
