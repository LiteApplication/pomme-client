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
const FRAME: f32 = 0.0625;
const TICKS_PER_SECOND: f64 = 20.0;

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

fn set_smoothing(host: &mut ModHost, seconds: f64) {
    host.set_setting("freecam", "smoothing", SettingValue::Float(seconds))
        .expect("smoothing is in range");
}

fn per_frame(speed: f64) -> f64 {
    speed * TICKS_PER_SECOND * f64::from(FRAME)
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

fn frame() -> ModView {
    ModView {
        delta_seconds: FRAME,
        ..view()
    }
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

fn input() -> ModInput {
    ModInput::default()
}

fn forward() -> ModInput {
    ModInput {
        forward: true,
        ..input()
    }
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
fn the_manifest_keybind_and_settings_are_known_without_running_the_mod() {
    let installed = install();
    let keys: Vec<_> = installed
        .host
        .keybinds()
        .map(|(mod_id, key)| (mod_id, key.id.as_str(), key.default.as_deref()))
        .collect();
    assert_eq!(keys, [("freecam", "toggle", Some("F6"))]);
    let entry = installed.host.entries().next().expect("one mod");
    assert_eq!(entry.settings.get("speed"), Some(&SettingValue::Float(0.5)));
    assert_eq!(
        entry.settings.get("smoothing"),
        Some(&SettingValue::Float(0.15))
    );
    assert_eq!(entry.settings.decls().len(), 2);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_speed_setting_is_read_from_the_host_and_follows_changes() {
    let mut installed = install();
    set_smoothing(&mut installed.host, 0.0);
    installed.host.build_view(&mut view());
    toggled(&mut installed.host);
    installed.host.filter_input(&mut forward());
    let mut moved = frame();
    installed.host.build_view(&mut moved);
    let yaw = f64::from(view().yaw).to_radians();
    close(moved.x, view().x - yaw.sin() * per_frame(0.5));

    set_speed(&mut installed.host, SPEED);
    installed.host.build_view(&mut moved);
    close(
        moved.x,
        view().x - yaw.sin() * (per_frame(0.5) + per_frame(SPEED)),
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_changed_speed_is_saved_and_read_back_after_a_restart() {
    let mut installed = install();
    set_speed(&mut installed.host, SPEED);
    assert!(installed.dir.path().join("config/freecam.json").is_file());
    let mut restarted = load(&installed.dir);
    set_smoothing(&mut restarted, 0.0);
    restarted.build_view(&mut view());
    toggled(&mut restarted);
    restarted.filter_input(&mut forward());
    let mut moved = frame();
    restarted.build_view(&mut moved);
    let yaw = f64::from(view().yaw).to_radians();
    close(moved.x, view().x - yaw.sin() * per_frame(SPEED));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_setting_outside_the_manifest_range_is_refused() {
    let mut installed = install();
    for (setting, value) in [
        ("speed", 0.0),
        ("speed", 11.0),
        ("speed", f64::NAN),
        ("smoothing", -0.1),
        ("smoothing", 1.5),
        ("smoothing", f64::NAN),
    ] {
        let result = installed
            .host
            .set_setting("freecam", setting, SettingValue::Float(value));
        assert!(
            matches!(result, Err(SettingError::Invalid { .. })),
            "{setting} {value}"
        );
    }
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn build_view_is_untouched_until_toggled_then_follows_the_camera() {
    let mut installed = install();
    set_speed(&mut installed.host, SPEED);
    set_smoothing(&mut installed.host, 0.0);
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
    let mut installed = install();
    set_speed(&mut installed.host, SPEED);
    set_smoothing(&mut installed.host, 0.0);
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
    let mut installed = install();
    set_speed(&mut installed.host, SPEED);
    set_smoothing(&mut installed.host, 0.5);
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
    let mut installed = install();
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
        sneak: true,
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
    set_smoothing(&mut installed.host, 0.0);
    let mut turned = frame();
    installed.host.build_view(&mut turned);
    assert_eq!((turned.yaw, turned.pitch), (99.0, 13.0));

    toggled(&mut installed.host);
    let mut back = busy;
    installed.host.filter_input(&mut back);
    assert_eq!(back, busy);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn keys_held_when_freecam_ends_do_not_leave_the_camera_or_the_player_stuck() {
    let mut installed = install();
    set_smoothing(&mut installed.host, 0.0);
    installed.host.build_view(&mut frame());
    toggled(&mut installed.host);
    installed.host.filter_input(&mut forward());
    installed.host.build_view(&mut frame());
    toggled(&mut installed.host);
    toggled(&mut installed.host);
    let mut resting = frame();
    installed.host.build_view(&mut resting);
    assert_eq!(resting, frame());
    let mut released = input();
    installed.host.filter_input(&mut released);
    let mut again = frame();
    installed.host.build_view(&mut again);
    assert_eq!(again, frame());
}
