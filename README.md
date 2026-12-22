# T3 Pet

[![Latest release](https://img.shields.io/github/v/release/ewonglh/t3-pet?label=release&color=346bf1)](https://github.com/ewonglh/t3-pet/releases)
[![Windows](https://img.shields.io/badge/platform-Windows-0078d6)](#install)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-dea584)](#build-from-source)
[![MIT licence](https://img.shields.io/github/license/ewonglh/t3-pet?color=3fb950)](LICENSE)

A small desktop pet for [T3 Code](https://github.com/pingdotgg/t3code). It sits on top of your
windows and watches your agent threads.

- A thread finishes, fails or needs an answer: a card appears beside the pet.
- You click the card: T3 Code opens that thread.
- Windows only. Mac and Linux support coming soon.

<p align="center"><img src="assets/pet-in-action.gif" width="672" alt="Pip reacts to the pointer, the hover pill appears, and the bell opens a card with a blue reply button"></p>

*t3-pet is an unofficial fan project. It is not affiliated with or endorsed by T3 Tools, Inc.*

## Install

1. Download `t3pet-app_<version>_x64-setup.exe` from the
   [releases page](https://github.com/ewonglh/t3-pet/releases).
2. Run it. It installs for your user only, so there is no admin prompt.

- The installer isn't code-signed yet, so Windows SmartScreen says the publisher is unknown. Choose
  **More info**, then **Run anyway**. Only run a file from the releases page.
- To update, open Settings → About and press **Check for updates**. Updates are checked against the
  project's signing key before they replace the app.

## What it does

- **Hover the pet** and a pill appears with three buttons: open T3 Code, show the cards, Settings.
- **Right-click** the pet for more.

<table>
<tr>
<td align="center"><img src="assets/overlay-cards.png" width="420" alt="Pip standing under the hover pill, with a finished-thread card in front of a stack of four"><br><sub>A finished thread, with the pill open</sub></td>
<td align="center"><img src="assets/overlay-working.png" width="420" alt="A working thread's card with a blue reply button and a red stop button, above Pip"><br><sub>A thread that is still working</sub></td>
</tr>
</table>

- **Cards** are your recent threads. Dismiss one with its x or by swiping it left. That hides the
  card here and leaves the thread alone in T3 Code.
- **No setup needed.** t3-pet reads T3 Code's local database (read only) for cards and status.
- **Pair it with T3 Code** and you can also stop a running thread, reply to or queue a message for
  one, settle a finished one by swiping its card right, or snooze it from its card.

More (keys, gravity, display following, pairing, Settings): [docs/usage.md](docs/usage.md).

## Why I made it

I like the pet in OpenAI's Codex app. I also wanted T3 Code as my control plane, so I can drive
agents from the different subscriptions I have in one place. T3 Code had no pet, so I made one.

- I want to see the status of my threads without keeping T3 Code open.
- I want a cute pet I can play with while I wait.

## Pets

- **Pip**, a small robot, is built in.
- **Add more:** Settings → Pet → Browse, then install from the
  [Petdex](https://github.com/crafter-station/petdex) catalogue.
- **Already have some?** t3-pet also picks up pets in `~/.petdex/pets` and `~/.codex/pets`.
- **Make your own:** [docs/pets.md](docs/pets.md) covers the format and the optional gaze frames.

![Pip stepping through its animation states](assets/demo.gif)

## What doesn't work yet

- **Windows only.** I have only tested it on Windows 11. macOS and Linux are untried
  ([#235](https://github.com/ewonglh/t3-pet/issues/235)).
- **Tiling window managers.** Some, such as GlazeWM, stop T3 Code switching to the thread you
  clicked, so it comes forward but stays on the old one
  ([#55](https://github.com/ewonglh/t3-pet/issues/55)).
- **Settling threads.** Dismissing a card doesn't settle the thread in T3 Code. Swiping it right does,
  once the pet is paired.

t3-pet never writes to T3 Code's own data.

## Coming from the Electron version

- **0.6.1 to 0.6.3** offer the native version as an update. It keeps your pet, your settings and
  launch at login.
- **0.6.0 and earlier** can't update themselves. Run the latest installer once by hand.

## Uninstall

1. Settings → Apps → Installed apps → T3 Pet.
2. Optional: delete `%APPDATA%\t3-pet` to remove your settings too.

## Build from source

You need the Rust toolchain; `rust-toolchain.toml` picks the version.

```
git clone https://github.com/ewonglh/t3-pet
cd t3-pet
cargo run -p t3pet-app
```

Before sending a change, run:

```
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

The crates:

- `t3pet-core`: logic
- `t3pet-status`: reads T3 state
- `t3pet-petdex`: pet downloads
- `t3pet-platform`: Windows
- `t3pet-ui`: views, written in [Rune](https://github.com/anomalyco/rune)
- `t3pet-app`: the wiring

More docs: [CI](docs/native-ci.md), [trying a build without touching your real pet](docs/native-preview.md),
[releases](docs/release.md). The old Electron app is still in `src/` but is no longer released.

## Where it came from

A fork of [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet) (MIT), rewritten in
Rust with new cards, settings, themes and a pet catalogue.

- [Lucide](https://lucide.dev) icons (ISC).
- The Petdex mark, from [crafter-station/petdex](https://github.com/crafter-station/petdex) (MIT, ©
  2026 Crafter Station), unaltered. It marks pets that come from Petdex.
- The OpenAI logo, from [OpenAI's brand page](https://openai.com/brand/), unaltered. It marks pets
  from Codex's folder. OpenAI, Codex and the OpenAI logo are OpenAI's, and this project is not
  affiliated with OpenAI or Petdex.
- Pip, the built-in pet, is original work for this repository (MIT).
- "T3" and "T3 Code" belong to their owners.
- Thanks to [@hazye06](https://github.com/hazye06) for the native Rust and Rune migration in
  [#207](https://github.com/ewonglh/t3-pet/pull/207).

## Licence

MIT, including Pip. Pets you install keep their creators' own terms. See `LICENSE`.
