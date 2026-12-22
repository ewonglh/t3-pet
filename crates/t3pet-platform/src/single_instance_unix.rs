//! Unix (macOS and Linux) single-instance: a lock file in the app's data directory decides who
//! runs, and a Unix domain socket in the per-user runtime or temporary directory lets a later
//! launch ask the copy already running to come forward.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::InstanceNames;
use crate::stub::fnv1a;

/// How long a later launch keeps retrying the wake socket: the copy holding the lock may still
/// be setting the socket up.
const WAKE_RETRY_LIMIT: Duration = Duration::from_millis(500);

/// The pause between wake retries.
const WAKE_RETRY_PAUSE: Duration = Duration::from_millis(20);

/// How long the watcher waits between polls of its non-blocking listener; the stop flag is
/// checked at least this often, and `Drop` unparks it sooner.
const WATCH_POLL: Duration = Duration::from_millis(50);

/// The longest wake-socket path (in bytes) this code will pick; macOS's `sun_path` holds 104
/// bytes including the trailing NUL and Linux's 108, so this stays well inside both.
const SUN_PATH_BUDGET: usize = 95;

/// The first copy's claim on the app: nothing else runs while it is alive.
pub struct SingleInstance {
    /// The locked file; the OS releases the lock when the handle closes. The file itself stays
    /// behind so the next launch can lock it again.
    _lock: File,
    /// The wake socket this copy bound, removed when the guard drops.
    socket: Option<PathBuf>,
    stop: Arc<AtomicBool>,
    watcher: Option<JoinHandle<()>>,
}

impl SingleInstance {
    /// Takes the single-instance lock for `names` in `data_dir`, or returns `None` when another
    /// copy already holds it, after asking that copy to come forward.
    ///
    /// `on_second_instance` runs on a small watcher thread, once per later launch, for as long
    /// as the returned value is alive. The wake socket is best effort: when it cannot be set up
    /// the lock is still held and `Some` is returned, because the lock is what keeps a second
    /// copy out.
    ///
    /// A lock file that cannot be opened or locked is treated as "already running", the same
    /// fail-closed rule as the Windows mutex: two pets are worse than none.
    pub fn acquire_with(
        names: &InstanceNames,
        data_dir: &Path,
        on_second_instance: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let socket_path = wake_socket_path(names, data_dir);
        let lock = open_lock(&lock_path(names, data_dir))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                wake(&socket_path);
                return None;
            }
            Err(_) => return None,
        }

        // Holding the lock means no live copy owns the wake socket, so anything at that path was
        // left behind by a copy that is gone and can be removed before binding.
        let _ = fs::remove_file(&socket_path);
        let stop = Arc::new(AtomicBool::new(false));
        let mut socket = None;
        let watcher = match bind_listener(&socket_path) {
            Some(listener) => {
                let stop_for_watcher = Arc::clone(&stop);
                let spawned = thread::Builder::new()
                    .name("single-instance".to_owned())
                    .spawn(move || watch(listener, stop_for_watcher, on_second_instance));
                match spawned {
                    Ok(handle) => {
                        socket = Some(socket_path.clone());
                        Some(handle)
                    }
                    Err(_) => {
                        let _ = fs::remove_file(&socket_path);
                        None
                    }
                }
            }
            // A failed wake setup must not make the app think another copy is running: the lock
            // alone still keeps duplicates out.
            None => None,
        };

        Some(Self {
            _lock: lock,
            socket,
            stop,
            watcher,
        })
    }
}

/// The lock file for `names` in the app's data directory; unique per lock name, so a preview and
/// the real pet never share one.
fn lock_path(names: &InstanceNames, data_dir: &Path) -> PathBuf {
    data_dir.join(format!("{}.lock", names.mutex))
}

/// Whether the wake socket at `path` fits inside the `sun_path` budget.
fn socket_path_fits(path: &Path) -> bool {
    path.as_os_str().len() <= SUN_PATH_BUDGET
}

