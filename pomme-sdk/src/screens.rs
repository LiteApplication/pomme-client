//! Mod screens and widgets: a mod adds a label, a rectangle or a button to a
//! screen with `ScreenEvents::draw`, hears the player press its buttons with
//! `ScreenEvents::button_clicked`, and opens screens of its own. Coordinates
//! are gui units relative to the panel the frame names; colors are ARGB.
//! Needs the `screens` hook.
//!
//! A screen is named like the game names it: `minecraft:pause` for the pause
//! menu, `minecraft:container` for the game's own container menus (with
//! `frame.container` naming the menu and giving its slots), the
//! `<mod id>:<name>` of a mod's container menu, or the id of a plain screen a
//! mod opened.

use std::ops::{Deref, DerefMut};

use crate::Identifier;
use crate::bindings::exports::pomme::mods::screens as wire;
use crate::bindings::exports::pomme::mods::screens::{Button, ScreenUi as WireUi};
use crate::bindings::pomme::mods::screen_control;
use crate::canvas::Canvas;
use crate::convert::Cross;
use crate::events::ScreenEvents;

mirror! {
    wire::SlotPlace =>
    /// Where a slot of a container is drawn, relative to the panel.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct SlotPlace {
        pub index: u32,
        pub x: i32,
        pub y: i32,
        pub inventory: bool,
    }
}

mirror! {
    wire::Rect =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Rect {
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
    }
}

mirror! {
    wire::ContainerLayout =>
    /// What a vanilla container's screen holds, relative to the panel: its
    /// menu, the title, every slot with the menu slot index it shows
    /// (`inventory` is the player's own rows and hotbar), and the rectangle
    /// those fill.
    #[derive(Debug, Clone, PartialEq)]
    pub struct ContainerLayout {
        pub menu: String,
        pub title: String,
        /// Where the title is drawn, relative to the panel.
        pub title_x: i32,
        pub title_y: i32,
        pub slots: Vec<SlotPlace>,
        pub inventory: Rect,
    }
}

mirror! {
    wire::ScreenFrame =>
    /// The screen being drawn and the panel every coordinate is relative to.
    #[derive(Debug, Clone, PartialEq)]
    pub struct ScreenFrame {
        pub screen: String,
        pub width: i32,
        pub height: i32,
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
        pub mouse_x: i32,
        pub mouse_y: i32,
        pub ticks: u64,
        /// Set for a vanilla container's screen.
        pub container: Option<ContainerLayout>,
    }
}

mirror_error! {
    screen_control::ScreenError =>
    pub enum ScreenError {
        NotYours = "not-yours",
        Unknown = "unknown",
        Full = "full",
    }
}

/// The pause menu.
pub const PAUSE_SCREEN: Identifier = Identifier::new("minecraft", "pause");

impl ScreenFrame {
    /// Whether this is the screen `id` names.
    #[must_use]
    pub fn is(&self, id: Identifier) -> bool {
        self.screen == id.to_string()
    }
}

/// What a mod adds to one screen this frame.
#[derive(Debug, Default)]
pub struct ScreenUi {
    canvas: Canvas,
    buttons: Vec<Button>,
}

impl Deref for ScreenUi {
    type Target = Canvas;

    fn deref(&self) -> &Canvas {
        &self.canvas
    }
}

impl DerefMut for ScreenUi {
    fn deref_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }
}

impl ScreenUi {
    /// A button the game draws and reports the presses of to
    /// `ScreenEvents::button_clicked` under `id`. Return the same ids every
    /// frame: a button is rebuilt each time the screen is drawn.
    pub fn button(&mut self, id: &str, x: i32, y: i32, width: i32, height: i32, label: &str) {
        self.button_enabled(id, [x, y, width, height], label, true);
    }

    /// A button that can be turned off: a disabled one is drawn greyed and
    /// does not react.
    pub fn button_enabled(&mut self, id: &str, rect: [i32; 4], label: &str, enabled: bool) {
        let [x, y, w, h] = rect;
        self.buttons.push(Button {
            id: id.to_owned(),
            x,
            y,
            w,
            h,
            label: label.to_owned(),
            enabled,
        });
    }
}

/// Opens the plain screen `screen` of this mod over the game. Only the mod that
/// owns the id may open it, and the mod's container menus are opened by the
/// server, not by the mod.
pub fn open(screen: Identifier) -> Result<(), ScreenError> {
    screen_control::open(&screen.to_string()).cross()
}

/// Closes the screen this mod opened, if it is the one open.
pub fn close() {
    screen_control::close();
}

pub(crate) fn draw(frame: &ScreenFrame) -> WireUi {
    let mut ui = ScreenUi::default();
    ScreenEvents::draw().invoke(frame, &mut ui);
    WireUi {
        ops: ui.canvas.into_ops(),
        buttons: ui.buttons,
    }
}

pub(crate) fn clicked(screen: &str, button: &str) {
    ScreenEvents::button_clicked().invoke(screen, button);
}
