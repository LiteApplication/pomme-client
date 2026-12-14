use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use pomme_mods::{
    Hook, KeyState, Lifecycle, ModHost, ModInput, ModView, ReloadError, SegmentChange,
};
use tempfile::TempDir;

mod common;

use common::{Installed, build, install};

const COUNTER: &str = "counter";
const FREECAM: &str = "freecam";
const WAIT: Duration = Duration::from_secs(20);

fn wasm_of(cell: &'static OnceLock<PathBuf>, example: &str, features: &str) -> &'static Path {
    cell.get_or_init(|| build(example, features))
}

fn counter_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    wasm_of(&WASM, COUNTER, "")
}

fn freecam_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    wasm_of(&WASM, FREECAM, "")
}

fn failing_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    wasm_of(&WASM, "events", "undeclared")
}

fn put_wasm(dir: &TempDir, example: &str, wasm: &Path) {
    std::fs::copy(wasm, dir.path().join("mods").join(example).join("mod.wasm")).expect("wasm");
}

fn ticks(host: &ModHost) -> u64 {
    let data = host.state_snapshot(COUNTER, "totals").expect("segment");
    u64::from_le_bytes(data[..8].try_into().expect("8 bytes"))
}

fn label(host: &ModHost) -> Vec<u8> {
    let data = host.state_snapshot(COUNTER, "totals").expect("segment");
    let len = u32::from_le_bytes(data[16..20].try_into().expect("4 bytes")) as usize;
    data[20..20 + len].to_vec()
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

fn toggled(host: &mut ModHost) {
    host.sync_keys(|_, _| KeyState {
        held: true,
        just_pressed: true,
        clicks: 1,
    });
    host.filter_input(&mut ModInput::default());
    host.sync_keys(|_, _| KeyState::default());
}

fn following_the_camera(host: &mut ModHost) -> bool {
    let mut moved = ModView { x: 99.0, ..view() };
    host.build_view(&mut moved);
    moved != ModView { x: 99.0, ..view() }
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_reload_keeps_the_state_and_the_workers_keep_working() {
    let Installed { dir, mut host } = install(COUNTER, counter_wasm());
    host.notify(Lifecycle::TickEnd);
    host.notify(Lifecycle::TickEnd);
    assert_eq!(ticks(&host), 2);

    let report = host.reload(COUNTER).expect("reloads");
    assert!(report.running);
    assert_eq!(
        report.segments,
        [("totals".to_owned(), SegmentChange::Kept)]
    );
    assert_eq!(ticks(&host), 2);

    host.notify(Lifecycle::TickEnd);
    assert_eq!(ticks(&host), 3);
    let started = Instant::now();
    while label(&host) != b"crunch:done" {
        assert!(started.elapsed() < WAIT, "the new workers did not answer");
        host.notify(Lifecycle::TickStart);
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(dir);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_reload_after_a_layout_change_reports_it_and_the_data_folder_stays() {
    let Installed { dir, mut host } = install(COUNTER, counter_wasm());
    host.notify(Lifecycle::TickEnd);
    let manifest = dir.path().join("mods/counter/pomme.mod.json");
    let json = std::fs::read_to_string(&manifest).expect("manifest");
    std::fs::write(
        &manifest,
        json.replace(
            r#"["label", "bytes"]"#,
            r#"["label", "bytes"], ["extra", "u8"]"#,
        ),
    )
    .expect("manifest");
    let report = host.reload(COUNTER).expect("reloads");
    assert_eq!(
        report.segments,
        [("totals".to_owned(), SegmentChange::Migrated)]
    );
    assert!(dir.path().join("mod-data").exists());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_reload_starts_the_mod_without_what_the_keys_had_done() {
    let Installed { dir, mut host } = install(FREECAM, freecam_wasm());
    host.build_view(&mut view());
    toggled(&mut host);
    assert!(following_the_camera(&mut host));

    host.reload(FREECAM).expect("reloads");
    assert!(host.wants(Hook::BuildView));
    let mut idle = view();
    host.build_view(&mut idle);
    assert_eq!(idle, view());
    toggled(&mut host);
    assert!(following_the_camera(&mut host));
    drop(dir);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_new_version_that_fails_to_start_leaves_the_running_one_and_says_why() {
    let Installed { dir, mut host } = install(FREECAM, freecam_wasm());
    host.build_view(&mut view());
    toggled(&mut host);
    put_wasm(&dir, FREECAM, failing_wasm());

    let error = host
        .reload(FREECAM)
        .expect_err("the new version is refused");
    assert!(matches!(error, ReloadError::Start(_)), "{error}");
    assert_eq!(host.reload_error(FREECAM), Some(error.to_string().as_str()));
    assert!(following_the_camera(&mut host));

    put_wasm(&dir, FREECAM, freecam_wasm());
    host.reload(FREECAM).expect("the fixed version reloads");
    assert_eq!(host.reload_error(FREECAM), None);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_new_version_that_does_not_compile_leaves_the_running_one() {
    let Installed { dir, mut host } = install(FREECAM, freecam_wasm());
    host.build_view(&mut view());
    toggled(&mut host);
    std::fs::write(dir.path().join("mods/freecam/mod.wasm"), b"not wasm").expect("wasm");
    assert!(matches!(host.reload(FREECAM), Err(ReloadError::Compile(_))));
    assert!(following_the_camera(&mut host));
}
