//! The product's names, and the data folder and log they lead to.

pub(crate) use ::product::*;
use store::{DataDir, Log};

/// The data folder and a log named `log_name` in it. Without a data folder there is nothing
/// to log to, and the log drops its lines.
pub(crate) fn open(log_name: &str) -> (Option<DataDir>, Log) {
    match DataDir::locate(DATA_VARIABLE, DATA_FOLDER) {
        Ok(data) => {
            let log = Log::open(&data.logs(), log_name);
            (Some(data), log)
        }
        Err(_) => (None, Log::discard()),
    }
}
