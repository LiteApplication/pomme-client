use std::collections::HashMap;
use std::ops::Range;

use image::RgbaImage;
use pomme_item::components::{Consumable, ConsumeEffect, Food};
use pomme_item::{ItemStack, ItemStackData};
use pomme_mods::{
    Clip, DrawOp, EffectView, FoodEffect, HudElement, HudFrame, HudLayer, ItemView, LayerBounds,
    ModHost, Placement, PlayerView, TooltipLine as ModLine, TooltipSpan,
};
use pomme_registry::Registry;

use crate::assets::{load_image_bytes, load_resource_image};
use crate::mob_effect::{self, ActiveMobEffects};
use crate::player::LocalPlayer;
use crate::renderer::pipelines::menu_overlay::{
    BlockOp, MenuElement, SpriteId, TooltipBlock, TooltipLine,
};
use crate::resources::{ResourceId, ResourceManager};
use crate::ui::common::{self, FONT_SIZE};
use crate::ui::hud::HudLayout;
use crate::ui::text::TextSpan;

const DEFAULT_NAMESPACE: &str = "minecraft";
const OPAQUE: u32 = 0xFF00_0000;
const WHITE: [f32; 4] = [1.0; 4];
const MAX_MEASURE_PASSES: usize = 2;
const NEUTRAL_EFFECTS: [&str; 4] = ["glowing", "bad_omen", "trial_omen", "raid_omen"];

/// The images mods draw, loaded once each from a mod package or the game's
/// resources and numbered for the sprite atlas.
#[derive(Default)]
pub struct ModSprites {
    ids: HashMap<String, Option<u32>>,
    next_id: u32,
    pending: Vec<(u32, RgbaImage)>,
    preloaded: bool,
}

impl ModSprites {
    /// Loads every image the mods package for the gui in one batch, so the
    /// sprite atlas is rebuilt once, not at the first frame each is drawn.
    pub(crate) fn preload(&mut self, mods: &ModHost, resources: &dyn ResourceManager) {
        if std::mem::replace(&mut self.preloaded, true) {
            return;
        }
        for texture in mods.gui_texture_names() {
            self.resolve(&texture, mods, resources);
        }
    }

    pub(crate) fn resolve(
        &mut self,
        texture: &str,
        mods: &ModHost,
        resources: &dyn ResourceManager,
    ) -> Option<SpriteId> {
        if let Some(known) = self.ids.get(texture) {
            return known.map(SpriteId::Mod);
        }
        let image = load_texture(texture, mods, resources);
        if image.is_none() {
            tracing::warn!(texture, "A mod draws a texture that cannot be loaded");
        }
        let id = image.map(|image| {
            let id = self.next_id;
            self.next_id += 1;
            self.pending.push((id, image));
            id
        });
        self.ids.insert(texture.to_owned(), id);
        id.map(SpriteId::Mod)
    }

    /// Forgets the images of a mod, so a reload that changed them draws the
    /// new ones.
    pub fn forget_mod(&mut self, mod_id: &str) {
        let prefix = format!("{mod_id}:");
        self.ids.retain(|texture, _| !texture.starts_with(&prefix));
        self.preloaded = false;
    }

    pub fn take_pending(&mut self) -> Vec<(u32, RgbaImage)> {
        std::mem::take(&mut self.pending)
    }
}

fn load_texture(
    texture: &str,
    mods: &ModHost,
    resources: &dyn ResourceManager,
) -> Option<RgbaImage> {
    let (namespace, path) = texture
        .split_once(':')
        .unwrap_or((DEFAULT_NAMESPACE, texture));
    let packaged = mods
        .read_asset(namespace, path)
        .and_then(|bytes| load_image_bytes(&bytes).ok());
    let image = match packaged {
        Some(image) => image,
        None => {
            load_resource_image(resources, &ResourceId::from_parts(namespace, path).ok()?).ok()?
        }
    };
    Some(image.to_rgba8())
}

fn gui(px: f32, gs: f32) -> i32 {
    (px / gs).round() as i32
}

/// What the mods are told of the frame, in gui units.
pub fn hud_frame(
    layout: &HudLayout,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    ticks: u64,
    gui_hidden: bool,
) -> HudFrame {
    HudFrame {
        width: common::gui_size(screen_w, gs) as i32,
        height: common::gui_size(screen_h, gs) as i32,
        ticks,
        gui_hidden,
        layers: layout
            .layers
            .iter()
            .map(|span| LayerBounds {
                layer: span.layer,
                x: gui(span.bounds[0], gs),
                y: gui(span.bounds[1], gs),
                w: gui(span.bounds[2], gs),
                h: gui(span.bounds[3], gs),
                icon_offsets: span.icon_offsets.clone(),
            })
            .collect(),
    }
}

