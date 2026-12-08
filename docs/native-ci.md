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

It also runs the preview scripts' Node tests (`test/native-preview-*.test.js`) on Node 24 and
`node --check` over `scripts/native-preview/*.js`. These need no `npm install`: they use only
Node's built-in modules, including `node:sqlite`.

The checkout has read-only repository permissions and does not retain Git credentials. No installer,
release, tag or publication step is included. Tests and scenes use temporary home, application-data,
pet and T3 paths, with updates disabled. Cargo and Rustup retain their runner toolchain paths.

## Preview bundle (manual)

A manual `preview` job builds the portable preview bundle from issue #217. It runs only on
`workflow_dispatch` (`if: github.event_name == 'workflow_dispatch'`), and after the `check` job, so
a dispatch from a branch runs the full suite before packing. It builds
`cargo build --locked --release -p t3pet-app` on a disposable `windows-latest` runner, packs the
release exe, the launcher, the fixture generator, Pip's art, the licence and a manifest with the
source SHA and a SHA-256 for every file, and uploads it as `native-preview-windows-x64`. It creates
no installer, tag or release. See `docs/native-preview.md` for the launcher, the environment
contract and the Windows checklist.

The job needs a successful `check` run. `workflow_dispatch` already exists on `main`, so the parent
can dispatch the branch by `--ref` without merging. The packer refuses a non-empty output folder
and never deletes anything.

## Acceptance gates

CI execution was approved for the owner-side migration branch. That approval does not authorise
running the native app on the owner's computer, merging a pull request or publishing a release.
Passing CI supports Windows verification; it does not establish feature parity or complete the
runtime transition.

Both source trees stay available until the native build is accepted. Snooze/Woke behaviour,
pet-sized window capture, mixed-DPI movement and upgrade compatibility with existing Electron
installations still need to be verified before a cutover is proposed.

The preview bundle is the way to check those on Windows. Building it does not approve running it:
a local native run on the owner's computer still needs the owner's go-ahead, and the installer,
updater and token migration rehearsal happen separately in a disposable Windows environment.
