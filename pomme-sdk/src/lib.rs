#![doc = include_str!("../README.md")]

use std::fmt;

#[macro_use]
mod convert;
mod bindings;
#[doc(hidden)]
pub mod export;

pub mod blocks;
pub mod canvas;
pub mod capabilities;
pub mod chat;
pub mod control;
pub mod events;
pub mod frames;
pub mod hud;
pub mod interaction;
pub mod loader;
pub mod network;
pub mod raw_input;
pub mod registry;
pub mod screens;
pub mod sound;
pub mod state;
pub mod text;
pub mod tooltip;
pub mod worker;

use bindings::pomme::mods::{keybinds, log as host_log, settings};
pub use pomme_sdk_macros::{block, frames, hook, lifecycle, mod_main};

use crate::convert::Cross;
use crate::tooltip::ItemStack;

mirror! {
    bindings::exports::pomme::mods::input::InputFrame =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct InputFrame {
        pub forward: bool,
        pub backward: bool,
        pub left: bool,
        pub right: bool,
        pub jump: bool,
        pub sneak: bool,
        pub sprint: bool,
        pub look_yaw: f32,
        pub look_pitch: f32,
        /// Held or pressed since the last tick. A mod that clears one consumes
        /// it: the game does not attack, use, drop or swap for it. A mod
        /// cannot add a press that was not there.
        pub attack: bool,
        pub use_item: bool,
        pub drop: bool,
        pub swap_hands: bool,
        /// Keeps the held slot from changing: the digits, the wheel and the
        /// bumpers do nothing while it is set.
        pub lock_hotbar: bool,
    }
}

mirror! {
    bindings::exports::pomme::mods::view::RenderView =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct RenderView {
        pub x: f64,
        pub y: f64,
        pub z: f64,
        pub yaw: f32,
        pub pitch: f32,
        pub fov: f32,
        /// Real seconds since the previous frame; read only, the game ignores
        /// what a mod returns here.
        pub delta_seconds: f32,
    }
}

mirror! {
    bindings::pomme::mods::cancel::ActionResult =>
    /// What a mod says of an action it may cancel, as Fabric's
    /// `InteractionResult` does: anything but `pass` cancels the game's own
    /// handling. `success` and `consume` count as handled, `success` swings
    /// the arm, and `fail` cancels without a swing.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum ActionResult {
        Pass,
        Success,
        Consume,
        Fail,
    }
}

mirror! {
    bindings::pomme::mods::log::Level =>
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Level {
        Trace,
        Debug,
        Info,
        Warn,
        Error,
    }
}

mirror! {
    bindings::pomme::mods::player::Effect =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct Effect {
        pub id: String,
        pub amplifier: u32,
        pub duration: i32,
    }
}

mirror! {
    bindings::pomme::mods::player::LocalPlayer =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct LocalPlayer {
        pub health: f32,
        pub max_health: f32,
        pub absorption: f32,
        pub food_level: u32,
        pub saturation: f32,
        /// The client's estimate of the food exhaustion, 0 to 40: the server
        /// never sends it, so the client replays vanilla's rules (movement,
        /// jumping, attacks, breaking blocks, damage, regeneration).
        pub exhaustion_estimate: f32,
        pub armor: u32,
        pub game_mode: u8,
        pub hardcore: bool,
        pub x: f64,
        pub y: f64,
        pub z: f64,
        pub selected_slot: u8,
        pub main_hand: Option<ItemStack>,
        pub off_hand: Option<ItemStack>,
        pub effects: Vec<Effect>,
    }
}

mirror! {
    bindings::pomme::mods::settings::SettingValue =>
    #[derive(Debug, Clone, PartialEq)]
    pub enum SettingValue {
        Boolean(value: bool),
        Integer(value: i64),
        Decimal(value: f64),
        Choice(value: String),
        Text(value: String),
    }
}

pub mod paths {
    pub const DATA: &str = "/data";
    pub const WORLD: &str = "/world";
    pub const MOD: &str = "/mod";
    pub const PICKED: &str = "/picked";
}