fn argb(color: u32) -> [f32; 4] {
    let channel = |shift: u32| ((color >> shift) & 0xFF) as f32 / 255.0;
    [channel(16), channel(8), channel(0), channel(24)]
}

/// A mod's draw ops as elements at `gs`, their gui units offset by `origin`
/// (screen pixels).
pub(crate) fn convert_op(
    op: &DrawOp,
    origin: (f32, f32),
    gs: f32,
    sprites: &mut ModSprites,
    mods: &ModHost,
    resources: &dyn ResourceManager,
    out: &mut Vec<MenuElement>,
) {
    let px_x = |value: i32| origin.0 + value as f32 * gs;
    let px_y = |value: i32| origin.1 + value as f32 * gs;
    let px = |value: i32| value as f32 * gs;
    match op {
        DrawOp::Rect(rect) => out.push(MenuElement::Rect {
            x: px_x(rect.x),
            y: px_y(rect.y),
            w: px(rect.w),
            h: px(rect.h),
            corner_radius: 0.0,
            color: argb(rect.color),
        }),
        DrawOp::Sprite(sprite) => {
            if let Some(id) = sprites.resolve(&sprite.texture, mods, resources) {
                out.push(MenuElement::SubImage {
                    x: px_x(sprite.x),
                    y: px_y(sprite.y),
                    w: px(sprite.w),
                    h: px(sprite.h),
                    sprite: id,
                    src_rect: [sprite.u0, sprite.v0, sprite.u1, sprite.v1],
                    tint: argb(sprite.tint),
                });
            }
        }
        DrawOp::Text(text) => out.push(MenuElement::McText {
            x: px_x(text.x),
            y: px_y(text.y),
            spans: vec![TextSpan::new(text.text.clone(), argb(text.color))],
            scale: FONT_SIZE * gs,
            centered: false,
            shadow: text.shadow,
        }),
    }
}

fn convert_element(
    element: &HudElement,
    gs: f32,
    sprites: &mut ModSprites,
    mods: &ModHost,
    resources: &dyn ResourceManager,
) -> Vec<MenuElement> {
    let mut out = Vec::new();
    if let Some(Clip { x, y, w, h }) = element.clip {
        out.push(MenuElement::ScissorPush {
            x: x as f32 * gs,
            y: y as f32 * gs,
            w: w as f32 * gs,
            h: h as f32 * gs,
        });
    }
    for op in &element.ops {
        convert_op(op, (0.0, 0.0), gs, sprites, mods, resources, &mut out);
    }
    if element.clip.is_some() {
        out.push(MenuElement::ScissorPop);
    }
    out
}

/// What the mods drew, in drawing order, as elements and the layer side each
/// attaches to.
pub fn convert_hud(
    mut drawn: Vec<HudElement>,
    gs: f32,
    sprites: &mut ModSprites,
    mods: &ModHost,
    resources: &dyn ResourceManager,
) -> Vec<Attached> {
    drawn.sort_by_key(|element| element.order);
    drawn
        .iter()
        .map(|element| Attached {
            layer: element.layer,
            placement: element.placement,
            elements: convert_element(element, gs, sprites, mods, resources),
        })
        .collect()
}

pub struct Attached {
    layer: HudLayer,
    placement: Placement,
    elements: Vec<MenuElement>,
}

/// What the mods drew while the gui is hidden: no layer is drawn, so the
/// elements go on top as they come.
pub fn flatten_hud(attached: Vec<Attached>) -> Vec<MenuElement> {
    attached
        .into_iter()
        .flat_map(|attached| attached.elements)
        .collect()
}

/// Inserts what the mods drew into `elements`, before or after the layer
/// each is attached to, and takes out the layers in `hidden`. A layer the
/// frame did not draw takes none.
pub fn splice_hud(
    elements: &mut Vec<MenuElement>,
    layout: &HudLayout,
    attached: Vec<Attached>,
    hidden: &[HudLayer],
) {
    let mut inserts: Vec<(usize, Vec<MenuElement>)> = attached
        .into_iter()
        .filter_map(|attached| {
            let span = layout
                .layers
                .iter()
                .find(|span| span.layer == attached.layer)?;
            let index = match attached.placement {
                Placement::Before => span.start,
                Placement::After => span.end,
            };
            Some((index, attached.elements))
        })
        .collect();
    let removed: Vec<Range<usize>> = layout
        .layers
        .iter()
        .filter(|span| hidden.contains(&span.layer))
        .map(|span| span.start..span.end)
        .collect();
    if inserts.is_empty() && removed.is_empty() {
        return;
    }
    inserts.sort_by_key(|(index, _)| *index);
    let original = std::mem::take(elements);
    let mut inserts = inserts.into_iter().peekable();
    for (i, element) in original.into_iter().enumerate() {
        while let Some((_, batch)) = inserts.next_if(|(index, _)| *index <= i) {
            elements.extend(batch);
        }
        if !removed.iter().any(|range| range.contains(&i)) {
            elements.push(element);
        }
    }
    for (_, batch) in inserts {
        elements.extend(batch);
    }
}

