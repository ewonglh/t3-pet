//! This machine's T3 Code environment id: a one-line text file in T3's user data folder.
//!
//! Only that file is opened. Nothing else in the folder is read, listed or logged (it also holds
//! T3's secrets).

use std::io::Read;
use std::path::{Path, PathBuf};

/// Longest read; the id is one short line.
const MAX_BYTES: u64 = 4096;

/// `~/.t3/userdata/environment-id`, or `T3_ENVIRONMENT_ID_FILE` when that is set.
pub fn environment_id_path() -> PathBuf {
    match std::env::var_os("T3_ENVIRONMENT_ID_FILE") {
        Some(path) => PathBuf::from(path),
        None => crate::userdata_dir().join("environment-id"),
    }
}

/// The id in `path`, or `None` when the file is missing, unreadable or empty.
pub fn read_environment_id_from(path: impl AsRef<Path>) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    let first = text.lines().next()?.trim();
    (!first.is_empty()).then(|| first.to_owned())
}

/// The id for this machine, read from [`environment_id_path`].
pub fn read_environment_id() -> Option<String> {
    read_environment_id_from(environment_id_path())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "t3pet-env-{name}-{}-{nanos}.txt",
            std::process::id()
        ))
    }

    #[test]
    fn reads_the_first_line_trimmed() {
        let file = temp_file("ok");
        std::fs::write(&file, "  2f1c9d4e  \r\nsecond line\n").unwrap();
        assert_eq!(read_environment_id_from(&file).as_deref(), Some("2f1c9d4e"));
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn a_missing_or_empty_file_is_none() {
        let missing = temp_file("missing");
        assert_eq!(read_environment_id_from(&missing), None);

        let empty = temp_file("empty");
        std::fs::write(&empty, " \r\n").unwrap();
        assert_eq!(read_environment_id_from(&empty), None);
        let _ = std::fs::remove_file(empty);
    }
}
