# macOS and Linux support

Status (22/12/2026): macOS and Linux X11 previews build on CI and can be downloaded from the workflow run. CI runs the workspace tests on both, including the app crate's. Neither is supported yet.

- macOS: the platform layer, menu-bar tray, protocol launch, preview guard, single-instance lock and Keychain pairing cipher are written. CI ad-hoc signs and zips a real `.app`. Nobody has run it on a Mac yet.
- Linux X11: monitors, pointer, mouse buttons, foreground window, keeping the pet on top, `xdg-open`, the tray (StatusNotifierItem over D-Bus), the Secret Service pairing cipher, and theme and reduced motion through the XDG Settings portal are written. It has run on a virtual X11 desktop (see the next section), but not on a real one. X11 scale is fixed at 1.0.
- Wayland: X11/XWayland only (see "Wayland decision").
- Still to do on both: signing and notarisation, self-update, and the checks on a real desktop in `docs/platform-testing.md`.

Research date 12/12/2026, issue #235; the sections below the test table are that research unless they say otherwise.

## What has been tested

| Check | Windows | macOS | Linux X11 |
|---|---|---|---|
| Workspace tests | CI | CI | CI and a local container |
| Preview packages build and have the right contents | CI | CI | CI |
| `.deb` installs on a clean system with every linked library found | not applicable | not applicable | CI, on Debian 13 |
| Pet draws, click-through beside it | desktop | not yet | virtual desktop |
| Pill, card stack, card opens its thread link | desktop | not yet | virtual desktop, with a stand-in for `xdg-open` |
| Pet walks to the pointer (gravity and follow on) | desktop | not yet | virtual desktop |
| Tray menu, Settings, Quit | desktop | not yet | virtual desktop, with a test tray host |
| Pairing, reply and stop | desktop | not yet | not yet |
| Mixed scaling, several displays, fullscreen apps | desktop | not yet | not yet |

"Virtual desktop" is Xvfb at 1600x900 with openbox and picom in a Debian container, software rendering, and made-up T3 data. It says nothing about GNOME, KDE, a real graphics card or real T3 Code. With no threads the pet used about 18% of one core and 180 MB there; software rendering inflates the first number, so it needs measuring on real hardware.

Linux previews are built on Ubuntu 24.04, so they need glibc 2.39 or later: Ubuntu 24.04, Debian 13 or newer. Previews from before that change were built on Ubuntu 26.04 and cannot start on anything older. The AppImage does not carry its own X11 or graphics libraries; a normal desktop has them.

## Where we are

The spike ran `cargo check` per crate on `ubuntu-latest` and `macos-latest` (workflow `portable-spike.yml` on branch `spike/235-portable-build`, Actions run 48820677876, `origin/main` at `f74fa96`, v0.7.1). Both OSes fail in the same places, so nothing found here is macOS-specific.

Passes on both OSes:
- `t3pet-core`, `t3pet-status`, `t3pet-petdex` (check) and `t3pet-ui` (Rune, winit, wgpu).
- `t3pet-platform` compiles only because `crates/t3pet-platform/src/lib.rs:7` is `#![cfg(windows)]`, so the crate is empty off Windows.
- On Linux, only `libssl-dev` shows evidence of being needed. `libxkbcommon`, `libwayland`, `libx11`, `libxcb` and `libvulkan` dev headers were installed but not proven necessary.

Fails on both OSes:
- `t3pet-app`: ten errors, all unresolved `t3pet_platform` names (`crates/t3pet-app/src/main.rs:52`, `crates/t3pet-app/src/backend.rs:12`), plus `reassert_topmost` (`crates/t3pet-app/src/backend.rs:220`).
- `t3pet-petdex`: `an_absolute_spritesheet_path_is_rejected` fails (`crates/t3pet-petdex/src/lib.rs:315`). The fixture at `:319` uses `C:/elsewhere/spritesheet.png`, which Unix does not treat as absolute, so the check at `:156` accepts it.
- The failing test binary stops `cargo test`, so `t3pet-status` tests never ran.
- `rust-toolchain.toml` pins `channel = "stable-x86_64-pc-windows-msvc"`, which rustup rejects off Windows.

