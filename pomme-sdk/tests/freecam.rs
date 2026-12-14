use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use pomme_mods::{Hook, ModHost, ModInput, ModStorage, ModView, discover};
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

impl Installed {
    fn data_file(&self) -> PathBuf {
        self.dir.path().join("mod-data/freecam/config.json")
    }
}

fn install(config: Option<&str>) -> Installed {
    let dir = TempDir::new().expect("temp dir");
    let package = dir.path().join("mods/freecam");
    fs::create_dir_all(&package).expect("package dir");
    fs::copy(built_wasm(), package.join("mod.wasm")).expect("copy wasm");
    fs::copy(
        Path::new(EXAMPLE).join("pomme.mod.json"),
        package.join("pomme.mod.json"),
    )
    .expect("copy manifest");
    let storage = ModStorage::new(dir.path().join("mod-data"));
    if let Some(config) = config {
        fs::create_dir_all(storage.data_dir("freecam")).expect("data dir");
        fs::write(storage.data_dir("freecam").join("config.json"), config).expect("seed config");
    }
    let discovery = discover(&dir.path().join("mods"));
    assert!(discovery.failures.is_empty(), "{:?}", discovery.failures);
    let host = ModHost::new(discovery.mods, &storage);
    Installed { dir, host }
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
    let mut chord = ModInput {
        jump: true,
        sneak: true,
        ..input()
    };
    host.filter_input(&mut chord);
    host.filter_input(&mut input());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn declared_hooks_are_loaded() {
    let installed = install(None);
    assert!(installed.host.wants(Hook::BuildView));
    assert!(installed.host.wants(Hook::FilterInput));
    assert!(!installed.host.wants(Hook::Hud));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn register_writes_the_default_config_to_data() {
    let installed = install(None);
    let text = fs::read_to_string(installed.data_file()).expect("config written");
    assert!(text.contains("\"speed\": 0.5"), "{text}");
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn build_view_is_untouched_until_toggled_then_follows_the_camera() {
    let mut installed = install(Some(r#"{"speed": 2.0}"#));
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
    let mut installed = install(None);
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
