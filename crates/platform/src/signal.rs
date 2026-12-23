//! Telling a window that something it shows may have changed, from any thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::window::Waker;

/// Raised by a callback, taken by the window when it wakes. Raised again before that, it does
/// not wake the window twice.
#[derive(Debug, Clone)]
pub struct Signal(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    raised: AtomicBool,
    waker: Waker,
}

impl Signal {
    #[must_use]
    pub fn new(waker: Waker) -> Self {
        Self(Arc::new(Shared {
            raised: AtomicBool::new(false),
            waker,
        }))
    }

    pub fn raise(&self) {
        if !self.0.raised.swap(true, Ordering::AcqRel) {
            self.0.waker.wake();
        }
    }

    /// Whether it was raised since the last call.
    #[must_use]
    pub fn take(&self) -> bool {
        self.0.raised.swap(false, Ordering::AcqRel)
    }
}
