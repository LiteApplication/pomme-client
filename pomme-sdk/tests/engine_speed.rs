use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use pomme_mods::{ChatKind, KeyEvent, ModHost, RUNS_INTERPRETED, RawEvent, ReceivedChat};
use tempfile::TempDir;

mod common;

use common::{build, load, put};

const GUARD: &str = "guard";
const CALLS: u32 = 20_000;

fn guard_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(GUARD, ""))
}

fn key(code: &str) -> RawEvent {
    RawEvent::Key(KeyEvent {
        code: code.to_owned(),
        pressed: true,
        repeat: false,
        modifiers: 0,
    })
}

fn received(text: &str) -> ReceivedChat {
    ReceivedChat {
        text: text.to_owned(),
        sender: None,
        kind: ChatKind::Game,
    }
}

fn loaded() -> (TempDir, ModHost) {
    let dir = TempDir::new().expect("temp dir");
    put(&dir, GUARD, guard_wasm());
    let host = load(&dir);
    (dir, host)
}

/// Prints how long loading a mod and calling its hook take on the engine this
/// build uses; run it with and without `--features pomme-mods/interpreter`.
#[test]
#[ignore = "a measurement: run with --nocapture"]
fn load_and_hook_call_times_on_this_engine() {
    let started = Instant::now();
    let (_dir, mut host) = loaded();
    let load_time = started.elapsed();
    let event = key("KeyH");
    let started = Instant::now();
    for _ in 0..CALLS {
        assert!(!host.raw_input(&event).consumed());
    }
    let raw_input = started.elapsed() / CALLS;
    let line = received("[shout] hello there");
    let started = Instant::now();
    for _ in 0..CALLS {
        assert!(!host.chat_received(&line).outcome.consumed());
    }
    let chat = started.elapsed() / CALLS;
    println!(
        "engine {} load {load_time:?} raw_input call {raw_input:?} chat call {chat:?}",
        if RUNS_INTERPRETED { "pulley" } else { "native" }
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_mod_behaves_the_same_on_the_interpreter() {
    let (dir, mut host) = loaded();
    assert!(!host.raw_input(&key("KeyG")).consumed());
    let seen = std::fs::read_to_string(dir.path().join("mod-data").join(GUARD).join("seen.txt"))
        .unwrap_or_default();
    assert_eq!(seen.lines().collect::<Vec<_>>(), ["key KeyG"]);
}