fn text_color(color: Option<u32>) -> [f32; 4] {
    match color {
        None => WHITE,
        Some(color) if color >> 24 == 0 => argb(color | OPAQUE),
        Some(color) => argb(color),
    }
}

fn block_op(
    op: &DrawOp,
    sprites: &mut ModSprites,
    mods: &ModHost,
    resources: &dyn ResourceManager,
) -> Option<BlockOp> {
    let unit = |value: i32| value as f32;
    Some(match op {
        DrawOp::Rect(rect) => BlockOp::Rect {
            x: unit(rect.x),
            y: unit(rect.y),
            w: unit(rect.w),
            h: unit(rect.h),
            color: argb(rect.color),
        },
        DrawOp::Sprite(sprite) => BlockOp::Sprite {
            x: unit(sprite.x),
            y: unit(sprite.y),
            w: unit(sprite.w),
            h: unit(sprite.h),
            sprite: sprites.resolve(&sprite.texture, mods, resources)?,
            src_rect: [sprite.u0, sprite.v0, sprite.u1, sprite.v1],
            tint: argb(sprite.tint),
        },
        DrawOp::Text(text) => BlockOp::Text {
            x: unit(text.x),
            y: unit(text.y),
            spans: vec![TextSpan::new(text.text.clone(), argb(text.color))],
            shadow: text.shadow,
        },
    })
}

fn tooltip_span(span: &TooltipSpan) -> TextSpan {
    TextSpan {
        bold: span.bold,
        italic: span.italic,
        ..TextSpan::new(span.text.clone(), text_color(span.color))
    }
}

fn tooltip_line(
    line: &ModLine,
    sprites: &mut ModSprites,
    mods: &ModHost,
    resources: &dyn ResourceManager,
) -> TooltipLine {
    match line {
        ModLine::Text(spans) => TooltipLine::from_spans(spans.iter().map(tooltip_span).collect()),
        ModLine::Block(block) => TooltipLine::from_block(TooltipBlock {
            width: block.width,
            height: block.height,
            ops: block
                .ops
                .iter()
                .filter_map(|op| block_op(op, sprites, mods, resources))
                .collect(),
        }),
    }
}

/// Calls `draw` and, while mods asked the width of text the font has not
/// measured, measures it and calls again, so what is drawn holds exact widths.
pub fn with_text_widths<T>(
    mods: &mut ModHost,
    measure: &dyn Fn(&str) -> f32,
    mut draw: impl FnMut(&mut ModHost) -> T,
) -> T {
    let mut drawn = draw(mods);
    for _ in 0..MAX_MEASURE_PASSES {
        let wanted = mods.unmeasured_text();
        if wanted.is_empty() {
            break;
        }
        mods.set_text_widths(wanted.into_iter().map(|text| {
            let width = measure(&text).round() as i32;
            (text, width)
        }));
        drawn = draw(mods);
    }
    drawn
}

/// What the `draw_hud` mods drew for `frame`, as elements, and the vanilla
/// layers they replace.
pub fn draw_mods(
    mods: &mut ModHost,
    sprites: &mut ModSprites,
    resources: &dyn ResourceManager,
    measure: &dyn Fn(&str) -> f32,
    frame: &HudFrame,
    gs: f32,
) -> (Vec<Attached>, Vec<HudLayer>) {
    let drawn = with_text_widths(mods, measure, |mods| mods.draw_hud(frame));
    (
        convert_hud(drawn.elements, gs, sprites, mods, resources),
        drawn.hide_layers,
    )
}