## Recommendation

Order: macOS, then Linux X11, then Linux Wayland with a reduced feature set.

- macOS first: every capability the pet needs exists, and none needs a privacy permission. The cost is 99 USD/year plus a Mac runner for signing.
- Linux X11 second: override-redirect plus XShape gives per-rectangle click-through, `XQueryPointer` gives the cursor, and `XGrabKey` needs no portal. Transparency needs a running compositor.
- Linux Wayland third, reduced: the gaps are protocol limits, not bugs we can fix cheaply.

What to cut on Wayland:
- Cursor following: cut it. Anchor the pet per output, move it on hotkey or tray click, and track only while the pointer is over our own surface.
- Per-element click-through: keep whole-surface only, and allow regions only where `zwlr_layer_shell_v1` exists (KDE, sway, Hyprland, river), never on GNOME.
- GNOME: no layer-shell and no tray. Ship the XWayland fallback, tell users to add an AppIndicator extension, and call always-on-top best effort.
- Global hotkeys: portal only, with a consent dialog per binding. Fall back to clicking the tray icon.
- Flatpak: do not ship in v1. Inside it, updates go through the sandbox.

## Wayland decision

Recorded 17/12/2026: the first Linux preview ships for X11 and XWayland only. Native Wayland is
deferred because the missing capabilities are protocol limits, not code to write: the pointer
position is hidden, global click-through needs `zwlr_layer_shell_v1`, hotkeys need the portal with
a consent dialog, and a background app cannot raise another app without an activation token. GNOME
and KDE Wayland sessions already reach the X11 path through XWayland.

If native Wayland is taken up later it starts from the reduced scope listed under Recommendation
above (no cursor following, whole-surface click-through except under `zwlr_layer_shell_v1`, portal
hotkeys, no Flatpak in v1) and needs a real compositor to validate it. Revisit after the X11
preview has been run on a real desktop.

## What each platform can do

A footnote marked unverified is prior knowledge, not a tested result.

| Capability | macOS | X11 | Wayland |
|---|---|---|---|
| Always on top | yes | yes | partly [1] |
| Transparent window | yes | partly [2] | yes |
| Click-through | partly [3] | yes | partly [1] |
| Follow cursor, global pointer | yes | yes | no [4] |
| Global mouse-button state | partly [5] | yes | no [4] |
| Global hotkeys | yes | yes | partly [6] |
| Tray icon | yes | yes | partly [7] |
| Launch at login | yes [8] | yes | yes |
| Multiple displays and DPI | yes | partly [9] | partly [10] |
| Above fullscreen apps and Spaces | partly [11] | yes | partly [12] |
| URL scheme, focus another app | yes | yes | partly [13] |

- [1] Wayland: only with `zwlr_layer_shell_v1` (`Layer::Overlay`). GNOME has no layer-shell, falls back to XWayland, and otherwise reports `placement`, `always_on_top` and `click_through` as unsupported.
- [2] X11: needs a compositing manager, else the window is black or the alpha tears.
- [3] macOS: whole window only, through `setIgnoresMouseEvents`. Per-element regions are unverified.
- [4] No global pointer or button protocol. Rune knows only the last position seen on its own surfaces.
- [5] macOS: `NSEvent` global monitors need Accessibility, while `CGEventSource.buttonState` needs none. Which works is unverified.
- [6] Wayland: `org.freedesktop.portal.GlobalShortcuts` only, a consent dialog per binding, and support varies by desktop.
- [7] Wayland: StatusNotifierItem needs a tray host (KDE, waybar, most bars). GNOME needs an extension.
- [8] macOS 13+ with a real `.app` bundle. An unbundled binary reports `NotFound`.
- [9] X11: exact only where displays share a scale, so mixed 100%/125% desktops misplace rects.
- [10] Wayland: fractional scaling is compositor-side, and Rune notes that GNOME at 125% differs from winit's integer scale.
- [11] macOS: a non-activating `NSPanel`, but floating above a fullscreen app depends on `collectionBehavior`. Unverified.
- [12] Wayland: `Layer::Overlay` is documented as above fullscreen. Whether each compositor honours that is unverified.
- [13] Wayland: needs an `xdg_activation_v1` token, and a background app usually cannot raise itself. Unverified.

