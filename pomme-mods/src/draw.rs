use wasmtime::component::{ComponentType, Lift, Lower};

/// A filled rectangle in gui units; `color` is ARGB.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct DrawRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub color: u32,
}

/// A texture region stretched over a gui-unit rectangle. `texture` is
/// `namespace:path`: the file `assets/<namespace>/<path>` of the mod's package
/// when the namespace is the mod's id, else a resource of the game's packs.
/// `u0..v1` are fractions of the texture.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct DrawSprite {
    pub texture: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub tint: u32,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct DrawText {
    pub x: i32,
    pub y: i32,
    pub text: String,
    pub color: u32,
    pub shadow: bool,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(variant)]
pub enum DrawOp {
    #[component(name = "rect")]
    Rect(DrawRect),
    #[component(name = "sprite")]
    Sprite(DrawSprite),
    #[component(name = "text")]
    Text(DrawText),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum HudLayer {
    #[component(name = "hotbar")]
    Hotbar,
    #[component(name = "armor-bar")]
    ArmorBar,
    #[component(name = "health-bar")]
    HealthBar,
    #[component(name = "food-bar")]
    FoodBar,
    #[component(name = "air-bar")]
    AirBar,
    #[component(name = "experience-bar")]
    ExperienceBar,
    #[component(name = "crosshair")]
    Crosshair,
    #[component(name = "boss-bars")]
    BossBars,
    #[component(name = "effects")]
    Effects,
    #[component(name = "scoreboard")]
    Scoreboard,
    #[component(name = "vehicle-hearts")]
    VehicleHearts,
}

impl HudLayer {
    /// The layer called `name` in the WIT, such as `armor-bar`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|layer| layer.name() == name)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hotbar => "hotbar",
            Self::ArmorBar => "armor-bar",
            Self::HealthBar => "health-bar",
            Self::FoodBar => "food-bar",
            Self::AirBar => "air-bar",
            Self::ExperienceBar => "experience-bar",
            Self::Crosshair => "crosshair",
            Self::BossBars => "boss-bars",
            Self::Effects => "effects",
            Self::Scoreboard => "scoreboard",
            Self::VehicleHearts => "vehicle-hearts",
        }
    }

    pub const ALL: [Self; 11] = [
        Self::Hotbar,
        Self::ArmorBar,
        Self::HealthBar,
        Self::FoodBar,
        Self::AirBar,
        Self::ExperienceBar,
        Self::Crosshair,
        Self::BossBars,
        Self::Effects,
        Self::Scoreboard,
        Self::VehicleHearts,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum Placement {
    #[component(name = "before")]
    Before,
    #[component(name = "after")]
    After,
}

/// Where a vanilla layer was drawn this frame, in gui units, and the vertical
/// offset of each of its icons (jitter, regeneration wave).
#[derive(Debug, Clone, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct LayerBounds {
    pub layer: HudLayer,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[component(name = "icon-offsets")]
    pub icon_offsets: Vec<i32>,
}

/// What a `draw_hud` mod is told of the frame, in gui units.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct HudFrame {
    pub width: i32,
    pub height: i32,
    pub ticks: u64,
    #[component(name = "gui-hidden")]
    pub gui_hidden: bool,
    pub layers: Vec<LayerBounds>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct Clip {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Ops drawn right before or after a vanilla layer. Elements on the same
/// side of a layer are drawn by ascending `order`, then by the mods' chain
/// order.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct HudElement {
    pub layer: HudLayer,
    pub placement: Placement,
    pub order: i32,
    pub clip: Option<Clip>,
    #[component(name = "when-hidden")]
    pub when_hidden: bool,
    pub ops: Vec<DrawOp>,
}

/// What a `draw_hud` mod drew and the vanilla layers it replaced.
#[derive(Debug, Clone, Default, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct HudDrawn {
    pub elements: Vec<HudElement>,
    #[component(name = "hide-layers")]
    pub hide_layers: Vec<HudLayer>,
}

/// A status effect a food applies when eaten, as its `ApplyEffects` consume
/// effects list them; `harmful` is the effect's `MobEffectCategory.HARMFUL`.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct FoodEffect {
    pub id: String,
    pub amplifier: i32,
    pub duration: i32,
    pub harmful: bool,
}

/// The `food` component of a stack that is also consumable.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct Food {
    pub nutrition: i32,
    pub saturation: f32,
    #[component(name = "can-always-eat")]
    pub can_always_eat: bool,
    pub effects: Vec<FoodEffect>,
}

/// A stack as a mod sees it: read-only.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ItemView {
    pub id: String,
    pub count: i32,
    pub food: Option<Food>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct EffectView {
    pub id: String,
    pub amplifier: u32,
    pub duration: i32,
}

