use std::fs::OpenOptions;
use std::io::Write;

use pomme_sdk::events::{
    ClientEntityEvents, ClientLevelEvents, ClientPlayConnectionEvents, ClientPlayerEvents,
    ClientReceiveMessageEvents, ClientTickEvents, DEFAULT_PHASE,
};
use pomme_sdk::{ActionResult, Identifier, lifecycle, mod_main, paths};

mod_main!("pomme.mod.json");

const LOG: &str = "seen.txt";
const EARLY: Identifier = Identifier::new("events", "early");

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

#[lifecycle(register)]
fn register() {
    if cfg!(feature = "silent") {
        return;
    }
    let chat = ClientReceiveMessageEvents::chat();
    chat.register(|message| {
        note(&format!(
            "chat-late {} {}",
            message.sender.as_deref().unwrap_or("-"),
            message.text
        ));
    });
    chat.register_phase(EARLY, |message| note(&format!("chat-early {}", message.text)));
    chat.add_phase_ordering(EARLY, DEFAULT_PHASE);
    ClientLevelEvents::blocks_changed().register(|changes| {
        for change in changes {
            note(&format!(
                "block {} {} {} {}",
                change.x, change.y, change.z, change.block
            ));
        }
    });
    ClientEntityEvents::entity_load()
        .register(|entity| note(&format!("spawn {} {} {}", entity.id, entity.kind, entity.y)));
    ClientEntityEvents::entities_unload().register(|ids| note(&format!("remove {ids:?}")));
    ClientPlayerEvents::health_changed()
        .register(|status| note(&format!("health {} {}", status.health, status.food)));
    ClientPlayerEvents::experience_changed()
        .register(|status| note(&format!("xp {}", status.level)));
    ClientPlayerEvents::game_mode_changed().register(|mode| note(&format!("mode {mode}")));
    ClientPlayerEvents::dimension_changed().register(|name| note(&format!("dimension {name}")));
    ClientPlayConnectionEvents::join().register(|| note("join"));
    ClientTickEvents::end_client_tick().register(|| note("tick"));
    if cfg!(feature = "veto") {
        veto();
    }
    if cfg!(feature = "undeclared") {
        pomme_sdk::events::WorldRenderEvents::build_view().register(|_| {});
    }
    if cfg!(feature = "foreign_key") {
        let _ = pomme_sdk::keys::KeyMappingHelper::register_key_mapping(Identifier::new(
            ids::MOD_ID,
            "missing",
        ));
    }
}

/// Cancels what the server sends about bedrock, bats and negative levels, and
/// notes what a mod before it cancelled.
fn veto() {
    let blocks = ClientLevelEvents::before_blocks_change();
    blocks.register(|changes| {
        if changes.iter().any(|change| change.block == "minecraft:bedrock") {
            ActionResult::Fail
        } else {
            ActionResult::Pass
        }
    });
    blocks.register_cancelled(|changes, by| note(&format!("blocks cancelled by {by}: {}", changes.len())));
    let entities = ClientEntityEvents::before_entity_load();
    entities.register(|entity| {
        if entity.kind == "minecraft:bat" {
            ActionResult::Consume
        } else {
            ActionResult::Pass
        }
    });
    entities.register_cancelled(|entity, by| note(&format!("spawn {} cancelled by {by}", entity.id)));
    ClientPlayerEvents::before_experience_change().register(|status| {
        if status.level < 0 {
            ActionResult::Fail
        } else {
            ActionResult::Pass
        }
    });
}
