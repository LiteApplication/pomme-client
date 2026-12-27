//! Drawing on the HUD, Fabric style: a mod attaches elements before or after a
//! vanilla layer from `#[lifecycle(register)]`, and each frame their callbacks
//! draw into a [`DrawContext`]. Coordinates are gui units, as the game's own
//! HUD uses; colors are ARGB. Needs the `draw_hud` hook.

use std::cell::RefCell;

use crate::bindings::exports::pomme::mods::hud::{
    Clip, Element, Frame, Layer, LayerBounds, Placement,
};
use crate::bindings::pomme::mods::draw::{Op, Rect, Sprite, Text};
use crate::{Identifier, events};

const HOOK_DRAW_HUD: &str = "draw_hud";
pub const OPAQUE_WHITE: u32 = 0xFFFF_FFFF;

/// A vanilla HUD layer a mod can attach to.
pub struct VanillaHudElements;

impl VanillaHudElements {
    pub const HOTBAR: Layer = Layer::Hotbar;
    pub const ARMOR_BAR: Layer = Layer::ArmorBar;
    pub const HEALTH_BAR: Layer = Layer::HealthBar;
    pub const FOOD_BAR: Layer = Layer::FoodBar;
    pub const AIR_BAR: Layer = Layer::AirBar;
    pub const EXPERIENCE_BAR: Layer = Layer::ExperienceBar;
}

/// Where a vanilla layer is drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub struct DrawContext<'a> {
    frame: &'a Frame,
    ops: Vec<Op>,
    clip: Option<Clip>,
}

impl DrawContext<'_> {
    #[must_use]
    pub fn width(&self) -> i32 {
        self.frame.width
    }

    #[must_use]
    pub fn height(&self) -> i32 {
        self.frame.height
    }

    /// Client ticks since the game started; a pulse is made from it.
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.frame.ticks
    }

    /// Where `layer` is drawn this frame, or none when the game skips it
    /// (the food bar in creative, for one).
    #[must_use]
    pub fn layer_bounds(&self, layer: Layer) -> Option<Bounds> {
        self.frame
            .layers
            .iter()
            .find(|bounds: &&LayerBounds| bounds.layer == layer)
            .map(|bounds| Bounds {
                x: bounds.x,
                y: bounds.y,
                width: bounds.w,
                height: bounds.h,
            })
    }

    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        self.ops.push(Op::Rect(Rect {
            x,
            y,
            w: width,
            h: height,
            color,
        }));
    }

    /// The whole of `texture` (`namespace:path`) over the rectangle. A texture
    /// in the mod's own namespace is the file `assets/<namespace>/<path>` of
    /// the package.
    pub fn blit(&mut self, texture: &str, x: i32, y: i32, width: i32, height: i32) {
        self.blit_region(
            texture,
            [x, y, width, height],
            [0.0, 0.0, 1.0, 1.0],
            OPAQUE_WHITE,
        );
    }

    /// The part `uv` (`[u0, v0, u1, v1]`, fractions of the texture) of
    /// `texture` over `rect` (`[x, y, width, height]`), multiplied by `tint`.
    pub fn blit_region(&mut self, texture: &str, rect: [i32; 4], uv: [f32; 4], tint: u32) {
        let [x, y, w, h] = rect;
        let [u0, v0, u1, v1] = uv;
        self.ops.push(Op::Sprite(Sprite {
            texture: texture.to_owned(),
            x,
            y,
            w,
            h,
            u0,
            v0,
            u1,
            v1,
            tint,
        }));
    }

    pub fn draw_text(&mut self, text: &str, x: i32, y: i32, color: u32, shadow: bool) {
        self.ops.push(Op::Text(Text {
            x,
            y,
            text: text.to_owned(),
            color,
            shadow,
        }));
    }

    /// Clips everything this element draws to the rectangle.
    pub fn set_clip(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.clip = Some(Clip {
            x,
            y,
            w: width,
            h: height,
        });
    }
}

type Callback = Box<dyn Fn(&mut DrawContext<'_>)>;

struct Attachment {
    layer: Layer,
    placement: Placement,
    id: Identifier,
    callback: Callback,
}

thread_local! {
    static ATTACHMENTS: RefCell<Vec<Attachment>> = const { RefCell::new(Vec::new()) };
}

/// Attaches HUD elements to vanilla layers. Elements on the same side of a
/// layer are drawn in the order they were attached; with several mods, in the
/// order of the host's `draw_hud` chain first.
pub struct HudElementRegistry;

impl HudElementRegistry {
    /// Draws `element` right after `layer`.
    pub fn attach_element_after(
        layer: Layer,
        id: Identifier,
        element: impl Fn(&mut DrawContext<'_>) + 'static,
    ) {
        Self::attach(layer, Placement::After, id, element);
    }

    /// Draws `element` right before `layer`.
    pub fn attach_element_before(
        layer: Layer,
        id: Identifier,
        element: impl Fn(&mut DrawContext<'_>) + 'static,
    ) {
        Self::attach(layer, Placement::Before, id, element);
    }

    fn attach(
        layer: Layer,
        placement: Placement,
        id: Identifier,
        element: impl Fn(&mut DrawContext<'_>) + 'static,
    ) {
        if !events::allow_listener("HudElementRegistry", Some(HOOK_DRAW_HUD)) {
            return;
        }
        events::check_namespace(id);
        let added = ATTACHMENTS.with_borrow_mut(|attachments| {
            if attachments.iter().any(|attached| attached.id == id) {
                return false;
            }
            attachments.push(Attachment {
                layer,
                placement,
                id,
                callback: Box::new(element),
            });
            true
        });
        if !added {
            events::fail(format!("attaches the HUD element {id} twice"));
        }
    }
}

#[doc(hidden)]
#[must_use]
pub fn draw(frame: &Frame) -> Vec<Element> {
    ATTACHMENTS.with_borrow(|attachments| {
        attachments
            .iter()
            .enumerate()
            .filter_map(|(order, attached)| {
                let mut context = DrawContext {
                    frame,
                    ops: Vec::new(),
                    clip: None,
                };
                (attached.callback)(&mut context);
                (!context.ops.is_empty()).then_some(Element {
                    layer: attached.layer,
                    placement: attached.placement,
                    order: i32::try_from(order).unwrap_or(i32::MAX),
                    clip: context.clip,
                    ops: context.ops,
                })
            })
            .collect()
    })
}
