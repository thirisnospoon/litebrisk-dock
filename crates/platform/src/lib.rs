//! Windows services the rest of the workspace needs, behind types that own what they open.
//!
//! Every `unsafe` block in the workspace lives in this crate, and nothing outside it sees a
//! Windows type. The modules know nothing about docks, so other tools can be built on them.

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "Windows API calls; each block states why it is sound"
    )
)]

#[cfg(not(windows))]
compile_error!("this crate wraps Windows APIs and builds for Windows only");

mod error;
mod geometry;
mod handle;

pub mod appbar;
pub mod apps;
pub mod autostart;
pub mod brightness;
pub mod clipboard;
pub mod clock;
pub mod compose;
pub mod dialog;
pub mod drop_files;
pub mod event_loop;
pub mod files;
pub mod fullscreen;
pub mod hash;
pub mod http;
pub mod input;
pub mod install;
pub mod jump_list;
pub mod monitor;
pub mod network;
pub mod power;
pub mod process;
pub mod recent_files;
pub mod recycle_bin;
pub mod session;
pub mod shell;
pub mod signal;
pub mod signature;
pub mod sound;
pub mod taken_keys;
pub mod taskband;
pub mod taskbar;
pub mod text;
pub mod thumbnail;
pub mod tray;
pub mod window;

pub use error::{Error, Result};
pub use geometry::{PointPx, RectPx};
