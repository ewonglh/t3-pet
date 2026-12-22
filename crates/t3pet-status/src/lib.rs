//! Reads T3's state.
//!
//! All knowledge of T3's internals lives here: every table, column and file name stays in this
//! crate, so a change in a T3 update is a one-crate fix. [`SqliteStatusPoller`] is the default
//! entry point, and the optional [`live::LiveStatusSource`] follows the same runs over T3 Code's
//! own WebSocket. Both emit [`StatusEvent`]s, so the app consumes one interface.
//!
//! **T3 data is read-only.** Databases are opened with [`OpenFlags::SQLITE_OPEN_READ_ONLY`] and
//! `PRAGMA query_only`, and only the two files T3 owns are named: `~/.t3/userdata/statev2.sqlite`
//! and `~/.t3/userdata/environment-id`. Nothing else under `~/.t3/userdata` (especially `secrets`)
//! is read, listed or logged. The live source's pairing token is stored by the app, beside
//! `settings.json`, never under `~/.t3`.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

mod environment;
mod fallback;
pub mod live;
mod pairing;
mod poller;
mod queries;
pub mod token;

pub use environment::{environment_id_path, read_environment_id, read_environment_id_from};
pub use fallback::{
    FallbackStatusSource, LiveInfo, LivePhase, RunDeduper, prefer_live, with_thought,
};
pub use live::{
    FollowUp, HttpExchanger, LiveConfig, LiveError, LiveStatusSource, WebSocketTransport,
};
pub use pairing::{
    Pairing, PairingError, PairingStore, pair_error, pair_with, server_from_input, token_from_input,
};
pub use poller::{CommandKind, CommandOutcome, SourceMode, SqliteStatusPoller, StatusEvent};
pub use queries::{ActivityStatus, LOOKBACK_MS, Queries, RECENT_MS, asleep_set, format_iso};
pub use token::{Cipher, TOKEN_FILE, TokenStore};

/// `~/.t3/userdata`, the only folder this crate reads from.
pub(crate) fn userdata_dir() -> PathBuf {
    std::env::home_dir()
        .unwrap_or_default()
        .join(".t3")
        .join("userdata")
}

/// `~/.t3/userdata/statev2.sqlite`, or `T3_STATE_DB` when that is set.
pub fn default_state_db() -> PathBuf {
    match std::env::var_os("T3_STATE_DB") {
        Some(path) => PathBuf::from(path),
        None => userdata_dir().join("statev2.sqlite"),
    }
}

/// Opens a T3 database read-only. Writes to `~/.t3` are never allowed, so this is the only way
/// this crate opens one.
pub fn open_read_only(path: impl AsRef<Path>) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // query_only is belt and braces on top of the read-only flag; the timeout keeps a poll from
    // failing while T3 is mid-write; the 64 MB page cache took a poll from ~73 ms to ~15 ms (#177).
    conn.execute_batch(
        "PRAGMA query_only = ON; PRAGMA busy_timeout = 250; PRAGMA cache_size = -65536;",
    )?;
    Ok(conn)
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
    fn the_default_state_db_sits_under_dot_t3_userdata() {
        let path = default_state_db();
        assert!(path.ends_with("statev2.sqlite"));
        assert!(path.parent().unwrap().ends_with("userdata"));
        assert_eq!(
            userdata_dir().file_name().unwrap().to_str(),
            Some("userdata")
        );
        assert_eq!(
            userdata_dir()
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
        let paths = [default_state_db(), environment_id_path()];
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