/// Appends what the `item_tooltip` mods add to every item tooltip drawn this
/// frame.
pub fn add_item_tooltips(
    elements: &mut [MenuElement],
    advanced: bool,
    measure: &dyn Fn(&str) -> f32,
    mods: &mut ModHost,
    sprites: &mut ModSprites,
    resources: &dyn ResourceManager,
) {
    for element in elements {
        let MenuElement::TooltipLines {
            lines,
            subject: Some(subject),
            ..
        } = element
        else {
            continue;
        };
        let view = data_view(subject);
        let added = with_text_widths(mods, measure, |mods| mods.item_tooltip(&view, advanced));
        lines.extend(
            added
                .iter()
                .map(|line| tooltip_line(line, sprites, mods, resources)),
        );
    }
}

fn is_harmful(effect_name: &str, beneficial: bool) -> bool {
    !beneficial && !NEUTRAL_EFFECTS.contains(&effect_name)
}

fn food_effects(consumable: &Consumable) -> Vec<FoodEffect> {
    consumable
        .on_consume_effects
        .iter()
        .filter_map(|effect| match effect {
            ConsumeEffect::ApplyEffects { effects, .. } => Some(effects),
            _ => None,
        })
        .flatten()
        .map(|instance| {
            let beneficial =
                mob_effect::info(instance.id.to_u32()).is_some_and(|info| info.beneficial);
            FoodEffect {
                id: instance.id.to_str().to_owned(),
                amplifier: instance.details.amplifier,
                duration: instance.details.duration,
                harmful: is_harmful(
                    instance.id.to_str().trim_start_matches("minecraft:"),
                    beneficial,
                ),
            }
        })
        .collect()
}

/// The stack as a mod sees it; the food only when it is also consumable.
fn data_view(data: &ItemStackData) -> ItemView {
    let food = data
        .component::<Food>()
        .zip(data.component::<Consumable>())
        .map(|(food, consumable)| pomme_mods::Food {
            nutrition: food.nutrition,
            saturation: food.saturation,
            can_always_eat: food.can_always_eat,
            effects: food_effects(&consumable),
        });
    ItemView {
        id: data.kind.to_str().to_owned(),
        count: data.count,
        food,
    }
}

fn item_view(stack: &ItemStack) -> Option<ItemView> {
    stack.as_present().map(data_view)
}

fn effect_views(effects: &ActiveMobEffects) -> Vec<EffectView> {
    effects
        .sorted()
        .iter()
        .filter_map(|effect| {
            Some(EffectView {
                id: format!("minecraft:{}", mob_effect::info(effect.effect_id)?.name),
                amplifier: u32::try_from(effect.amplifier).unwrap_or(0),
                duration: effect.duration,
            })
        })
        .collect()
}

