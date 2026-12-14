use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use pomme_mods::{ModHost, ModStorage, discover};
use tempfile::TempDir;

const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples");
const TARGET_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/mod-examples");

static BUILDING: Mutex<()> = Mutex::new(());

/// Builds an example for wasm32-wasip2 with `features`, each set into its own
/// target folder, and returns the wasm.
pub fn build(example: &str, features: &str) -> PathBuf {
    let _one_build_at_a_time = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    let target = Path::new(TARGET_DIR).join(format!("{example}-{features}"));
    let status = Command::new(env!("CARGO"))
        .args(["build", "--release", "--target", "wasm32-wasip2"])
        .args(if features.is_empty() {
            vec![]
        } else {
            vec!["--features", features]
        })
        .current_dir(Path::new(EXAMPLES).join(example))
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .expect("cargo runs");
    assert!(status.success(), "the {example} example builds");
    target.join(format!("wasm32-wasip2/release/{example}.wasm"))
}

pub struct Installed {
    pub dir: TempDir,
    pub host: ModHost,
}

fn storage(dir: &TempDir) -> ModStorage {
    ModStorage::new(dir.path().join("mod-data"), dir.path().join("config"))
}

pub fn load(dir: &TempDir) -> ModHost {
    let discovery = discover(&dir.path().join("mods"));
    assert!(discovery.failures.is_empty(), "{:?}", discovery.failures);
    ModHost::new(discovery.mods, &storage(dir))
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("asset dir");
    for entry in fs::read_dir(from).expect("read assets") {
        let entry = entry.expect("asset entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy asset");
        }
    }
}

/// Puts a built example, with its manifest and assets, in a fresh profile and
/// loads it.
pub fn install(example: &str, wasm: &Path) -> Installed {
    install_all(&[(example, wasm)])
}

/// Puts several built examples in one fresh profile and loads them together.
pub fn install_all(examples: &[(&str, &Path)]) -> Installed {
    let dir = TempDir::new().expect("temp dir");
    for (example, wasm) in examples {
        put(&dir, example, wasm);
    }
    let host = load(&dir);
    Installed { dir, host }
}

fn put(dir: &TempDir, example: &str, wasm: &Path) {
    let package = dir.path().join("mods").join(example);
    fs::create_dir_all(&package).expect("package dir");
    fs::copy(wasm, package.join("mod.wasm")).expect("copy wasm");
    fs::copy(
        Path::new(EXAMPLES).join(example).join("pomme.mod.json"),
        package.join("pomme.mod.json"),
    )
    .expect("copy manifest");
    for folder in ["assets", "blocks"] {
        let source = Path::new(EXAMPLES).join(example).join(folder);
        if source.is_dir() {
            copy_dir(&source, &package.join(folder));
        }
    }
}
