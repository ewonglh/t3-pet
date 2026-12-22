# Releasing t3-pet

The release workflow (`.github/workflows/release.yml`) builds the **native** app on a `v*` tag and
attaches three files to a **draft** GitHub release. It never creates a tag and never publishes.
The Electron packaging described further down is the old build, kept until it is removed.

This follows AGENTS.md, "Milestones and versions": a milestone *is* a version, and the tag is made
when the milestone closes. Do not tag early to "see if it works"; run the workflow by hand
(Actions, "release", "Run workflow", on a branch). That builds everything and uploads a workflow
artifact, and makes no release.

## The native release

1. Set the workspace version in `Cargo.toml` (`[workspace.package] version`) in the
   milestone-closing pull request. The workflow refuses a tag that is not `v` + that version.
2. Merge the last pull request, then tag the release commit and push the tag:
   `git tag v0.7.0` and `git push origin v0.7.0`.
3. The workflow builds on `windows-latest` and drafts the release with:
   - `t3pet-app_<version>_x64-setup.exe`, the per-user NSIS installer (cargo-packager 0.11.8,
     pinned in the workflow);
   - `latest.yml`, the feed an installed **Electron** copy reads (see below);
   - `t3pet-app-x86_64-pc-windows-msvc.zip`, holding `t3pet-app.exe`, which the **native** app's own
     updater (`self_update`, `crates/t3pet-app/src/update.rs`) downloads.
4. Open the draft, check the three file names and sizes, write the notes, then publish. Publish the
   release, not just the tag: GitHub's "latest release" skips drafts, so nobody is offered a draft.

The installer is unsigned, so Windows SmartScreen shows "unknown publisher". electron-updater stays
on 6.8.x until the installer is signed: 7.x refuses an unsigned update.

## Windows name and icon

The installed display name is **T3 Pet**. The executable and updater archive remain `t3pet-app`,
and the app ID remains `dev.t3.pet`. The native executable, installer and tray use the dedicated
Pip face artwork in `assets/icons/`; edit `pip.svg` and export the square `pip.png` after changes.

Cargo Packager uses the product name for its installation folder and uninstall entry. New
installs therefore go in `%LOCALAPPDATA%\T3 Pet`. The updater also recognises the previous
`%LOCALAPPDATA%\t3-pet` folder. Settings and card marks stay in `%APPDATA%\t3-pet`.

The installer retires the previous native installation through its own uninstaller before
installing the renamed product. It stops if that fails or the previous executable remains.
The native app's normal update replaces only the executable: existing Windows shortcut and
installed-app names change when the new installer is run.

Before releasing this change, rehearse a fresh install and an upgrade from the previous native
version in a disposable Windows environment. Check that only one installed-app entry and one
Start menu shortcut remain, Settings survives, the icon reads at small sizes, and launch at login
still targets the installed executable. Also try cancelling or failing the old uninstaller.

## Upgrading from the Electron build

An installed Electron copy (0.6.x) updates itself with electron-updater: it reads `latest.yml` from
the latest published release, downloads the installer named in it, checks its SHA-512 and runs it as
`<installer> --updated /S --force-run`. `scripts/release/make-latest-yml.mjs` writes that file;
the installer file name must not contain a space.

That installer is the native one, so it has to retire the Electron copy. The hook for that is
`preinstall-section` in `crates/t3pet-app/Cargo.toml`. It runs before the install and:

- runs the Electron uninstaller silently, keeping `%APPDATA%\t3-pet`, which the native app reads
  as it is (the pet choice and settings carry over);
- points the `Run\dev.t3.pet` login entry at the new exe if the old copy started at login;
- turns `--force-run`, which cargo-packager ignores, into its own `/R` so the new app starts;
- creates no desktop shortcut if the old copy had none.

**Rehearsed on 10/12/2026**, on a real Electron 0.6.3 install, with the dry-run installer
(0.7.0-alpha.3) run as electron-updater runs it: the Electron folder and both its registry keys
went, the data folder was untouched (154 of 154 files), the login entry pointed at the native exe,
the app started, no desktop shortcut appeared, the Start menu entry moved to the native one, and the
owner confirmed the pet and settings carried over. **Not rehearsed:** electron-updater itself
fetching `latest.yml` from a published release (that needs a real release, which is a publish), and
a machine with a custom Electron install folder (the hook reads it from the registry).

Users on 0.6.0 or earlier have no updater: say so in the notes and have them install by hand.

## Electron build (old)

The release workflow no longer builds this installer; `npm run dist` still builds it locally. The
"tag and release" steps below describe how it used to ship and are kept for reference.

### One-time setup

- `npm ci` in the repo root (pulls electron-builder and Electron 44).
- Nothing else. The installer is unsigned, so Windows SmartScreen shows its "unknown publisher"
  warning on first run. That is expected until a code-signing certificate is bought; signing is a
  later decision, not a blocker for a pre-1.0 build.

### Build locally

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

### The tag and the release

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

### Updates (Electron)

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

### What is in the installer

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

### Installer size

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

### Uninstall (for the README)

Settings > Apps > Installed apps > t3-pet > Uninstall. To also remove the saved pet choice,
follow-cursor setting and card marks, delete `%APPDATA%\t3-pet` afterwards.