pub mod hooks {
    use crate::{InputFrame, RenderView};

    #[diagnostic::on_unimplemented(
        message = "#[hook(build_view)] is used but pomme.mod.json does not declare the hook",
        label = "add \"build_view\" to \"hooks\" in pomme.mod.json"
    )]
    pub trait DeclaresBuildView {}

    #[diagnostic::on_unimplemented(
        message = "#[hook(filter_input)] is used but pomme.mod.json does not declare the hook",
        label = "add \"filter_input\" to \"hooks\" in pomme.mod.json"
    )]
    pub trait DeclaresFilterInput {}

    pub trait DeclaresEvents {}

    pub trait DeclaresDrawHud {}

    pub trait DeclaresLocalPlayer {}

    pub trait DeclaresItemTooltip {}

    pub trait DeclaresScreens {}

    pub trait DeclaresRawInput {}

    pub trait DeclaresInteraction {}

    pub trait DeclaresChat {}

    pub trait DeclaresSound {}

    pub trait DeclaresFramesIn {}

    pub trait DeclaresFramesOut {}

    #[diagnostic::on_unimplemented(
        message = "#[block] is used but pomme.mod.json does not declare the hook",
        label = "add \"block_cache\" to \"hooks\" in pomme.mod.json"
    )]
    pub trait DeclaresBlockCache {}

    /// What a mod without a `#[hook]` handler does: nothing. A handler's own
    /// inherent items take precedence.
    #[doc(hidden)]
    pub trait Defaults {
        const __POMME_HAS_BUILD_VIEW: bool = false;
        const __POMME_HAS_FILTER_INPUT: bool = false;

        fn __pomme_build_view(_: &mut RenderView) {}

        fn __pomme_filter_input(_: &mut InputFrame) {}
    }

    impl<T> Defaults for T {}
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

    #[doc(hidden)]
    pub trait RegisterDefault {
        fn __pomme_register() -> Result<(), String> {
            Ok(())
        }
    }

    impl<T> RegisterDefault for T {}

    /// What a `#[lifecycle(register)]` function may return. An `Err` fails the
    /// load: the host disables the mod and shows the message.
    pub trait RegisterResult {
        fn into_register(self) -> Result<(), String>;
    }

    impl RegisterResult for () {
        fn into_register(self) -> Result<(), String> {
            Ok(())
        }
    }

    impl<E: ToString> RegisterResult for Result<(), E> {
        fn into_register(self) -> Result<(), String> {
            self.map_err(|error| error.to_string())
        }
    }

    defaults!(
        __pomme_unload,
        __pomme_tick_start,
        __pomme_tick_end,
        __pomme_join,
        __pomme_disconnect,
        __pomme_resources_reloaded,
        __pomme_config_changed
    );
}

/// Writes a line to Pomme's log, tagged with the mod id.
pub fn log(level: Level, message: &str) {
    host_log::log(level.cross(), message);
}

pub fn trace(message: &str) {
    log(Level::Trace, message);
}

pub fn debug(message: &str) {
    log(Level::Debug, message);
}

pub fn info(message: &str) {
    log(Level::Info, message);
}

pub fn warn(message: &str) {
    log(Level::Warn, message);
}

pub fn error(message: &str) {
    log(Level::Error, message);
}

/// Reads a manifest keybind by its `ids::KEY_*` constant. The state is that of
/// the start of the frame the call runs in.
pub mod keys {
    use super::{Identifier, events, keybinds};

    pub struct KeyMappingHelper;

