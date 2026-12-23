//! A small append-only log with one rotation and a size cap.
//!
//! Lines carry no user content and no user paths: error classes, codes and counts only.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// A file is rotated once it passes this size, so the log never takes more than twice it.
const ROTATE_AT: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

/// One log file, `<name>.log`, rotated to `<name>.1.log`.
#[derive(Debug)]
pub struct Log {
    path: PathBuf,
    rotated: PathBuf,
    /// `None` when the file could not be opened: logging must never stop the dock.
    file: Mutex<Option<File>>,
}

impl Log {
    /// Opens `<dir>\<name>.log` for appending, creating `dir` if needed. A log that cannot be
    /// opened drops its lines.
    #[must_use]
    pub fn open(dir: &Path, name: &str) -> Self {
        let path = dir.join(format!("{name}.log"));
        let rotated = dir.join(format!("{name}.1.log"));
        let file = std::fs::create_dir_all(dir)
            .ok()
            .and_then(|()| append(&path));
        Self {
            path,
            rotated,
            file: Mutex::new(file),
        }
    }

    /// A log that drops every line, for tests and for when there is no data folder.
    #[must_use]
    pub fn discard() -> Self {
        Self {
            path: PathBuf::new(),
            rotated: PathBuf::new(),
            file: Mutex::new(None),
        }
    }

    pub fn write(&self, level: Level, message: fmt::Arguments<'_>) {
        let Ok(mut guard) = self.file.lock() else {
            return;
        };
        let Some(file) = guard.as_mut() else {
            return;
        };
        let line = format!(
            "{} {:5} [{}] {message}\n",
            timestamp(SystemTime::now()),
            level.as_str(),
            std::process::id()
        );
        // A failed write is dropped: there is nowhere better to report it.
        let _ = file.write_all(line.as_bytes());
        if file.metadata().is_ok_and(|meta| meta.len() >= ROTATE_AT) {
            *guard = None;
            let _ = std::fs::rename(&self.path, &self.rotated);
            *guard = append(&self.path);
        }
    }

    pub fn info(&self, message: fmt::Arguments<'_>) {
        self.write(Level::Info, message);
    }

    pub fn warn(&self, message: fmt::Arguments<'_>) {
        self.write(Level::Warn, message);
    }

    pub fn error(&self, message: fmt::Arguments<'_>) {
        self.write(Level::Error, message);
    }
}

fn append(path: &Path) -> Option<File> {
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// `YYYY-MM-DDTHH:MM:SSZ` in UTC.
fn timestamp(now: SystemTime) -> String {
    let seconds = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::TempDir;
    use std::time::Duration;

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            timestamp(UNIX_EPOCH + Duration::from_secs(1_766_257_445)),
            "2025-12-20T19:04:05Z"
        );
        // A leap day.
        assert_eq!(
            timestamp(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00Z"
        );
    }

    #[test]
    fn appends_lines() {
        let dir = TempDir::new();
        let log = Log::open(&dir.0, "test");
        log.info(format_args!("one"));
        log.error(format_args!("two {}", 2));
        let text = std::fs::read_to_string(dir.0.join("test.log")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("one") && lines[0].contains("INFO"));
        assert!(lines[1].ends_with("two 2") && lines[1].contains("ERROR"));
    }

    #[test]
    fn rotates_once_past_the_limit_and_keeps_one_old_file() {
        let dir = TempDir::new();
        let log = Log::open(&dir.0, "test");
        let long = "x".repeat(10_000);
        for _ in 0..250 {
            log.info(format_args!("{long}"));
        }
        let current = std::fs::metadata(dir.0.join("test.log")).unwrap().len();
        let old = std::fs::metadata(dir.0.join("test.1.log")).unwrap().len();
        assert!(current < ROTATE_AT);
        assert!((ROTATE_AT..ROTATE_AT + 20_000).contains(&old));
    }

    #[test]
    fn a_discarded_log_accepts_lines() {
        Log::discard().warn(format_args!("dropped"));
    }
}
