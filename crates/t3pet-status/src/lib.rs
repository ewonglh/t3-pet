//! Reads T3's state.
//!
//! All knowledge of T3's internals lives here: every table, column and file name stays in this
//! crate, behind [`StatusSource`], so a change in a T3 update is a one-crate fix. Nothing outside
//! imports anything else from here.
//!
//! **T3 data is read-only.** Databases are opened with
//! [`OpenFlags::SQLITE_OPEN_READ_ONLY`], and only the two files T3 owns are named:
//! `~/.t3/userdata/statev2.sqlite` and `~/.t3/userdata/environment-id`. Nothing else under
//! `~/.t3/userdata` (especially `secrets`) is read, listed or logged.
//!
//! Phase 0 fixes the shape only: no table is queried yet.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use t3pet_core::PetState;

/// A change worth waking the overlay for. One enum keeps the interface small: the UI reacts to
/// events rather than reading T3 itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusEvent {
    /// The pet's visible state changed.
    Activity { state: PetState },
    /// A thread's run finished, so a card may be added to the stack.
    RunCompleted { thread_id: String, title: String },
    /// T3 switched between live and offline mode.
    Mode { live: bool },
}

/// The two files this crate may read, resolved from a home directory so tests never touch a real
/// profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct T3Paths {
    pub state_db: PathBuf,
    pub environment_id: PathBuf,
}

impl T3Paths {
    /// `~/.t3/userdata/statev2.sqlite` and `~/.t3/userdata/environment-id` under `home`.
    pub fn under(home: impl AsRef<Path>) -> Self {
        let userdata = home.as_ref().join(".t3").join("userdata");
        Self {
            state_db: userdata.join("statev2.sqlite"),
            environment_id: userdata.join("environment-id"),
        }
    }

    /// Whether both files exist, so a caller can fall back to the offline source quietly.
    pub fn present(&self) -> bool {
        self.state_db.is_file() && self.environment_id.is_file()
    }
}

/// A T3 environment id, which thread links embed. Kept as its own type so it cannot be confused
/// with a thread id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EnvironmentId(pub String);

/// Opens a T3 database read-only. Writes to `~/.t3` are never allowed, so this is the only way
/// this crate opens one.
pub fn open_read_only(path: impl AsRef<Path>) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

/// One poll of T3: returns what changed since the last poll. A source owns its connection and
/// its cursor; the renderer only consumes events.
pub trait StatusSource {
    fn poll(&mut self) -> Vec<StatusEvent>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_db() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "t3pet-status-{}-{nanos}.sqlite",
            std::process::id()
        ))
    }

    #[test]
    fn paths_sit_under_dot_t3_userdata() {
        let paths = T3Paths::under("C:/Users/Example");
        assert!(paths.state_db.ends_with("statev2.sqlite"));
        assert!(paths.environment_id.ends_with("environment-id"));
        assert!(paths.state_db.parent().unwrap().ends_with("userdata"));
        assert_eq!(
            paths
                .state_db
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_str(),
            Some(".t3")
        );
    }

    #[test]
    fn only_the_two_named_files_are_ever_addressed() {
        let paths = T3Paths::under("/home/example");
        let text = format!("{paths:?}");
        assert!(
            !text.contains("secrets"),
            "never address the secrets folder: {text}"
        );
    }

    #[test]
    fn a_read_only_connection_reads_but_never_writes() {
        let path = temp_db();
        {
            let writer = rusqlite::Connection::open(&path).unwrap();
            writer
                .execute_batch(
                    "create table thread (id text primary key); insert into thread values ('t1');",
                )
                .unwrap();
        }

        let reader = open_read_only(&path).unwrap();
        let count: i64 = reader
            .query_row("select count(*) from thread", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        assert!(
            reader
                .execute("insert into thread values ('t2')", [])
                .is_err(),
            "read-only connections must reject writes"
        );

        drop(reader);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_database_is_an_error_not_a_new_file() {
        let missing = temp_db().with_extension("missing.sqlite");
        assert!(open_read_only(&missing).is_err());
        assert!(
            !missing.exists(),
            "read-only open must not create a database"
        );
    }
}
