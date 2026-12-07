# Native build CI (not yet enabled)

The native Rust + Rune rewrite arrives with a GitHub Actions workflow that checks the Rust
workspace. It is **not active** in this integration branch: it is kept here as documentation only,
so it cannot run until the owner approves it. The active release path is unchanged
(`.github/workflows/release.yml`, the Electron `npm run dist` build), and no Rust job runs in this
repository yet.

The Electron tree (`src/`, `test/`, `package.json`, `preview.html`, `design/`) and the Rust tree
(`crates/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`) both stay in the tree until the owner
accepts the native build on Windows. See "Enabling it later" below.

## What the proposed workflow does

The job would run on `windows-latest`, because the app is Windows-only (Win32, DX12, MSVC), with no
Linux or macOS job. Its steps, in order:

1. Check out the repository.
2. Install Rust with `dtolnay/rust-toolchain@stable` plus the `rustfmt` and `clippy` components;
   `rust-toolchain.toml` already pins `stable-x86_64-pc-windows-msvc`, which is the runner's own
   stable host toolchain.
3. Cache the build with `Swatinem/rust-cache@v2`.
4. `cargo fmt --all --check`.
5. `cargo clippy --workspace --all-targets -- -D warnings`.
6. `cargo test --workspace`.
7. `pwsh -File scripts/snap-scenes.ps1` to render every headless scene in dark and light into
   `target/snaps`.
8. Upload `target/snaps` as an artifact (`if: always()`, `if-no-files-found: warn`), so the
   snapshots are kept even when an earlier step failed.

It would trigger on a push to `main`, on every pull request, and by hand with `workflow_dispatch`.

## Why it is not enabled here

- The owner has not authorised execution of the proposed native code yet. The Electron app is the
  shipping product, and adding a Rust CI job would run the rewrite's code on every push and pull
  request before that execution approval.
- The contributor's own workflow also pinned their `feat/rust-rune-rewrite` branch by name. On
  `main` after the fork's rename, that line would be stale.

## Enabling it later

After static review and explicit owner approval to build and test the native code:

1. Add the workflow back at `.github/workflows/ci.yml` with the steps above (the contributor's
   version in PR #207 is the starting point).
2. Drop the contributor's branch entry from `push.branches`, leaving `main`.
3. Keep `pull_request: {}` so every pull request is checked.
4. Optionally fold the same checks into `.github/workflows/release.yml` before the packaging step, so
   a tagged release cannot ship what a pull request would have failed. This is a separate change to the
   active release path, and it needs the owner's approval.

Enabling checks supports Windows validation; it does not approve shipping the native app. The
owner must still accept the tested build and approve each merge and any release separately.