## What has to change in the code

| Capability | Where (file:line) | Difficulty |
|---|---|---|
| Topmost, with a 2 s re-raise | `crates/t3pet-platform/src/win32.rs:185`, `:205`, `crates/t3pet-platform/src/linux.rs:232`, `crates/t3pet-app/src/backend.rs:220` | macOS medium (`reassert_topmost` is still the stub), X11 written (`reassert_topmost` restacks own override-redirect overlay windows above viewable foreign windows; not yet run on a desktop), Wayland hard |
| Click-through regions | `crates/t3pet-app/src/main.rs:450`, `crates/t3pet-ui/src/overlay.rs:541` | easy-medium, app side unchanged |
| Transparent background | `crates/t3pet-app/src/main.rs:441` | easy on all three |
| Cursor position | `crates/t3pet-platform/src/win32.rs:42`, `crates/t3pet-platform/src/macos.rs:98`, `crates/t3pet-platform/src/linux.rs:152`, `crates/t3pet-app/src/backend.rs:223` | macOS and X11 written, not yet run on a desktop; Wayland impossible |
| Global mouse-button state | `crates/t3pet-platform/src/win32.rs:160`, `crates/t3pet-platform/src/macos.rs:109`, `crates/t3pet-platform/src/linux.rs:167`, `crates/t3pet-app/src/backend.rs:228` | macOS written, not yet run on a Mac (permission unverified); X11 written, not yet run on a desktop; Wayland hard |
| Monitor list and work areas | `crates/t3pet-platform/src/win32.rs:67`, `crates/t3pet-platform/src/macos.rs:83`, `crates/t3pet-platform/src/linux.rs:142`, `crates/t3pet-app/src/pet.rs:509` | macOS and X11 written, not yet run on a desktop; X11 scale is 1.0; medium |
| Foreground window rect | `crates/t3pet-platform/src/win32.rs:51`, `crates/t3pet-platform/src/macos.rs:120`, `crates/t3pet-platform/src/linux.rs:182`, `crates/t3pet-app/src/pet.rs:41` | macOS and X11 written (EWMH active window with frame extents), not yet run on a desktop; hard on Wayland |
| Global hotkeys | `crates/t3pet-app/src/main.rs:122`, `:575` | easy-medium, registration unverified |
| Tray icon and menu | `crates/t3pet-platform/src/tray.rs:12` (Windows), `crates/t3pet-app/src/tray.rs:46` (macOS and Linux, Rune Tray), `crates/t3pet-app/src/main.rs:539` | macOS and Linux written via Rune Tray (StatusNotifierItem over D-Bus on Linux), not yet run on a real desktop (`tray-icon`/`muda` unused there); medium |
| Single instance | `crates/t3pet-platform/src/single_instance.rs:165`, `crates/t3pet-platform/src/single_instance_unix.rs` | macOS and Linux lock file and Unix socket written, not yet run on a real desktop |
| Launch at login | `crates/t3pet-app/src/settings_window.rs:359` | easy-medium |
| App data folder | `crates/t3pet-app/src/main.rs:612` (Windows), `:622` (macOS), `:633` (Linux), `crates/t3pet-app/src/preview.rs` | macOS (`HOME`-derived) and Linux (`$XDG_CONFIG_HOME/t3-pet` or `~/.config/t3-pet`) written, not yet run on a desktop; the preview harness accepts `HOME` on macOS and Linux |
| Paired-token cipher (DPAPI) | `crates/t3pet-platform/src/win32.rs:464`, `crates/t3pet-platform/src/macos.rs:600`, `crates/t3pet-app/src/cipher.rs` (Linux), `crates/t3pet-app/src/main.rs:367` | macOS Keychain-backed cipher with forget-on-unpair written, not yet run on a Mac; Linux Secret Service cipher via Rune credentials with async forget-on-unpair written, not yet run on a desktop; easy-medium |
| Theme and reduced motion | `crates/t3pet-platform/src/win32.rs:433`, `:444`, `crates/t3pet-platform/src/macos.rs:174`, `:186`, `crates/t3pet-app/src/appearance.rs` | macOS written, not yet run on a Mac; Linux follows the XDG Settings portal through Rune's `desktop_setting` in `crates/t3pet-app/src/appearance.rs`, not yet run on a real desktop (no portal answer means light and no reduced motion); easy |
| Self-update install dir | `crates/t3pet-app/src/update.rs:55` | medium on macOS, not started |
| Icon, subsystem, app id | `crates/t3pet-app/build.rs:20`, `crates/t3pet-app/src/main.rs:25`, `:262`, `scripts/release/make-macos-app.sh`, `scripts/release/make-linux-tarball.sh`, `scripts/release/make-linux-deb.sh`, `scripts/release/make-linux-appimage.sh` | trivial; macOS bundle Info.plist and ad-hoc signing come from the macOS script, the Linux preview tarball, `.deb` and AppImage come from the Linux scripts, `build.rs` writes the `.ico` on Windows and hicolor PNGs (`build/icons/hicolor/<size>x<size>/apps/t3-pet.png`) on Linux, `set_app_user_model_id` stays a no-op on macOS and Linux |

