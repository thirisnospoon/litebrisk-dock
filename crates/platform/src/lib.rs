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

pub mod account;
pub mod appbar;
pub mod apps;
pub mod autostart;
pub mod banners;
pub mod bluetooth;
pub mod brightness;
pub mod captions;
pub mod clipboard;
pub mod clock;
pub mod close_keys;
pub mod compose;
pub mod compression;
pub mod compute;
pub mod desktop_fade;
pub mod dialog;
pub mod drop_files;
pub mod event_loop;
pub mod explorer;
pub mod files;
pub mod film;
pub mod flyout;
pub mod fullscreen;
pub mod hash;
pub mod http;
pub mod input;
pub mod install;
pub mod jump_list;
pub mod live_layer;
pub mod load;
pub mod memory;
pub mod menus;
pub mod minimizing;
pub mod monitor;
pub mod network;
pub mod notices;
pub mod opening;
pub mod pictures;
pub mod places;
pub mod power;
pub mod process;
pub mod recent_files;
pub mod recycle_bin;
pub mod screen;
pub mod secrets;
pub mod session;
pub mod shell;
pub mod show_desktop;
pub mod signal;
pub mod signature;
pub mod sound;
pub mod system;
pub mod taken_keys;
pub mod taskband;
pub mod taskbar;
pub mod text;
pub mod thumbnail;
pub mod tray;
pub mod volume_keys;
pub mod wallpaper;
pub mod window;

pub use error::{Error, Result};
pub use geometry::{PointPx, RectPx};
