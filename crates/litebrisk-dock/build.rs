//! Embeds the manifest (per-monitor DPI awareness, long paths, no elevation), the icon and
//! version info.

#[path = "../../build/resources.rs"]
mod resources;

fn main() {
    resources::embed("Litebrisk Dock", "litebrisk-dock.exe");
}
