//! Compiles the shaders of every landscape and packs them into one file: compiling them takes
//! the compiler seconds, and unpacked they are as large as the rest of the dock.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use platform::compression::{Method, pack};

/// As `Scene` counts them.
const SCENES: usize = 9;
/// As `Pass` counts them.
const PASSES: [&str; 3] = ["heights", "shape", "light"];

fn main() {
    println!("cargo:rerun-if-changed=shaders");
    println!("cargo:rerun-if-env-changed=FXC");
    let out = PathBuf::from(variable("OUT_DIR"));
    let compiler = compiler();
    let next = AtomicUsize::new(0);
    let compiled = Mutex::new(vec![Vec::new(); SCENES * PASSES.len()]);
    thread::scope(|scope| {
        let threads = thread::available_parallelism().map_or(1, usize::from);
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= SCENES * PASSES.len() {
                        return;
                    }
                    let code = compile(&compiler, &out, index);
                    compiled.lock().expect("no thread has panicked")[index] = code;
                }
            });
        }
    });

    let compiled = compiled.into_inner().expect("no thread has panicked");
    let packed = pack(&compiled.concat(), Method::Small).expect("Windows packs bytes");
    fs::write(out.join("shaders.bin"), packed).expect("OUT_DIR is writable");
    let sizes: Vec<usize> = compiled.iter().map(Vec::len).collect();
    // Only the light is not part of a shape.
    let shapes: Vec<u32> = compiled
        .chunks(PASSES.len())
        .map(|scene| stamp(&scene[..2].concat()))
        .collect();
    let table = format!(
        "const SIZES: [usize; {}] = {sizes:?};\n\
         /// Of the code that makes each scene's shape: another code makes another shape.\n\
         pub(crate) const SHAPES: [u32; {SCENES}] = {shapes:?};\n",
        SCENES * PASSES.len()
    );
    fs::write(out.join("sizes.rs"), table).expect("OUT_DIR is writable");
}

/// FNV-1a.
fn stamp(code: &[u8]) -> u32 {
    code.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

fn compile(compiler: &Path, out: &Path, index: usize) -> Vec<u8> {
    let (scene, pass) = (index / PASSES.len(), PASSES[index % PASSES.len()]);
    let file = out.join(format!("{pass}{scene}.cso"));
    let done = Command::new(compiler)
        .args(["/nologo", "/T", "cs_5_0", "/E", "main", "/O3"])
        .args(["/Qstrip_reflect", "/Qstrip_debug", "/D"])
        .arg(format!("SCENE={scene}"))
        .arg("/Fo")
        .arg(&file)
        .arg(format!("shaders/{pass}.hlsl"))
        .output()
        .expect("the shader compiler runs");
    assert!(
        done.status.success(),
        "{pass}.hlsl, scene {scene}:\n{}",
        String::from_utf8_lossy(&done.stderr)
    );
    fs::read(&file).expect("the compiler wrote its result")
}

/// The newest `fxc.exe` of the Windows SDK, which the resource compiler needs as well. `FXC`
/// names another.
fn compiler() -> PathBuf {
    if let Some(named) = std::env::var_os("FXC") {
        return named.into();
    }
    let kits = PathBuf::from(variable("ProgramFiles(x86)")).join("Windows Kits/10/bin");
    let mut found: Vec<PathBuf> = fs::read_dir(kits)
        .into_iter()
        .flatten()
        .flatten()
        .map(|version| version.path().join("x64/fxc.exe"))
        .filter(|path| path.is_file())
        .collect();
    found.sort();
    found
        .pop()
        .expect("fxc.exe of the Windows SDK is installed, or FXC names it")
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is set"))
}