/// The wake socket's file name: both the wake name and the data directory are hashed into a
/// short name, so production, previews and profiles with different data directories get
/// distinct sockets even in a shared temporary directory.
fn wake_socket_file_name(names: &InstanceNames, data_dir: &Path) -> String {
    format!(
        "t3pet-{:016x}-{:016x}.sock",
        fnv1a(names.wake.as_bytes()),
        fnv1a(data_dir.as_os_str().as_bytes())
    )
}

/// Picks the wake socket path: the per-user runtime directory when it is given and the path
/// fits `sun_path`, otherwise the temporary directory. When even the temporary directory's path
/// does not fit, it is returned anyway and the bind is left to fail gracefully.
fn choose_wake_socket_path(
    runtime_dir: Option<&Path>,
    temp_dir: &Path,
    file_name: &str,
) -> PathBuf {
    if let Some(runtime) = runtime_dir {
        let candidate = runtime.join(file_name);
        if socket_path_fits(&candidate) {
            return candidate;
        }
    }
    temp_dir.join(file_name)
}

/// `XDG_RUNTIME_DIR` when it holds an absolute path: the per-user runtime directory Linux sets.
/// macOS leaves it unset.
fn runtime_dir_from(value: Option<&OsStr>) -> Option<PathBuf> {
    let path = PathBuf::from(value?);
    path.is_absolute().then_some(path)
}

/// The per-user runtime directory, when set to an absolute path.
fn runtime_dir() -> Option<PathBuf> {
    runtime_dir_from(std::env::var_os("XDG_RUNTIME_DIR").as_deref())
}

/// The wake socket for `names` and `data_dir`: a short hashed name in the per-user runtime
/// directory (or the temporary directory), so it stays inside the `sun_path` limit even when
/// the data directory is long.
fn wake_socket_path(names: &InstanceNames, data_dir: &Path) -> PathBuf {
    choose_wake_socket_path(
        runtime_dir().as_deref(),
        &std::env::temp_dir(),
        &wake_socket_file_name(names, data_dir),
    )
}

/// Opens, creating if needed, the file the lock is taken on. `None` when it cannot be opened,
/// which the caller treats as "already running".
fn open_lock(path: &Path) -> Option<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .ok()
}

/// Binds the wake socket and keeps it owner-only. `None` when the socket cannot be bound or
/// configured; the caller treats that as "wake unavailable", not as "another copy is running".
fn bind_listener(socket_path: &Path) -> Option<UnixListener> {
    let listener = UnixListener::bind(socket_path).ok()?;
    // The socket only means "come forward", but only this user has any business connecting.
    let _ = fs::set_permissions(socket_path, fs::Permissions::from_mode(0o600));
    if listener.set_nonblocking(true).is_err() {
        let _ = fs::remove_file(socket_path);
        return None;
    }
    Some(listener)
}

/// Asks the copy holding the lock to come forward. Best effort: the other copy may still be
/// binding its socket, so retry briefly, and a socket that never answers is not an error.
fn wake(socket_path: &Path) {
    let deadline = Instant::now() + WAKE_RETRY_LIMIT;
    loop {
        if UnixStream::connect(socket_path).is_ok() {
            return;
        }
        if Instant::now() >= deadline {
            return;
        }
        thread::sleep(WAKE_RETRY_PAUSE);
    }
}

