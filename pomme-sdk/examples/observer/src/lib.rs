use std::fs::OpenOptions;
use std::io::Write;

use pomme_sdk::chat::{
    ClientCommandRegistrationCallback, ClientSendMessageEvents, CommandContext, feedback,
};
use pomme_sdk::events::{ClientReceiveMessageEvents, DEFAULT_PHASE};
use pomme_sdk::interaction::{
    AttackBlockCallback, AttackEntityCallback, PlaceBlockCallback, UseBlockCallback,
    UseEntityCallback, UseItemCallback,
};
use pomme_sdk::raw_input::ClientRawInputEvents;
use pomme_sdk::sound::SoundEvents;
use pomme_sdk::{ActionResult, Identifier, lifecycle, mod_main, paths};

mod_main!("pomme.mod.json");

const LOG: &str = "seen.txt";
const EARLY: Identifier = Identifier::new("observer", "early");
const MANY: usize = 40;
const SPAM: usize = 100;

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

fn answer() -> ActionResult {
    match ids::SETTING_ANSWER.get().as_str() {
        "success" => ActionResult::Success,
        "consume" => ActionResult::Consume,
        "fail" => ActionResult::Fail,
        _ => ActionResult::Pass,
    }
}

fn spam(_: &CommandContext) -> Result<(), String> {
    for line in 0..SPAM {
        feedback(&format!("spam {line}"));
    }
    Ok(())
}

fn echo(context: &CommandContext) -> Result<(), String> {
    if context.args.is_empty() {
        return Err("nothing to echo".to_owned());
    }
    feedback(&context.args);
    Ok(())
}

#[lifecycle(register)]
fn register() {
    ClientCommandRegistrationCallback::event().register(|commands| {
        commands.register("echo", "<text>", echo);
        commands.register("spam", "", spam);
        if cfg!(feature = "bad_name") {
            commands.register("Bad Name", "", echo);
        }
        if cfg!(feature = "many_commands") {
            for n in 0..MANY {
                commands.register(&format!("extra{n}"), "", echo);
            }
        }
    });
    if cfg!(feature = "trap") {
        ClientRawInputEvents::raw_input().register(|_| panic!("trapped"));
        AttackBlockCallback::event().register(|_| panic!("trapped"));
        SoundEvents::play().register(|_| panic!("trapped"));
        return;
    }
    ClientRawInputEvents::raw_input().register(|event| {
        note(&format!("raw {event:?}"));
        answer()
    });
    ClientRawInputEvents::raw_input()
        .register_cancelled(|event, by| note(&format!("raw told {by} {event:?}")));
    AttackBlockCallback::event().register(|target| {
        note(&format!("attack-block {target:?}"));
        answer()
    });
    AttackBlockCallback::event()
        .register_cancelled(|target, by| note(&format!("attack-block told {by} {target:?}")));
    UseBlockCallback::event().register(|event| {
        note(&format!("use-block {event:?}"));
        answer()
    });
    PlaceBlockCallback::event().register(|event| {
        note(&format!("place-block {event:?}"));
        answer()
    });
    let use_item = UseItemCallback::event();
    use_item.register(|event| {
        note(&format!("use-item late {event:?}"));
        answer()
    });
    use_item.register_phase(EARLY, |event| {
        note(&format!("use-item early {event:?}"));
        answer()
    });
    use_item.add_phase_ordering(EARLY, DEFAULT_PHASE);
    AttackEntityCallback::event().register(|target| {
        note(&format!("attack-entity {target:?}"));
        answer()
    });
    UseEntityCallback::event().register(|event| {
        note(&format!("use-entity {event:?}"));
        answer()
    });
    ClientSendMessageEvents::allow_chat().register(|message| {
        note(&format!("send-chat {}", message.text));
        answer() == ActionResult::Pass
    });
    ClientSendMessageEvents::allow_chat()
        .register_cancelled(|message, by| note(&format!("send-chat told {by} {}", message.text)));
    ClientSendMessageEvents::allow_command().register(|message| {
        note(&format!("send-command {}", message.text));
        true
    });
    ClientReceiveMessageEvents::allow_game().register(|message| {
        note(&format!("game {} {:?}", message.text, message.sender));
        answer() == ActionResult::Pass
    });
    ClientReceiveMessageEvents::allow_chat().register(|message| {
        note(&format!("chat {} {:?}", message.text, message.sender));
        true
    });
    SoundEvents::play().register(|sound| {
        note(&format!("sound {sound:?}"));
        answer()
    });
    SoundEvents::play()
        .register_cancelled(|sound, by| note(&format!("sound told {by} {}", sound.id)));
}
