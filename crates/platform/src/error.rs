use std::fmt;

use windows::Win32::Foundation::D2DERR_RECREATE_TARGET;
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET};
use windows::core::HRESULT;

/// A failed Windows call: what was being done and the code Windows returned.
///
/// The message never contains user data, so it can go to the log as it is.
#[derive(Debug, Clone, thiserror::Error)]
pub struct Error {
    action: &'static str,
    code: i32,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn new(action: &'static str, error: &windows::core::Error) -> Self {
        Self {
            action,
            code: error.code().0,
        }
    }

    pub(crate) fn from_code(action: &'static str, code: HRESULT) -> Self {
        Self {
            action,
            code: code.0,
        }
    }

    /// The last Win32 error of this thread, for calls that report failure through it.
    pub(crate) fn last(action: &'static str) -> Self {
        Self::new(action, &windows::core::Error::from_thread())
    }

    #[must_use]
    pub fn action(&self) -> &'static str {
        self.action
    }

    /// The `HRESULT` Windows returned.
    #[must_use]
    pub fn code(&self) -> i32 {
        self.code
    }

    /// Whether the GPU device behind a drawing or composition call is gone and everything made
    /// on it has to be created again.
    #[must_use]
    pub fn is_device_lost(&self) -> bool {
        [
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_DEVICE_RESET,
            D2DERR_RECREATE_TARGET,
        ]
        .iter()
        .any(|code| code.0 == self.code)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The code as unsigned hex is how HRESULTs are written in Microsoft's documentation.
        write!(f, "{} failed (0x{:08X})", self.action, self.code as u32)
    }
}

/// Attaches an action to a `windows` result.
pub(crate) trait Context<T> {
    fn context(self, action: &'static str) -> Result<T>;
}

impl<T> Context<T> for windows::core::Result<T> {
    fn context(self, action: &'static str) -> Result<T> {
        self.map_err(|error| Error::new(action, &error))
    }
}
