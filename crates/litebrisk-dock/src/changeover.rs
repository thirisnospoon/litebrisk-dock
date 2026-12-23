//! What the supervisor, a dock and its successor say to each other when one dock takes over from
//! another (ADR 0014). They may be of different versions, so none of this can change.

use std::time::Duration;

use platform::window::{self, WindowRef};

use crate::product;

/// The dock asks the supervisor to start a successor.
pub(crate) const CHANGE: usize = 1;
/// The successor asks the dock to let go of everything but its picture and the screen edge.
const YIELD: usize = 2;
/// The successor shows and asks the dock to leave.
const LEAVE: usize = 3;

/// The exit code of a dock that left to its successor.
pub(crate) const EXIT_REPLACED: u8 = 4;

/// How long the supervisor gives a successor to take over.
pub(crate) const LIMIT: Duration = Duration::from_secs(15);

/// What a successor asks of the dock before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Request {
    Yield,
    Leave,
}

impl Request {
    pub(crate) fn from_number(what: usize) -> Option<Self> {
        match what {
            YIELD => Some(Self::Yield),
            LEAVE => Some(Self::Leave),
            _ => None,
        }
    }

    /// Has the other dock do it. `false` when there is none or it does not answer.
    pub(crate) fn send(self, own: WindowRef) -> bool {
        let what = match self {
            Self::Yield => YIELD,
            Self::Leave => LEAVE,
        };
        window::ask(product::DOCK_CLASS, what, Some(own))
    }
}

/// Asks the supervisor for a successor. `false` when there is no supervisor.
pub(crate) fn begin() -> bool {
    window::ask(product::SESSION_CLASS, CHANGE, None)
}