fn watch(listener: UnixListener, stop: Arc<AtomicBool>, on_second_instance: impl Fn()) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            // A later launch connected: the connection itself is the whole message.
            Ok((_stream, _peer)) => on_second_instance(),
            // WouldBlock between launches, and any other accept error: wait briefly before
            // looking again, so the watcher neither spins nor gives up on wake.
            Err(_) => thread::park_timeout(WATCH_POLL),
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(watcher) = self.watcher.take() {
            watcher.thread().unpark();
            let _ = watcher.join();
        }
        if let Some(socket) = self.socket.take() {
            let _ = fs::remove_file(socket);
        }
        // `_lock` closes after this, releasing the lock; the file stays for the next launch.
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    use super::*;

    /// A private, empty data directory for one test, removed at the end of it.
    fn unique_dir(role: &str) -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "t3pet-si-test-{}-{count}-{role}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Lock and wake names no other test in this process uses, so tests can run in parallel.
    fn unique_names(role: &str) -> InstanceNames {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let prefix = format!("dev.t3.pet.test.{}.{count}.{role}", std::process::id());
        InstanceNames {
            mutex: format!("{prefix}.single-instance"),
            wake: format!("{prefix}.wake"),
        }
    }

    #[test]
    fn a_second_copy_finds_the_first_and_wakes_it() {
        let dir = unique_dir("wake");
        let names = unique_names("wake");
        let (woken, heard) = mpsc::channel();
        let first = SingleInstance::acquire_with(&names, &dir, move || {
            let _ = woken.send(());
        })
        .expect("the first copy takes the lock");

        // A second launch cannot have the lock, and the first is told at once.
        let second = SingleInstance::acquire_with(&names, &dir, || {});
        assert!(second.is_none(), "a second copy cannot take the lock");
        heard
            .recv_timeout(Duration::from_secs(5))
            .expect("the first copy is woken by the second launch");

        drop(first);
        // With the first gone, the lock is free again.
        let third = SingleInstance::acquire_with(&names, &dir, || {});
        assert!(
            third.is_some(),
            "the lock should be free once its owner is dropped"
        );
        drop(third);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropping_the_owner_stops_the_watcher_and_removes_the_socket() {
        let dir = unique_dir("drop");
        let names = unique_names("drop");
        let socket = wake_socket_path(&names, &dir);
        let (woken, heard) = mpsc::channel();
        let first = SingleInstance::acquire_with(&names, &dir, move || {
            let _ = woken.send(());
        })
        .unwrap();
        assert!(socket.exists(), "the first copy binds its wake socket");

        let started = Instant::now();
        drop(first);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "drop must not hang on the watcher"
        );
        assert!(
            !socket.exists(),
            "the wake socket is removed with the guard"
        );
        // The watcher thread has exited and dropped the callback, so the channel disconnects
        // rather than merely timing out.
        assert!(matches!(
            heard.recv_timeout(Duration::from_millis(200)),
            Err(RecvTimeoutError::Disconnected)
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn separate_names_and_directories_neither_block_nor_wake_each_other() {
        let dir_a = unique_dir("separate-a");
        let dir_b = unique_dir("separate-b");
        let names_a = unique_names("separate-a");
        let names_b = unique_names("separate-b");
        let names_c = unique_names("separate-c");
        let (woken_a, heard_a) = mpsc::channel();
        let (woken_c, heard_c) = mpsc::channel();
        let first = SingleInstance::acquire_with(&names_a, &dir_a, move || {
            let _ = woken_a.send(());
        })
        .unwrap();

        // Another name in the same directory takes its own lock file and socket.
        let sibling = SingleInstance::acquire_with(&names_b, &dir_a, || {});
        assert!(sibling.is_some(), "a different name must not be blocked");

        // Another name in another directory runs alongside as well.
        let elsewhere = SingleInstance::acquire_with(&names_c, &dir_b, move || {
            let _ = woken_c.send(());
        });
        assert!(elsewhere.is_some(), "a separate profile runs alongside");

        // A second launch of that profile finds it, not either of the others.
        assert!(SingleInstance::acquire_with(&names_c, &dir_b, || {}).is_none());
        heard_c
            .recv_timeout(Duration::from_secs(5))
            .expect("the second profile is woken by its own second launch");
        assert!(
            matches!(
                heard_a.recv_timeout(Duration::from_millis(200)),
                Err(RecvTimeoutError::Timeout)
            ),
            "a separate profile must not wake the first copy"
        );

        drop(elsewhere);
        drop(sibling);
        drop(first);
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn a_stale_socket_file_is_replaced() {
        let dir = unique_dir("stale");
        let names = unique_names("stale");
        let socket = wake_socket_path(&names, &dir);
        fs::write(&socket, b"left behind by a copy that is gone").unwrap();

        let (woken, heard) = mpsc::channel();
        let first = SingleInstance::acquire_with(&names, &dir, move || {
            let _ = woken.send(());
        })
        .expect("the lock is taken even when a stale socket file is in the way");

        assert!(SingleInstance::acquire_with(&names, &dir, || {}).is_none());
        heard
            .recv_timeout(Duration::from_secs(5))
            .expect("the fresh socket wakes the first copy");

        drop(first);
        assert!(
            !socket.exists(),
            "the wake socket is removed with the guard"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_wake_socket_still_holds_the_lock() {
        let dir = unique_dir("no-socket");
        let names = unique_names("no-socket");
        let socket = wake_socket_path(&names, &dir);
        // A directory where the socket should go: the stale unlink cannot remove it and the
        // bind fails.
        fs::create_dir_all(&socket).unwrap();

        let first = SingleInstance::acquire_with(&names, &dir, || {})
            .expect("the lock is held even when the wake socket cannot be bound");
        assert!(
            SingleInstance::acquire_with(&names, &dir, || {}).is_none(),
            "the lock alone still keeps a second copy out"
        );

        drop(first);
        let _ = fs::remove_dir_all(&socket);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn socket_file_names_differ_for_distinct_wake_names_and_data_directories() {
        let names_a = unique_names("path-a");
        let names_b = unique_names("path-b");
        let dir_a = Path::new("/home/alice/.local/share/t3pet");
        let dir_b = Path::new("/home/bob/.local/share/t3pet");

        let name = wake_socket_file_name(&names_a, dir_a);
        assert_eq!(
            name,
            wake_socket_file_name(&names_a, dir_a),
            "the same names and data directory map to the same socket"
        );
        assert_ne!(
            name,
            wake_socket_file_name(&names_b, dir_a),
            "a different wake name gets its own socket"
        );
        assert_ne!(
            name,
            wake_socket_file_name(&names_a, dir_b),
            "a different data directory gets its own socket"
        );
        assert_eq!(name.len(), 44, "the hashed name is always short");
        assert!(name.starts_with("t3pet-") && name.ends_with(".sock"));
        assert_ne!(
            wake_socket_path(&names_a, dir_a),
            wake_socket_path(&names_a, dir_b),
            "different data directories map to different socket paths"
        );
    }

    #[test]
    fn wake_socket_prefers_a_runtime_dir_that_fits_and_falls_back_when_too_long() {
        let temp = Path::new("/tmp");
        let file = "t3pet-0123456789abcdef-0123456789abcdef.sock";
        let runtime = Path::new("/run/user/1000");

        assert_eq!(
            choose_wake_socket_path(Some(runtime), temp, file),
            runtime.join(file)
        );
        assert_eq!(choose_wake_socket_path(None, temp, file), temp.join(file));

        // A deeply nested runtime directory pushes the path past the sun_path budget, so the
        // temporary directory is used instead.
        let long_runtime = PathBuf::from(format!("/run/user/1000/{}", "x".repeat(SUN_PATH_BUDGET)));
        assert_eq!(
            choose_wake_socket_path(Some(&long_runtime), temp, file),
            temp.join(file)
        );

        // When even the temporary directory cannot fit, the path comes back anyway and the
        // bind is left to fail gracefully.
        let long_temp = PathBuf::from(format!("/tmp/{}", "y".repeat(SUN_PATH_BUDGET)));
        assert_eq!(
            choose_wake_socket_path(Some(&long_runtime), &long_temp, file),
            long_temp.join(file)
        );
    }

    #[test]
    fn xdg_runtime_dir_must_be_an_absolute_path() {
        assert_eq!(runtime_dir_from(None), None);
        assert_eq!(runtime_dir_from(Some(OsStr::new(""))), None);
        assert_eq!(runtime_dir_from(Some(OsStr::new("run/user/1000"))), None);
        assert_eq!(
            runtime_dir_from(Some(OsStr::new("/run/user/1000"))),
            Some(PathBuf::from("/run/user/1000"))
        );
    }
}