    impl KeyMappingHelper {
        /// Claims a keybind of the manifest for the mod. Registration fails
        /// when the manifest declares no such keybind.
        #[must_use]
        pub fn register_key_mapping(id: Identifier) -> KeyMapping {
            events::check_key(id);
            KeyMapping { id }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct KeyMapping {
        id: Identifier,
    }

    impl KeyMapping {
        #[must_use]
        pub fn is_down(self) -> bool {
            held(self.id)
        }

        #[must_use]
        pub fn was_just_pressed(self) -> bool {
            just_pressed(self.id)
        }

        /// The presses since the last call; a press is returned once.
        #[must_use]
        pub fn take_clicks(self) -> u32 {
            take_clicks(self.id)
        }
    }

    #[must_use]
    pub fn held(key: Identifier) -> bool {
        keybinds::held(key.path)
    }

    #[must_use]
    pub fn just_pressed(key: Identifier) -> bool {
        keybinds::just_pressed(key.path)
    }

    /// The presses since the last call; a press is returned once.
    #[must_use]
    pub fn take_clicks(key: Identifier) -> u32 {
        keybinds::take_clicks(key.path)
    }
}

/// A Rust type a manifest setting can be read as.
pub trait SettingType: Sized {
    fn from_setting(value: SettingValue) -> Option<Self>;
}

impl SettingType for bool {
    fn from_setting(value: SettingValue) -> Option<Self> {
        match value {
            SettingValue::Boolean(value) => Some(value),
            _ => None,
        }
    }
}

impl SettingType for i64 {
    fn from_setting(value: SettingValue) -> Option<Self> {
        match value {
            SettingValue::Integer(value) => Some(value),
            _ => None,
        }
    }
}

impl SettingType for f64 {
    fn from_setting(value: SettingValue) -> Option<Self> {
        match value {
            SettingValue::Decimal(value) => Some(value),
            _ => None,
        }
    }
}

impl SettingType for String {
    fn from_setting(value: SettingValue) -> Option<Self> {
        match value {
            SettingValue::Choice(value) | SettingValue::Text(value) => Some(value),
            _ => None,
        }
    }
}

/// A manifest setting, declared once as an `ids::SETTING_*` constant. `get`
/// reads the player's current value, or the manifest default if the host has
/// none.
pub struct Setting<T> {
    id: &'static str,
    default: fn() -> T,
}

impl<T: SettingType> Setting<T> {
    #[must_use]
    pub const fn new(id: &'static str, default: fn() -> T) -> Self {
        Self { id, default }
    }

    #[must_use]
    pub fn get(&self) -> T {
        settings::get(self.id)
            .cross()
            .and_then(T::from_setting)
            .unwrap_or_else(self.default)
    }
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

impl ActionResult {
    /// Whether the result cancels the game's own handling: anything but
    /// `Pass`.
    #[must_use]
    pub const fn is_cancel(self) -> bool {
        !matches!(self, Self::Pass)
    }
}

impl LocalPlayer {
    /// The local player as of the start of the frame, or none outside a world.
    /// Needs the `local_player` hook in the manifest; without it there is
    /// never a player.
    #[must_use]
    pub fn get() -> Option<Self> {
        bindings::pomme::mods::player::get().cross()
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
    fn setting_types_accept_only_their_own_variant() {
        assert_eq!(f64::from_setting(SettingValue::Decimal(1.5)), Some(1.5));
        assert_eq!(f64::from_setting(SettingValue::Integer(1)), None);
        assert_eq!(i64::from_setting(SettingValue::Integer(3)), Some(3));
        assert_eq!(bool::from_setting(SettingValue::Boolean(true)), Some(true));
        assert_eq!(
            String::from_setting(SettingValue::Choice("a".into())),
            Some("a".into())
        );
        assert_eq!(
            String::from_setting(SettingValue::Text("b".into())),
            Some("b".into())
        );
        assert_eq!(String::from_setting(SettingValue::Boolean(true)), None);
    }

    #[test]
    fn a_register_function_may_return_nothing_or_a_result() {
        use lifecycle::RegisterResult;
        assert_eq!(().into_register(), Ok(()));
        assert_eq!(Ok::<(), String>(()).into_register(), Ok(()));
        assert_eq!(
            Err::<(), _>("bad config").into_register(),
            Err("bad config".to_owned())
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
