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

Download `t3-pet-Setup-<version>.exe` from the [releases page](https://github.com/ewonglh/t3-pet/releases)
and run it. The file name has no spaces. It installs for the current user, so Windows does not ask
for an administrator password, and it needs no Node, no build step and no account. Setup asks
whether to add a desktop shortcut, ticked by default.

It then updates itself: it checks once, a few seconds after start-up, and again when you press
**Check for updates** in Settings → About, shows what is new, downloads only when you ask, and
installs when you quit or straight away with **Restart now**. It never restarts on its own. **If you
are on v0.6.0 or earlier**, your build predates the updater, so install this version by hand once;
from then on it updates itself. See [docs/release.md](docs/release.md#updates-electron).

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

### The Rust rewrite (in development)

A native rewrite in Rust with the [Rune](https://github.com/anomalyco/rune) UI toolkit lives beside
the Electron app under `crates/`; `rust-toolchain.toml` selects its toolchain. It is
**not shipped yet**: the Electron app is still the product, and the two trees stay together until
the owner has accepted the native build on Windows. When the rewrite lands, it will be the same pet,
card stack and settings window as one native Windows binary.

- The crates are split by job: `t3pet-core` (pure logic), `t3pet-status` (reads T3 state),
  `t3pet-petdex` (pet downloads), `t3pet-platform` (Win32 glue), `t3pet-ui` (the Rune views)
  and `t3pet-app` (the wiring).
- Build it with `cargo run -p t3pet-app`; check it with `cargo test --workspace`,
  `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
- Native validation runs on GitHub-hosted Windows runners; see `docs/native-ci.md`. A manual
  workflow job can pack an isolated preview bundle (`native-preview-windows-x64`) with a launcher
  and synthetic data, so the native build can be checked without touching the Electron pet or its
  data; see `docs/native-preview.md`. The active release path is still the Electron installer.

## What the pet does

### The status dot and the pill

At rest the pill stays hidden. While a thread is working or waiting on you, or a card is unread, a
small status dot sits just above the pet's head: an accent dot for unread cards, the same dot
breathing slowly while a thread works, and an amber dot while a thread waits on you.

Hovering the pet brings up a small glass pill with three buttons: Open T3 Code, the bell, and the
gear for Settings. Open T3 Code brings the app forward as it is and does not change the thread on
screen. While the pill is up, its bell is the status light: a spinner while a thread works, an amber
alert while one waits on you, and the unread count on it either way. Only the bell opens the cards;
the gear opens Settings.

### The cards

Each thread whose latest turn finished gets a card: a green tick or a red cross, the title, the
start of the answer and how long ago it finished. A thread that is working or waiting on you leads
the stack with a live card, "Needs your input" while it waits, or "Working…" while it runs. A working
card can show one short line of what the agent is thinking in place of "Working…" (see
[Live data](#live-data)); with nothing fresh to show, it says "Working…". Subagents belong to the
thread that started them, so that thread stays working while any of them runs and its card says how
many.

Threads you have settled in T3 Code get no card, so the stack is recent work you have not cleared
away rather than a log of every run. It holds the 20 most recent threads, and draws the newest four:
one in front with three peeking out behind, stepped through with the two chips on the front card's
edge, the wheel or the keys. Clicking a card opens that thread in T3 Code. A thread that newly
finishes, fails or starts waiting on you opens the stack on its own, with its card in front.

A thread you have snoozed in T3 Code gets no card either, and is not counted as unread. When it
wakes, because its timer has passed or because it needs something from you, its card comes back at
the front of the stack with a small alarm clock and the word "Woke", and the stack opens. Opening the
card, dismissing it or visiting the thread in T3 Code clears the chip. See
[docs/cards.md](docs/cards.md) for the rules.

Dismiss the front card with its x, or swipe it sideways: past about 96 px, or a quick flick, the
card goes, and a short drag springs back. Dismissing hides the card and keeps it hidden, but it does
not settle the thread in T3 Code (see [Limits](#limits)).

![Pip with the pill open and a live card at the front of the stack, showing a line of what the agent is thinking in place of "Working…", with the two edge chips reading 1 / 4](docs/images/live-card-thought.png)

![Pip's nine rows](assets/animations.png)

### The right-click menu

Right-click the pet or the pill for Open T3 Code, Mark all read, Pet it, Pause or Resume following,
Turn gravity off (or on), Switch pet, Settings… and Quit. Pause following appears only while gravity
is on, because a floating pet has nowhere to walk. The menu works from the keyboard with Up, Down,
Enter and Escape, and Switch pet opens a submenu of Pip (built-in) and every pet you have installed.

### Hover keys

While the pointer is over the open stack, Up and Down step through the cards and stop at the ends,
Enter opens the front card and Delete dismisses it, exactly like clicking. The keys exist only while
the pointer is over the pet, pill or cards, so every other app keeps them. The edge chips and their
n / total count take an accent outline while they are live. All four are rebindable in Settings > Keyboard.

### Gaze

A pet with gaze frames looks at your pointer while it stands still, inside a hover radius (220 px by
default, 80 to 400 in Settings > Pet). Walking, asleep or in the air, it looks where it is going
instead. Pip has gaze frames, and so does a Petdex v2 pet (a sheet with 11 rows), which turns in 16
directions; most other Petdex pets do not (see [Pets](#pets)).

### Gravity

Off by default, the pet floats in the middle of the screen, drifting and bobbing, never landing, so
it never falls or gets hurt, and it keeps looking at your pointer while it drifts.

With gravity on, the pet stands on the bottom edge of the screen, walks after the pointer (if
Follow cursor is on) and falls when dropped. Throw it hard into an edge, or drop it from high up,
and it is hurt and plays its failed row; five quick clicks knock it out.

### Display following

The pet lives on one screen at a time, always whole. Settings > Pet > Display, or the tray's
Display submenu, picks which: never move until you drag it (the default), the screen your pointer is
on, or the screen of the active window. The active-window option asks Windows for the foreground
window, so it is Windows only, and with a single display there is nowhere for it to move. Dragging
the pet carries it to another screen by hand.

### Live data

T3 Code can tell the pet about your threads as they run, and let the pet act on them. Pair once: in
T3 Code open **Settings → Sharing & access**, turn on **Network access** and create a pairing link,
then paste the link (or its token) into t3-pet's **Settings → Connection** and press **Pair**. A
token from the `t3 auth pairing create` command works in the same field. The token stays on this
computer, encrypted with Windows' own protection. Settings → Connection shows the state and offers
**Replace token** or **Unpair**.

While connected:

- **Stop** a run with the square button on its live card. It stops the run the thread is doing now,
  and the icon turns into a spinner until T3 Code answers.
- **Reply** to a finished card with its speech-bubble button. A one-line bar opens under the front
  card (above it when the stack sits above the pet); Enter or Send posts the message, and Escape or
  the x closes it and keeps your draft.
- **Queue or Steer** a message to a working thread with the message button left of Stop. The same
  bar opens, with Queue (send the message when the run ends) and Steer (send it into the run now).
  Enter does what Settings → Keyboard → Follow-up behaviour says, Queue by default, and Ctrl+Enter
  does the other.
- **See the agent's latest thought.** While a thread runs, its live card shows one short line of the
  agent's latest reasoning step in place of "Working…", cut to about 60 characters. It is on by
  default; turn it off with Settings → Cards → "Show the agent's latest thought on live cards".

Stop, Reply, Queue and Steer need the connection; without it they are absent, not disabled.
Everything else works unpaired: the pet reads T3 Code's local database, read-only, to make the cards
and the status.

![Settings → Connection while paired: the Connection row reads Connected, and the Paired connection row offers Replace token and Unpair](docs/images/settings-connection-paired.png)

## Settings

Open Settings from the gear in the pill, the right-click menu or the tray. The search box at the top
finds a setting by name.

- **General:** launch at login; theme (Match system, Light or Dark), applied at once to the pill,
  cards, menu and the settings window itself.
- **Pet:** an Installed/Browse switch; the pet itself, with a search field, **Refresh** to rescan
  the pet folders and a small Remove on pets you installed; Follow the pointer; Display; Gravity;
  Size (50% to 200%); Frame rate for the chosen pet; Animation pause; and the hover radius for gaze,
  with a live preview.
- **Cards:** how often to check T3 for finished runs (1 s, 5 s or 30 s); whether a live card shows
  the agent's latest thought; and, read-only, that cards open in the T3 Code desktop app. The
  switches for failed runs, provider and project, and stack size are shown disabled.
- **Keyboard:** the four card keys, rebindable in a capture field that refuses clashes; Follow-up
  behaviour for a running thread's message field; and the opt-in test commands that force a status,
  off by default because they are global shortcuts.
- **Connection:** pairing for live data, with the connection state, Replace token and Unpair.
- **About:** version, **Check for updates** with the release notes, the pet format and the icon
  licence.

## Resource use

Measured on Windows 11 with the default settings: the pet draws about 7% of one CPU core while it
floats, about 1% when it is asleep or with gravity on, and uses about 300 MB of RAM. The settings
window adds about 100 MB while it is open.

Gravity is the big lever. An awake floating pet bobs continuously and is redrawn up to 30 times a
second. A pet with gravity on stands still on the floor when nothing is happening, sleeps, and is
redrawn only a few times a second, which is why it costs about 1%. Follow the pointer at speed and
the pet walks, drawing 60 times a second: about 13–14% of a core with gravity on while it chases the
cursor.

## Pets

The default pet is Pip, a small robot with a screen for a face. Pip is original work for this
repository, MIT-licensed like the code, and lives in `assets/pets/pip/` as a Petdex-format pet. It
is used when you have not chosen one, and when the chosen pet cannot be loaded.

### Browse

To add a pet, open **Settings → Pet → Browse**. It lists the Petdex catalogue, about 5,400 pets:
search by name or creator, filter by kind (character, creature or object), switch between list and
grid view, choose a pet and press **Install**. The new pet appears under Installed, and **Use**
switches to it. Grid view downloads about 2 MB per pet for its picture. Browse needs a network
connection; pets you already installed keep working offline. It has its own **Refresh** for the
list and a **Clear cache** for the downloaded pictures.

![Settings → Pet with Browse open in list view: the search field, kind filter and list/grid switch above rows of Petdex pets with their creators and kinds, and the pet count with Clear cache underneath. The list view draws no pet pictures](docs/images/settings-pet-browse.png)

### Installed

Pets are read from `~/.petdex/pets` and `~/.codex/pets`, one folder each with a `pet.json` and a
spritesheet. Install one with Browse, the Petdex CLI, or by copying a Codex pet folder you already
have into `~/.codex/pets`, then choose it in Settings → Pet or the tray's Pet menu. The choice is
remembered. A small mark beside a pet's name says where it comes from: the Petdex mark for pets from
Petdex, the OpenAI logo for pets from Codex's folder. Community pets keep their creators' own terms
and are not included here.

To remove a pet, press the small cross beside it and confirm. This works for Petdex and Codex pets
alike and deletes only that pet's folder. Pip is built in, so it cannot be removed. A Codex pet
lives in `~/.codex/pets`, which Codex uses too, so removing one also removes it from Codex; the
dialog says so before anything is deleted.

![The remove dialog for a Codex pet, over Settings → Pet → Installed in dark theme: "Remove Pip?" above one sentence saying it deletes the folder from Codex's pets folder (~/.codex/pets), with Cancel and Remove underneath](docs/images/remove-codex-pet.png)

### Gaze frames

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
- **Settling a thread is still T3 Code's job.** Dismissing a card hides it and keeps it hidden, but
  it does not settle the thread in T3 Code, even while paired. Settle it in T3 Code.
- **Windows only, tested.** Everything was built and checked on Windows 11. macOS and Linux are
  untried. The active-window display option and opening a thread both lean on Windows behaviour.

## Credits

- [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet), the original project, MIT.
- [Lucide](https://lucide.dev) icons, ISC licence.
- The Petdex mark (`public/brand/petdex-mark.svg`), from [crafter-station/petdex](https://github.com/crafter-station/petdex), MIT, © 2026 Crafter Station, unaltered. It marks pets that come from Petdex.
- The OpenAI logo, from [OpenAI's brand page](https://openai.com/brand/), unaltered, in black or white. It marks pets from Codex's folder. OpenAI, Codex and the OpenAI logo are OpenAI's; this project is not affiliated with OpenAI or Petdex.
- Pip, the built-in pet, original work for this repository, MIT.
- Thanks to [@hazye06](https://github.com/hazye06) for contributing the native Rust + Rune migration in [#207](https://github.com/ewonglh/t3-pet/pull/207).

## License

MIT, including Pip. Community pets you install keep their creators' own terms. See `LICENSE`.
