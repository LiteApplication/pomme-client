use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use pomme_mods::{Budgets, CallKind, Lifecycle, ModHost};

mod common;

use common::{Installed, build, install, load};

const COUNTER: &str = "counter";
const READER: &str = "reader";
const WAIT: Duration = Duration::from_secs(20);

fn counter_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(COUNTER, ""))
}

fn reader_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(READER, ""))
}

#[derive(Debug, PartialEq, Eq)]
struct Totals {
    ticks: u64,
    sum: u64,
    label: Vec<u8>,
}

fn totals(host: &ModHost) -> Totals {
    let data = host.state_snapshot(COUNTER, "totals").expect("segment");
    let word = |at: usize| u64::from_le_bytes(data[at..at + 8].try_into().expect("8 bytes"));
    let len = u32::from_le_bytes(data[16..20].try_into().expect("4 bytes")) as usize;
    Totals {
        ticks: word(0),
        sum: word(8),
        label: data[20..20 + len].to_vec(),
    }
}

fn wait_for(host: &mut ModHost, done: impl Fn(&ModHost) -> bool) {
    let started = Instant::now();
    while !done(host) {
        assert!(started.elapsed() < WAIT, "timed out");
        host.notify(Lifecycle::TickStart);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn disabled(host: &ModHost, id: &str) -> Option<String> {
    host.entries()
        .find(|entry| entry.manifest.id == id)
        .and_then(|entry| entry.disabled.map(str::to_owned))
}

fn add_reader(dir: &tempfile::TempDir, suggests: &str) -> ModHost {
    let package = dir.path().join("mods").join(READER);
    std::fs::create_dir_all(&package).expect("package dir");
    std::fs::copy(reader_wasm(), package.join("mod.wasm")).expect("wasm");
    let manifest = include_str!("../examples/reader/pomme.mod.json").replace(
        r#""counter": "1.*""#,
        &format!(r#""counter": "{suggests}""#),
    );
    std::fs::write(package.join("pomme.mod.json"), manifest).expect("manifest");
    load(dir)
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_worker_adds_to_the_state_and_answers_the_main_instance() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(COUNTER, counter_wasm());
    for _ in 0..3 {
        host.notify(Lifecycle::TickEnd);
    }
    wait_for(&mut host, |host| totals(host).label == b"crunch:done");
    wait_for(&mut host, |host| totals(host).sum == 6);
    assert_eq!(totals(&host).ticks, 3);
    assert_eq!(disabled(&host, COUNTER), None);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn persisted_state_survives_a_restart() {
    let Installed { dir, mut host } = install(COUNTER, counter_wasm());
    host.notify(Lifecycle::TickEnd);
    host.notify(Lifecycle::TickEnd);
    host.flush_state();
    drop(host);
    let host = load(&dir);
    assert_eq!(totals(&host).ticks, 2);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_spinning_worker_is_stopped_and_started_again_while_the_mod_keeps_running() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(COUNTER, counter_wasm());
    host.set_budgets(Budgets {
        fuel: u64::MAX / 2,
        wall_clock: Duration::from_millis(100),
    });
    for _ in 0..5 {
        host.notify(Lifecycle::TickEnd);
    }
    let before_the_spin = totals(&host).sum;
    let started = Instant::now();
    while totals(&host).sum <= before_the_spin + 6 {
        assert!(started.elapsed() < WAIT, "the worker did not serve again");
        host.notify(Lifecycle::TickEnd);
        host.notify(Lifecycle::TickStart);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(disabled(&host, COUNTER), None);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_worker_that_keeps_failing_disables_its_mod_without_touching_the_main_instance() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(COUNTER, counter_wasm());
    host.set_kind_budgets(
        CallKind::Worker,
        Budgets {
            fuel: 1,
            wall_clock: Duration::from_millis(100),
        },
    );
    host.notify(Lifecycle::TickEnd);
    let started = Instant::now();
    while disabled(&host, COUNTER).is_none() {
        assert!(started.elapsed() < WAIT, "the worker was not given up on");
        host.notify(Lifecycle::TickStart);
        std::thread::sleep(Duration::from_millis(5));
    }
    let reason = disabled(&host, COUNTER).expect("a reason");
    assert!(reason.contains("crunch"), "{reason}");
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_suggesting_mod_in_range_reads_and_writes_the_segment_and_one_out_of_range_cannot() {
    let Installed { dir, host } = install(COUNTER, counter_wasm());
    drop(host);
    let mut host = add_reader(&dir, "1.*");
    host.notify(Lifecycle::TickEnd);
    assert_eq!(totals(&host).sum % 1000, 0);
    assert!(totals(&host).sum >= 1000);
    assert_eq!(disabled(&host, READER), None);
    drop(host);
    let mut host = add_reader(&dir, "9.*");
    let before = totals(&host).sum;
    host.notify(Lifecycle::TickEnd);
    wait_for(&mut host, |host| totals(host).ticks >= 2);
    assert!(totals(&host).sum < before + 1000);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_segment_shared_read_only_is_not_written_by_a_mod_that_reads_it() {
    let Installed { dir, host } = install(COUNTER, counter_wasm());
    drop(host);
    let manifest = dir.path().join("mods").join(COUNTER).join("pomme.mod.json");
    let text = std::fs::read_to_string(&manifest).expect("manifest");
    std::fs::write(
        &manifest,
        text.replace(
            r#""persist": true"#,
            r#""persist": true, "shared": "read-only""#,
        ),
    )
    .expect("manifest written");
    let mut host = add_reader(&dir, "1.*");
    host.notify(Lifecycle::TickEnd);
    wait_for(&mut host, |host| totals(host).ticks >= 1);
    assert!(totals(&host).sum < 1000);
    assert_eq!(disabled(&host, READER), None);
}
