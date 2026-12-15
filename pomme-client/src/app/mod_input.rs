//! What the mods with the `raw_input` hook are told of the window's, mouse's
//! and gamepads' input before the game handles it, and which events they take.

use std::collections::HashSet;

use gilrs::{Axis, Button, EventType, GamepadId};
use pomme_mods::{
    CursorEvent, GamepadAxis, GamepadButton, GamepadEvent, GamepadKind, Hook, KeyEvent, LookDelta,
    MODIFIER_ALT, MODIFIER_CONTROL, MODIFIER_SHIFT, MODIFIER_SUPER, ModHost, MouseButtonEvent,
    RawEvent, ScrollEvent, TouchEvent, TouchPhase,
};
use winit::dpi::PhysicalPosition;
use winit::event::{
    ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase as WinitTouchPhase, WindowEvent,
};
use winit::keyboard::{KeyCode, ModifiersState};

use crate::app::input::{self, InputKey};

/// A key or button whose press a mod took, so the game never saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Press {
    Key(KeyCode),
    Mouse(MouseButton),
    Pad(GamepadId, Button),
    Touch(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PressChange {
    press: Press,
    pressed: bool,
    repeat: bool,
}

/// An input event as a mod is told of it, with the press it changes.
#[derive(Clone, Debug, PartialEq)]
pub struct RawInput {
    event: RawEvent,
    change: Option<PressChange>,
}

impl RawInput {
    pub fn plain(event: RawEvent) -> Self {
        Self {
            event,
            change: None,
        }
    }

    fn press(event: RawEvent, press: Press, pressed: bool, repeat: bool) -> Self {
        Self {
            event,
            change: Some(PressChange {
                press,
                pressed,
                repeat,
            }),
        }
    }
}

/// Which presses the mods took, so that the rest of their key, button or
/// click is kept from the game too: it never saw the press, and must not see
/// a repeat or a release of it. A release the game did see a press of is
/// always passed on, so no key stays held.
#[derive(Default)]
pub struct RawInputGate {
    taken: HashSet<Press>,
}

impl RawInputGate {
    /// Whether the game handles `input`, after the mods that want raw input
    /// have been asked.
    pub fn delivers(&mut self, mods: &mut ModHost, input: &RawInput) -> bool {
        if !mods.wants(Hook::RawInput) {
            return true;
        }
        let consumed = mods.raw_input(&input.event).consumed();
        self.settle(input, consumed)
    }

    /// Whether the game handles `input` when the mods did or did not consume
    /// it. Focus is never taken: the game must know when the window loses it.
    fn settle(&mut self, input: &RawInput, consumed: bool) -> bool {
        if matches!(input.event, RawEvent::Focus(_)) {
            return true;
        }
        let Some(change) = input.change else {
            return !consumed;
        };
        if !change.pressed {
            return !self.taken.remove(&change.press);
        }
        if consumed {
            if !change.repeat {
                self.taken.insert(change.press);
            }
            false
        } else {
            !(change.repeat && self.taken.contains(&change.press))
        }
    }

    /// Whether the game still gets the text a key press typed.
    pub fn delivers_text(&mut self, mods: &mut ModHost, text: &str) -> bool {
        if !mods.wants(Hook::RawInput) {
            return true;
        }
        self.delivers(mods, &RawInput::plain(RawEvent::Text(text.to_owned())))
    }

    /// Whether the game handles the `event` of a window, a mouse, or a gamepad.
    pub fn delivers_window(
        &mut self,
        mods: &mut ModHost,
        event: &WindowEvent,
        modifiers: ModifiersState,
    ) -> bool {
        if !mods.wants(Hook::RawInput) {
            return true;
        }
        window_input(event, modifiers).is_none_or(|input| self.delivers(mods, &input))
    }

    pub fn delivers_look(&mut self, mods: &mut ModHost, delta: (f64, f64)) -> bool {
        if !mods.wants(Hook::RawInput) {
            return true;
        }
        self.delivers(mods, &look_input(delta))
    }

    pub fn delivers_gamepad(
        &mut self,
        mods: &mut ModHost,
        id: GamepadId,
        event: &EventType,
    ) -> bool {
        if !mods.wants(Hook::RawInput) {
            return true;
        }
        gamepad_input(id, event).is_none_or(|input| self.delivers(mods, &input))
    }
}

/// The bits of `KeyEvent::modifiers` for the modifiers held.
pub fn modifier_bits(modifiers: ModifiersState) -> u8 {
    [
        (modifiers.shift_key(), MODIFIER_SHIFT),
        (modifiers.control_key(), MODIFIER_CONTROL),
        (modifiers.alt_key(), MODIFIER_ALT),
        (modifiers.super_key(), MODIFIER_SUPER),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// How a mouse button is named to mods.
pub fn mouse_button_name(button: MouseButton) -> String {
    match button {
        MouseButton::Left => "left".to_owned(),
        MouseButton::Right => "right".to_owned(),
        MouseButton::Middle => "middle".to_owned(),
        MouseButton::Back => "back".to_owned(),
        MouseButton::Forward => "forward".to_owned(),
        MouseButton::Other(number) => format!("other-{number}"),
    }
}

pub fn key_input(
    code: KeyCode,
    pressed: bool,
    repeat: bool,
    modifiers: ModifiersState,
) -> RawInput {
    RawInput::press(
        RawEvent::Key(KeyEvent {
            code: format!("{code:?}"),
            pressed,
            repeat,
            modifiers: modifier_bits(modifiers),
        }),
        Press::Key(code),
        pressed,
        repeat,
    )
}

pub fn mouse_button_input(button: MouseButton, state: ElementState) -> RawInput {
    let pressed = state.is_pressed();
    RawInput::press(
        RawEvent::MouseButton(MouseButtonEvent {
            button: mouse_button_name(button),
            pressed,
        }),
        Press::Mouse(button),
        pressed,
        false,
    )
}

/// A finger as a mod is told of it: its start is a press, its moves are
/// repeats of it and its end or cancel is the release.
pub fn touch_input(id: u64, phase: WinitTouchPhase, location: PhysicalPosition<f64>) -> RawInput {
    let phase = match phase {
        WinitTouchPhase::Started => TouchPhase::Started,
        WinitTouchPhase::Moved => TouchPhase::Moved,
        WinitTouchPhase::Ended => TouchPhase::Ended,
        WinitTouchPhase::Cancelled => TouchPhase::Cancelled,
    };
    let event = RawEvent::Touch(TouchEvent {
        id,
        phase,
        x: location.x,
        y: location.y,
    });
    let pressed = matches!(phase, TouchPhase::Started | TouchPhase::Moved);
    RawInput::press(event, Press::Touch(id), pressed, phase == TouchPhase::Moved)
}

/// The input a window event is, for the mods; the events that are not input
/// are not.
pub fn window_input(event: &WindowEvent, modifiers: ModifiersState) -> Option<RawInput> {
    Some(match event {
        WindowEvent::KeyboardInput { event, .. } => key_input(
            input::key_code(event)?,
            event.state.is_pressed(),
            event.repeat,
            modifiers,
        ),
        WindowEvent::Ime(Ime::Commit(text)) => RawInput::plain(RawEvent::Text(text.clone())),
        WindowEvent::MouseInput { state, button, .. } => mouse_button_input(*button, *state),
        WindowEvent::CursorMoved { position, .. } => cursor_input(position.x, position.y),
        WindowEvent::MouseWheel { delta, .. } => scroll_input(*delta),
        WindowEvent::Focused(focused) => RawInput::plain(RawEvent::Focus(*focused)),
        WindowEvent::Touch(touch) => touch_input(touch.id, touch.phase, touch.location),
        _ => return None,
    })
}

pub fn cursor_input(x: f64, y: f64) -> RawInput {
    RawInput::plain(RawEvent::Cursor(CursorEvent { x, y }))
}

pub fn scroll_input(delta: MouseScrollDelta) -> RawInput {
    let (dx, dy) = input::scroll_amount(delta);
    RawInput::plain(RawEvent::Scroll(ScrollEvent {
        dx: f64::from(dx),
        dy: f64::from(dy),
    }))
}

pub fn look_input((dx, dy): (f64, f64)) -> RawInput {
    RawInput::plain(RawEvent::LookDelta(LookDelta { dx, dy }))
}

fn axis_name(axis: Axis) -> Option<&'static str> {
    Some(match axis {
        Axis::LeftStickX => "key.gamepad.axis.left.stick.x",
        Axis::LeftStickY => "key.gamepad.axis.left.stick.y",
        Axis::LeftZ => "key.gamepad.axis.left.z",
        Axis::RightStickX => "key.gamepad.axis.right.stick.x",
        Axis::RightStickY => "key.gamepad.axis.right.stick.y",
        Axis::RightZ => "key.gamepad.axis.right.z",
        Axis::DPadX => "key.gamepad.axis.dpad.x",
        Axis::DPadY => "key.gamepad.axis.dpad.y",
        Axis::Unknown => return None,
    })
}

/// The input a gamepad event is, for the mods: the buttons by the ids their
/// key bindings use, and the axes that moved. Unmapped buttons and axes are
/// not named, so they are not reported.
pub fn gamepad_input(id: GamepadId, event: &EventType) -> Option<RawInput> {
    let pad = u32::try_from(usize::from(id)).unwrap_or(u32::MAX);
    let (kind, change) = gamepad_kind(event)?;
    let event = RawEvent::Gamepad(GamepadEvent { pad, kind });
    Some(match change {
        Some((button, pressed)) => RawInput::press(event, Press::Pad(id, button), pressed, false),
        None => RawInput::plain(event),
    })
}

/// What a gamepad event says, and the button it presses or releases.
fn gamepad_kind(event: &EventType) -> Option<(GamepadKind, Option<(Button, bool)>)> {
    Some(match *event {
        EventType::Connected => (GamepadKind::Connected(true), None),
        EventType::Disconnected => (GamepadKind::Connected(false), None),
        EventType::ButtonPressed(button, _) => (button_kind(button, true)?, Some((button, true))),
        EventType::ButtonReleased(button, _) => {
            (button_kind(button, false)?, Some((button, false)))
        }
        EventType::AxisChanged(axis, value, _) => (axis_kind(axis, value)?, None),
        _ => return None,
    })
}

fn button_kind(button: Button, pressed: bool) -> Option<GamepadKind> {
    let name = InputKey::Controller(button).input_id()?.into_owned();
    Some(GamepadKind::Button(GamepadButton { name, pressed }))
}

fn axis_kind(axis: Axis, value: f32) -> Option<GamepadKind> {
    Some(GamepadKind::Axis(GamepadAxis {
        name: axis_name(axis)?.to_owned(),
        value,
    }))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use pomme_mods::{ModStorage, SettingValue, discover};

    use super::*;

    fn key(code: KeyCode, pressed: bool, repeat: bool) -> RawInput {
        key_input(code, pressed, repeat, ModifiersState::empty())
    }

    const OBSERVER: &str = "observer";

    /// The observer example, built for wasm32-wasip2 and loaded into a fresh
    /// profile with its `answer` setting set to `answer`.
    fn observer_host(answer: &str) -> (tempfile::TempDir, ModHost) {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pomme-sdk/examples");
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/mod-examples/client");
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "--release", "--target", "wasm32-wasip2"])
            .current_dir(examples.join(OBSERVER))
            .env("CARGO_TARGET_DIR", &target)
            .status()
            .expect("cargo runs");
        assert!(status.success(), "the observer example builds");
        let dir = tempfile::tempdir().expect("temp dir");
        let package = dir.path().join("mods").join(OBSERVER);
        std::fs::create_dir_all(&package).expect("package dir");
        std::fs::copy(
            target.join("wasm32-wasip2/release/observer.wasm"),
            package.join("mod.wasm"),
        )
        .expect("wasm");
        std::fs::copy(
            examples.join(OBSERVER).join("pomme.mod.json"),
            package.join("pomme.mod.json"),
        )
        .expect("manifest");
        let discovery = discover(&dir.path().join("mods"));
        let storage = ModStorage::new(dir.path().join("mod-data"), dir.path().join("config"));
        let mut host = ModHost::new(discovery.mods, &storage);
        host.set_setting(OBSERVER, "answer", SettingValue::Choice(answer.to_owned()))
            .expect("setting");
        (dir, host)
    }

    #[test]
    #[ignore = "builds the observer example for wasm32-wasip2"]
    fn a_loaded_mod_that_consumes_input_keeps_it_from_the_game_until_it_passes_again() {
        let (_dir, mut host) = observer_host("consume");
        let mut gate = RawInputGate::default();
        assert!(host.wants(Hook::RawInput));
        assert!(!gate.delivers(&mut host, &key(KeyCode::KeyG, true, false)));
        assert!(!gate.delivers(&mut host, &key(KeyCode::KeyG, true, true)));
        assert!(!gate.delivers(&mut host, &key(KeyCode::KeyG, false, false)));
        let finger = |phase| touch_input(1, phase, PhysicalPosition::new(4.0, 5.0));
        assert!(!gate.delivers(&mut host, &finger(WinitTouchPhase::Started)));
        assert!(!gate.delivers(&mut host, &finger(WinitTouchPhase::Ended)));
        host.set_setting(OBSERVER, "answer", SettingValue::Choice("pass".to_owned()))
            .expect("setting");
        assert!(gate.delivers(&mut host, &key(KeyCode::KeyG, true, false)));
        assert!(gate.delivers(&mut host, &key(KeyCode::KeyG, false, false)));
        assert!(gate.delivers_text(&mut host, "g"));
    }

    #[test]
    fn modifiers_are_one_bit_each() {
        assert_eq!(modifier_bits(ModifiersState::empty()), 0);
        let held = ModifiersState::SHIFT | ModifiersState::ALT;
        assert_eq!(modifier_bits(held), MODIFIER_SHIFT | MODIFIER_ALT);
        let all = ModifiersState::SHIFT
            | ModifiersState::CONTROL
            | ModifiersState::ALT
            | ModifiersState::SUPER;
        assert_eq!(
            modifier_bits(all),
            MODIFIER_SHIFT | MODIFIER_CONTROL | MODIFIER_ALT | MODIFIER_SUPER
        );
    }

    #[test]
    fn a_key_is_named_by_its_winit_code() {
        let input = key_input(KeyCode::KeyW, true, false, ModifiersState::CONTROL);
        assert_eq!(
            input.event,
            RawEvent::Key(KeyEvent {
                code: "KeyW".to_owned(),
                pressed: true,
                repeat: false,
                modifiers: MODIFIER_CONTROL,
            })
        );
    }

    #[test]
    fn mouse_buttons_have_stable_names() {
        let names: Vec<_> = [
            MouseButton::Left,
            MouseButton::Right,
            MouseButton::Middle,
            MouseButton::Back,
            MouseButton::Forward,
            MouseButton::Other(7),
        ]
        .into_iter()
        .map(mouse_button_name)
        .collect();
        assert_eq!(
            names,
            ["left", "right", "middle", "back", "forward", "other-7"]
        );
    }

    #[test]
    fn window_events_convert_and_the_rest_do_not() {
        assert_eq!(
            cursor_input(3.0, 4.0).event,
            RawEvent::Cursor(CursorEvent { x: 3.0, y: 4.0 })
        );
        assert_eq!(
            scroll_input(MouseScrollDelta::LineDelta(0.0, -1.0)).event,
            RawEvent::Scroll(ScrollEvent { dx: 0.0, dy: -1.0 })
        );
        let click = mouse_button_input(MouseButton::Back, ElementState::Pressed);
        assert_eq!(
            click.event,
            RawEvent::MouseButton(MouseButtonEvent {
                button: "back".to_owned(),
                pressed: true,
            })
        );
        assert_eq!(
            click.change,
            Some(PressChange {
                press: Press::Mouse(MouseButton::Back),
                pressed: true,
                repeat: false,
            })
        );
        let focus = window_input(&WindowEvent::Focused(true), ModifiersState::empty());
        assert_eq!(focus.map(|input| input.event), Some(RawEvent::Focus(true)));
        assert!(window_input(&WindowEvent::RedrawRequested, ModifiersState::empty()).is_none());
    }

    #[test]
    fn a_pad_button_uses_the_name_of_its_key_binding() {
        assert_eq!(
            button_kind(Button::South, true),
            Some(GamepadKind::Button(GamepadButton {
                name: "key.gamepad.south".to_owned(),
                pressed: true,
            }))
        );
        assert!(button_kind(Button::Unknown, false).is_none());
    }

    #[test]
    fn a_pad_axis_and_its_connection_are_reported() {
        assert_eq!(
            axis_kind(Axis::LeftStickX, 0.5),
            Some(GamepadKind::Axis(GamepadAxis {
                name: "key.gamepad.axis.left.stick.x".to_owned(),
                value: 0.5,
            }))
        );
        assert!(axis_kind(Axis::Unknown, 1.0).is_none());
        assert_eq!(
            gamepad_kind(&EventType::Disconnected),
            Some((GamepadKind::Connected(false), None))
        );
        assert!(gamepad_kind(&EventType::Dropped).is_none());
    }

    #[test]
    fn a_consumed_press_hides_its_repeats_and_its_release_from_the_game() {
        let mut gate = RawInputGate::default();
        assert!(!gate.settle(&key(KeyCode::KeyG, true, false), true));
        assert!(!gate.settle(&key(KeyCode::KeyG, true, true), false));
        assert!(!gate.settle(&key(KeyCode::KeyG, false, false), false));
        assert!(gate.settle(&key(KeyCode::KeyG, true, false), false));
    }

    #[test]
    fn a_consumed_repeat_of_a_delivered_press_does_not_take_its_release() {
        let mut gate = RawInputGate::default();
        assert!(gate.settle(&key(KeyCode::KeyW, true, false), false));
        assert!(!gate.settle(&key(KeyCode::KeyW, true, true), true));
        assert!(gate.settle(&key(KeyCode::KeyW, false, false), false));
    }

    fn touch(id: u64, phase: WinitTouchPhase) -> RawInput {
        touch_input(id, phase, PhysicalPosition::new(10.0, 20.0))
    }

    #[test]
    fn a_finger_is_a_press_its_moves_are_repeats_and_its_end_is_the_release() {
        let started = touch(4, WinitTouchPhase::Started);
        assert_eq!(
            started.event,
            RawEvent::Touch(TouchEvent {
                id: 4,
                phase: TouchPhase::Started,
                x: 10.0,
                y: 20.0,
            })
        );
        let mut gate = RawInputGate::default();
        assert!(!gate.settle(&started, true));
        assert!(!gate.settle(&touch(4, WinitTouchPhase::Moved), false));
        assert!(gate.settle(&touch(5, WinitTouchPhase::Started), false));
        assert!(!gate.settle(&touch(4, WinitTouchPhase::Ended), false));
        assert!(gate.settle(&touch(5, WinitTouchPhase::Cancelled), false));
        assert!(gate.taken.is_empty());
    }

    #[test]
    fn a_release_after_a_delivered_press_is_never_taken() {
        let mut gate = RawInputGate::default();
        assert!(gate.settle(&key(KeyCode::KeyW, true, false), false));
        assert!(gate.settle(&key(KeyCode::KeyW, false, false), true));
    }

    #[test]
    fn a_taken_key_does_not_take_another() {
        let mut gate = RawInputGate::default();
        assert!(!gate.settle(&key(KeyCode::KeyG, true, false), true));
        assert!(gate.settle(&key(KeyCode::KeyH, true, false), false));
        assert!(gate.settle(&key(KeyCode::KeyH, false, false), false));
    }

    #[test]
    fn plain_events_follow_the_verdict_and_focus_is_always_delivered() {
        let mut gate = RawInputGate::default();
        let cursor = RawInput::plain(RawEvent::Cursor(CursorEvent { x: 1.0, y: 2.0 }));
        assert!(!gate.settle(&cursor, true));
        assert!(gate.settle(&cursor, false));
        assert!(gate.settle(&RawInput::plain(RawEvent::Focus(false)), true));
    }

    #[test]
    fn with_no_mods_everything_is_delivered_untouched() {
        let mut gate = RawInputGate::default();
        let mut mods = ModHost::default();
        assert!(gate.delivers_look(&mut mods, (1.0, 2.0)));
        assert!(gate.delivers_text(&mut mods, "a"));
        assert!(gate.delivers_window(
            &mut mods,
            &WindowEvent::Focused(false),
            ModifiersState::empty()
        ));
        assert!(gate.taken.is_empty());
    }
}
