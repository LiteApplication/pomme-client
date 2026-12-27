//! Raw input: a mod is shown every key, mouse, cursor, scroll, gamepad and
//! focus event before the game's own input handling, and may consume it with
//! `ClientRawInputEvents::raw_input`. A consumed press and its release are
//! decided separately. Needs the `raw_input` hook.

use crate::ActionResult;
use crate::bindings::exports::pomme::mods::raw_input as wire;
use crate::events::{HOOK_RAW_INPUT, cancellable};

mirror! {
    wire::KeyEvent =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct KeyEvent {
        /// The winit key code name, such as `KeyW`.
        pub code: String,
        pub pressed: bool,
        pub repeat: bool,
        /// See the `MODIFIER_*` bits.
        pub modifiers: u8,
    }
}

mirror! {
    wire::MouseButtonEvent =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct MouseButtonEvent {
        /// `left`, `right`, `middle`, `back`, `forward` or `other-<n>`.
        pub button: String,
        pub pressed: bool,
    }
}

mirror! {
    wire::CursorEvent =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct CursorEvent {
        pub x: f64,
        pub y: f64,
    }
}

mirror! {
    wire::LookDelta =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct LookDelta {
        pub dx: f64,
        pub dy: f64,
    }
}

mirror! {
    wire::ScrollEvent =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct ScrollEvent {
        pub dx: f64,
        pub dy: f64,
    }
}

mirror! {
    wire::GamepadButton =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct GamepadButton {
        pub name: String,
        pub pressed: bool,
    }
}

mirror! {
    wire::GamepadAxis =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct GamepadAxis {
        pub name: String,
        pub value: f32,
    }
}

mirror! {
    wire::GamepadKind =>
    #[derive(Debug, Clone, PartialEq)]
    pub enum GamepadKind {
        Connected(connected: bool),
        Button(button: GamepadButton),
        Axis(axis: GamepadAxis),
    }
}

mirror! {
    wire::GamepadEvent =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct GamepadEvent {
        pub pad: u32,
        pub kind: GamepadKind,
    }
}

mirror! {
    wire::TouchPhase =>
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum TouchPhase {
        Started,
        Moved,
        Ended,
        Cancelled,
    }
}

mirror! {
    wire::TouchEvent =>
    /// One finger on a touch screen, in window pixels.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct TouchEvent {
        pub id: u64,
        pub phase: TouchPhase,
        pub x: f64,
        pub y: f64,
    }
}

mirror! {
    wire::RawEvent =>
    #[derive(Debug, Clone, PartialEq)]
    pub enum RawEvent {
        Key(event: KeyEvent),
        Text(text: String),
        MouseButton(event: MouseButtonEvent),
        Cursor(event: CursorEvent),
        LookDelta(delta: LookDelta),
        Scroll(event: ScrollEvent),
        Gamepad(event: GamepadEvent),
        Focus(focused: bool),
        Touch(event: TouchEvent),
    }
}

pub const MODIFIER_SHIFT: u8 = 1;
pub const MODIFIER_CONTROL: u8 = 2;
pub const MODIFIER_ALT: u8 = 4;
pub const MODIFIER_SUPER: u8 = 8;

pub struct ClientRawInputEvents;

cancellable!(
    /// An input event arrived. A listener that does not return `Pass` consumes
    /// it. Needs the `raw_input` hook.
    ClientRawInputEvents::raw_input -> RawInput, Some(HOOK_RAW_INPUT),
    (event: &RawEvent) -> ActionResult, observed (event: &RawEvent)
);

impl KeyEvent {
    /// Whether the modifier bits include every one of `modifiers`.
    #[must_use]
    pub const fn has_modifiers(&self, modifiers: u8) -> bool {
        self.modifiers & modifiers == modifiers
    }
}

pub(crate) fn dispatch(event: RawEvent, cancelled_by: Option<String>) -> ActionResult {
    match cancelled_by {
        Some(by) => {
            ClientRawInputEvents::raw_input().notify(&event, &by);
            ActionResult::Pass
        }
        None => ClientRawInputEvents::raw_input().invoke(&event),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::begin;

    fn key(modifiers: u8) -> KeyEvent {
        KeyEvent {
            code: "KeyG".to_owned(),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn modifiers_are_bits_and_all_asked_for_must_be_held() {
        let held = key(MODIFIER_SHIFT | MODIFIER_ALT);
        assert!(held.has_modifiers(MODIFIER_SHIFT));
        assert!(held.has_modifiers(MODIFIER_SHIFT | MODIFIER_ALT));
        assert!(!held.has_modifiers(MODIFIER_SHIFT | MODIFIER_CONTROL));
        assert!(held.has_modifiers(0));
    }

    #[test]
    fn a_listener_consumes_an_event_by_not_passing() {
        begin("demo", &["raw_input"], &[]);
        ClientRawInputEvents::raw_input().register(|event| match event {
            RawEvent::Key(key) if key.code == "KeyG" => ActionResult::Consume,
            _ => ActionResult::Pass,
        });
        assert_eq!(dispatch(RawEvent::Key(key(0)), None), ActionResult::Consume);
        assert_eq!(dispatch(RawEvent::Focus(true), None), ActionResult::Pass);
    }
}
