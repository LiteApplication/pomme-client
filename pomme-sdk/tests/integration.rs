use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use pomme_mods::{
    ActionResult, BlockTarget, ChatKind, FrameOutcome, FramePhase, Hook, Interaction, ModHost,
    ReceivedChat, SendKind, SentChat,
};
use tempfile::TempDir;

mod common;

use common::{build, load, put};

const GUARD: &str = "guard";
const OBSERVER: &str = "observer";
const TRANSLATOR: &str = "translator";
const VAULT: &str = "vault";
const WAIT: Duration = Duration::from_secs(30);

fn wasm(example: &'static str) -> &'static Path {
    static BUILT: OnceLock<std::sync::Mutex<Vec<(&'static str, &'static PathBuf)>>> =
        OnceLock::new();
    let built = BUILT.get_or_init(Default::default);
    let mut built = built.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, path)) = built.iter().find(|(name, _)| *name == example) {
        return path;
    }
    let path: &'static PathBuf = Box::leak(Box::new(build(example, "")));
    built.push((example, path));
    path
}

fn pack() -> (TempDir, ModHost) {
    let dir = TempDir::new().expect("temp dir");
    for example in [VAULT, GUARD, OBSERVER, TRANSLATOR] {
        put(&dir, example, wasm(example));
    }
    let host = load(&dir);
    (dir, host)
}

fn seen(dir: &TempDir, mod_id: &str) -> Vec<String> {
    fs::read_to_string(dir.path().join("mod-data").join(mod_id).join("seen.txt"))
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn enabled(host: &ModHost, mod_id: &str) -> bool {
    host.entries()
        .find(|entry| entry.manifest.id == mod_id)
        .is_some_and(|entry| entry.disabled.is_none())
}

fn game_message(text: &str) -> ReceivedChat {
    ReceivedChat {
        text: text.to_owned(),
        sender: None,
        kind: ChatKind::Game,
    }
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn four_mods_load_together_and_each_hook_lists_the_mods_that_declared_it() {
    let (_dir, host) = pack();
    for mod_id in [VAULT, GUARD, OBSERVER, TRANSLATOR] {
        assert!(enabled(&host, mod_id), "{mod_id}");
    }
    let chain = |hook| host.chain(hook).collect::<Vec<_>>();
    assert_eq!(chain(Hook::Screens), [VAULT]);
    assert_eq!(chain(Hook::Interaction), [GUARD, OBSERVER]);
    assert_eq!(chain(Hook::Chat), [GUARD, OBSERVER]);
    assert_eq!(chain(Hook::Sound), [GUARD, OBSERVER]);
    assert_eq!(chain(Hook::FramesIn), [TRANSLATOR]);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_rewritten_chat_line_is_what_the_next_mod_and_the_screen_get() {
    let (dir, mut host) = pack();
    let answer = host.chat_received(&game_message("[shout] hello"));
    assert!(!answer.outcome.consumed());
    assert_eq!(answer.text, "[SHOUT] HELLO");
    let lines = seen(&dir, OBSERVER);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("game [SHOUT] HELLO")),
        "{lines:?}"
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_line_one_mod_cancels_never_reaches_the_screen_and_the_other_is_told() {
    let (dir, mut host) = pack();
    let sent = host.chat_send(&SentChat {
        text: "this is forbidden".to_owned(),
        kind: SendKind::Message,
    });
    assert!(sent.outcome.consumed());
    let lines = seen(&dir, OBSERVER);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("send-chat told guard")),
        "{lines:?}"
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn interaction_cancels_and_frames_filters_do_not_disturb_each_other() {
    let (_dir, mut host) = pack();
    let verdict = host.interact(&Interaction::AttackBlock(BlockTarget {
        x: 4,
        y: 64,
        z: -2,
        face: "up".to_owned(),
        block: "minecraft:bedrock".to_owned(),
        inside: false,
    }));
    assert_eq!(verdict.result, ActionResult::Fail);
    assert_eq!(verdict.cancelled_by.as_deref(), Some(GUARD));
    let filter = host.frame_filter();
    let started = Instant::now();
    while filter.inbound(FramePhase::Game, &[0x7e]) == FrameOutcome::Pass {
        assert!(
            started.elapsed() < WAIT,
            "the frames instance never answered"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        filter.inbound(FramePhase::Game, &[0x20]),
        FrameOutcome::Pass
    );
}
