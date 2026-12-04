# Releasing t3-pet

Packaging is electron-builder with an NSIS installer (`npm run dist`). The build is Windows only
(x64) for now. From the next release the app updates itself (see "Updates" below); before that,
each release was a fresh `.exe` to install.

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
  system `node` fallback poller, whose files are unpacked beside the asar for this reason). The
  default worker reader loads `src/status/poll-worker.js` and the `queries.js` it requires from the
  same unpacked folder, so `build.asarUnpack` must keep covering `src/status/*.js`.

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

## Updates

Installed builds update themselves through `electron-updater` (#169). It reads the `latest.yml`
that this workflow attaches to the GitHub release, so the download comes from `ewonglh/t3-pet`
(the explicit `build.publish` in `package.json`), never from the upstream fork.

- **When it checks:** once, about five seconds after start-up, and again when the user presses
  "Check for updates" in Settings → About. There is no timer, so an idle pet makes no requests.
- **What it shows:** an item at the top of the tray menu ("Update to vX.Y.Z…"), and a line with the
  release notes in Settings → About with an **Update** button. No pop-ups or notifications.
- **How it installs:** the update downloads only when the user asks. Once it has, the tray says
  "Restart to update" and About says it installs the next time t3-pet quits, with a **Restart now**
  button. The app never restarts on its own.
- **Drafts and pre-releases are ignored:** GitHub's "latest release" endpoint skips both, which
  suits the draft-first flow above. Publish the release (not just the tag) or nobody is offered it.
- **The version must change:** the updates come from `version` in `package.json`, so bump it in the
  milestone-closing pull request. A release that reuses the old version is never offered.
- **`T3PET_NO_UPDATE=1`** turns the updater off for one run, for testing an older build or a build
  made from source. A dev run (`npm start`) never checks, because Electron reports it as unpacked.
- **Unsigned builds update fine** while electron-updater stays on 6.8.x. Do not move to 7.x until
  the installer is signed: 7.x refuses updates from a build with no publisher name.
- **Users on v0.6.0 or earlier must install the next release by hand.** Their build predates the
  updater, so nothing tells them a new version exists. Say so in the release notes for the first
  release with the updater.

## What is in the installer

- The app: `src/`, `design/tokens.css`, `design/pet.css`, Pip (`assets/pets/pip/`). Nothing else:
  no scripts, tests, docs or `package.json` extras beyond what Electron needs.
- `src/status/*.js` is *unpacked* beside `app.asar` (`app.asar.unpacked`) so the system-`node`
  fallback poller can be started in a packaged build. Plain Node cannot read inside an asar.
- Per-user install (no admin prompt), install folder can be chosen, Start menu shortcut. Uninstall
  from Windows Settings > Apps; it leaves `%APPDATA%\t3-pet` (settings and card marks) in place.
- **The desktop shortcut is optional** (#193): setup shows a "Create a desktop shortcut" checkbox,
  ticked by default, and an unchecked box means none. It is drawn by `build/installer.nsh` (the NSIS
  include electron-builder picks up), with `build.nsis.createDesktopShortcut: false` so
  electron-builder's own shortcut code is out of the way. A silent update (`--updated`) skips the
  page and the shortcut code, so it keeps whatever choice the user made, and uninstall removes the
  shortcut only if it is there.

## Installer size

Measured on 30/11/2026 with Electron 44.11.6 and electron-builder 26.18.0 (sizes in MiB, as Windows
shows them). The "about 367 MB" Windows asks for is the *installed* size; the `.exe` you download
is smaller because it is compressed.

| | Before | After |
| --- | --- | --- |
| Installer `.exe` | 114.8 | 106.5 |
| Installed size (`dist/win-unpacked`) | 368.0 | 321.0 |
| `locales/` | 48.3 (55 files) | 1.1 (2 files) |

Where the space goes (before): Electron's own `t3-pet.exe` 234.9, `locales/` 48.3,
`dxcompiler.dll` + `dxil.dll` 26.0, `LICENSES.chromium.html` 19.5, `resources.pak` 11.9,
`icudtl.dat` 10.3, the software-rendering and shader libraries (`vk_swiftshader.dll`,
`d3dcompiler_47.dll`, `vulkan-1.dll`) 10.7, `ffmpeg.dll` 3.0. Our own code and Pip are
`resources/app.asar` (0.46) plus `app.asar.unpacked` (0.07): about 0.5 in total, with no runtime
dependencies. So the size is the Electron runtime, not the app.

Tried, one at a time:

- **`electronLanguages: ["en-US", "en-GB"]`: applied, saves 47 MiB installed (8.7 MiB in the
  installer).** The app's own text is English only. Trade-off: Chromium's built-in strings (the
  right-click menu in a text field, native dialogs) show in English on a machine set to another
  language. en-GB costs 0.6 MiB.
- **Tighter `files` excludes: nothing to gain.** The package already holds only `src/`, two
  CSS files and Pip.
- **Compression and asar: nothing to gain.** `compression: "maximum"` gave an installer 2 bytes
  different, and the asar is 0.46 MiB.
- **Not applied, by choice:**
  - `LICENSES.chromium.html` (19.5): it carries the third-party licence notices that Chromium's
    terms expect a redistributed build to include.
  - `dxcompiler.dll` and `dxil.dll` (26.0): as far as I know they are Chromium's WebGPU shader
    compiler, which the pet does not use. I did not test removing them: it needs an `afterPack`
    hook, is not a supported electron-builder option, and could break on an Electron upgrade.
  - `vk_swiftshader.dll` and `ffmpeg.dll`: software rendering and media; leave them.
  Together the first two would give about 45 MiB more. Revisit only if 321 MiB is still too much.

The packaged app was started after the cut (`dist\win-unpacked\t3-pet.exe` with
`T3_STATE_DB` pointing at a missing file): Pip loaded, the log said `[t3] mode: demo`, and there
was no stderr output.

## Uninstall (for the README)

Settings > Apps > Installed apps > t3-pet > Uninstall. To also remove the saved pet choice,
follow-cursor setting and card marks, delete `%APPDATA%\t3-pet` afterwards.