/// The local player as `local_player` mods read it, refreshed by the client
/// each frame. `exhaustion_estimate` is the client's estimate: the server never
/// sends the exhaustion, so the client replays what vanilla adds to it.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct PlayerView {
    pub health: f32,
    #[component(name = "max-health")]
    pub max_health: f32,
    pub absorption: f32,
    #[component(name = "food-level")]
    pub food_level: u32,
    pub saturation: f32,
    #[component(name = "exhaustion-estimate")]
    pub exhaustion_estimate: f32,
    pub armor: u32,
    #[component(name = "game-mode")]
    pub game_mode: u8,
    pub hardcore: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    #[component(name = "selected-slot")]
    pub selected_slot: u8,
    #[component(name = "main-hand")]
    pub main_hand: Option<ItemView>,
    #[component(name = "off-hand")]
    pub off_hand: Option<ItemView>,
    pub effects: Vec<EffectView>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct TooltipSpan {
    pub text: String,
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct TooltipBlock {
    pub width: i32,
    pub height: i32,
    pub ops: Vec<DrawOp>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(variant)]
pub enum TooltipLine {
    #[component(name = "text")]
    Text(Vec<TooltipSpan>),
    #[component(name = "block")]
    Block(TooltipBlock),
}

pub(crate) const MAX_HUD_ELEMENTS: usize = 64;
pub(crate) const MAX_OPS_PER_CALL: usize = 2048;
pub(crate) const MAX_TEXT_BYTES: usize = 256;
pub(crate) const MAX_TOOLTIP_LINES: usize = 32;
pub(crate) const MAX_SPANS_PER_LINE: usize = 16;

pub(crate) fn truncate_at_boundary(text: &mut String, max: usize) {
    if text.len() > max {
        let end = (0..=max)
            .rev()
            .find(|&end| text.is_char_boundary(end))
            .unwrap_or(0);
        text.truncate(end);
    }
}

impl DrawOp {
    fn is_drawable(&self) -> bool {
        match self {
            Self::Rect(rect) => rect.w >= 0 && rect.h >= 0,
            Self::Sprite(sprite) => {
                sprite.w >= 0
                    && sprite.h >= 0
                    && [sprite.u0, sprite.v0, sprite.u1, sprite.v1]
                        .iter()
                        .all(|uv| uv.is_finite())
            }
            Self::Text(_) => true,
        }
    }

    fn limit(&mut self) {
        if let Self::Text(text) = self {
            truncate_at_boundary(&mut text.text, MAX_TEXT_BYTES);
        }
    }
}

/// Drops the ops the client could not draw and the ones past `budget`, which
/// it then lowers by what was kept.
pub(crate) fn limit_ops(ops: &mut Vec<DrawOp>, budget: &mut usize) {
    ops.retain(DrawOp::is_drawable);
    ops.truncate(*budget);
    *budget -= ops.len();
    ops.iter_mut().for_each(DrawOp::limit);
}

pub(crate) fn limit_hud(elements: &mut Vec<HudElement>) {
    elements.truncate(MAX_HUD_ELEMENTS);
    let mut budget = MAX_OPS_PER_CALL;
    for element in elements.iter_mut() {
        limit_ops(&mut element.ops, &mut budget);
    }
    elements.retain(|element| !element.ops.is_empty());
}

pub(crate) fn limit_tooltip(lines: &mut Vec<TooltipLine>) {
    lines.truncate(MAX_TOOLTIP_LINES);
    let mut budget = MAX_OPS_PER_CALL;
    for line in lines.iter_mut() {
        match line {
            TooltipLine::Text(spans) => {
                spans.truncate(MAX_SPANS_PER_LINE);
                for span in spans {
                    truncate_at_boundary(&mut span.text, MAX_TEXT_BYTES);
                }
            }
            TooltipLine::Block(block) => {
                block.width = block.width.max(0);
                block.height = block.height.max(0);
                limit_ops(&mut block.ops, &mut budget);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(w: i32) -> DrawOp {
        DrawOp::Rect(DrawRect {
            x: 0,
            y: 0,
            w,
            h: 1,
            color: 0,
        })
    }

    fn element(ops: Vec<DrawOp>) -> HudElement {
        HudElement {
            layer: HudLayer::Hotbar,
            placement: Placement::After,
            order: 0,
            clip: None,
            when_hidden: false,
            ops,
        }
    }

    #[test]
    fn undrawable_ops_and_empty_elements_are_dropped() {
        let nan_uv = DrawOp::Sprite(DrawSprite {
            texture: "minecraft:x".into(),
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            u0: f32::NAN,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
            tint: 0,
        });
        let mut elements = vec![element(vec![rect(-1), nan_uv]), element(vec![rect(2)])];
        limit_hud(&mut elements);
        assert_eq!(elements, [element(vec![rect(2)])]);
    }

    #[test]
    fn ops_past_the_budget_and_long_text_are_cut() {
        let text = DrawOp::Text(DrawText {
            x: 0,
            y: 0,
            text: "é".repeat(MAX_TEXT_BYTES),
            color: 0,
            shadow: false,
        });
        let mut elements = vec![
            element(vec![text]),
            element(vec![rect(1); MAX_OPS_PER_CALL]),
        ];
        limit_hud(&mut elements);
        let DrawOp::Text(text) = &elements[0].ops[0] else {
            panic!("text kept");
        };
        assert_eq!(text.text.len(), MAX_TEXT_BYTES);
        assert_eq!(elements[1].ops.len(), MAX_OPS_PER_CALL - 1);
    }

    #[test]
    fn elements_past_the_cap_are_dropped() {
        let mut elements = vec![element(vec![rect(1)]); MAX_HUD_ELEMENTS + 5];
        limit_hud(&mut elements);
        assert_eq!(elements.len(), MAX_HUD_ELEMENTS);
    }

    #[test]
    fn tooltip_blocks_clamp_their_size_and_lines_are_capped() {
        let block = TooltipLine::Block(TooltipBlock {
            width: -3,
            height: 9,
            ops: vec![rect(1)],
        });
        let mut lines = vec![block; MAX_TOOLTIP_LINES + 4];
        limit_tooltip(&mut lines);
        assert_eq!(lines.len(), MAX_TOOLTIP_LINES);
        let TooltipLine::Block(first) = &lines[0] else {
            panic!("block kept");
        };
        assert_eq!((first.width, first.height), (0, 9));
    }
}
