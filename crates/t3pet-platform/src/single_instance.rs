//! One running copy. A named mutex decides who runs; a named event lets a second launch ask the
//! copy already running to come forward.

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
}