## Smallest steps to a Mac build

1. Done: `portable-validation.yml` runs on `macos-latest` and `ubuntu-24.04` (`cargo check` for the portable crates and the app crate, plus `cargo test`). On macOS only it then runs `cargo build --locked --release -p t3pet-app` and `bash scripts/release/make-macos-app.sh`, which assembles, ad-hoc signs and zips a real `.app` bundle, uploaded as the `t3-pet-preview-macos` workflow artifact for 14 days.
2. Done in code: `crates/t3pet-platform/src/macos.rs` implements the names the app imports (display list, cursor, mouse buttons, foreground rect, theme, reduced motion, `open_url`, `open_protocol_app`, Keychain cipher, tray icon sheet); `lend_foreground`, `reassert_topmost` and `set_app_user_model_id` still come from the stub. Not yet run on a Mac.
3. Done: `NativeDisplayId` is chosen per OS (`crates/t3pet-app/src/main.rs:258`), with no hard-coded `NativeDisplayId::Windows` left; `update.rs` already compiles away. The `windows_subsystem` attribute at `crates/t3pet-app/src/main.rs:25` is still in place and untested on a Mac.
4. Done: `data_dir()` is per OS, `~/Library/Application Support/t3-pet` on macOS (`crates/t3pet-app/src/main.rs:622`), and the preview harness accepts `HOME` only on macOS/Linux (`crates/t3pet-app/src/preview.rs:27`).
5. Remaining: run the bundle on a real Mac — `--snap` first, then the overlay at a fixed `Rect` placement — then signing, notarisation and macOS self-update.

Steps 1 to 4 are in the tree and compile on CI; none has been run on a Mac yet. Step 5 is what remains.

## Smallest steps to a Linux preview

