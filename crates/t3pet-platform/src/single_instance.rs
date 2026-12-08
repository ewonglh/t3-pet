//! One running copy. A named mutex decides who runs; a named event lets a second launch ask the
//! copy already running to come forward.

use std::path::Path;
use std::ptr;
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForMultipleObjects,
};

/// `Local\` keeps both names per logon session, so two users can each run the pet.
const MUTEX_NAME: &str = r"Local\dev.t3.pet.single-instance";
const WAKE_NAME: &str = r"Local\dev.t3.pet.wake";

/// The namespace a native preview takes its lock and wake event from. It sits beside the
/// production names, never on them, so a preview can neither block nor wake the real pet. The
/// root is folded into each name, so two previews with different temporary roots are two pets
/// while a relaunch of the same profile still pets the copy already running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceNames {
    pub mutex: String,
    pub wake: String,
}

impl InstanceNames {
    /// The names every release has used.
    pub fn production() -> Self {
        Self {
            mutex: MUTEX_NAME.to_owned(),
            wake: WAKE_NAME.to_owned(),
        }
    }

    /// A preview's own names, from its validated profile root. The root is hashed, so no path
    /// text reaches the object namespace and the name stays well inside Windows' 260-character
    /// object limit.
    pub fn for_preview_root(root: &Path) -> Self {
        let leaf = root
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| "root".to_owned());
        let tag = format!(
            "{:016x}-{:08x}",
            fnv1a(root.to_string_lossy().to_lowercase().as_bytes()),
            fnv1a(leaf.as_bytes()) as u32
        );
        Self {
            mutex: format!(r"Local\dev.t3.pet.preview.{tag}.single-instance"),
            wake: format!(r"Local\dev.t3.pet.preview.{tag}.wake"),
        }
    }
}

/// FNV-1a, 64-bit: a stable, dependency-free digest. Only ever identifies a namespace here.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The first copy's claim on the app: nothing else runs while it is alive.
pub struct SingleInstance {
    mutex: HANDLE,
    wake: HANDLE,
    stop: HANDLE,
    watcher: Option<JoinHandle<()>>,
}

impl SingleInstance {
    /// Takes the single-instance lock, or returns `None` when another copy already has it, after
    /// waking that copy. `on_second_instance` runs on a small watcher thread, once per later
    /// launch, for as long as the returned value is alive.
    ///
    /// A mutex Windows refuses to create is treated as "already running": two pets are worse than
    /// none.
    pub fn acquire(on_second_instance: impl Fn() + Send + 'static) -> Option<Self> {
        Self::acquire_named(MUTEX_NAME, WAKE_NAME, on_second_instance)
    }

    /// [`Self::acquire`] under an explicit namespace: a preview passes its own names, so it never
    /// touches the production mutex or wake event.
    pub fn acquire_with(
        names: &InstanceNames,
        on_second_instance: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        Self::acquire_named(&names.mutex, &names.wake, on_second_instance)
    }

    fn acquire_named(
        mutex_name: &str,
        wake_name: &str,
        on_second_instance: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let mutex_name = crate::wide(mutex_name);
        // SAFETY: the name is a live NUL-terminated string and the attributes are the default
        // ones; the handle returned is closed in `Drop` or below.
        let mutex = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
        if mutex.is_null() {
            return None;
        }
        // SAFETY: reading the thread's last error is always sound and touches nothing.
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

        let wake_name = crate::wide(wake_name);
        // An auto-reset event: a second launch asks once and the wait consumes the ask.
        // SAFETY: as above; the attributes are the default ones.
        let wake = unsafe { CreateEventW(ptr::null(), 0, 0, wake_name.as_ptr()) };
        if wake.is_null() {
            // SAFETY: `mutex` is ours and nothing else holds it.
            unsafe { CloseHandle(mutex) };
            return None;
        }
        if exists {
            // SAFETY: both handles are ours; the running copy holds the event object itself.
            unsafe {
                SetEvent(wake);
                CloseHandle(wake);
                CloseHandle(mutex);
            }
            return None;
        }

        // A manual-reset event, so a stop that arrives before the watcher wakes is not lost.
        // SAFETY: unnamed, default attributes; the handle is closed in `Drop`.
        let stop = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if stop.is_null() {
            // SAFETY: both handles are ours and unused from here.
            unsafe {
                CloseHandle(wake);
                CloseHandle(mutex);
            }
            return None;
        }

        let wake_handle = wake as usize;
        let stop_handle = stop as usize;
        let watcher = thread::Builder::new()
            .name("single-instance".to_owned())
            .spawn(move || watch(wake_handle, stop_handle, on_second_instance));
        match watcher {
            Ok(watcher) => Some(Self {
                mutex,
                wake,
                stop,
                watcher: Some(watcher),
            }),
            Err(_) => {
                // SAFETY: all three handles are ours and no thread is using them.
                unsafe {
                    CloseHandle(stop);
                    CloseHandle(wake);
                    CloseHandle(mutex);
                }
                None
            }
        }
    }
}

