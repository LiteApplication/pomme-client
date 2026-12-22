//! Raw input: a mod is shown every key, mouse, cursor, scroll, gamepad and
//! focus event before the game's own input handling, and may consume it with
//! `ClientRawInputEvents::raw_input`. A consumed press and its release are
//! decided separately. Needs the `raw_input` hook.

use crate::ActionResult;
pub use crate::bindings::exports::pomme::mods::raw_input::{
    CursorEvent, GamepadAxis, GamepadButton, GamepadEvent, GamepadKind, KeyEvent, LookDelta,
    MouseButtonEvent, RawCall, RawEvent, ScrollEvent, TouchEvent, TouchPhase,
};
use crate::events::{HOOK_RAW_INPUT, cancellable};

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

#[doc(hidden)]
#[must_use]
pub fn dispatch(call: RawCall) -> ActionResult {
    match call.cancelled_by {
        Some(by) => {
            ClientRawInputEvents::raw_input().notify(&call.event, &by);
            ActionResult::Pass
        }
        None => ClientRawInputEvents::raw_input().invoke(&call.event),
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
        let call = |event| RawCall {
            event,
            cancelled_by: None,
        };
        assert_eq!(dispatch(call(RawEvent::Key(key(0)))), ActionResult::Consume);
        assert_eq!(dispatch(call(RawEvent::Focus(true))), ActionResult::Pass);
    }
}
