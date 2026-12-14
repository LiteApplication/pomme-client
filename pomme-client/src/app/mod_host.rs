use std::borrow::Cow;

use pomme_block::BlockState;
use pomme_mods::{
    BlockChange, ChatMessage, EntitySpawn, KeyState, KeybindDecl, ModEvent, ModHost,
    PlayerExperience, PlayerHealth,
};

use crate::app::input::{
    DisplayText, DynamicActionDef, InputKey, InputState, KeyBindings, KeybindCategory, ModActionId,
};
use crate::chat_component::ComponentText;
use crate::net::NetworkEvent;
use crate::position::BlockPos;

const KEYBOARD_PREFIX: &str = "key.keyboard.";
const DEFAULT_NAMESPACE: &str = "minecraft:";

/// A manifest `default`: a full input id such as `key.mouse.left`, or a
/// keyboard key by its name, such as `F6` or `Left Shift`.
fn parse_default(name: &str) -> Option<InputKey> {
    let id = if name.starts_with("key.") {
        name.to_owned()
    } else {
        let key = name.trim().to_lowercase().replace(' ', ".");
        format!("{KEYBOARD_PREFIX}{key}")
    };
    InputKey::from_input_id(&id).ok()
}

fn action_def(mod_id: &str, keybind: &KeybindDecl) -> Result<DynamicActionDef, String> {
    let id = ModActionId::new(mod_id, &keybind.id).map_err(|error| error.to_string())?;
    let defaults = match keybind.default.as_deref() {
        None => Vec::new(),
        Some(name) => {
            vec![parse_default(name).ok_or_else(|| format!("unknown default key {name:?}"))?]
        }
    };
    Ok(DynamicActionDef {
        display: DisplayText {
            translation_id: None,
            fallback: Cow::Owned(keybind.name.clone().unwrap_or_else(|| keybind.id.clone())),
        },
        category: KeybindCategory::Mod(keybind.category.clone()),
        listed: true,
        ui_order: 0,
        defaults,
        fixed_inputs: Vec::new(),
        id,
    })
}

/// A key that the default of keybinds of more than one mod falls on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDefault {
    pub key: InputKey,
    /// The mod id and keybind id of each keybind that defaults to `key`.
    pub binds: Vec<(String, String)>,
}

/// The default keys that more than one mod claims, in the order the first
/// claim was made. A key shared inside one mod is not reported.
pub fn shared_defaults<'a>(
    keybinds: impl Iterator<Item = (&'a str, &'a KeybindDecl)>,
) -> Vec<SharedDefault> {
    let mut claims: Vec<SharedDefault> = Vec::new();
    for (mod_id, keybind) in keybinds {
        let Some(key) = keybind.default.as_deref().and_then(parse_default) else {
            continue;
        };
        let bind = (mod_id.to_owned(), keybind.id.clone());
        match claims.iter_mut().find(|claim| claim.key == key) {
            Some(claim) => claim.binds.push(bind),
            None => claims.push(SharedDefault {
                key,
                binds: vec![bind],
            }),
        }
    }
    claims.retain(|claim| {
        claim
            .binds
            .iter()
            .any(|(mod_id, _)| *mod_id != claim.binds[0].0)
    });
    claims
}

/// Registers every keybind the loaded mods declare, under the mod's id as
/// namespace, so they show on the Key Binds screen and save with the rest.
/// Mods that default to the same key are logged: both fire until the player
/// rebinds one.
pub fn register_keybinds(bindings: &mut KeyBindings, mods: &ModHost) {
    for claim in &shared_defaults(mods.keybinds()) {
        let binds: Vec<String> = claim
            .binds
            .iter()
            .map(|(mod_id, keybind)| format!("{mod_id}:{keybind}"))
            .collect();
        tracing::warn!(
            "Mod keybinds {} share the default key {:?}",
            binds.join(", "),
            claim.key
        );
    }
    for (mod_id, keybind) in mods.keybinds() {
        let registered = action_def(mod_id, keybind).and_then(|def| {
            bindings
                .register(def)
                .map(drop)
                .map_err(|error| error.to_string())
        });
        if let Err(error) = registered {
            tracing::warn!(
                "Mod {mod_id} keybind {:?} not registered: {error}",
                keybind.id
            );
        }
    }
}

