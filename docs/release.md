# Releasing t3-pet

Packaging is electron-builder with an NSIS installer (`npm run dist`). The build is Windows only
(x64) for now, and there is no automatic updater: each release is a fresh `.exe` to install.

This follows AGENTS.md, "Milestones and versions": a milestone *is* a version, and the tag is made
when the milestone closes. Do not tag early to "see if it works"; use the `workflow_dispatch` run
below for that.

## One-time setup

- `npm ci` in the repo root (pulls electron-builder and Electron 44).
- Nothing else. The installer is unsigned, so Windows SmartScreen shows its "unknown publisher"
  warning on first run. That is expected until a code-signing certificate is bought; signing is a
  later decision, not a blocker for a pre-1.0 build.

## Build locally

```
npm test
npm run dist:dir   # unpacked app in dist/win-unpacked, for a quick check
npm run dist       # the installer, dist/t3-pet Setup <version>.exe
```

- The version comes from `package.json`. Change it in the milestone-closing pull request, not by
  hand in the installer.
- `npm run dist` first runs `npm run icon`, which redraws `build/icon.ico` from Pip's spritesheet
  (`scripts/make-ico.mjs`). The icon is generated, not committed.
- Output goes to `dist/`, which is git-ignored.
- Run the unpacked build before trusting the installer:
  `dist\win-unpacked\t3-pet.exe --user-data-dir=<empty folder>`. Check that Pip appears, the tray
  works, the settings window opens, and the log says `[t3] mode: live` when T3 Code is running.
  Both readers count: `--user-data-dir` with and without `T3PET_SQLITE=child` (the second uses the
  system `node` fallback poller, whose files are unpacked beside the asar for this reason).

## The tag and the release

1. Decide that the milestone is done. The status flow in AGENTS.md has every issue at
   `status:review` until the owner closes them.
2. Merge the last pull request; `main` now has everything for the release.
3. Tag the release commit and push the tag:

   ```
   git tag v0.4.0
   git push origin v0.4.0
   ```

   The tag name must match the `package.json` version (`v` + the version).
4. The `release` workflow (`.github/workflows/release.yml`) builds the installer on
   `windows-latest` and creates a **draft** GitHub release with the `.exe` and `latest.yml`
   attached. It never publishes and never makes a tag of its own; it only runs on a `v*` tag
   (or by hand, with `workflow_dispatch`, which builds but attaches nothing).
5. Open the draft, check the attached file's name and size, write or adjust the notes, then
   publish. The version is visible in the installer's file name.

If the workflow needs trying without a tag, run it from the Actions tab ("Run workflow") on a
branch. It builds and uploads a workflow artifact, and makes no release.

## What is in the installer

- The app: `src/`, `design/tokens.css`, `design/pet.css`, Pip (`assets/pets/pip/`). Nothing else:
  no scripts, tests, docs or `package.json` extras beyond what Electron needs.
- `src/status/*.js` is *unpacked* beside `app.asar` (`app.asar.unpacked`) so the system-`node`
  fallback poller can be started in a packaged build. Plain Node cannot read inside an asar.
- Per-user install (no admin prompt), install folder can be chosen, Start menu shortcut. Uninstall
  from Windows Settings > Apps; it leaves `%APPDATA%\t3-pet` (settings and card marks) in place.

## Uninstall (for the README)

Settings > Apps > Installed apps > t3-pet > Uninstall. To also remove the saved pet choice,
follow-cursor setting and card marks, delete `%APPDATA%\t3-pet` afterwards.