1. Done in code: `crates/t3pet-platform/src/linux.rs` implements X11 monitors and work areas (scale fixed at 1.0), `cursor_pos`, `mouse_buttons_down`, EWMH `foreground_rect`, `reassert_topmost` (restacks own override-redirect overlay windows above viewable foreign windows), and `open_url`/`open_protocol_app` via `xdg-open`; `crates/t3pet-platform/src/single_instance_unix.rs` implements the lock file and Unix socket; `crates/t3pet-app/src/tray.rs` (with `crates/t3pet-platform/src/tray_icon.rs`) uses Rune Tray, a StatusNotifierItem over D-Bus; `crates/t3pet-app/src/cipher.rs` keeps the pairing token in the Secret Service via Rune credentials and forgets it asynchronously on unpair; `crates/t3pet-app/src/appearance.rs` follows dark theme and reduced motion through the XDG Settings portal via Rune's `desktop_setting` (no portal answer means light and no reduced motion); `data_dir()` is `$XDG_CONFIG_HOME/t3-pet` or `~/.config/t3-pet` and the preview harness accepts `HOME` (`crates/t3pet-app/src/preview.rs`). All but pairing, the portal and several displays has run on a virtual X11 desktop; none on a real one.
2. Still stubs on Linux: only the Windows-only no-ops `lend_foreground` and `set_app_user_model_id` (from `crates/t3pet-platform/src/stub.rs`). Wayland is not implemented beyond X11/XWayland.
3. Done: on `ubuntu-24.04`, `portable-validation.yml` runs `cargo build --locked --release -p t3pet-app`, `bash scripts/release/make-linux-tarball.sh`, then checks that `dist/t3pet-app-linux-*.tar.gz` exists and contains the binary and `LICENSE`; it then runs `bash scripts/release/make-linux-deb.sh` and checks that `dist/t3-pet_*.deb` has `Package: t3-pet` and contains `usr/bin/t3pet-app`, `usr/share/applications/t3-pet.desktop` and hicolor `apps/t3-pet.png` icons; it then downloads `appimagetool` into `$RUNNER_TEMP`, runs `bash scripts/release/make-linux-appimage.sh` with `APPIMAGETOOL` and `APPIMAGE_EXTRACT_AND_RUN=1`, checks that `dist/t3-pet-*.AppImage` exists and extracts it to confirm `squashfs-root/AppRun`, `squashfs-root/t3-pet.desktop` and `squashfs-root/usr/bin/t3pet-app`. The three files are uploaded as the `t3-pet-preview-linux` workflow artifact for 14 days; nothing is signed.
4. Remaining: run the preview tarball, `.deb` or AppImage on a real X11 desktop (`--snap` first, then the overlay). The `.deb` and AppImage are built and checked on CI but not yet installed or run on a real desktop. Wayland: see the decision above.

## Cost and packaging

