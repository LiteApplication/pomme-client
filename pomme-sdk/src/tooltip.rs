//! Item tooltips: a mod adds lines to the tooltip of any item stack with
//! `ItemTooltipCallback`, Fabric style. Needs the `item_tooltip` hook.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};

use crate::bindings::exports::pomme::mods::tooltip::{Block, Line, Span};
use crate::bindings::pomme::mods::{item, tooltip_control as host};
use crate::canvas::Canvas;
use crate::events;

mirror! {
    item::FoodEffect =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct FoodEffect {
        pub id: String,
        pub amplifier: i32,
        pub duration: i32,
        pub harmful: bool,
    }
}

mirror! {
    item::Food =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct Food {
        pub nutrition: i32,
        pub saturation: f32,
        pub can_always_eat: bool,
        pub effects: Vec<FoodEffect>,
    }
}

mirror! {
    item::ItemStack =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct ItemStack {
        pub id: String,
        pub count: i32,
        pub food: Option<Food>,
    }
}

const HOOK_ITEM_TOOLTIP: &str = "item_tooltip";

/// Adds a plain line to the tooltip being built, from anywhere inside the
/// `item_tooltip` call; false past 32 lines. The same as `TooltipLines::add`
/// without holding the lines.
pub fn add_text(text: &str, color: Option<u32>) -> bool {
    host::add_text(text, color)
}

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

fn span(component: Component) -> Span {
    Span {
        text: component.text,
        color: component.color,
        bold: component.bold,
        italic: component.italic,
    }
}

/// The lines a mod appends below the game's own, in the order it adds them.
#[derive(Debug, Default)]
pub struct TooltipLines(Vec<Line>);

impl TooltipLines {
    pub fn add(&mut self, component: Component) {
        self.0.push(Line::Text(vec![span(component)]));
    }

    pub fn add_all(&mut self, components: impl IntoIterator<Item = Component>) {
        self.0
            .push(Line::Text(components.into_iter().map(span).collect()));
    }

    /// A `width` by `height` area of gui units, filled by `draw` the way a
    /// HUD element is.
    pub fn add_block(&mut self, width: i32, height: i32, draw: impl FnOnce(&mut BlockContext)) {
        let mut context = BlockContext::default();
        draw(&mut context);
        self.0.push(Line::Block(Block {
            width,
            height,
            ops: context.canvas.into_ops(),
        }));
    }
}

/// Draws inside a tooltip block; `(0, 0)` is the block's top left. Text is at
/// the tooltip's font size, and its width is not known to the mod.
#[derive(Debug, Default)]
pub struct BlockContext {
    canvas: Canvas,
}

impl Deref for BlockContext {
    type Target = Canvas;

    fn deref(&self) -> &Canvas {
        &self.canvas
    }
}

impl DerefMut for BlockContext {
    fn deref_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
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

pub(crate) fn lines(stack: &ItemStack, advanced: bool) -> Vec<Line> {
    let mut lines = TooltipLines::default();
    LISTENERS.with_borrow(|listeners| {
        for listener in listeners {
            listener(stack, advanced, &mut lines);
        }
    });
    lines.0
}
