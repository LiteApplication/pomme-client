//! Screens as mods see them: what a `screens` mod is told of a screen it may
//! add to, what it returns, and the `screen-control` import with which a mod
//! opens and closes its own screens.

use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, Lower};

use crate::blocks::is_name;
use crate::draw::{DrawOp, MAX_OPS_PER_CALL, MAX_TEXT_BYTES, limit_ops, truncate_at_boundary};
use crate::host::{ModState, interface};

pub(crate) const MAX_SCREEN_BUTTONS: usize = 64;
const MAX_QUEUED_REQUESTS: usize = 64;

/// The screen a mod is asked to add to, in gui units. `x, y, w, h` is the panel
/// the mod's coordinates are relative to; the mouse is relative to it too.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ScreenFrame {
    pub screen: String,
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[component(name = "mouse-x")]
    pub mouse_x: i32,
    #[component(name = "mouse-y")]
    pub mouse_y: i32,
    pub ticks: u64,
    pub container: Option<ContainerLayout>,
}

/// A slot of a vanilla container screen, relative to its panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct SlotPlace {
    pub index: u32,
    pub x: i32,
    pub y: i32,
    pub inventory: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// What a vanilla container's screen holds, for the mods drawing on it.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ContainerLayout {
    pub menu: String,
    pub title: String,
    /// Where the title is drawn, relative to the panel in GUI units.
    #[component(name = "title-x")]
    pub title_x: i32,
    #[component(name = "title-y")]
    pub title_y: i32,
    pub slots: Vec<SlotPlace>,
    pub inventory: Rect,
}

/// A button the client draws and reports presses of, relative to the panel.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ScreenButton {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub label: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ScreenUi {
    pub ops: Vec<DrawOp>,
    pub buttons: Vec<ScreenButton>,
}

/// What one mod added to a screen.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenContribution {
    pub mod_id: String,
    pub ops: Vec<DrawOp>,
    pub buttons: Vec<ScreenButton>,
}

/// A screen a mod asked for through `screen-control`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenRequest {
    Open { mod_id: String, screen: String },
    Close { mod_id: String },
}

impl ScreenButton {
    fn is_drawable(&self) -> bool {
        self.w >= 0 && self.h >= 0
    }

    fn limit(&mut self) {
        truncate_at_boundary(&mut self.id, MAX_TEXT_BYTES);
        truncate_at_boundary(&mut self.label, MAX_TEXT_BYTES);
    }
}

/// Drops what the client could not draw and what is past the caps.
pub(crate) fn limit_screen(ui: &mut ScreenUi) {
    let mut budget = MAX_OPS_PER_CALL;
    limit_ops(&mut ui.ops, &mut budget);
    ui.buttons.retain(ScreenButton::is_drawable);
    ui.buttons.truncate(MAX_SCREEN_BUTTONS);
    ui.buttons.iter_mut().for_each(ScreenButton::limit);
}

#[derive(ComponentType, Lift, Lower, Debug, Clone, Copy, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
pub(crate) enum ScreenControlError {
    #[component(name = "not-yours")]
    NotYours,
    #[component(name = "unknown")]
    Unknown,
    #[component(name = "full")]
    Full,
}

/// The screens a mod asked to open or close since the client last took them.
#[derive(Default)]
pub(crate) struct ScreenControl {
    mod_id: String,
    containers: Vec<String>,
    queued: Vec<ScreenRequest>,
}

impl ScreenControl {
    /// `containers` are the menus the mod's layouts declare: the server opens
    /// those, a mod cannot.
    pub(crate) fn new(mod_id: &str, containers: Vec<String>) -> Self {
        Self {
            mod_id: mod_id.to_owned(),
            containers,
            queued: Vec::new(),
        }
    }

    fn push(&mut self, request: ScreenRequest) -> Result<(), ScreenControlError> {
        if self.queued.len() >= MAX_QUEUED_REQUESTS {
            return Err(ScreenControlError::Full);
        }
        self.queued.push(request);
        Ok(())
    }

