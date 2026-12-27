//! Loads an SDK example, built for wasm32-wasip2, into a fresh profile for the
//! client tests that run a real mod.

use std::path::Path;

use pomme_mods::{ModHost, ModStorage, SettingValue, discover};

/// The example `name` loaded into a temporary profile with `settings` set.
pub fn loaded(name: &str, settings: &[(&str, &str)]) -> (tempfile::TempDir, ModHost) {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pomme-sdk/examples");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/mod-examples/client");
    let status = std::process::Command::new(env!("CARGO"))
        .args(["build", "--release", "--target", "wasm32-wasip2"])
        .current_dir(examples.join(name))
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .expect("cargo runs");
    assert!(status.success(), "the {name} example builds");
    let dir = tempfile::tempdir().expect("temp dir");
    let package = dir.path().join("mods").join(name);
    std::fs::create_dir_all(&package).expect("package dir");
    std::fs::copy(
        target.join(format!("wasm32-wasip2/release/{name}.wasm")),
        package.join("mod.wasm"),
    )
    .expect("wasm");
    std::fs::copy(
        examples.join(name).join("pomme.mod.json"),
        package.join("pomme.mod.json"),
    )
    .expect("manifest");
    let discovery = discover(&dir.path().join("mods"));
    let storage = ModStorage::new(dir.path().join("mod-data"), dir.path().join("config"));
    let mut host = ModHost::new(discovery.mods, &storage);
    for (key, value) in settings {
        host.set_setting(name, key, SettingValue::Choice((*value).to_owned()))
            .expect("setting");
    }
    (dir, host)
}
