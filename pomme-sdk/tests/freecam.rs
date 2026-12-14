use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use pomme_mods::{
    Hook, KeyState, ModHost, ModInput, ModStorage, ModView, SettingError, SettingValue, discover,
};
use tempfile::TempDir;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/freecam");
const TARGET_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/mod-examples");
const SPEED: f64 = 2.0;

fn built_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| {
        let status = Command::new(env!("CARGO"))
            .args(["build", "--release", "--target", "wasm32-wasip2"])
            .current_dir(EXAMPLE)
            .env("CARGO_TARGET_DIR", TARGET_DIR)
            .status()
            .expect("cargo runs");
        assert!(
            status.success(),
            "the freecam example builds for wasm32-wasip2"
        );
        Path::new(TARGET_DIR).join("wasm32-wasip2/release/freecam.wasm")
    })
}

struct Installed {
    dir: TempDir,
    host: ModHost,
}

fn storage(dir: &TempDir) -> ModStorage {
    ModStorage::new(dir.path().join("mod-data"), dir.path().join("config"))
}

fn load(dir: &TempDir) -> ModHost {
    let discovery = discover(&dir.path().join("mods"));
    assert!(discovery.failures.is_empty(), "{:?}", discovery.failures);
    ModHost::new(discovery.mods, &storage(dir))
}

fn install() -> Installed {
    let dir = TempDir::new().expect("temp dir");
    let package = dir.path().join("mods/freecam");
    fs::create_dir_all(&package).expect("package dir");
    fs::copy(built_wasm(), package.join("mod.wasm")).expect("copy wasm");
    fs::copy(
        Path::new(EXAMPLE).join("pomme.mod.json"),
        package.join("pomme.mod.json"),
    )
    .expect("copy manifest");
    let host = load(&dir);
    Installed { dir, host }
}

fn set_speed(host: &mut ModHost, speed: f64) {
    host.set_setting("freecam", "speed", SettingValue::Float(speed))
        .expect("speed is in range");
}

fn view() -> ModView {
    ModView {
        x: 10.0,
        y: 64.0,
        z: -5.0,
        yaw: 90.0,
        pitch: 10.0,
        fov: 70.0,
    }
}

fn input() -> ModInput {
    ModInput::default()
}

fn toggled(host: &mut ModHost) {
    host.sync_keys(|_, _| KeyState {
        held: true,
        just_pressed: true,
        clicks: 1,
    });
    host.filter_input(&mut input());
    host.sync_keys(|_, _| KeyState::default());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn declared_hooks_are_loaded() {
    let installed = install();
    assert!(installed.host.wants(Hook::BuildView));
    assert!(installed.host.wants(Hook::FilterInput));
    assert!(!installed.host.wants(Hook::Hud));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_manifest_keybind_and_setting_are_known_without_running_the_mod() {
    let installed = install();
    let keys: Vec<_> = installed
        .host
        .keybinds()
        .map(|(mod_id, key)| (mod_id, key.id.as_str(), key.default.as_deref()))
        .collect();
    assert_eq!(keys, [("freecam", "toggle", Some("F6"))]);
    let entry = installed.host.entries().next().expect("one mod");
    assert_eq!(entry.settings.get("speed"), Some(&SettingValue::Float(0.5)));
    assert_eq!(entry.settings.decls().len(), 1);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_speed_setting_is_read_from_the_host_and_follows_changes() {
    let mut installed = install();
    installed.host.build_view(&mut view());
    toggled(&mut installed.host);
    let mut step = ModInput {
        forward: true,
        ..input()
    };
    installed.host.filter_input(&mut step);
    let mut moved = view();
    installed.host.build_view(&mut moved);
    let yaw = f64::from(view().yaw).to_radians();
    assert_eq!(moved.x, view().x - yaw.sin() * 0.5);

    set_speed(&mut installed.host, SPEED);
    let mut step = ModInput {
        forward: true,
        ..input()
    };
    installed.host.filter_input(&mut step);
    installed.host.build_view(&mut moved);
    assert_eq!(moved.x, view().x - yaw.sin() * (0.5 + SPEED));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_changed_speed_is_saved_and_read_back_after_a_restart() {
    let mut installed = install();
    set_speed(&mut installed.host, SPEED);
    assert!(installed.dir.path().join("config/freecam.json").is_file());
    let mut restarted = load(&installed.dir);
    restarted.build_view(&mut view());
    toggled(&mut restarted);
    let mut step = ModInput {
        forward: true,
        ..input()
    };
    restarted.filter_input(&mut step);
    let mut moved = view();
    restarted.build_view(&mut moved);
    let yaw = f64::from(view().yaw).to_radians();
    assert_eq!(moved.x, view().x - yaw.sin() * SPEED);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_speed_outside_the_manifest_range_is_refused() {
    let mut installed = install();
    for speed in [0.0, 11.0, f64::NAN] {
        let result = installed
            .host
            .set_setting("freecam", "speed", SettingValue::Float(speed));
        assert!(
            matches!(result, Err(SettingError::Invalid { .. })),
            "{speed}"
        );
    }
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn build_view_is_untouched_until_toggled_then_follows_the_camera() {
    let mut installed = install();
    set_speed(&mut installed.host, SPEED);
    let mut before = view();
    installed.host.build_view(&mut before);
    assert_eq!(before, view());

    toggled(&mut installed.host);
    let mut forward = ModInput {
        forward: true,
        look_yaw: 0.0,
        ..input()
    };
    installed.host.filter_input(&mut forward);
    let mut moved = ModView {
        x: 99.0,
        y: 99.0,
        z: 99.0,
        yaw: 0.0,
        pitch: 0.0,
        ..view()
    };
    installed.host.build_view(&mut moved);
    let yaw = f64::from(view().yaw).to_radians();
    assert_eq!(moved.x, view().x - yaw.sin() * SPEED);
    assert_eq!(moved.z, view().z + yaw.cos() * SPEED);
    assert_eq!(
        (moved.y, moved.yaw, moved.pitch, moved.fov),
        (64.0, 90.0, 10.0, 70.0)
    );

    toggled(&mut installed.host);
    let mut back = view();
    installed.host.build_view(&mut back);
    assert_eq!(back, view());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn filter_input_swallows_movement_and_look_only_while_active() {
    let mut installed = install();
    let mut idle = ModInput {
        forward: true,
        look_yaw: 3.0,
        look_pitch: 1.0,
        ..input()
    };
    installed.host.build_view(&mut view());
    installed.host.filter_input(&mut idle);
    assert!(idle.forward && idle.look_yaw == 3.0);

    toggled(&mut installed.host);
    let mut held = ModInput {
        forward: true,
        sprint: true,
        look_yaw: 3.0,
        look_pitch: 1.0,
        ..input()
    };
    installed.host.filter_input(&mut held);
    assert_eq!(held, input());
    let mut turned = view();
    installed.host.build_view(&mut turned);
    assert_eq!((turned.yaw, turned.pitch), (93.0, 11.0));
}