- Apple Developer Program: 99 USD/year. Signing needs a Developer ID Application certificate, an App Store Connect API key, hardened runtime and entitlements, and a Mac, so a macOS CI runner. `cargo-packager`'s own signing options are unverified.
- Linux: AppImage fits `self_update` best, and Rune's login item prefers `$APPIMAGE`, so autostart survives reboots. `.deb` is the second artefact and updates belong to `apt`.
- Flatpak is not a `cargo-packager` target. Its sandbox also restricts autostart (Background portal) and global hotkeys (portal only).
- `cargo-packager` offers `.app`, `.dmg`, AppImage, `.deb`, pacman and NSIS. The repo ships NSIS only today (`crates/t3pet-app/Cargo.toml:45`).
- The preview `.app` bundle is assembled by `scripts/release/make-macos-app.sh`, not `cargo-packager`: it copies the release binary into `dist/t3-pet.app/Contents/MacOS/t3pet-app`, writes `Info.plist` (`LSUIElement`, no Dock icon, minimum macOS 11.0) and `PkgInfo`, ad-hoc signs with `codesign --sign -`, verifies, and zips with `ditto` as `dist/t3pet-app-macos.zip`. No icon yet (no `.icns` asset on this branch). Signing and notarisation with a Developer ID are still to do.
- The Linux preview tarball is assembled by `scripts/release/make-linux-tarball.sh`, not `cargo-packager`: it copies the release binary to `dist/t3pet-app-linux-<arch>/t3pet-app`, copies `LICENSE`, adds a short `README-linux-preview.txt`, and writes `dist/t3pet-app-linux-<arch>.tar.gz`. It is an unsigned preview. On `ubuntu-latest`, portable-validation builds, checks and uploads the archive.
- The Linux preview `.deb` is assembled by `scripts/release/make-linux-deb.sh`, not `cargo-packager`: it copies the release binary to `usr/bin/t3pet-app`, writes `DEBIAN/control` (depends on `libc6` at the version the binary needs, the linked libraries, the X11 libraries winit opens at run time, and Vulkan or EGL), a `usr/share/applications/t3-pet.desktop` desktop entry, `usr/share/doc/t3-pet/copyright` from `LICENSE`, and the hicolor PNG icons that `crates/t3pet-app/build.rs` writes into `build/icons/hicolor/<size>x<size>/apps/t3-pet.png` on Linux, then builds `dist/t3-pet_<version>_<deb-arch>.deb` with `dpkg-deb`. It is unsigned and has not been installed or run on a real desktop. On `ubuntu-latest`, portable-validation builds, checks and uploads the `.deb`.
- The Linux preview AppImage is assembled by `scripts/release/make-linux-appimage.sh`, not `cargo-packager`: it stages `dist/t3-pet.AppDir` with `usr/bin/t3pet-app`, an `AppRun` relative symlink to it, a `t3-pet.desktop` (`Exec=t3pet-app`) at the root and in `usr/share/applications`, `t3-pet.png` at the root copied from the 256x256 icon, every hicolor icon under `usr/share/icons/hicolor/<size>x<size>/apps/`, and `usr/share/doc/t3-pet/copyright` from `LICENSE`, then runs `appimagetool --no-appstream` to write `dist/t3-pet-<version>-<appimage-arch>.AppImage` (`x86_64` or `aarch64` only). `appimagetool` is supplied through `APPIMAGETOOL` and downloaded at CI time, not vendored. It is unsigned and has not been run on a real desktop; at runtime the AppImage needs FUSE, or `--appimage-extract-and-run` (or `APPIMAGE_EXTRACT_AND_RUN=1`) where FUSE is unavailable. On `ubuntu-latest`, portable-validation downloads `appimagetool`, builds the AppImage, checks it by extracting it, and uploads it.
- `self_update` has GitHub, GitLab, Gitea, Gitee and S3 backends, and verifies `.zip` and `.tar.gz` with zipsign. On macOS, replace the whole bundle: swapping files inside `Contents/MacOS` leaves stale resources and breaks the signature.
- `rune bundle` is planned, not shipped (#6141). Do not depend on it.

## Not known yet

One bullet each; test on a Mac or Linux box before relying on them.

Rune:
- The macOS `NativeDisplayId` variant, and whether Rune enumerates displays itself.
- Which Rune feature replaces `windows-system-material` (`Cargo.toml:27`) on macOS and Linux.
- How `OverlayInput::Regions` is implemented, and whether the macOS and Linux backends honour it.
- What `OverlayLevel::AboveOverlays` maps to on each OS.
- Which API Rune uses for global keys, and which permissions that triggers.
- What `rune::set_login_item` does on macOS and Linux, and whether it needs a bundle.
- The `tray-icon` 0.28 and `muda` 0.22 backends: Linux GTK/GLib needs, and the macOS main-thread rule.

T3 Code and the pet:
- T3 Code's data path on macOS and Linux. `~/.t3/userdata` is a Windows observation, and macOS may use `~/Library/Application Support`.
- Whether `t3code://` is registered on macOS and Linux, by which installer, and whether a second launch focuses the running app.
- `self_update` replacing a file inside a signed `.app`, and whether the bundle must be re-signed.
- macOS permissions for the pet's global reads: cursor position, mouse-button state and key monitoring.
- `cargo-packager`'s macOS signing configuration.

Linux dependencies:
- Whether the tray (Rune Tray / StatusNotifierItem) needs GTK, libappindicator or a StatusNotifier host at runtime, and which.
- Whether the Wayland, X11, XCB and Vulkan headers are needed at build time; CI installs `libssl-dev`, `pkg-config` and `libxkbcommon-dev`.

Platform behaviour:
- Whether the macOS panel floats above a fullscreen app, which depends on `collectionBehavior`.
- Whether focusing another app from the pet is refused without Accessibility on macOS.
- Whether macOS needs no privacy permission at all for this feature set. This is unverified as a general OS statement.
- Whether some X11 window managers restack override-redirect windows oddly.
- Whether the Linux X11 implementation works end to end on a real desktop: monitor work areas, cursor and mouse-button reads, EWMH foreground rect, `xdg-open` launch, Rune Tray icon and Secret Service pairing.
- X11 URL scheme handling and focusing another app. There is no permission model, but it is untested.
- Wayland feasibility overall. The judgement comes from the protocol surface, not from running anything.
- Whether `Layer::Overlay` floats above fullscreen apps on KDE and GNOME.
- Whether `xdg_activation_v1` lets a background Wayland app raise itself.
- Whether a Wayland compositor can run headless on GitHub runners for automated overlay tests.
