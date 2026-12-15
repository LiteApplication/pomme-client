use std::cell::Cell;
use std::fs::OpenOptions;
use std::io::Write;

use pomme_sdk::chat::{
    ClientCommandRegistrationCallback, ClientSendMessageEvents, CommandContext, feedback,
};
use pomme_sdk::events::ClientReceiveMessageEvents;
use pomme_sdk::interaction::{AttackBlockCallback, PlaceBlockCallback, UseBlockCallback};
use pomme_sdk::raw_input::{ClientRawInputEvents, RawEvent};
use pomme_sdk::sound::SoundEvents;
use pomme_sdk::{ActionResult, lifecycle, mod_main, paths};

mod_main!("pomme.mod.json");

const LOG: &str = "seen.txt";
const ALWAYS_PROTECTED: &str = "minecraft:bedrock";
const FORBIDDEN_WORD: &str = "forbidden";
const SHOUT_PREFIX: &str = "[shout]";
const EXPLOSION: &str = "minecraft:entity.generic.explode";
const NOTE_BLOCK_PREFIX: &str = "minecraft:block.note_block.";
const LOG_KEY: &str = "KeyG";
const USAGE: &str = "<on|off|status>";

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(true) };
}

fn enabled() -> bool {
    ENABLED.get()
}

fn note(line: &str) {
    let path = format!("{}/{LOG}", paths::DATA);
    let written = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| writeln!(file, "{line}"));
    if let Err(error) = written {
        pomme_sdk::error(&format!("cannot write {LOG}: {error}"));
    }
}

fn is_protected(block: &str) -> bool {
    block == ALWAYS_PROTECTED || block == ids::SETTING_PROTECTED_BLOCK.get()
}

fn guarding(block: &str) -> ActionResult {
    if enabled() && is_protected(block) {
        ActionResult::Fail
    } else {
        ActionResult::Pass
    }
}

fn guard_command(context: &CommandContext) -> Result<(), String> {
    match context.args.as_str() {
        "on" | "off" => ENABLED.set(context.args == "on"),
        "status" => {}
        _ => return Err(format!("usage: /{} {USAGE}", context.name)),
    }
    feedback(&format!(
        "guard is {}",
        if enabled() { "on" } else { "off" }
    ));
    Ok(())
}

#[lifecycle(register)]
fn register() {
    ClientCommandRegistrationCallback::event().register(|commands| {
        commands.register("guard", USAGE, guard_command);
    });
    ClientRawInputEvents::raw_input().register(|event| {
        if let RawEvent::Key(key) = event
            && key.code == LOG_KEY
            && key.pressed
            && !key.repeat
        {
            note(&format!("key {LOG_KEY}"));
        }
        ActionResult::Pass
    });
    ClientRawInputEvents::raw_input().register_cancelled(|_, by| note(&format!("raw told {by}")));
    AttackBlockCallback::event().register(|target| guarding(&target.block));
    AttackBlockCallback::event()
        .register_cancelled(|target, by| note(&format!("attack-block told {by} {}", target.block)));
    UseBlockCallback::event().register(|event| guarding(&event.target.block));
    PlaceBlockCallback::event().register(|event| guarding(&event.item));
    ClientSendMessageEvents::allow_chat()
        .register(|message| !(enabled() && message.text.contains(FORBIDDEN_WORD)));
    ClientSendMessageEvents::allow_chat()
        .register_cancelled(|message, by| note(&format!("send-chat told {by} {}", message.text)));
    ClientReceiveMessageEvents::modify_game().register(|message| {
        if enabled() && message.text.starts_with(SHOUT_PREFIX) {
            message.text = message.text.to_uppercase();
        }
    });
    SoundEvents::play()
        .register_cancelled(|sound, by| note(&format!("sound told {by} {}", sound.id)));
    SoundEvents::play().register(|sound| {
        if !enabled() {
            return ActionResult::Pass;
        }
        if sound.id == EXPLOSION {
            sound.volume *= 0.5;
        }
        if sound.id.starts_with(NOTE_BLOCK_PREFIX) {
            return ActionResult::Fail;
        }
        ActionResult::Pass
    });
}