/// Unloads a mod and the mods that require it, and removes their keybinds and
/// everything they had pressed or queued. Returns the unloaded ids in order.
pub fn unload_mod(input: &mut InputState, mods: &mut ModHost, mod_id: &str) -> Vec<String> {
    let unloaded = mods.unload(mod_id);
    for id in &unloaded {
        input.unregister_dynamic_namespace(id);
    }
    unloaded
}

/// Hands the mods this frame's keybind state and takes the presses queued for
/// them.
pub fn sync_keys(input: &mut InputState, mods: &mut ModHost) {
    mods.sync_keys(|mod_id, key| {
        let Ok(id) = ModActionId::new(mod_id, key) else {
            return KeyState::default();
        };
        KeyState {
            held: input.dynamic_action_held(&id),
            just_pressed: input.dynamic_action_just_pressed(&id),
            clicks: input.dynamic_take_clicks(&id),
        }
    });
}

fn block_change(
    pos: BlockPos,
    state: BlockState,
    block_name: &impl Fn(BlockState) -> String,
) -> BlockChange {
    BlockChange {
        x: pos.x,
        y: pos.y,
        z: pos.z,
        block: block_name(state),
    }
}

/// The registry id of a block with its namespace, as a mod reads it.
pub fn namespaced(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("{DEFAULT_NAMESPACE}{id}")
    }
}

