//! The pieces of a message loop that sleeps while nothing happens.
//!
//! The caller owns the loop: block in [`wait`] while idle, and while something animates call
//! [`pump`], draw one frame, and [`wait_for_frame`].

use std::time::Duration;

use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, TranslateMessage, WM_QUIT,
    WaitMessage,
};

/// Whether the loop goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// [`quit`] was called with this code.
    Quit(i32),
}

/// Dispatches every message already queued for this thread, without waiting.
pub fn pump() -> Flow {
    let mut message = MSG::default();
    // SAFETY: `message` is a valid out pointer; a null window takes all of this thread's
    // messages.
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        if message.message == WM_QUIT {
            return Flow::Quit(message.wParam.0 as i32);
        }
        // SAFETY: `message` was filled by PeekMessageW. The result only says whether a
        // character message was produced.
        let _ = unsafe { TranslateMessage(&message) };
        // SAFETY: as above; the window procedure's result is meaningless to the loop.
        unsafe { DispatchMessageW(&message) };
    }
    Flow::Continue
}

/// Sleeps until a message arrives, then dispatches all queued ones.
pub fn wait() -> Flow {
    // SAFETY: no arguments. A failure returns at once, and `pump` then finds nothing; the
    // caller's loop comes back here, so the worst case is one extra turn.
    let _ = unsafe { WaitMessage() };
    pump()
}

/// Sleeps until the compositor's next frame, or `limit` at most.
///
/// Messages that arrive meanwhile wait for the next [`pump`], at most one frame later.
pub fn wait_for_frame(limit: Duration) {
    let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: no handles are passed; the call only waits.
    let _ = unsafe { DCompositionWaitForCompositorClock(None, limit) };
}

/// Ends the loop: the next [`pump`] or [`wait`] returns [`Flow::Quit`] with `code`.
pub fn quit(code: i32) {
    // SAFETY: posts WM_QUIT to this thread's queue; no preconditions.
    unsafe { PostQuitMessage(code) };
}
