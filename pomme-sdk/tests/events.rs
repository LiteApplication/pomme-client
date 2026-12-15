use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{
    BlockChange, ChatMessage, EntitySpawn, Hook, Lifecycle, ModEvent, ModHost, PlayerExperience,
    PlayerHealth,
};

mod common;

use common::{Installed, build, install, load};

const EXAMPLE: &str = "events";

fn built_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(EXAMPLE, ""))
}

fn seen(installed: &Installed) -> Vec<String> {
    let path = installed.dir.path().join("mod-data/events/seen.txt");
    fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn disabled_reason(host: &ModHost) -> Option<String> {
    host.entries()
        .next()
        .and_then(|entry| entry.disabled.map(str::to_owned))
}

fn failing_registration(features: &str) -> String {
    let installed = install(EXAMPLE, &build(EXAMPLE, features));
    disabled_reason(&installed.host).expect("the mod is disabled")
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_events_hook_is_declared_and_listeners_register() {
    let installed = install(EXAMPLE, built_wasm());
    assert!(installed.host.wants(Hook::Events));
    assert!(!installed.host.wants(Hook::BuildView));
    assert_eq!(disabled_reason(&installed.host), None);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn chat_reaches_the_listeners_of_each_phase_in_order() {
    let mut installed = install(EXAMPLE, built_wasm());
    installed.host.event(&ModEvent::ChatMessage(ChatMessage {
        text: "hi".into(),
        sender: Some("abc".into()),
    }));
    installed.host.event(&ModEvent::ChatMessage(ChatMessage {
        text: "system".into(),
        sender: None,
    }));
    assert_eq!(
        seen(&installed),
        [
            "chat-early hi",
            "chat-late abc hi",
            "chat-early system",
            "chat-late - system"
        ]
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn world_and_player_events_reach_their_listeners() {
    let mut installed = install(EXAMPLE, built_wasm());
    let events = [
        ModEvent::BlockChanges(vec![
            BlockChange {
                x: 1,
                y: -2,
                z: 3,
                block: "minecraft:stone".into(),
            },
            BlockChange {
                x: 4,
                y: 5,
                z: 6,
                block: "minecraft:air".into(),
            },
        ]),
        ModEvent::EntitySpawned(EntitySpawn {
            id: 9,
            kind: "minecraft:pig".into(),
            x: 0.0,
            y: 64.5,
            z: 0.0,
        }),
        ModEvent::EntitiesRemoved(vec![9, 10]),
        ModEvent::PlayerHealth(PlayerHealth {
            health: 12.5,
            food: 18,
            saturation: 2.0,
        }),
        ModEvent::PlayerExperience(PlayerExperience {
            progress: 0.5,
            level: 7,
        }),
        ModEvent::GameModeChanged(1),
        ModEvent::DimensionChanged("minecraft:the_nether".into()),
    ];
    for event in &events {
        installed.host.event(event);
    }
    assert_eq!(
        seen(&installed),
        [
            "block 1 -2 3 minecraft:stone",
            "block 4 5 6 minecraft:air",
            "spawn 9 minecraft:pig 64.5",
            "remove [9, 10]",
            "health 12.5 18",
            "xp 7",
            "mode 1",
            "dimension minecraft:the_nether",
        ]
    );
    assert_eq!(disabled_reason(&installed.host), None);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn events_the_client_has_not_applied_can_be_cancelled_and_the_others_cannot() {
    let mut installed = install(EXAMPLE, &build(EXAMPLE, "veto"));
    let block = |name: &str| {
        ModEvent::BlockChanges(vec![BlockChange {
            x: 0,
            y: 0,
            z: 0,
            block: name.into(),
        }])
    };
    let spawn = |kind: &str| {
        ModEvent::EntitySpawned(EntitySpawn {
            id: 3,
            kind: kind.into(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
        })
    };
    let experience = |level| {
        ModEvent::PlayerExperience(PlayerExperience {
            progress: 0.0,
            level,
        })
    };
    let host = &mut installed.host;
    assert!(host.event(&block("minecraft:bedrock")).consumed());
    assert!(!host.event(&block("minecraft:stone")).consumed());
    assert!(host.event(&spawn("minecraft:bat")).consumed());
    assert!(!host.event(&spawn("minecraft:pig")).consumed());
    assert!(host.event(&experience(-1)).consumed());
    assert!(!host.event(&experience(4)).consumed());
    let health = ModEvent::PlayerHealth(PlayerHealth {
        health: 0.0,
        food: 0,
        saturation: 0.0,
    });
    assert!(!host.event(&health).consumed());
    assert_eq!(
        seen(&installed),
        [
            "block 0 0 0 minecraft:stone",
            "spawn 3 minecraft:pig 0",
            "xp 4",
            "health 0 0",
        ]
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_reload_keeps_cancelling_events_with_the_new_listeners() {
    let mut installed = install(EXAMPLE, &build(EXAMPLE, "veto"));
    let bat = ModEvent::EntitySpawned(EntitySpawn {
        id: 3,
        kind: "minecraft:bat".into(),
        x: 0.0,
        y: 0.0,
        z: 0.0,
    });
    assert!(installed.host.event(&bat).consumed());
    installed.host.reload(EXAMPLE).expect("reloads");
    assert!(installed.host.event(&bat).consumed());
    assert_eq!(disabled_reason(&installed.host), None);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn lifecycle_events_run_the_listeners_without_a_declared_hook() {
    let mut installed = install(EXAMPLE, built_wasm());
    installed.host.notify(Lifecycle::TickEnd);
    installed.host.notify(Lifecycle::TickEnd);
    assert_eq!(seen(&installed), ["tick", "tick"]);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_restarted_host_registers_the_listeners_again() {
    let mut installed = install(EXAMPLE, built_wasm());
    installed.host.notify(Lifecycle::TickEnd);
    let mut restarted = load(&installed.dir);
    restarted.notify(Lifecycle::TickEnd);
    assert_eq!(seen(&installed), ["tick", "tick"]);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_listener_on_an_undeclared_hook_fails_the_load() {
    let reason = failing_registration("undeclared");
    assert!(
        reason.contains("failed to register")
            && reason.contains("does not declare the hook \"build_view\""),
        "{reason}"
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_declared_hook_without_a_listener_fails_the_load() {
    let reason = failing_registration("silent");
    assert!(
        reason.contains("declares the hook \"events\" but the mod registers no handler"),
        "{reason}"
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_key_mapping_the_manifest_does_not_declare_fails_the_load() {
    let reason = failing_registration("foreign_key");
    assert!(
        reason.contains("declares no keybind \"missing\""),
        "{reason}"
    );
}
