# Releasing t3-pet

Packaging is `cargo-packager` with a per-user NSIS installer. The build is Windows only (x64) for
now. The release workflow (`.github/workflows/release.yml`) builds the installer, the portable zip
the updater downloads, and the scene snapshots on `windows-latest`, then attaches the two files to
a **draft** GitHub release.

This follows AGENTS.md, "Milestones and versions": a milestone *is* a version, and the tag is made
when the milestone closes. Do not tag early to "see if it works"; use the `workflow_dispatch` run
below for that.

## One-time setup

- Windows 11 with the MSVC Rust toolchain (`rust-toolchain.toml` pins
  `stable-x86_64-pc-windows-msvc`) and the Visual Studio C++ build tools.
- `cargo install cargo-packager --locked --version 0.11.8`. The release workflow installs the same
  version, so a local build and a CI build match.
- Nothing else. The installer is unsigned, so Windows SmartScreen shows its "unknown publisher"
  warning on first run. That is expected until a code-signing certificate is bought; signing is a
  later decision, not a blocker for a pre-1.0 build.

## Build locally

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
powershell -File scripts/snap-scenes.ps1   # target/snaps, dark and light (pwsh works too)
cargo packager -p t3pet-app --release
```

- The version comes from `[workspace.package] version` in the root `Cargo.toml`, which every crate
  and the About pane read. Change it in the milestone-closing pull request, not by hand in the
  installer.
- `build.rs` draws `build/icon.ico` from Pip's spritesheet on every build and embeds it in the exe;
  the packager uses the same file for the installer icon. The icon is generated, not committed.
- Output goes to `dist/`, which is git-ignored:
  `dist\t3pet-app_<version>_x64-setup.exe`.
- Run the release build before trusting the installer:
  `target\release\t3pet-app.exe`. Check that Pip appears, the tray works, the settings window
  opens, and a finished T3 thread shows a card while T3 Code is running.

## The tag and the release

1. Decide that the milestone is done. The status flow in AGENTS.md has every issue at
   `status:review` until the owner closes them.
2. Merge the last pull request; `main` now has everything for the release.
3. Tag the release commit and push the tag:

   ```
   git tag v0.7.0
   git push origin v0.7.0
   ```

   The tag name must be `v` + the version in `Cargo.toml`.

4. The `release` workflow runs the same checks as CI — format, clippy, tests and the scene
   snapshots — then installs `cargo-packager` 0.11.8, builds `cargo build -p t3pet-app --release`,
   and runs `cargo packager -p t3pet-app --release`. It zips the release exe as the updater asset
   (see "Updates"), and creates a **draft** GitHub release with the installer and the zip attached.
   It never publishes and never makes a tag of its own.
5. Open the draft, check the two attached files (names and sizes), write or adjust the notes, then
   publish. The version is visible in the installer's file name.

If the workflow needs trying without a tag, run it from the Actions tab ("Run workflow") on a
branch. It builds, uploads the installer, the zip and the snapshots as workflow artifacts, and
makes no release.

## Updates

Installed copies update themselves through `self_update` (GitHub backend). The workflow attaches
`t3pet-app-x86_64-pc-windows-msvc.zip`, a zip holding `t3pet-app.exe` at its root. The asset name
must contain the full target triple: `self_update` picks the asset whose name contains the target,
so a renamed zip silently stops the updater working.

- **When it checks:** only when the user presses "Check for updates" in Settings > About. There is
  no timer, so an idle pet makes no requests.
- **What it shows:** the version and the release notes in About, with an **Update** button. No
  pop-ups or notifications.
- **How it installs:** the zip downloads only when the user asks. `self_update` replaces the exe in
  place, and About then offers **Restart now**, which quits the pet and starts the new copy. The app
  never restarts on its own.
- **Only an installed copy checks:** the exe must sit under `%LOCALAPPDATA%\t3-pet`, which is where
  the per-user installer puts it. A `cargo run`, a `target\release` build or a portable copy shows
  "Updates only run in an installed copy." instead.
- **Drafts and pre-releases are ignored:** GitHub's "latest release" endpoint skips both, which
  suits the draft-first flow above. Publish the release (not just the tag) or nobody is offered it.
- **The version must change:** the updater compares `CARGO_PKG_VERSION` with the release tag, so
  bump `Cargo.toml` in the milestone-closing pull request. A release that reuses the old version is
  never offered.
- **`T3PET_NO_UPDATE=1`** turns the updater off for one run, for testing an older build or a build
  made from source.
- **Unsigned builds update fine:** `self_update` does not check a publisher name. SmartScreen may
  still warn on the first installer download, and on the replacement exe until the build is signed.
- **Users on an Electron release must install the first Rust release by hand.** Their build predates
  this updater, and it looks for `latest.yml`, not the new zip. Say so in the release notes.

## What is in the installer

- One binary, `t3pet-app.exe`, with Pip's spritesheet compiled in and the design tokens mirrored in
  code (`crates/t3pet-ui/src/tokens.rs`, kept equal to `design/tokens.css` by a test). There is no
  runtime, no `node_modules` and no separate assets folder to install.
- Per-user install (no admin prompt) in `%LOCALAPPDATA%\t3-pet`, with a Start menu entry and an
  uninstaller. Uninstall from Windows Settings > Apps; it leaves `%APPDATA%\t3-pet` (settings,
  keyboard bindings and card marks) in place.
- The icon comes from `build/icon.ico`, generated by `build.rs` from Pip's first frame and embedded
  in both the exe and the installer.

Sizes of the 0.7.0-alpha.1 build on 05/12/2026:

| File | Bytes | MiB |
| --- | --- | --- |
| Installer `dist\t3pet-app_0.7.0-alpha.1_x64-setup.exe` | 12,815,724 | 12.2 |
| Release exe `target\release\t3pet-app.exe` | 40,809,472 | 38.9 |
| Updater zip `target\t3pet-app-x86_64-pc-windows-msvc.zip` | 16,306,001 | 15.6 |

## Uninstall (for the README)

Settings > Apps > Installed apps > t3-pet > Uninstall. To also remove the saved pet choice,
follow-cursor setting, keyboard bindings and card marks, delete `%APPDATA%\t3-pet` afterwards.
