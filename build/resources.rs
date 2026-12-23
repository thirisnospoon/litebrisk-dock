//! What every executable of the product embeds: its manifest, the icon and version info.
//! Included by the build scripts of the crates that make one.

use std::path::PathBuf;

/// Embeds them in the package's binaries. `description` is what Task Manager and the file's
/// properties call the program, `file` its file name. The manifest is `app.manifest` next to
/// the package's `Cargo.toml`.
pub(crate) fn embed(description: &str, file: &str) {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=../../build/resources.rs");
    println!("cargo:rerun-if-changed=../../build/version.rc");
    println!("cargo:rerun-if-changed=../../assets/litebrisk-dock.ico");
    if variable("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let package = PathBuf::from(variable("CARGO_MANIFEST_DIR"));
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        package.join("app.manifest").display()
    );

    let version = variable("CARGO_PKG_VERSION");
    let mut numbers: Vec<String> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|part| part.parse::<u16>().unwrap_or(0).to_string())
        .collect();
    numbers.resize(4, "0".into());
    let icon = package.join("../../assets/litebrisk-dock.ico");
    let script = std::fs::read_to_string("../../build/version.rc")
        .expect("version.rc is part of the repository")
        .replace("@NUMBERS@", &numbers.join(","))
        .replace("@VERSION@", &version)
        .replace("@DESCRIPTION@", description)
        .replace("@FILE@", file)
        .replace("@ICON@", &icon.display().to_string().replace('\\', "/"));
    let out = PathBuf::from(variable("OUT_DIR")).join("version.rc");
    std::fs::write(&out, script).expect("OUT_DIR is writable");
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_required()
        .expect("the resource compiler of the Windows SDK runs");
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("cargo sets {name}"))
}
