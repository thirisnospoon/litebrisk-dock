use std::io::{Read, Write};
use std::path::Path;

use crate::{Error, Result};

/// Replaces `path` with `bytes` so that a crash at any point leaves either the old file or the
/// new one, never a mix: write a sibling temporary file, flush it to disk, rename it over.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8], file: &'static str) -> Result<()> {
    let io = |action| {
        move |source| Error::Io {
            action,
            file,
            source,
        }
    };
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = Path::new(&temporary);
    let mut out = std::fs::File::create(temporary).map_err(io("create"))?;
    out.write_all(bytes).map_err(io("write"))?;
    out.sync_all().map_err(io("flush"))?;
    drop(out);
    // On Windows `rename` replaces an existing file (MoveFileExW with REPLACE_EXISTING).
    std::fs::rename(temporary, path).map_err(io("replace"))
}

/// Reads `path` if it exists and is at most `limit` bytes. `Ok(None)` when it does not exist;
/// `Ok(Some(None))` when it is larger than the limit.
pub(crate) fn read_bounded(
    path: &Path,
    limit: u64,
    file: &'static str,
) -> Result<Option<Option<Vec<u8>>>> {
    let input = match std::fs::File::open(path) {
        Ok(input) => input,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(Error::Io {
                action: "open",
                file,
                source,
            });
        }
    };
    let mut bytes = Vec::new();
    // One byte past the limit tells a file at the limit from one over it without trusting the
    // size the file system reports.
    input
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| Error::Io {
            action: "read",
            file,
            source,
        })?;
    if bytes.len() as u64 > limit {
        return Ok(Some(None));
    }
    Ok(Some(Some(bytes)))
}

/// Removes `path`; a file that is already gone is not an error.
pub(crate) fn remove(path: &Path, file: &'static str) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(Error::Io {
            action: "delete",
            file,
            source,
        }),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh empty folder under the system temp folder, removed on drop.
    pub(crate) struct TempDir(pub(crate) PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "store-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::TempDir;
    use super::*;

    #[test]
    fn an_atomic_write_replaces_the_file_and_leaves_no_temporary() {
        let dir = TempDir::new();
        let path = dir.0.join("a.json");
        write_atomic(&path, b"one", "a.json").unwrap();
        write_atomic(&path, b"two", "a.json").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert!(!dir.0.join("a.json.tmp").exists());
    }

    #[test]
    fn a_missing_file_reads_as_none() {
        let dir = TempDir::new();
        assert!(
            read_bounded(&dir.0.join("none"), 10, "none")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_file_over_the_limit_is_refused_and_one_at_it_is_read() {
        let dir = TempDir::new();
        let path = dir.0.join("big");
        std::fs::write(&path, [b'x'; 11]).unwrap();
        assert_eq!(read_bounded(&path, 10, "big").unwrap(), Some(None));
        std::fs::write(&path, [b'x'; 10]).unwrap();
        assert_eq!(
            read_bounded(&path, 10, "big").unwrap(),
            Some(Some(vec![b'x'; 10]))
        );
    }

    #[test]
    fn removing_a_missing_file_is_fine() {
        let dir = TempDir::new();
        remove(&dir.0.join("gone"), "gone").unwrap();
    }
}