fn watch(wake: usize, stop: usize, on_second_instance: impl Fn()) {
    let events = [wake as HANDLE, stop as HANDLE];
    loop {
        // SAFETY: both handles stay open until `SingleInstance::drop` has joined this thread.
        let hit = unsafe { WaitForMultipleObjects(2, events.as_ptr(), 0, INFINITE) };
        if hit == WAIT_OBJECT_0 {
            // The wake event, signalled by a later launch.
            on_second_instance();
        } else {
            // The stop event from `Drop`, `WAIT_FAILED`, or an abandoned wait: nothing left to
            // watch either way.
            return;
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: `stop` is ours; setting it is what wakes the watcher out of its wait.
        unsafe {
            SetEvent(self.stop);
        }
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        // SAFETY: the watcher has stopped, so nothing else uses these handles.
        unsafe {
            CloseHandle(self.stop);
            CloseHandle(self.wake);
            CloseHandle(self.mutex);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    fn unique(role: &str) -> String {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        format!(
            r"Local\dev.t3.pet.test.{}.{count}.{role}",
            std::process::id()
        )
    }

    #[test]
    fn a_second_copy_finds_the_first_and_wakes_it() {
        let mutex = unique("mutex");
        let wake = unique("wake");
        let (woken, heard) = mpsc::channel();
        let first = SingleInstance::acquire_named(&mutex, &wake, move || {
            let _ = woken.send(());
        })
        .expect("the first copy takes the lock");

        // A second copy cannot have it, and the first is told at once.
        let second = SingleInstance::acquire_named(&mutex, &wake, || {});
        assert!(second.is_none());
        heard
            .recv_timeout(Duration::from_secs(5))
            .expect("the first copy is woken by the second launch");

        drop(first);
        // With the first gone, the lock is free again.
        let third = SingleInstance::acquire_named(&mutex, &wake, || {});
        assert!(
            third.is_some(),
            "the lock should be free once its owner is dropped"
        );
    }

    #[test]
    fn dropping_the_owner_stops_the_watcher() {
        let mutex = unique("mutex");
        let wake = unique("wake");
        let first = SingleInstance::acquire_named(&mutex, &wake, || {}).unwrap();
        drop(first);
        assert!(SingleInstance::acquire_named(&mutex, &wake, || {}).is_some());
    }

    #[test]
    fn a_preview_namespace_is_separate_from_production_and_from_other_previews() {
        let production = InstanceNames::production();
        assert_eq!(production.mutex, r"Local\dev.t3.pet.single-instance");
        assert_eq!(production.wake, r"Local\dev.t3.pet.wake");

        let first = InstanceNames::for_preview_root(Path::new(r"C:\Temp\t3pet-native-preview-a"));
        let same = InstanceNames::for_preview_root(Path::new(r"c:\temp\T3PET-NATIVE-PREVIEW-A"));
        let other = InstanceNames::for_preview_root(Path::new(r"C:\Temp\t3pet-native-preview-b"));
        // Case and separators are not two profiles; a different root is.
        assert_eq!(first.mutex, same.mutex);
        assert_eq!(first.wake, same.wake);
        assert_ne!(first.mutex, other.mutex);
        assert_ne!(first.mutex, production.mutex);
        assert_ne!(first.wake, production.wake);
        assert!(first.mutex.starts_with(r"Local\dev.t3.pet.preview."));
        // The path itself never reaches the object namespace.
        assert!(!first.mutex.contains("temp"));
        assert!(first.mutex.len() < 200 && first.wake.len() < 200);
    }

    #[test]
    fn a_preview_lock_does_not_block_or_wake_the_production_one() {
        let root = std::env::temp_dir().join(format!(
            "t3pet-native-preview-test-{}",
            std::process::id()
        ));
        let preview = InstanceNames::for_preview_root(&root);
        let (woken, heard) = mpsc::channel();
        let production_wake = unique("prod-wake");
        let production_mutex = unique("prod-mutex");
        let production =
            SingleInstance::acquire_named(&production_mutex, &production_wake, move || {
                let _ = woken.send(());
            })
            .unwrap();

        // The preview takes its own lock while production holds its: both run.
        let held = SingleInstance::acquire_with(&preview, || {});
        assert!(held.is_some());
        // A second launch of the same preview finds it, not production.
        assert!(SingleInstance::acquire_with(&preview, || {}).is_none());
        let woken = heard.recv_timeout(Duration::from_millis(300));
        assert!(woken.is_err(), "a preview launch must not wake production");

        drop(held);
        assert!(SingleInstance::acquire_with(&preview, || {}).is_some());
        drop(production);
    }
}
