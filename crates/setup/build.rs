//! Embeds the manifest (no elevation, the common controls that have task dialogs), the icon
//! and version info.

#[path = "../../build/resources.rs"]
mod resources;

fn main() {
    resources::embed("Litebrisk Dock Setup", "litebrisk-dock-setup.exe");
}
