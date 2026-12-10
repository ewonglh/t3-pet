# t3-pet

[![Latest release](https://img.shields.io/github/v/release/ewonglh/t3-pet?label=release&color=346bf1)](https://github.com/ewonglh/t3-pet/releases)
[![Windows](https://img.shields.io/badge/platform-Windows-0078d6)](#install)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-dea584)](#build-from-source)
[![MIT licence](https://img.shields.io/github/license/ewonglh/t3-pet?color=3fb950)](LICENSE)

> **Unofficial.** t3-pet is a fan project. It is not affiliated with or endorsed by T3 Tools, Inc.
> "T3" and "T3 Code" belong to their owners.

A small desktop pet for [T3 Code](https://github.com/pingdotgg/t3code), for Windows. It sits on top
of your windows and keeps an eye on your agent threads. When one finishes, fails or needs you, a
card appears beside the pet. Click the card and T3 Code opens that thread.

This is a fork of [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet) (MIT). It has
been rewritten in Rust, with new cards, settings, themes and a pet catalogue.

<p align="center"><img src="assets/pet-in-action.gif" width="672" alt="Pip reacts to the pointer, the hover pill appears, and the bell opens a card with a blue reply button"></p>

<table>
<tr>
<td align="center"><img src="assets/overlay-cards.png" width="420" alt="Pip standing under the hover pill, with a finished-thread card in front of a stack of four"><br><sub>A finished thread, with the pill open</sub></td>
<td align="center"><img src="assets/overlay-working.png" width="420" alt="A working thread's card with a blue reply button and a red stop button, above Pip"><br><sub>A thread that is still working</sub></td>
</tr>
</table>

## Install

Download `t3pet-app_<version>_x64-setup.exe` from the
[releases page](https://github.com/ewonglh/t3-pet/releases) and run it. It installs for your user
only, so there is no admin prompt.

The installer is not code-signed yet, so Windows SmartScreen will say the publisher is unknown.
Choose **More info**, then **Run anyway**. Only run a file that came from the releases page.

**Updates.** Open Settings → About and press **Check for updates**. Every update is checked against
the project's signing key before it replaces the app.

**Coming from the Electron version (0.6.x)?** Versions 0.6.1 to 0.6.3 offer 0.7.0 as an update. It
replaces the old version and keeps your pet, your settings and launch at login. Version 0.6.0 and
earlier can't update themselves, so run the 0.7.0 installer once by hand.

**Uninstall.** Settings → Apps → Installed apps → t3-pet. Your settings live in `%APPDATA%\t3-pet`;
delete that folder too if you want them gone.

## Using it

Hover the pet and a small pill appears with three buttons: open T3 Code, show the cards, and
Settings. Right-click the pet for more.

The cards are your recent threads. Dismiss one with its x or by swiping it away. Dismissing hides
the card here and leaves the thread alone in T3 Code.

Without any setup, t3-pet reads T3 Code's local database (read only) to show cards and status.
Pair it with T3 Code and you can also stop a running thread, and reply to or queue a message for
one, straight from its card.

The full tour (cards, keys, gravity, display following, pairing and Settings) is in
[docs/usage.md](docs/usage.md).

## Pets

Pip, a small robot, is built in. To add more, open Settings → Pet → Browse and install one from the
[Petdex](https://github.com/crafter-station/petdex) catalogue. t3-pet also picks up pets in
`~/.petdex/pets` and `~/.codex/pets`. [docs/pets.md](docs/pets.md) covers the format and the
optional gaze frames.

![Pip stepping through its animation states](assets/demo.gif)

## Limits

- **Windows only.** I have only tested it on Windows 11. macOS and Linux are untried
  ([#235](https://github.com/ewonglh/t3-pet/issues/235)).
- **Tiling window managers.** Some, such as GlazeWM, stop T3 Code switching to the thread you
  clicked, so it comes forward but stays on the old one
  ([#55](https://github.com/ewonglh/t3-pet/issues/55)).
- **Settling threads.** Dismissing a card doesn't settle the thread in T3 Code. Do that in T3 Code.

t3-pet never writes to T3 Code's own data.

## Build from source

You need the Rust toolchain; `rust-toolchain.toml` picks the version.

```
git clone https://github.com/ewonglh/t3-pet
cd t3-pet
cargo run -p t3pet-app
```

Run the checks with `cargo test --workspace`, `cargo fmt --all --check` and
`cargo clippy --workspace --all-targets -- -D warnings`. The crates are `t3pet-core` (logic),
`t3pet-status` (reads T3 state), `t3pet-petdex` (pet downloads), `t3pet-platform` (Windows),
`t3pet-ui` ([Rune](https://github.com/anomalyco/rune) views) and `t3pet-app` (the wiring).

More: [docs/native-ci.md](docs/native-ci.md) for CI, [docs/native-preview.md](docs/native-preview.md)
for trying a build without touching your real pet, and [docs/release.md](docs/release.md) for
releases. The old Electron app is still in the repository (`src/`) but is no longer released.

## Credits

- [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet), the original project (MIT).
- [Lucide](https://lucide.dev) icons (ISC).
- The Petdex mark, from [crafter-station/petdex](https://github.com/crafter-station/petdex) (MIT, ©
  2026 Crafter Station), unaltered. It marks pets that come from Petdex.
- The OpenAI logo, from [OpenAI's brand page](https://openai.com/brand/), unaltered. It marks pets
  from Codex's folder. OpenAI, Codex and the OpenAI logo are OpenAI's, and this project is not
  affiliated with OpenAI or Petdex.
- Pip, the built-in pet, is original work for this repository (MIT).
- Thanks to [@hazye06](https://github.com/hazye06) for the native Rust and Rune migration in
  [#207](https://github.com/ewonglh/t3-pet/pull/207).

## Licence

MIT, including Pip. Pets you install keep their creators' own terms. See `LICENSE`.
