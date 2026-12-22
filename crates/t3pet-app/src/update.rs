//! The self-updater. Only an installed copy checks: one that sits under the packager's per-user
//! install folder, and not when `T3PET_NO_UPDATE=1`. A dev or portable copy shows the notice in
//! About instead of reaching GitHub.
//!
//! The release the updater downloads is a zip named after the target triple, e.g.
//! `t3pet-app-x86_64-pc-windows-msvc.zip`, holding `t3pet-app.exe` at its root. self_update's
//! GitHub backend picks the asset whose name contains the full target (`Release::asset_for`,
//! self_update 1.3). Publish it beside the NSIS installer; the installer is not used for updates.
//!
//! The zip is signed (zipsign, ed25519) when the release is built, and `config()` makes the update
//! refuse any download that does not carry a valid signature from `release-signing.pub` (#238). A
//! swapped or tampered release asset therefore cannot replace the exe, even for someone who can
//! upload to the release. The private key lives only in the `ZIPSIGN_PRIVATE_KEY` repository
//! secret and its owner's backup; see docs/release.md.

use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use t3pet_core::shell::{UpdateState, should_check};

/// The GitHub repo releases are published to. This is this fork's owner, the only repo whose
/// releases are built here; the contributor's fork (`hazye06/t3-pet`) is not a release source.
const REPO_OWNER: &str = "ewonglh";
const REPO_NAME: &str = "t3-pet";
/// The binary inside the release zip, and the file self_update replaces.
const BIN_NAME: &str = "t3pet-app";

/// The public half of the release signing key: 32 raw bytes, made by `zipsign gen-key`'s format.
const VERIFYING_KEY: self_update::VerifyingKey = *include_bytes!("../release-signing.pub");

pub const OFF_DEV: &str = "Updates only run in an installed copy.";
pub const OFF_ENV: &str = "Updates are turned off by T3PET_NO_UPDATE.";

/// A restart asked for from About, carried to `windowed` after the app has quit and released the
/// single-instance lock. Starting the new copy any sooner makes it find the old one and exit.
static RESTART: AtomicBool = AtomicBool::new(false);

/// What About says when updates cannot run, or `None` when they can.
pub fn off_message() -> Option<&'static str> {
    if !should_check(installed(), no_update_env()) {
        return Some(if no_update_env() { OFF_ENV } else { OFF_DEV });
    }
    None
}

fn no_update_env() -> bool {
    std::env::var("T3PET_NO_UPDATE").is_ok_and(|value| value == "1")
}

/// Folder names cargo-packager's per-user NSIS install uses: `T3 Pet` for new installs and
/// `t3-pet` for copies installed before the product name changed. Both count as installed so
/// existing copies keep self-updating.
const INSTALL_DIRS: [&str; 2] = ["T3 Pet", "t3-pet"];

/// Whether this exe is the installed one: `%LOCALAPPDATA%\T3 Pet` (or its legacy `t3-pet`
/// folder), which is where cargo-packager's per-user NSIS install puts it (its `currentUser` mode
/// sets `$INSTDIR = $LOCALAPPDATA\<product name>`). A `target\debug` or `target\release` build is
/// not, so development never updates itself.
fn installed() -> bool {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    std::env::current_exe()
        .ok()
        .is_some_and(|exe| is_installed(&exe, local.as_deref()))
}

/// The path rule on its own, so it can be tested without an install. Windows paths are
/// case-insensitive and accept either separator.
pub fn is_installed(exe: &Path, local_app_data: Option<&Path>) -> bool {
    let Some(local) = local_app_data else {
        return false;
    };
    let normal = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
    let exe = normal(exe);
    INSTALL_DIRS.iter().any(|dir| {
        let root = normal(&local.join(dir));
        let root = root.trim_end_matches('\\');
        exe == root || exe.starts_with(&format!("{root}\\"))
    })
}

/// Checks GitHub for a newer release.
pub fn check() -> UpdateState {
    let checking = UpdateState::checking();
    let updater = match config() {
        Ok(updater) => updater,
        Err(error) => return UpdateState::failed(&checking, &error.to_string()),
    };
    match updater.is_update_available() {
        Ok(Some(release)) => {
            let notes = release.body().map_or(serde_json::Value::Null, |body| {
                serde_json::Value::String(body.to_owned())
            });
            UpdateState::available(release.version(), &notes)
        }
        Ok(None) => UpdateState::none(),
        Err(error) => UpdateState::failed(&checking, &error.to_string()),
    }
}