/// The part of a network event `Hook::Events` mods are told about: chat,
/// block changes, entity spawns and removals, and player status. `block_name`
/// names a block state.
pub fn mod_event(
    event: &NetworkEvent,
    block_name: impl Fn(BlockState) -> String,
) -> Option<ModEvent> {
    Some(match event {
        NetworkEvent::ChatMessage {
            component,
            sender_uuid,
            ..
        } => ModEvent::ChatMessage(ChatMessage {
            text: component.plain_text(),
            sender: sender_uuid.map(|uuid| uuid.to_string()),
        }),
        NetworkEvent::BlockUpdate { pos, state } => {
            ModEvent::BlockChanges(vec![block_change(*pos, *state, &block_name)])
        }
        NetworkEvent::SectionBlocksUpdate { updates } => ModEvent::BlockChanges(
            updates
                .iter()
                .map(|(pos, state)| block_change(*pos, *state, &block_name))
                .collect(),
        ),
        NetworkEvent::EntitySpawned {
            id,
            entity_type,
            position,
            ..
        } => ModEvent::EntitySpawned(EntitySpawn {
            id: *id,
            kind: entity_type.to_str().to_owned(),
            x: position.x,
            y: position.y,
            z: position.z,
        }),
        NetworkEvent::EntitiesRemoved { ids } => ModEvent::EntitiesRemoved(ids.clone()),
        NetworkEvent::PlayerHealth {
            health,
            food,
            saturation,
        } => ModEvent::PlayerHealth(PlayerHealth {
            health: *health,
            food: *food,
            saturation: *saturation,
        }),
        NetworkEvent::PlayerExperience { progress, level } => {
            ModEvent::PlayerExperience(PlayerExperience {
                progress: *progress,
                level: *level,
            })
        }
        NetworkEvent::GameModeChanged { game_mode, .. } => ModEvent::GameModeChanged(*game_mode),
        NetworkEvent::DimensionName { name, .. } => ModEvent::DimensionChanged(name.clone()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use pomme_mods::ModStorage;
    use pomme_registry::builtin::EntityKind;
    use winit::keyboard::KeyCode;

    use super::*;
    use crate::chat_component::Component;
    use crate::entity::components::Position;
    use crate::ui::chat::ChatMessageSource;

    fn stone(_: BlockState) -> String {
        "minecraft:stone".to_owned()
    }

    fn chat(text: &str, sender: Option<uuid::Uuid>) -> NetworkEvent {
        NetworkEvent::ChatMessage {
            component: Box::new(
                Component::from_value(&serde_json::json!({ "text": text })).unwrap(),
            ),
            secure_component: None,
            missing_profile_component: None,
            signature: None,
            sender_uuid: sender,
            signed_body: None,
            source: ChatMessageSource::Player,
            tag: None,
        }
    }

    fn decl(json: &str) -> KeybindDecl {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn chat_reaches_mods_as_plain_text_with_its_sender() {
        let sender = uuid::Uuid::from_u128(7);
        assert_eq!(
            mod_event(&chat("hello", Some(sender)), stone),
            Some(ModEvent::ChatMessage(ChatMessage {
                text: "hello".into(),
                sender: Some(sender.to_string()),
            }))
        );
        assert_eq!(
            mod_event(&chat("server notice", None), stone),
            Some(ModEvent::ChatMessage(ChatMessage {
                text: "server notice".into(),
                sender: None,
            }))
        );
    }

    #[test]
    fn block_changes_carry_the_position_and_block_name() {
        let pos = BlockPos { x: 1, y: -64, z: 3 };
        let one = NetworkEvent::BlockUpdate {
            pos,
            state: BlockState::AIR,
        };
        let change = BlockChange {
            x: 1,
            y: -64,
            z: 3,
            block: "minecraft:stone".into(),
        };
        assert_eq!(
            mod_event(&one, stone),
            Some(ModEvent::BlockChanges(vec![change.clone()]))
        );
        let section = NetworkEvent::SectionBlocksUpdate {
            updates: vec![(pos, BlockState::AIR), (pos, BlockState::AIR)],
        };
        assert_eq!(
            mod_event(&section, stone),
            Some(ModEvent::BlockChanges(vec![change.clone(), change]))
        );
    }

    #[test]
    fn entities_and_player_status_are_passed_on() {
        let spawned = NetworkEvent::EntitySpawned {
            id: 9,
            uuid: uuid::Uuid::nil(),
            entity_type: EntityKind::Pig,
            position: Position::new(1.0, 2.0, 3.0),
            velocity: glam::DVec3::ZERO,
            x_rot_deg: 0.0,
            y_rot_deg: 0.0,
            head_y_rot_deg: 0.0,
            data: 0,
        };
        assert_eq!(
            mod_event(&spawned, stone),
            Some(ModEvent::EntitySpawned(EntitySpawn {
                id: 9,
                kind: "minecraft:pig".into(),
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }))
        );
        assert_eq!(
            mod_event(&NetworkEvent::EntitiesRemoved { ids: vec![1, 2] }, stone),
            Some(ModEvent::EntitiesRemoved(vec![1, 2]))
        );
        let health = NetworkEvent::PlayerHealth {
            health: 12.5,
            food: 18,
            saturation: 2.0,
        };
        assert_eq!(
            mod_event(&health, stone),
            Some(ModEvent::PlayerHealth(PlayerHealth {
                health: 12.5,
                food: 18,
                saturation: 2.0,
            }))
        );
        let experience = NetworkEvent::PlayerExperience {
            progress: 0.5,
            level: 7,
        };
        assert_eq!(
            mod_event(&experience, stone),
            Some(ModEvent::PlayerExperience(PlayerExperience {
                progress: 0.5,
                level: 7,
            }))
        );
        let mode = NetworkEvent::GameModeChanged {
            game_mode: 1,
            previous: None,
        };
        assert_eq!(mod_event(&mode, stone), Some(ModEvent::GameModeChanged(1)));
        let dimension = NetworkEvent::DimensionName {
            name: "minecraft:the_nether".into(),
            login: false,
        };
        assert_eq!(
            mod_event(&dimension, stone),
            Some(ModEvent::DimensionChanged("minecraft:the_nether".into()))
        );
    }

    #[test]
    fn other_network_events_are_not_passed_on() {
        assert_eq!(mod_event(&NetworkEvent::LoggedIn, stone), None);
    }

    #[test]
    fn block_ids_get_the_default_namespace() {
        assert_eq!(namespaced("stone"), "minecraft:stone");
        assert_eq!(namespaced("create:cogwheel"), "create:cogwheel");
    }

    #[test]
    fn defaults_parse_as_names_or_input_ids() {
        assert_eq!(parse_default("F6"), Some(InputKey::Keyboard(KeyCode::F6)));
        assert_eq!(parse_default("g"), Some(InputKey::Keyboard(KeyCode::KeyG)));
        assert_eq!(
            parse_default("Left Shift"),
            Some(InputKey::Keyboard(KeyCode::ShiftLeft))
        );
        assert!(matches!(
            parse_default("key.mouse.left"),
            Some(InputKey::Mouse(_))
        ));
        assert_eq!(parse_default("Banana"), None);
    }

    #[test]
    fn a_keybind_becomes_a_mod_action_under_its_category() {
        let def = action_def(
            "freecam",
            &decl(r#"{"id":"toggle","name":"Toggle freecam","default":"F6","category":"Freecam"}"#),
        )
        .unwrap();
        assert_eq!(def.id.as_str(), "freecam:toggle");
        assert_eq!(def.display.fallback, "Toggle freecam");
        assert_eq!(def.category, KeybindCategory::Mod("Freecam".into()));
        assert_eq!(def.defaults, [InputKey::Keyboard(KeyCode::F6)]);
        let unnamed = action_def("m", &decl(r#"{"id":"go","category":"c"}"#)).unwrap();
        assert_eq!(unnamed.display.fallback, "go");
        assert!(unnamed.defaults.is_empty());
        assert!(
            action_def(
                "m",
                &decl(r#"{"id":"go","default":"Banana","category":"c"}"#)
            )
            .is_err()
        );
    }

    #[test]
    fn registered_keybinds_list_press_and_unregister_with_the_namespace() {
        let mut input = InputState::released();
        let def = action_def(
            "freecam",
            &decl(r#"{"id":"toggle","default":"F6","category":"Freecam"}"#),
        )
        .unwrap();
        input.key_bindings.register(def).unwrap();
        let rows = input.key_bindings.rows();
        assert!(
            rows.iter()
                .any(|row| row.category.display_name() == "Freecam")
        );

        let id = ModActionId::new("freecam", "toggle").unwrap();
        input.tap_dynamic_action(&id);
        assert!(input.dynamic_action_held(&id));
        assert_eq!(input.unregister_dynamic_namespace("freecam"), 1);
        assert!(!input.dynamic_action_held(&id));
    }

    fn shared(entries: &[(&str, &str)]) -> Vec<SharedDefault> {
        let decls: Vec<(String, KeybindDecl)> = entries
            .iter()
            .map(|(mod_id, key)| {
                let json = format!(r#"{{"id":"go","default":"{key}","category":"c"}}"#);
                ((*mod_id).to_owned(), decl(&json))
            })
            .collect();
        shared_defaults(decls.iter().map(|(mod_id, decl)| (mod_id.as_str(), decl)))
    }

    #[test]
    fn defaults_on_the_same_key_are_reported_per_key_across_mods() {
        assert!(shared(&[("a_mod", "F6"), ("b_mod", "F7")]).is_empty());
        let report = shared(&[
            ("a_mod", "F6"),
            ("b_mod", "key.keyboard.f6"),
            ("c_mod", "F7"),
            ("d_mod", "F6"),
        ]);
        assert_eq!(
            report,
            [SharedDefault {
                key: InputKey::Keyboard(KeyCode::F6),
                binds: ["a_mod", "b_mod", "d_mod"]
                    .map(|mod_id| (mod_id.to_owned(), "go".to_owned()))
                    .to_vec(),
            }]
        );
        assert!(shared(&[("a_mod", "F6"), ("a_mod", "F6")]).is_empty());
    }

    const EMPTY_COMPONENT: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];

    fn mod_with_key(mods_dir: &std::path::Path, id: &str, key: &str, requires: &str) {
        let dir = mods_dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mod.wasm"), EMPTY_COMPONENT).unwrap();
        let manifest = format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","wasm":"mod.wasm",{requires}
                "keybinds":[{{"id":"go","default":"{key}","category":"c"}}]}}"#
        );
        std::fs::write(dir.join("pomme.mod.json"), manifest).unwrap();
    }

    #[test]
    fn unloading_a_mod_removes_the_keybinds_of_it_and_its_dependents_only() {
        let dir = tempfile::tempdir().unwrap();
        let mods_dir = dir.path().join("mods");
        mod_with_key(&mods_dir, "base_mod", "F6", "");
        mod_with_key(&mods_dir, "addon", "F7", r#""depends":{"base_mod":"*"},"#);
        mod_with_key(&mods_dir, "alone", "F8", "");
        let storage = ModStorage::new(dir.path().join("data"), dir.path().join("config"));
        let mut mods = ModHost::new(pomme_mods::discover(&mods_dir).mods, &storage);
        let mut input = InputState::released();
        register_keybinds(&mut input.key_bindings, &mods);
        let held = |input: &mut InputState, id: &str| {
            let id = ModActionId::new(id, "go").unwrap();
            input.tap_dynamic_action(&id);
            input.dynamic_action_held(&id)
        };
        assert!(
            held(&mut input, "base_mod") && held(&mut input, "addon") && held(&mut input, "alone")
        );
        assert_eq!(
            unload_mod(&mut input, &mut mods, "base_mod"),
            ["addon", "base_mod"]
        );
        assert!(!held(&mut input, "base_mod") && !held(&mut input, "addon"));
        assert!(held(&mut input, "alone"));
        assert!(unload_mod(&mut input, &mut mods, "base_mod").is_empty());
    }
}
