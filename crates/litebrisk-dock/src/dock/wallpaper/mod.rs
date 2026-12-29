//! The living wallpaper (ADR 0033): a thread that knows which picture is due, and the process
//! that draws them.

mod draw;
mod forecasts;
mod keeper;
mod plan;
mod preview;
mod sharpen;
mod timing;

pub(crate) use draw::{WALLPAPER, run};
pub(super) use keeper::{Keeper, News, Wanted};
pub(super) use preview::LANDSCAPES;
