//! Drawing on the HUD, Fabric style: a mod attaches elements before or after a
//! vanilla layer from `#[lifecycle(register)]`, and each frame their callbacks
//! draw into a [`DrawContext`]. Coordinates are gui units, as the game's own
//! HUD uses; colors are ARGB. Needs the `draw_hud` hook.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};

use crate::bindings::exports::pomme::mods::hud::{
    Clip, Drawn, Element, Frame, LayerBounds, Placement,
};
use crate::bindings::pomme::mods::hud_control as host;
use crate::canvas::Canvas;
use crate::convert::Cross;
use crate::{Identifier, events};

mirror! {
    crate::bindings::exports::pomme::mods::hud::Layer =>
    /// A vanilla HUD layer.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Layer {
        Hotbar,
        ArmorBar,
        HealthBar,
        FoodBar,
        AirBar,
        ExperienceBar,
        Crosshair,
        BossBars,
        Effects,
        Scoreboard,
        VehicleHearts,
    }
}

const HOOK_DRAW_HUD: &str = "draw_hud";
pub use crate::canvas::OPAQUE_WHITE;

const fn layer_name(layer: Layer) -> &'static str {
    match layer {
        Layer::Hotbar => "hotbar",
        Layer::ArmorBar => "armor-bar",
        Layer::HealthBar => "health-bar",
        Layer::FoodBar => "food-bar",
        Layer::AirBar => "air-bar",
        Layer::ExperienceBar => "experience-bar",
        Layer::Crosshair => "crosshair",
        Layer::BossBars => "boss-bars",
        Layer::Effects => "effects",
        Layer::Scoreboard => "scoreboard",
        Layer::VehicleHearts => "vehicle-hearts",
    }
}

/// Hides a vanilla layer, or shows it again, from any hook, worker or
/// lifecycle call of a `draw_hud` mod, until the mod changes it. The same as
/// `DrawContext::hide_vanilla` without being inside a draw call.
pub fn set_layer_hidden(layer: Layer, hidden: bool) -> bool {
    host::set_layer_hidden(layer_name(layer), hidden)
}

/// Whether this mod hides `layer` now.
#[must_use]
pub fn layer_hidden(layer: Layer) -> bool {
    host::layer_hidden(layer_name(layer))
}

/// A vanilla HUD layer a mod can attach to.
pub struct VanillaHudElements;

impl VanillaHudElements {
    pub const HOTBAR: Layer = Layer::Hotbar;
    pub const ARMOR_BAR: Layer = Layer::ArmorBar;
    pub const HEALTH_BAR: Layer = Layer::HealthBar;
    pub const FOOD_BAR: Layer = Layer::FoodBar;
    pub const AIR_BAR: Layer = Layer::AirBar;
    pub const EXPERIENCE_BAR: Layer = Layer::ExperienceBar;
    pub const CROSSHAIR: Layer = Layer::Crosshair;
    pub const BOSS_BARS: Layer = Layer::BossBars;
    pub const EFFECTS: Layer = Layer::Effects;
    pub const SCOREBOARD: Layer = Layer::Scoreboard;
    pub const VEHICLE_HEARTS: Layer = Layer::VehicleHearts;
}

/// Where a vanilla layer is drawn this frame. `icon_offsets` is the vertical
/// offset of each icon of the layer as the game drew it (the heart row's
/// jitter and regeneration wave; negative is up), empty for a layer without
/// icons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub icon_offsets: Vec<i32>,
}

pub struct DrawContext<'a> {
    frame: &'a Frame,
    canvas: Canvas,
    clip: Option<Clip>,
    when_hidden: bool,
    hidden_layers: Vec<Layer>,
}

impl Deref for DrawContext<'_> {
    type Target = Canvas;

    fn deref(&self) -> &Canvas {
        &self.canvas
    }
}

impl DerefMut for DrawContext<'_> {
    fn deref_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }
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
            .find(|bounds: &&LayerBounds| Cross::<Layer>::cross(bounds.layer) == layer)
            .map(|bounds| Bounds {
                x: bounds.x,
                y: bounds.y,
                width: bounds.w,
                height: bounds.h,
                icon_offsets: bounds.icon_offsets.clone(),
            })
    }

    /// Whether the player hid the gui (F1). An element is drawn then only
    /// after `show_when_hidden`.
    #[must_use]
    pub fn gui_hidden(&self) -> bool {
        self.frame.gui_hidden
    }

    /// Keeps this element on screen while the gui is hidden.
    pub fn show_when_hidden(&mut self) {
        self.when_hidden = true;
    }

    /// Stops the game drawing `layer` this frame, so what this element draws
    /// replaces it.
    pub fn hide_vanilla(&mut self, layer: Layer) {
        if !self.hidden_layers.contains(&layer) {
            self.hidden_layers.push(layer);
        }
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

pub(crate) fn draw(frame: &Frame) -> Drawn {
    ATTACHMENTS.with_borrow(|attachments| {
        let mut drawn = Drawn {
            elements: Vec::new(),
            hide_layers: Vec::new(),
        };
        for (order, attached) in attachments.iter().enumerate() {
            let mut context = DrawContext {
                frame,
                canvas: Canvas::default(),
                clip: None,
                when_hidden: false,
                hidden_layers: Vec::new(),
            };
            (attached.callback)(&mut context);
            for layer in context.hidden_layers {
                if !drawn.hide_layers.contains(&layer.cross()) {
                    drawn.hide_layers.push(layer.cross());
                }
            }
            if !context.canvas.is_empty() {
                drawn.elements.push(Element {
                    layer: attached.layer.cross(),
                    placement: attached.placement,
                    order: i32::try_from(order).unwrap_or(i32::MAX),
                    clip: context.clip,
                    when_hidden: context.when_hidden,
                    ops: context.canvas.into_ops(),
                });
            }
        }
        drawn
    })
}