/// Downloads the offered release and replaces this exe, off the UI thread. self_update exposes
/// no byte progress, so the caller shows an indeterminate state rather than a percentage.
pub fn download(previous: &UpdateState) -> UpdateState {
    let updater = match config() {
        Ok(updater) => updater,
        Err(error) => return UpdateState::failed(previous, &error.to_string()),
    };
    match updater.update() {
        Ok(status) if status.is_updated() => UpdateState::downloaded(previous, status.version()),
        Ok(_) => UpdateState::none(),
        Err(error) => UpdateState::failed(previous, &error.to_string()),
    }
}

fn config() -> self_update::errors::Result<self_update::backends::github::Update> {
    self_update::backends::github::Update::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name(BIN_NAME)
        .current_version(env!("CARGO_PKG_VERSION"))
        .no_confirm(true)
        .show_output(false)
        .verifying_keys([VERIFYING_KEY])
        .build()
}

/// Marks that the app should start itself again once it has quit. `settings_window` then asks
/// the pet to quit; `windowed` spawns the new copy after the single-instance lock is released.
pub fn request_restart() {
    RESTART.store(true, Ordering::SeqCst);
}

pub fn restart_requested() -> bool {
    RESTART.load(Ordering::SeqCst)
}

/// Starts this exe again, detached, with no console of ours and outliving this process.
pub fn spawn_self() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        command.creation_flags(DETACHED_PROCESS);
    }
    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zip with no entries and no signature: the smallest file that is a valid zip.
    const EMPTY_ZIP: [u8; 22] = [
        0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];

    #[test]
    fn the_updater_is_built_with_the_release_key() {
        assert_ne!(
            VERIFYING_KEY, [0u8; 32],
            "the key must not be a placeholder"
        );
        assert!(config().is_ok(), "the updater builds with the key set");
    }

    #[test]
    fn an_unsigned_download_is_refused() {
        let dir = std::env::temp_dir().join(format!("t3pet-sig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip = dir.join("t3pet-app-x86_64-pc-windows-msvc.zip");
        std::fs::write(&zip, EMPTY_ZIP).unwrap();
        let result = self_update::verify_signature(&zip, &[VERIFYING_KEY]);
        std::fs::remove_dir_all(&dir).ok();
        assert!(result.is_err(), "an unsigned zip must not verify");
    }

    #[test]
    fn only_the_per_user_install_folders_count_as_installed() {
        let local = Path::new(r"C:\Users\User\AppData\Local");
        assert!(is_installed(
            Path::new(r"C:\Users\User\AppData\Local\T3 Pet\t3pet-app.exe"),
            Some(local)
        ));
        // A copy installed before the product rename still updates in place.
        assert!(is_installed(
            Path::new(r"C:\Users\User\AppData\Local\t3-pet\t3pet-app.exe"),
            Some(local)
        ));
        // Case and separator do not matter on Windows.
        assert!(is_installed(
            Path::new(r"c:/users/user/appdata/local/T3-PET/t3pet-app.exe"),
            Some(local)
        ));
        assert!(is_installed(
            Path::new(r"c:/users/user/appdata/local/t3 pet/t3pet-app.exe"),
            Some(local)
        ));
        // A dev build, a portable copy and a sibling folder with a shared prefix are not.
        assert!(!is_installed(
            Path::new(r"C:\Users\User\Desktop\t3-pet-rs\target\release\t3pet-app.exe"),
            Some(local)
        ));
        assert!(!is_installed(
            Path::new(r"C:\Users\User\AppData\Local\t3-pet-portable\t3pet-app.exe"),
            Some(local)
        ));
        assert!(!is_installed(
            Path::new(r"C:\Users\User\AppData\Local\T3 Pet portable\t3pet-app.exe"),
            Some(local)
        ));
        assert!(!is_installed(
            Path::new(r"C:\Users\User\AppData\Local\T3 Pet\t3pet-app.exe"),
            None
        ));
    }
}
