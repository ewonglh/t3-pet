# Native validation

The native Rust + Rune migration is checked by `.github/workflows/native-validation.yml` on
GitHub-hosted Windows runners. It runs for pull requests touching the workspace, scene script or
workflow, and exposes a manual dispatch event. The Electron app remains the shipping product;
`.github/workflows/release.yml` is unchanged.

## Checks

The workflow checks formatting, runs Clippy and workspace tests with the lockfile, and renders
headless scenes into `target/snaps`. Scene images are uploaded as `native-scenes`. A run is limited
to 45 minutes; a newer run for the same pull request cancels the previous one.
A formatting failure also uploads a `native-format` patch for review, so formatting can be fixed
without running native tools locally. The workflow does not commit or push that patch.

The checkout has read-only repository permissions and does not retain Git credentials. No installer,
release, tag or publication step is included. Tests and scenes use temporary home, application-data,
pet and T3 paths, with updates disabled. Cargo and Rustup retain their runner toolchain paths.

## Acceptance gates

CI execution was approved for the owner-side migration branch. That approval does not authorise
running the native app on the owner's computer, merging a pull request or publishing a release.
Passing CI supports Windows verification; it does not establish feature parity or complete the
runtime transition.

Both source trees stay available until the native build is accepted. Snooze/Woke behaviour,
pet-sized window capture, mixed-DPI movement and upgrade compatibility with existing Electron
installations still need to be verified before a cutover is proposed.
