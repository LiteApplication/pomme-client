//! Item tooltips: a mod adds lines to the tooltip of any item stack with
//! `ItemTooltipCallback`, Fabric style. Needs the `item_tooltip` hook.

use std::cell::RefCell;

use crate::bindings::exports::pomme::mods::tooltip::{Block, Line, Span};
use crate::bindings::pomme::mods::draw::{Op, Rect, Sprite, Text};
pub use crate::bindings::pomme::mods::item::{Food, FoodEffect, ItemStack};
use crate::events;

const HOOK_ITEM_TOOLTIP: &str = "item_tooltip";

/// A run of tooltip text, named after Minecraft's `Component`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    text: String,
    color: Option<u32>,
    bold: bool,
    italic: bool,
}

impl Component {
    #[must_use]
    pub fn literal(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            color: None,
            bold: false,
            italic: false,
        }
    }

    /// An RGB or ARGB color; the tooltip's default (white) without one.
    #[must_use]
    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    #[must_use]
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    #[must_use]
    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }
}

impl From<Component> for Span {
    fn from(component: Component) -> Self {
        Self {
            text: component.text,
            color: component.color,
            bold: component.bold,
            italic: component.italic,
        }
    }
}

/// The lines a mod appends below the game's own, in the order it adds them.
#[derive(Debug, Default)]
pub struct TooltipLines(Vec<Line>);

impl TooltipLines {
    pub fn add(&mut self, component: Component) {
        self.0.push(Line::Text(vec![component.into()]));
    }

    pub fn add_all(&mut self, components: impl IntoIterator<Item = Component>) {
        self.0
            .push(Line::Text(components.into_iter().map(Span::from).collect()));
    }

    /// A `width` by `height` area of gui units, filled by `draw` the way a
    /// HUD element is.
    pub fn add_block(&mut self, width: i32, height: i32, draw: impl FnOnce(&mut BlockContext)) {
        let mut context = BlockContext { ops: Vec::new() };
        draw(&mut context);
        self.0.push(Line::Block(Block {
            width,
            height,
            ops: context.ops,
        }));
    }
}

/// Draws inside a tooltip block; `(0, 0)` is the block's top left.
pub struct BlockContext {
    ops: Vec<Op>,
}

impl BlockContext {
    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        self.ops.push(Op::Rect(Rect {
            x,
            y,
            w: width,
            h: height,
            color,
        }));
    }

    /// Text at the tooltip's font size; its width is not known to the mod.
    pub fn draw_text(&mut self, text: &str, x: i32, y: i32, color: u32, shadow: bool) {
        self.ops.push(Op::Text(Text {
            x,
            y,
            text: text.to_owned(),
            color,
            shadow,
        }));
    }

    /// The part `uv` of `texture` (see `DrawContext::blit_region`) over `rect`.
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
}

type Callback = Box<dyn Fn(&ItemStack, bool, &mut TooltipLines)>;

thread_local! {
    static LISTENERS: RefCell<Vec<Callback>> = const { RefCell::new(Vec::new()) };
}

/// Called for each item stack whose tooltip is shown, with whether advanced
/// tooltips (F3+H) are on.
pub struct ItemTooltipCallback;

impl ItemTooltipCallback {
    pub fn register(listener: impl Fn(&ItemStack, bool, &mut TooltipLines) + 'static) {
        if !events::allow_listener("ItemTooltipCallback", Some(HOOK_ITEM_TOOLTIP)) {
            return;
        }
        LISTENERS.with_borrow_mut(|listeners| listeners.push(Box::new(listener)));
    }
}

#[doc(hidden)]
#[must_use]
pub fn lines(stack: &ItemStack, advanced: bool) -> Vec<Line> {
    let mut lines = TooltipLines::default();
    LISTENERS.with_borrow(|listeners| {
        for listener in listeners {
            listener(stack, advanced, &mut lines);
        }
    });
    lines.0
}
