use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{
    ActionResult, BlockTarget, ChatKind, ClientCommand, EntityTarget, Hand, Hook, Interaction,
    MAX_FEEDBACK_PER_CALL, ModHost, RawEvent, ReceivedChat, SendKind, SentChat, SettingValue,
    SoundEvent, TouchEvent, TouchPhase, UseBlockEvent, UseEntityEvent, UseItemEvent,
};
use tempfile::TempDir;

mod common;

use common::{Installed, build, install, load, put};

const GUARD: &str = "guard";
const OBSERVER: &str = "observer";
const BEDROCK: &str = "minecraft:bedrock";
const STONE: &str = "minecraft:stone";
const TNT: &str = "minecraft:tnt";
const EXPLOSION: &str = "minecraft:entity.generic.explode";
const NOTE: &str = "minecraft:block.note_block.harp";
const FIRST: i32 = 10;

fn guard_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(GUARD, ""))
}

fn observer_wasm(features: &'static str) -> &'static Path {
    static PLAIN: OnceLock<PathBuf> = OnceLock::new();
    static TRAP: OnceLock<PathBuf> = OnceLock::new();
    static BAD_NAME: OnceLock<PathBuf> = OnceLock::new();
    static MANY: OnceLock<PathBuf> = OnceLock::new();
    let cell = match features {
        "" => &PLAIN,
        "trap" => &TRAP,
        "bad_name" => &BAD_NAME,
        _ => &MANY,
    };
    cell.get_or_init(|| build(OBSERVER, features))
}

fn seen(dir: &TempDir, mod_id: &str) -> Vec<String> {
    fs::read_to_string(dir.path().join("mod-data").join(mod_id).join("seen.txt"))
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn rewrite_manifest(dir: &TempDir, mod_id: &str, edit: impl Fn(&str) -> String) {
    let path = dir.path().join("mods").join(mod_id).join("pomme.mod.json");
    let text = fs::read_to_string(&path).expect("manifest");
    fs::write(&path, edit(&text)).expect("manifest written");
}

fn runs_first(dir: &TempDir, mod_id: &str) {
    rewrite_manifest(dir, mod_id, |manifest| {
        manifest.replace(
            r#""wasm": "mod.wasm","#,
            &format!(r#""wasm": "mod.wasm", "priority": {{ "default": {FIRST} }},"#),
        )
    });
}

fn guard_alone() -> (TempDir, ModHost) {
    let Installed { dir, host } = install(GUARD, guard_wasm());
    (dir, host)
}

struct Pair {
    dir: TempDir,
    host: ModHost,
}

fn pair(features: &'static str, observer_first: bool) -> Pair {
    let dir = TempDir::new().expect("temp dir");
    put(&dir, GUARD, guard_wasm());
    put(&dir, OBSERVER, observer_wasm(features));
    if observer_first {
        runs_first(&dir, OBSERVER);
    }
    let host = load(&dir);
    Pair { dir, host }
}

fn answer(host: &mut ModHost, answer: &str) {
    host.set_setting(OBSERVER, "answer", SettingValue::Choice(answer.to_owned()))
        .expect("the answer is set");
}

fn block(name: &str) -> BlockTarget {
    BlockTarget {
        x: 4,
        y: 64,
        z: -2,
        face: "up".to_owned(),
        block: name.to_owned(),
        inside: false,
    }
}

fn attack(name: &str) -> Interaction {
    Interaction::AttackBlock(block(name))
}

fn key(code: &str) -> RawEvent {
    RawEvent::Key(pomme_mods::KeyEvent {
        code: code.to_owned(),
        pressed: true,
        repeat: false,
        modifiers: 0,
    })
}

fn sent(text: &str, kind: SendKind) -> SentChat {
    SentChat {
        text: text.to_owned(),
        kind,
    }
}

fn received(text: &str, kind: ChatKind) -> ReceivedChat {
    ReceivedChat {
        text: text.to_owned(),
        sender: None,
        kind,
    }
}

fn sound(id: &str) -> SoundEvent {
    SoundEvent {
        id: id.to_owned(),
        category: "block".to_owned(),
        position: Some((1.0, 2.0, 3.0)),
        volume: 1.0,
        pitch: 1.0,
    }
}

fn disabled_reason(host: &ModHost, mod_id: &str) -> Option<String> {
    host.entries()
        .find(|entry| entry.manifest.id == mod_id)
        .and_then(|entry| entry.disabled.map(str::to_owned))
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn the_four_hooks_are_declared_and_the_mods_run() {
    let (_dir, host) = guard_alone();
    for hook in [Hook::RawInput, Hook::Interaction, Hook::Chat, Hook::Sound] {
        assert!(host.wants(hook), "{hook:?}");
    }
    assert_eq!(disabled_reason(&host, GUARD), None);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn guard_logs_raw_key_presses_of_g_only() {
    let (dir, mut host) = guard_alone();
    assert!(!host.raw_input(&key("KeyG")).consumed());
    assert!(!host.raw_input(&key("KeyH")).consumed());
    assert!(!host.raw_input(&RawEvent::Focus(true)).consumed());
    assert_eq!(seen(&dir, GUARD), ["key KeyG"]);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn guard_cancels_attacks_and_uses_on_protected_blocks() {
    let (_dir, mut host) = guard_alone();
    let verdict = host.interact(&attack(BEDROCK));
    assert_eq!(verdict.result, ActionResult::Fail);
    assert_eq!(verdict.cancelled_by.as_deref(), Some(GUARD));
    assert_eq!(host.interact(&attack(STONE)).result, ActionResult::Pass);
    let use_block = |name: &str| {
        Interaction::UseBlock(UseBlockEvent {
            target: block(name),
            hand: Hand::MainHand,
            item: None,
        })
    };
    assert_eq!(host.interact(&use_block(TNT)).result, ActionResult::Fail);
    assert_eq!(host.interact(&use_block(STONE)).result, ActionResult::Pass);
    host.set_setting(
        GUARD,
        "protected_block",
        SettingValue::Text(STONE.to_owned()),
    )
    .expect("the setting is set");
    assert_eq!(host.interact(&use_block(STONE)).result, ActionResult::Fail);
    assert_eq!(host.interact(&use_block(TNT)).result, ActionResult::Pass);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn guard_command_toggles_the_guard_and_answers_in_feedback() {
    let (_dir, mut host) = guard_alone();
    let run = host.run_client_command("guard off").expect("a command");
    assert_eq!((run.mod_id.as_str(), run.result), (GUARD, Ok(())));
    assert_eq!(host.take_feedback(), ["guard is off"]);
    assert_eq!(host.interact(&attack(BEDROCK)).result, ActionResult::Pass);
    assert!(
        !host
            .chat_send(&sent("forbidden", SendKind::Message))
            .outcome
            .consumed()
    );
    assert!(host.run_client_command("guard on").is_some());
    host.run_client_command("guard status");
    assert_eq!(host.take_feedback(), ["guard is on", "guard is on"]);
    assert_eq!(host.interact(&attack(BEDROCK)).result, ActionResult::Fail);
    let wrong = host.run_client_command("guard maybe").expect("a command");
    assert!(wrong.result.is_err());
    assert!(host.take_feedback().is_empty());
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn guard_blocks_forbidden_chat_but_not_commands() {
    let (_dir, mut host) = guard_alone();
    let blocked = host.chat_send(&sent("a forbidden word", SendKind::Message));
    assert!(blocked.outcome.consumed());
    assert_eq!(blocked.outcome.cancelled_by.as_deref(), Some(GUARD));
    let fine = host.chat_send(&sent("a fine word", SendKind::Message));
    assert!(!fine.outcome.consumed());
    assert_eq!(fine.text, "a fine word");
    let command = host.chat_send(&sent("say forbidden", SendKind::Command));
    assert!(!command.outcome.consumed());
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn guard_upper_cases_shouted_game_messages_only() {
    let (_dir, mut host) = guard_alone();
    let shout = host.chat_received(&received("[shout] hello", ChatKind::Game));
    assert!(!shout.outcome.consumed());
    assert_eq!(shout.text, "[SHOUT] HELLO");
    assert_eq!(
        host.chat_received(&received("[shout] hello", ChatKind::Chat))
            .text,
        "[shout] hello"
    );
    assert_eq!(
        host.chat_received(&received("quiet", ChatKind::Game)).text,
        "quiet"
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn guard_halves_explosions_and_silences_note_blocks() {
    let (_dir, mut host) = guard_alone();
    let boom = host.sound(&sound(EXPLOSION));
    assert!(!boom.outcome.consumed());
    assert_eq!((boom.sound.volume, boom.sound.pitch), (0.5, 1.0));
    assert_eq!(boom.sound.position, Some((1.0, 2.0, 3.0)));
    let note = host.sound(&sound(NOTE));
    assert_eq!(note.outcome.result, ActionResult::Fail);
    assert_eq!(note.outcome.cancelled_by.as_deref(), Some(GUARD));
    let other = host.sound(&sound("minecraft:entity.pig.ambient"));
    assert_eq!(other.sound, sound("minecraft:entity.pig.ambient"));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn the_payloads_reach_the_mods_whole() {
    let Pair { dir, mut host } = pair("", false);
    host.raw_input(&key("KeyG"));
    host.interact(&Interaction::UseBlock(UseBlockEvent {
        target: block(STONE),
        hand: Hand::OffHand,
        item: Some("minecraft:stick".to_owned()),
    }));
    host.interact(&Interaction::UseEntity(UseEntityEvent {
        target: EntityTarget {
            id: 17,
            kind: "minecraft:pig".to_owned(),
        },
        hand: Hand::MainHand,
    }));
    host.interact(&Interaction::AttackEntity(EntityTarget {
        id: 18,
        kind: "minecraft:cow".to_owned(),
    }));
    host.sound(&sound(EXPLOSION));
    host.chat_received(&ReceivedChat {
        text: "hello".to_owned(),
        sender: Some("abc".to_owned()),
        kind: ChatKind::Chat,
    });
    let lines = seen(&dir, OBSERVER);
    let has = |prefix: &str, parts: &[&str]| {
        lines
            .iter()
            .any(|line| line.starts_with(prefix) && parts.iter().all(|part| line.contains(part)))
    };
    assert!(has("raw ", &["Key", "KeyG"]), "{lines:?}");
    assert!(
        has("use-block ", &[STONE, "OffHand", "minecraft:stick", "64"]),
        "{lines:?}"
    );
    assert!(
        has("use-entity ", &["17", "minecraft:pig", "MainHand"]),
        "{lines:?}"
    );
    assert!(has("attack-entity ", &["18", "minecraft:cow"]), "{lines:?}");
    assert!(has("sound ", &[EXPLOSION, "block", "1.0"]), "{lines:?}");
    assert!(has("chat hello ", &["abc"]), "{lines:?}");
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn listeners_of_phases_run_in_the_order_the_mod_sets() {
    let Pair { dir, mut host } = pair("", false);
    host.interact(&Interaction::UseItem(UseItemEvent {
        hand: Hand::MainHand,
        item: None,
    }));
    let order: Vec<String> = seen(&dir, OBSERVER)
        .into_iter()
        .filter(|line| line.starts_with("use-item"))
        .map(|line| line.split(' ').take(2).collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(order, ["use-item early", "use-item late"]);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_finger_reaches_the_mods_and_can_be_consumed() {
    let Pair { dir, mut host } = pair("", false);
    let touch = RawEvent::Touch(TouchEvent {
        id: 7,
        phase: TouchPhase::Started,
        x: 12.5,
        y: 30.0,
    });
    assert!(!host.raw_input(&touch).consumed());
    answer(&mut host, "consume");
    assert!(host.raw_input(&touch).consumed());
    let lines = seen(&dir, OBSERVER);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|line| line.contains("Touch")), "{lines:?}");
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn the_first_mod_cancels_and_the_second_is_told_who_did() {
    let Pair { dir, mut host } = pair("", false);
    assert_eq!(
        host.chain(Hook::Interaction).collect::<Vec<_>>(),
        [GUARD, OBSERVER]
    );
    let verdict = host.interact(&attack(BEDROCK));
    assert_eq!(verdict.cancelled_by.as_deref(), Some(GUARD));
    assert_eq!(verdict.result, ActionResult::Fail);
    let lines = seen(&dir, OBSERVER);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("attack-block told guard "),
        "{lines:?}"
    );
    assert!(lines[0].contains(BEDROCK));
    assert!(seen(&dir, GUARD).is_empty());
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_mod_that_passes_lets_the_next_one_cancel_and_is_not_told_afterwards() {
    let Pair { dir, mut host } = pair("", false);
    answer(&mut host, "consume");
    let verdict = host.interact(&attack(STONE));
    assert_eq!(verdict.cancelled_by.as_deref(), Some(OBSERVER));
    assert_eq!(verdict.result, ActionResult::Consume);
    assert!(seen(&dir, GUARD).is_empty());
    assert!(seen(&dir, OBSERVER)[0].starts_with("attack-block "));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn priority_decides_which_mod_cancels_first() {
    let Pair { dir, mut host } = pair("", true);
    assert_eq!(
        host.chain(Hook::Interaction).collect::<Vec<_>>(),
        [OBSERVER, GUARD]
    );
    answer(&mut host, "success");
    let verdict = host.interact(&attack(BEDROCK));
    assert_eq!(verdict.cancelled_by.as_deref(), Some(OBSERVER));
    assert_eq!(verdict.result, ActionResult::Success);
    let lines = seen(&dir, GUARD);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("attack-block told observer "),
        "{lines:?}"
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn every_hook_follows_the_cancel_protocol() {
    let Pair { dir, mut host } = pair("", true);
    answer(&mut host, "fail");
    assert_eq!(
        host.raw_input(&key("KeyG")).cancelled_by.as_deref(),
        Some(OBSERVER)
    );
    assert!(
        host.chat_send(&sent("hi", SendKind::Message))
            .outcome
            .consumed()
    );
    assert!(host.sound(&sound(EXPLOSION)).outcome.consumed());
    let lines = seen(&dir, GUARD);
    for told in [
        "raw told observer",
        "send-chat told observer hi",
        "sound told observer ",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(told)),
            "{told}: {lines:?}"
        );
    }
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_trapped_mod_counts_as_a_pass_and_is_skipped_afterwards() {
    let Pair { dir, mut host } = pair("trap", true);
    let verdict = host.interact(&attack(BEDROCK));
    assert_eq!(verdict.cancelled_by.as_deref(), Some(GUARD));
    assert_eq!(verdict.result, ActionResult::Fail);
    assert!(disabled_reason(&host, OBSERVER).is_some());
    assert!(!host.raw_input(&key("KeyG")).consumed());
    assert_eq!(host.interact(&attack(STONE)).result, ActionResult::Pass);
    assert_eq!(disabled_reason(&host, GUARD), None);
    assert_eq!(seen(&dir, GUARD), ["key KeyG"]);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_disabled_mod_is_not_asked_and_its_commands_are_gone() {
    let Pair { mut host, .. } = pair("trap", false);
    host.interact(&attack(STONE));
    assert!(disabled_reason(&host, OBSERVER).is_some());
    assert!(host.run_client_command("echo hi").is_none());
    let names: Vec<_> = host.client_commands().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["guard"]);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn undeclared_hooks_are_never_called() {
    let Pair { dir, mut host } = pair("", false);
    drop(host);
    rewrite_manifest(&dir, OBSERVER, |manifest| {
        manifest.replace(
            "\"raw_input\",\n    \"interaction\",\n    \"chat\",\n    \"sound\"",
            "\"chat\"",
        )
    });
    host = load(&dir);
    assert!(!host.wants(Hook::Sound) || host.chain(Hook::Sound).all(|id| id == GUARD));
    answer(&mut host, "fail");
    host.raw_input(&key("KeyG"));
    host.interact(&attack(STONE));
    host.sound(&sound(EXPLOSION));
    assert!(seen(&dir, OBSERVER).is_empty());
    assert!(host.interact(&attack(STONE)).cancelled_by.is_none());
    host.chat_send(&sent("hi", SendKind::Message));
    assert!(!seen(&dir, OBSERVER).is_empty());
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn client_commands_are_listed_by_name_and_run_in_their_mod() {
    let Pair { mut host, .. } = pair("", false);
    let commands = host.client_commands();
    assert_eq!(
        commands,
        [
            ClientCommand {
                name: "echo".to_owned(),
                usage: "<text>".to_owned(),
                mod_id: OBSERVER.to_owned(),
            },
            ClientCommand {
                name: "guard".to_owned(),
                usage: "<on|off|status>".to_owned(),
                mod_id: GUARD.to_owned(),
            },
            ClientCommand {
                name: "spam".to_owned(),
                usage: String::new(),
                mod_id: OBSERVER.to_owned(),
            },
        ]
    );
    let run = host
        .run_client_command("echo  hello there")
        .expect("a command");
    assert_eq!((run.mod_id.as_str(), run.result), (OBSERVER, Ok(())));
    assert_eq!(host.take_feedback(), ["hello there"]);
    let empty = host.run_client_command("echo").expect("a command");
    assert_eq!(empty.result, Err("nothing to echo".to_owned()));
    assert!(host.run_client_command("nothing here").is_none());
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn the_feedback_of_a_call_and_of_the_queue_is_bounded() {
    let Pair { mut host, .. } = pair("", false);
    host.run_client_command("spam");
    let lines = host.take_feedback();
    assert_eq!(lines.len(), MAX_FEEDBACK_PER_CALL as usize);
    assert_eq!(lines[0], "spam 0");
    assert!(host.take_feedback().is_empty());
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_second_mod_cannot_take_a_command_name_and_is_disabled() {
    let Pair { dir, host } = pair("", false);
    drop(host);
    let copy = dir.path().join("mods/observer2");
    fs::create_dir_all(&copy).expect("package dir");
    fs::copy(
        dir.path().join("mods/observer/mod.wasm"),
        copy.join("mod.wasm"),
    )
    .expect("wasm");
    let manifest = fs::read_to_string(dir.path().join("mods/observer/pomme.mod.json"))
        .expect("manifest")
        .replace(r#""id": "observer""#, r#""id": "observer2""#);
    fs::write(copy.join("pomme.mod.json"), manifest).expect("manifest written");
    let host = load(&dir);
    assert_eq!(disabled_reason(&host, OBSERVER), None);
    let reason = disabled_reason(&host, "observer2").expect("the second is disabled");
    assert!(reason.contains("echo"), "{reason}");
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn an_invalid_command_name_disables_the_mod() {
    let Pair { host, .. } = pair("bad_name", false);
    let reason = disabled_reason(&host, OBSERVER).expect("disabled");
    assert!(reason.contains("Bad Name"), "{reason}");
    assert_eq!(disabled_reason(&host, GUARD), None);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn too_many_commands_disable_the_mod() {
    let Pair { host, .. } = pair("many_commands", false);
    let reason = disabled_reason(&host, OBSERVER).expect("disabled");
    assert!(reason.contains("extra"), "{reason}");
}
