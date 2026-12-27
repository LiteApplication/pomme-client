use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use pomme_mods::{Hook, ModHost, ModInput, ModStorage, ModView, discover};
use tempfile::TempDir;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/freecam");
const TARGET_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/mod-examples");
const SPEED: f64 = 2.0;
const FRAME: f32 = 0.0625;
const TICKS_PER_SECOND: f64 = 20.0;
const FAST: &str = r#"{"speed": 2.0, "smoothing": 0.0}"#;

#[path = "../examples/freecam/src/smoothing.rs"]
mod smoothing;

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
        delta_seconds: 0.0,
    }
}

fn frame() -> ModView {
    ModView {
        delta_seconds: FRAME,
        ..view()
    }
}

fn per_frame(speed: f64) -> f64 {
    speed * TICKS_PER_SECOND * f64::from(FRAME)
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

fn forward() -> ModInput {
    ModInput {
        forward: true,
        ..input()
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
    let mut installed = install(Some(FAST));
    let mut before = frame();
    installed.host.build_view(&mut before);
    assert_eq!(before, frame());

    toggled(&mut installed.host);
    installed.host.filter_input(&mut forward());
    let mut moved = ModView {
        x: 99.0,
        y: 99.0,
        z: 99.0,
        yaw: 0.0,
        pitch: 0.0,
        ..frame()
    };
    installed.host.build_view(&mut moved);
    let yaw = f64::from(view().yaw).to_radians();
    close(moved.x, view().x - yaw.sin() * per_frame(SPEED));
    close(moved.z, view().z + yaw.cos() * per_frame(SPEED));
    assert_eq!(
        (moved.y, moved.yaw, moved.pitch, moved.fov),
        (64.0, 90.0, 10.0, 70.0)
    );

    toggled(&mut installed.host);
    let mut back = frame();
    installed.host.build_view(&mut back);
    assert_eq!(back, frame());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_camera_covers_the_same_distance_at_any_frame_rate() {
    let mut installed = install(Some(FAST));
    installed.host.build_view(&mut view());
    toggled(&mut installed.host);
    installed.host.filter_input(&mut forward());
    let moved = (0..4)
        .map(|_| {
            let mut sub = ModView {
                delta_seconds: FRAME / 4.0,
                ..view()
            };
            installed.host.build_view(&mut sub);
            sub
        })
        .last()
        .expect("four frames");
    let yaw = f64::from(view().yaw).to_radians();
    close(moved.x, view().x - yaw.sin() * per_frame(SPEED));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn smoothing_eases_the_camera_towards_where_the_keys_lead_it() {
    let mut installed = install(Some(r#"{"speed": 2.0, "smoothing": 0.5}"#));
    installed.host.build_view(&mut view());
    toggled(&mut installed.host);
    installed.host.filter_input(&mut forward());
    let yaw = f64::from(view().yaw).to_radians();
    let target = view().x - yaw.sin() * per_frame(SPEED);
    let mut moved = frame();
    installed.host.build_view(&mut moved);
    let eased = smoothing::ease(view().x, target, smoothing::blend(0.5, f64::from(FRAME)));
    close(moved.x, eased);
    assert!(moved.x < view().x && moved.x > target);

    let mut looked = ModInput {
        look_yaw: 10.0,
        ..input()
    };
    installed.host.filter_input(&mut looked);
    let mut turned = frame();
    installed.host.build_view(&mut turned);
    assert!(turned.yaw > view().yaw && turned.yaw < view().yaw + 10.0);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn filter_input_keeps_the_player_neutral_only_while_active() {
    let mut installed = install(None);
    let mut idle = ModInput {
        forward: true,
        jump: true,
        look_yaw: 3.0,
        look_pitch: 1.0,
        ..input()
    };
    installed.host.build_view(&mut frame());
    installed.host.filter_input(&mut idle);
    assert!(idle.forward && idle.jump && idle.look_yaw == 3.0 && !idle.lock_hotbar);

    toggled(&mut installed.host);
    let busy = ModInput {
        forward: true,
        backward: true,
        left: true,
        right: true,
        jump: true,
        sneak: false,
        sprint: true,
        look_yaw: 3.0,
        look_pitch: 1.0,
        attack: true,
        use_item: true,
        drop: true,
        swap_hands: true,
        lock_hotbar: false,
    };
    for _ in 0..3 {
        let mut held = busy;
        installed.host.filter_input(&mut held);
        assert_eq!(
            held,
            ModInput {
                lock_hotbar: true,
                ..input()
            }
        );
    }
    let mut turned = frame();
    installed.host.build_view(&mut turned);
    assert!(turned.yaw > view().yaw && turned.pitch > view().pitch);

    toggled(&mut installed.host);
    let mut back = busy;
    installed.host.filter_input(&mut back);
    assert_eq!(back, busy);
}
