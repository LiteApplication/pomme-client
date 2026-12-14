use std::borrow::Cow;

use pomme_mods::{KeyState, KeybindDecl, ModHost};

use crate::app::input::{
    DisplayText, DynamicActionDef, InputKey, InputState, KeyBindings, KeybindCategory, ModActionId,
};

const KEYBOARD_PREFIX: &str = "key.keyboard.";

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

/// Registers every keybind the loaded mods declare, under the mod's id as
/// namespace, so they show on the Key Binds screen and save with the rest.
pub fn register_keybinds(bindings: &mut KeyBindings, mods: &ModHost) {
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

#[cfg(test)]
mod tests {
    use winit::keyboard::KeyCode;

    use super::*;

    fn decl(json: &str) -> KeybindDecl {
        serde_json::from_str(json).unwrap()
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
}
