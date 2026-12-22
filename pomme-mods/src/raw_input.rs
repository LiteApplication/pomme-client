//! The raw input events a `raw_input` mod is shown before the game's own
//! input handling.

use wasmtime::component::{ComponentType, Lift, Lower};

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct KeyEvent {
    /// The winit key code name, such as `KeyW`.
    pub code: String,
    pub pressed: bool,
    pub repeat: bool,
    pub modifiers: u8,
}

/// The bits of `KeyEvent::modifiers`.
pub const MODIFIER_SHIFT: u8 = 1;
pub const MODIFIER_CONTROL: u8 = 2;
pub const MODIFIER_ALT: u8 = 4;
pub const MODIFIER_SUPER: u8 = 8;

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct MouseButtonEvent {
    pub button: String,
    pub pressed: bool,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct CursorEvent {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct LookDelta {
    pub dx: f64,
    pub dy: f64,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ScrollEvent {
    pub dx: f64,
    pub dy: f64,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct GamepadButton {
    pub name: String,
    pub pressed: bool,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct GamepadAxis {
    pub name: String,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(variant)]
pub enum GamepadKind {
    #[component(name = "connected")]
    Connected(bool),
    #[component(name = "button")]
    Button(GamepadButton),
    #[component(name = "axis")]
    Axis(GamepadAxis),
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct GamepadEvent {
    pub pad: u32,
    pub kind: GamepadKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum TouchPhase {
    #[component(name = "started")]
    Started,
    #[component(name = "moved")]
    Moved,
    #[component(name = "ended")]
    Ended,
    #[component(name = "cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct TouchEvent {
    pub id: u64,
    pub phase: TouchPhase,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(variant)]
pub enum RawEvent {
    #[component(name = "key")]
    Key(KeyEvent),
    #[component(name = "text")]
    Text(String),
    #[component(name = "mouse-button")]
    MouseButton(MouseButtonEvent),
    #[component(name = "cursor")]
    Cursor(CursorEvent),
    #[component(name = "look-delta")]
    LookDelta(LookDelta),
    #[component(name = "scroll")]
    Scroll(ScrollEvent),
    #[component(name = "gamepad")]
    Gamepad(GamepadEvent),
    #[component(name = "focus")]
    Focus(bool),
    #[component(name = "touch")]
    Touch(TouchEvent),
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct RawCall {
    pub event: RawEvent,
    #[component(name = "cancelled-by")]
    pub cancelled_by: Option<String>,
}
