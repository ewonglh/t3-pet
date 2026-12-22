# Testing the macOS and Linux previews

A checklist for someone with a real Mac or Linux desktop (#267). It takes about 15 minutes. What is already covered without one is in `docs/platform-support.md`, "What has been tested".

The previews are unsigned test builds. They do not update themselves.

## Get the build

1. Open the latest passing "Portable validation" run for the pull request on GitHub (you need to be signed in).
2. Under Artifacts, download `t3-pet-preview-macos` or `t3-pet-preview-linux`. They are kept for 14 days.

**macOS** (Apple silicon, macOS 11 or later): unzip the download, then unzip `t3pet-app-macos.zip` inside it, and open the app. macOS will refuse the first time, because the app is not notarised. Go to System Settings, Privacy & Security, and choose Open Anyway.

**Linux** (x86_64, Ubuntu 24.04, Debian 13 or newer, an X11 session or XWayland): use one of the three files.
- `.deb`: `sudo apt install ./t3-pet_*.deb`, then run `t3pet-app`.
- AppImage: `chmod +x t3-pet-*.AppImage`, then run it. Without FUSE, add `--appimage-extract-and-run`.
- Tarball: extract it and run `./t3pet-app`.

GNOME has no tray of its own: install the AppIndicator extension first.

## Write down first

- OS version, and Mac model or Linux distribution.
- Linux: desktop and session type (`echo $XDG_CURRENT_DESKTOP $XDG_SESSION_TYPE`) and graphics card.
- Number of displays and their scaling.
- T3 Code version, and which preview file you used.

## Check

For each line, note pass, fail or not tried. A screenshot helps for a failure, but hide thread titles you would not share.

1. The app starts, and the pet shows with a clear background: no black box.
2. Clicks beside the pet reach the window underneath.
3. The pet stays above other windows. Note what happens over a fullscreen app.
4. The tray or menu-bar icon shows, and its menu opens Settings.
5. Turn on Gravity and "Head and eyes follow the pointer": the pet walks to the pointer.
6. Drag the pet, including to a second display if you have one.
7. With T3 Code installed, a running thread changes the pet, and a finished one gets a card. If nothing appears, note where T3 Code keeps its `userdata` folder.
8. Click the card: T3 Code opens on that thread.
9. Pair with T3 Code from Settings, then quit and reopen: it is still paired. Note any password or Keychain prompt.
10. On a thread you do not mind changing, send a reply from the card, then stop a run.
11. Unpair: the reply and stop buttons go away.
12. Turn on Launch at login, sign out and back in: one pet appears.
13. Start the app a second time: there is still only one pet and one tray icon.
14. Switch the system between light and dark, and turn on reduced motion: the pet follows both.
15. Leave it idle for a minute and note its CPU and memory use.
16. Quit from the tray: the pet and its process are gone within a few seconds.

Note any permission macOS asks for. None is expected, so any prompt is a finding.

## Report

Add a comment to #267 with the details and results. Do not paste pairing codes or tokens.
