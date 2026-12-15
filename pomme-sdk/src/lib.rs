#![doc = include_str!("../README.md")]

use std::fmt;

#[doc(hidden)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "mod-world",
        path: "../pomme-mods/wit",
        additional_derives: [PartialEq],
        pub_export_macro: true,
        default_bindings_module: "pomme_sdk::bindings",
    });
}

pub use bindings::exports::pomme::mods::input::InputFrame;
pub use bindings::exports::pomme::mods::view::RenderView;
pub use pomme_sdk_macros::{hook, lifecycle, mod_main};

pub mod paths {
    pub const DATA: &str = "/data";
    pub const WORLD: &str = "/world";
    pub const MOD: &str = "/mod";
}

pub mod hooks {
    use crate::{InputFrame, RenderView};

    #[diagnostic::on_unimplemented(
        message = "#[hook(build_view)] is used but pomme.mod.json does not declare the hook",
        label = "add \"build_view\" to \"hooks\" in pomme.mod.json"
    )]
    pub trait DeclaresBuildView {}

    #[diagnostic::on_unimplemented(
        message = "pomme.mod.json declares the hook build_view but no #[hook(build_view)] function exists",
        label = "write a #[hook(build_view)] function or remove the hook from the manifest"
    )]
    pub trait BuildView: DeclaresBuildView {
        fn build_view(view: &mut RenderView);
    }

    #[diagnostic::on_unimplemented(
        message = "#[hook(filter_input)] is used but pomme.mod.json does not declare the hook",
        label = "add \"filter_input\" to \"hooks\" in pomme.mod.json"
    )]
    pub trait DeclaresFilterInput {}

    #[diagnostic::on_unimplemented(
        message = "pomme.mod.json declares the hook filter_input but no #[hook(filter_input)] function exists",
        label = "write a #[hook(filter_input)] function or remove the hook from the manifest"
    )]
    pub trait FilterInput: DeclaresFilterInput {
        fn filter_input(frame: &mut InputFrame);
    }
}

pub mod lifecycle {
    macro_rules! defaults {
        ($($event:ident),*) => {
            #[doc(hidden)]
            pub trait Defaults {
                $(fn $event() {})*
            }

            impl<T> Defaults for T {}
        };
    }

    defaults!(
        __pomme_register,
        __pomme_unload,
        __pomme_tick_start,
        __pomme_tick_end,
        __pomme_join,
        __pomme_disconnect,
        __pomme_resources_reloaded,
        __pomme_config_changed
    );
}

/// A namespaced id such as `freecam:toggle`, named after Minecraft's
/// `Identifier`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Identifier {
    pub namespace: &'static str,
    pub path: &'static str,
}

impl Identifier {
    #[must_use]
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self { namespace, path }
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.path)
    }
}

impl InputFrame {
    pub fn clear_movement(&mut self) {
        self.forward = false;
        self.backward = false;
        self.left = false;
        self.right = false;
        self.jump = false;
        self.sneak = false;
        self.sprint = false;
    }

    pub fn clear_look(&mut self) {
        self.look_yaw = 0.0;
        self.look_pitch = 0.0;
    }

    /// Consumes the attack, use, drop and swap presses, so the game does not
    /// act on them.
    pub fn clear_actions(&mut self) {
        self.attack = false;
        self.use_item = false;
        self.drop = false;
        self.swap_hands = false;
    }

    /// Keeps the held slot from changing, whatever key or wheel asks.
    pub fn lock_hotbar(&mut self) {
        self.lock_hotbar = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifier_displays_as_namespace_and_path() {
        assert_eq!(
            Identifier::new("freecam", "toggle").to_string(),
            "freecam:toggle"
        );
    }

    #[test]
    fn clearing_the_frame_keeps_the_other_half() {
        let mut frame = InputFrame {
            forward: true,
            backward: false,
            left: true,
            right: false,
            jump: true,
            sneak: false,
            sprint: true,
            look_yaw: 1.0,
            look_pitch: 2.0,
            attack: true,
            use_item: true,
            drop: true,
            swap_hands: true,
            lock_hotbar: false,
        };
        frame.clear_movement();
        assert!(!frame.forward && !frame.left && !frame.jump && !frame.sprint);
        assert_eq!(frame.look_yaw, 1.0);
        frame.clear_look();
        assert_eq!((frame.look_yaw, frame.look_pitch), (0.0, 0.0));
        assert!(frame.attack && frame.swap_hands && !frame.lock_hotbar);
        frame.clear_actions();
        frame.lock_hotbar();
        assert!(!frame.attack && !frame.use_item && !frame.drop && !frame.swap_hands);
        assert!(frame.lock_hotbar);
    }
}