    fn open(&mut self, screen: &str) -> Result<(), ScreenControlError> {
        let (namespace, name) = screen.split_once(':').ok_or(ScreenControlError::Unknown)?;
        if namespace != self.mod_id {
            return Err(ScreenControlError::NotYours);
        }
        if !is_name(name) || self.containers.iter().any(|menu| menu == screen) {
            return Err(ScreenControlError::Unknown);
        }
        self.push(ScreenRequest::Open {
            mod_id: self.mod_id.clone(),
            screen: screen.to_owned(),
        })
    }

    fn close(&mut self) {
        let request = ScreenRequest::Close {
            mod_id: self.mod_id.clone(),
        };
        if self.queued.last() != Some(&request) {
            let _ = self.push(request);
        }
    }

    pub(crate) fn take(&mut self) -> Vec<ScreenRequest> {
        std::mem::take(&mut self.queued)
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut control = linker.instance(&interface("screen-control"))?;
    control.func_wrap(
        "open",
        |mut store: StoreContextMut<'_, ModState>, (screen,): (String,)| {
            Ok((store.data_mut().screens.open(&screen),))
        },
    )?;
    control.func_wrap(
        "close",
        |mut store: StoreContextMut<'_, ModState>, (): ()| {
            store.data_mut().screens.close();
            Ok(())
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::DrawRect;

    fn control() -> ScreenControl {
        ScreenControl::new("vault", vec!["vault:vault".to_owned()])
    }

    fn rect(w: i32) -> DrawOp {
        DrawOp::Rect(DrawRect {
            x: 0,
            y: 0,
            w,
            h: 1,
            color: 0,
        })
    }

    fn button(id: &str, w: i32) -> ScreenButton {
        ScreenButton {
            id: id.to_owned(),
            x: 0,
            y: 0,
            w,
            h: 10,
            label: "Sort".to_owned(),
            enabled: true,
        }
    }

    #[test]
    fn a_mod_opens_only_its_own_plain_screens() {
        let mut control = control();
        assert_eq!(control.open("vault:help"), Ok(()));
        assert_eq!(
            control.open("pipes:help"),
            Err(ScreenControlError::NotYours)
        );
        assert_eq!(control.open("help"), Err(ScreenControlError::Unknown));
        assert_eq!(control.open("vault:Help"), Err(ScreenControlError::Unknown));
        assert_eq!(
            control.open("vault:vault"),
            Err(ScreenControlError::Unknown)
        );
        assert_eq!(
            control.take(),
            [ScreenRequest::Open {
                mod_id: "vault".into(),
                screen: "vault:help".into()
            }]
        );
        assert!(control.take().is_empty());
    }

    #[test]
    fn requests_are_bounded_and_repeated_closes_are_one() {
        let mut control = control();
        control.close();
        control.close();
        assert_eq!(control.take().len(), 1);
        for _ in 0..MAX_QUEUED_REQUESTS {
            assert_eq!(control.open("vault:help"), Ok(()));
        }
        assert_eq!(control.open("vault:help"), Err(ScreenControlError::Full));
    }

    #[test]
    fn what_the_client_cannot_draw_or_hold_is_dropped() {
        let mut ui = ScreenUi {
            ops: vec![rect(-1), rect(2)],
            buttons: vec![button("bad", -1)],
        };
        ui.buttons
            .extend((0..MAX_SCREEN_BUTTONS).map(|n| button(&n.to_string(), 5)));
        ui.buttons[1].label = "é".repeat(MAX_TEXT_BYTES);
        limit_screen(&mut ui);
        assert_eq!(ui.ops, [rect(2)]);
        assert_eq!(ui.buttons.len(), MAX_SCREEN_BUTTONS);
        assert_eq!(ui.buttons[0].id, "0");
        assert_eq!(ui.buttons[0].label.len(), MAX_TEXT_BYTES);
    }
}