/// The local player as `local_player` mods read it. The server never sends
/// exhaustion, so it is the client's estimate.
pub fn player_view(
    player: &LocalPlayer,
    hardcore: bool,
    selected_slot: u8,
    effects: &ActiveMobEffects,
) -> PlayerView {
    PlayerView {
        health: player.health,
        max_health: player.max_health,
        absorption: player.absorption,
        food_level: player.food,
        saturation: player.saturation,
        exhaustion_estimate: player.exhaustion.value(),
        armor: player.armor,
        game_mode: player.game_mode,
        hardcore,
        x: player.position.x,
        y: player.position.y,
        z: player.position.z,
        selected_slot,
        main_hand: player
            .inventory
            .hotbar_slots()
            .get(usize::from(selected_slot))
            .and_then(item_view),
        off_hand: item_view(player.inventory.offhand()),
        effects: effect_views(effects),
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;
    use crate::ui::hud::LayerSpan;

    #[test]
    fn forgetting_a_mod_drops_its_images_and_keeps_numbers_unique() {
        let mut sprites = ModSprites::default();
        sprites.ids.extend([
            ("cam:icon.png".to_owned(), Some(0)),
            ("cam:missing.png".to_owned(), None),
            ("other:icon.png".to_owned(), Some(1)),
            ("minecraft:textures/item/apple.png".to_owned(), Some(2)),
        ]);
        sprites.next_id = 3;
        sprites.forget_mod("cam");
        let mut left: Vec<_> = sprites.ids.keys().cloned().collect();
        left.sort();
        assert_eq!(
            left,
            ["minecraft:textures/item/apple.png", "other:icon.png"]
        );
        assert_eq!(sprites.next_id, 3);
    }

    fn layout() -> HudLayout {
        HudLayout {
            layers: vec![
                LayerSpan {
                    layer: HudLayer::Hotbar,
                    start: 0,
                    end: 2,
                    bounds: [0.0; 4],
                    icon_offsets: Vec::new(),
                },
                LayerSpan {
                    layer: HudLayer::FoodBar,
                    start: 2,
                    end: 4,
                    bounds: [0.0; 4],
                    icon_offsets: Vec::new(),
                },
            ],
        }
    }

    fn rect(x: f32) -> MenuElement {
        MenuElement::Rect {
            x,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            corner_radius: 0.0,
            color: [1.0; 4],
        }
    }

    fn attached(layer: HudLayer, placement: Placement, x: f32) -> Attached {
        Attached {
            layer,
            placement,
            elements: vec![rect(x)],
        }
    }

    fn xs(elements: &[MenuElement]) -> Vec<f32> {
        elements
            .iter()
            .filter_map(|element| match element {
                MenuElement::Rect { x, .. } => Some(*x),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn colors_are_unpacked_from_argb() {
        assert_eq!(argb(0x80FF_0000), [1.0, 0.0, 0.0, 128.0 / 255.0]);
    }

    #[test]
    fn a_tooltip_color_without_alpha_is_opaque() {
        assert_eq!(text_color(None), [1.0; 4]);
        assert_eq!(text_color(Some(0x00FF_0000)), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(text_color(Some(0x80FF_0000))[3], 128.0 / 255.0);
    }

    #[test]
    fn a_food_item_shows_its_nutrition_and_harmful_effects() {
        let apple = data_view(&ItemStackData::new(ItemKind::Apple, 3));
        assert_eq!((apple.id.as_str(), apple.count), ("minecraft:apple", 3));
        let food = apple.food.expect("an apple is food");
        assert_eq!(food.nutrition, 4);
        assert!(food.effects.is_empty());

        let flesh = data_view(&ItemStackData::new(ItemKind::RottenFlesh, 1));
        let effects = flesh.food.expect("rotten flesh is food").effects;
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].id, "minecraft:hunger");
        assert!(effects[0].harmful);

        assert_eq!(
            data_view(&ItemStackData::new(ItemKind::Stone, 1)).food,
            None
        );
    }

    #[test]
    fn neutral_effects_are_not_harmful() {
        assert!(!is_harmful("speed", true));
        assert!(is_harmful("hunger", false));
        assert!(!is_harmful("glowing", false));
    }

    #[test]
    fn frames_report_the_layers_in_gui_units() {
        let mut layout = layout();
        layout.layers[1].bounds = [200.0, 100.0, 162.0, 18.0];
        layout.layers[1].icon_offsets = vec![0, -2];
        let frame = hud_frame(&layout, 640.0, 480.0, 2.0, 7, true);
        assert_eq!((frame.width, frame.height, frame.ticks), (320, 240, 7));
        assert!(frame.gui_hidden);
        assert_eq!(
            frame.layers[1],
            LayerBounds {
                layer: HudLayer::FoodBar,
                x: 100,
                y: 50,
                w: 81,
                h: 9,
                icon_offsets: vec![0, -2],
            }
        );
    }

    #[test]
    fn elements_splice_before_and_after_their_layer_in_order() {
        let mut elements: Vec<MenuElement> = (0..4).map(|i| rect(i as f32)).collect();
        let drawn = vec![
            attached(HudLayer::FoodBar, Placement::Before, 10.0),
            attached(HudLayer::FoodBar, Placement::Before, 11.0),
            attached(HudLayer::FoodBar, Placement::After, 20.0),
            attached(HudLayer::AirBar, Placement::After, 99.0),
        ];
        splice_hud(&mut elements, &layout(), drawn, &[]);
        assert_eq!(xs(&elements), [0.0, 1.0, 10.0, 11.0, 2.0, 3.0, 20.0]);
    }

    #[test]
    fn a_hidden_layer_is_replaced_by_what_is_attached_to_it() {
        let mut elements: Vec<MenuElement> = (0..4).map(|i| rect(i as f32)).collect();
        let drawn = vec![attached(HudLayer::FoodBar, Placement::After, 20.0)];
        splice_hud(&mut elements, &layout(), drawn, &[HudLayer::FoodBar]);
        assert_eq!(xs(&elements), [0.0, 1.0, 20.0]);
        let mut elements: Vec<MenuElement> = (0..4).map(|i| rect(i as f32)).collect();
        splice_hud(&mut elements, &layout(), Vec::new(), &[HudLayer::Hotbar]);
        assert_eq!(xs(&elements), [2.0, 3.0]);
    }

    #[test]
    fn with_the_gui_hidden_elements_keep_their_order_without_layers() {
        let drawn = vec![
            attached(HudLayer::FoodBar, Placement::After, 1.0),
            attached(HudLayer::Hotbar, Placement::Before, 2.0),
        ];
        assert_eq!(xs(&flatten_hud(drawn)), [1.0, 2.0]);
    }
}
