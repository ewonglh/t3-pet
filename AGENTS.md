# AGENTS.md

Conventions for anyone (human or agent) working in this repo. Read this and the issue you are picking up before changing code.

## What this is

A desktop pet for T3 Code on Windows, forked from [kausthubh-coder/t3-pet](https://github.com/kausthubh-coder/t3-pet) (MIT) and rewritten in Rust on [Rune](https://github.com/anomalyco/rune). It shows completed T3 threads as stacked frosted-glass cards under the pet, opens a thread on click, loads Petdex/Codex-format pets, and tracks the cursor with the pet's head. Plan: `docs/SPEC.md`. Visual design: `design/`.

The pre-rewrite Electron tree (`src/`, `test/`, `package.json`, `preview.html`, `build/installer.nsh`) is legacy. It sits in the tree for reference only and is removed once the owner has verified the Rust build. Do not add features to it; every fix and feature lands in the Rust crates.

## Run it

- Windows 11 (x64) only, with the MSVC Rust toolchain (`rust-toolchain.toml` pins `stable-x86_64-pc-windows-msvc`) and the Visual Studio C++ build tools. No Node or npm is involved.
- `cargo run -p t3pet-app`. A debug build keeps its console for the log lines; a release build has none.
- `cargo test --workspace`, `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` are the checks; `powershell -File scripts/snap-scenes.ps1` (or `pwsh -File`) renders every headless scene in dark and light into `target/snaps`.
- Packaging: `cargo packager -p t3pet-app --release` builds the per-user NSIS installer into `dist/` (after `cargo install cargo-packager --locked --version 0.11.8`); configuration is `[package.metadata.packager]` in `crates/t3pet-app/Cargo.toml`. `build.rs` regenerates `build/icon.ico` from Pip's sheet. See `docs/release.md`.
- Force states without a live T3: tray menu State submenu. The global hotkeys `Control+Alt+0` to `5` (live, idle, working, waiting, done, error) are off by default and not saved; set `T3PET_TEST_KEYS=1` to turn them on. For a headless look, `T3PET_SCENE` and `T3PET_THEME` with `cargo run -p t3pet-app -- --snap target/snaps/idle.png`. `T3PET_OPEN_SETTINGS=1` opens Settings at start-up.
- Choose a pet: Settings > Pets (the Browse tab installs from Petdex, or install one with the Petdex CLI), or the tray menu under Pet. `T3PET_PET` (a folder name from `~/.petdex/pets` or `~/.codex/pets`, or an absolute folder path) overrides the saved choice at start-up, for example `$env:T3PET_PET='boba'; cargo run -p t3pet-app`. With no pet, or an invalid one, Pip (`assets/pets/pip/`, our own pet) is used.

## Layout

- `crates/t3pet-app/`: the binary. The overlay window, the tray, the settings window, the updater and the status poll loop, wired together in `main.rs` (`pet.rs` holds the pet's behaviour, `settings_window.rs` the settings state, `update.rs` the updater).
- `crates/t3pet-core/`: the logic with no window and no OS call — the card stack and its marks, the settings, the pet model, the physics, the shell state and thread links. Most tests live here.
- `crates/t3pet-status/`: reads T3 state (polling). All knowledge of T3 internals stays here. Every table, column and file name lives in this crate, behind one interface, so a T3 update is a one-place fix.
- `crates/t3pet-petdex/`: the Petdex catalogue, the safe download, the install and the pet thumbnails.
- `crates/t3pet-platform/`: the Win32 and platform glue — the tray, the cursor, the displays, the single-instance lock and the system theme.
- `crates/t3pet-ui/`: the Rune views for the overlay (`overlay.rs`) and the settings window (`settings.rs`), the icons, the sprite drawing and the theme tokens.
- `assets/pets/pip/`: Pip, the built-in pet (a Petdex-format folder, compiled into the exe with `include_bytes!`).
- `design/`: design tokens and mockups. `design/tokens.css` is the source of truth for colours, radii, blur and spacing; `crates/t3pet-ui/src/tokens.rs` mirrors it and a test keeps the two equal.
- `scripts/`: `snap-scenes.ps1` and the measurement and spritesheet tools that remain useful to the Rust build.
- `docs/`: spec, decisions, data-source notes, animations, displays, keyboard, performance, pets (where to get them, licensing), cards (what shows, caps, read marks), release (tagging and the installer).

## Rune

`Cargo.toml` pins Rune to a dev revision (`rev = "d28ca19d..."`) and repeats that revision for every crate in Rune's own `[patch.crates-io]` block — nine of them today. Cargo does not inherit patches from a dependency, so they must stay here, all at the same rev, or Cargo builds an unpatched second copy. When bumping Rune, read Rune's root `Cargo.toml`, update `rune` and every patch together, and keep the list in step with Rune's. `dev` is never rewritten.

## Tracker

GitHub Issues in this repo are the tracker. Do not keep a parallel TODO list.

Every issue has:
- one **type** label: `type:feature`, `type:bug`, `type:chore`, `type:docs`, `type:design`, `type:spike`;
- one **status** label (below);
- one **priority** label: `priority:p0` (do first), `p1`, `p2`;
- at least one **area** label: `area:data`, `area:main`, `area:renderer`, `area:sprites`, `area:settings`, `area:design`, `area:release`;
- one **milestone**.

Status flow: `status:backlog` -> `status:ready` -> `status:in-progress` -> `status:review` -> closed. Closed means done, so there is no `status:done`. Use `status:blocked` alongside a comment that says what it is waiting on. Change the status label when you start and when you hand over.

Spikes produce a decision or note (in `docs/` or the issue), not polished code. Time-box them and say what was decided.

Do not create new labels or milestones without asking the owner.

## Milestones and versions

Milestones are versions (semantic versioning, pre-1.0 until the first stable release):

| Milestone | Theme |
|---|---|
| v0.1.0 Foundations | Fork set-up, click to open, completed-run data |
| v0.2.0 Pets | Petdex/Codex pet format |
| v0.3.0 Cards | HTML/CSS overlay, card stack, keyboard navigation |
| v0.4.0 Settings and theme | Settings window, keybinds, T3 theme |
| v0.5.0 Gaze | Head and eye tracking |
| v0.6.0 Live data | Optional WebSocket source, stop and follow-up |
| v1.0.0 Release | Packaging, README, first stable release |

When a milestone closes, tag the release commit `vX.Y.Z` and create a GitHub release with notes. `upstream-base` tags the commit this fork started from. If scope moves between milestones, change the milestone and leave a comment saying why.

## Branches, commits, pull requests

- Branch from `main`: `<type>/<issue-number>-<short-slug>`, for example `feat/2-click-to-open`.
- One issue per pull request. The body says `Closes #<number>` and what you ran to check it.
- Commit messages follow Conventional Commits: `feat(main): open thread on click (#2)`. Types: `feat`, `fix`, `chore`, `docs`, `refactor`, `design`, `ci`. Scopes match the area labels.
- Squash merge. The owner merges.
- Do not add `Co-Authored-By` lines or any "generated with" attribution to commits, pull requests or comments.
- Repo bootstrap (this file, labels, milestones) was committed straight to `main`. Everything after goes through a branch and a pull request.

## Code rules

- Follow the existing style. Plain Rust, no framework, no bundler, no new crate without a comment on the issue that says why.
- Keep the crates as they are: pure logic in `t3pet-core`, T3 in `t3pet-status`, OS calls in `t3pet-platform`, views in `t3pet-ui`, wiring in `t3pet-app`. The UI never touches SQL or Win32 directly.
- **T3 data is read-only.** Open the database with `rusqlite`'s `SQLITE_OPEN_READ_ONLY`. Never write to anything under `~/.t3`.
- Read only the specific T3 files an issue names: `~/.t3/userdata/statev2.sqlite` and `~/.t3/userdata/environment-id`. Never read, list or log anything else in `~/.t3/userdata`, especially the `secrets` folder.
- T3 storage is private and can change in any update. Keep every table, column and file name in `crates/t3pet-status/`, so a break is a one-file fix.
- Thread links use `t3code://threads/<environmentId>/<threadId>` (`t3code-dev://` for dev builds), URL-encoded, opened through `ShellExecuteW` in `t3pet-platform`. Never use `https://` links; they open a browser page.
- Never commit third-party pet art. Petdex pets belong to their creators. `design/assets/`, `pets/`, pet spritesheet images and screenshots that show a pet are git-ignored. The one exception is Pip (`assets/pets/pip/`), the built-in pet, which is original work for this repo under MIT and has a `.gitignore` exception. See `docs/pets.md`.
- Do not hard-code personal paths, IDs or account names. Resolve paths from the home directory.

## Design

- Use `design/tokens.css` for every colour, radius, blur and spacing value. Do not hard-code them in components; `t3pet-ui/src/tokens.rs` mirrors the CSS and its test fails if they drift.
- Light and dark must both work. Respect `prefers-reduced-motion`.
- Icons are Lucide (ISC licence), inline SVG. See `design/icons.md`.
- The mockups show Pip, read from `assets/pets/pip/spritesheet.png`.

## Checking your work

Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. Logic that can run without a desktop (queries, card marks, link building, mapping tables, settings) should have a test in its crate; the query tests use a throwaway in-memory database, never real T3 data. Then run `powershell -File scripts/snap-scenes.ps1` and check the images it writes, and run the app on Windows 11 to exercise the change (use the tray State submenu, or `T3PET_TEST_KEYS=1`). Say in the pull request what you tried and what you did not.

## Writing

British spelling. Dates as DD/MM/YYYY. Plain, direct wording in docs, UI copy and issues.

## Upstream

`upstream` is `kausthubh-coder/t3-pet`. Keep `LICENSE` and credit the original author in the README. To pull upstream changes, merge `upstream/main` on a `chore/` branch and open a pull request.
