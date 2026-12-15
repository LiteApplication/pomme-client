mod food;

use food::{FoodOutline, MAX_EXHAUSTION};
use pomme_sdk::hud::{DrawContext, HudElementRegistry, VanillaHudElements};
use pomme_sdk::keys::{KeyMapping, KeyMappingHelper};
use pomme_sdk::tooltip::{BlockContext, Food, ItemStack, ItemTooltipCallback, TooltipLines};
use pomme_sdk::{Identifier, LocalPlayer, lifecycle, mod_main};

mod_main!("pomme.mod.json");

const ICONS: &str = "appleskin:textures/icons.png";
const HUNGER_OUTLINE: &str = "appleskin:textures/gui/sprites/tooltip_hunger_outline.png";
const SPRITES: &str = "minecraft:textures/gui/sprites/hud";
const TEXTURE_SIZE: f32 = 256.0;
const ICON: i32 = 9;
const SMALL_ICON: i32 = 7;
const FOOD_BAR_WIDTH: i32 = 81;
const FOOD_ICON_STRIDE: i32 = 8;
const MAX_ICONS: i32 = 10;
const BLOCK_HEIGHT: i32 = 9 + 1 + 7 + 3;
const TEXT_COLOR: u32 = 0xFFAA_AAAA;
const WHITE: u32 = 0x00FF_FFFF;
const EXHAUSTION_ALPHA: u32 = 0xBF;
const BACKGROUND_FRACTION: f32 = 0.25;

fn with_alpha(alpha: f32) -> u32 {
    ((alpha.clamp(0.0, 1.0) * 255.0) as u32) << 24 | WHITE
}

fn icon_uv(u: i32, v: i32, size: i32) -> [f32; 4] {
    let at = |value: i32| value as f32 / TEXTURE_SIZE;
    [at(u), at(v), at(u + size), at(v + size)]
}

fn food_sprite(rotten: bool, kind: &str) -> String {
    let suffix = if rotten { "_hunger" } else { "" };
    format!("{SPRITES}/food_{kind}{suffix}.png")
}

fn heart_sprite(hardcore: bool, kind: &str) -> String {
    let name = match (hardcore, kind) {
        (true, "container") => "container_hardcore".to_owned(),
        (true, kind) => format!("hardcore_{kind}"),
        (false, kind) => kind.to_owned(),
    };
    format!("{SPRITES}/heart/{name}.png")
}

fn held_food(player: &LocalPlayer) -> Option<Food> {
    [&player.main_hand, &player.off_hand]
        .into_iter()
        .flatten()
        .filter_map(|stack| stack.food.clone())
        .find(|food| food::can_eat(player.food_level, player.game_mode, food.can_always_eat))
}

fn food_origin(context: &DrawContext<'_>) -> Option<(i32, i32)> {
    let bounds = context.layer_bounds(VanillaHudElements::FOOD_BAR)?;
    Some((bounds.x + bounds.width, bounds.y))
}

fn saturation_overlay(
    context: &mut DrawContext<'_>,
    origin: (i32, i32),
    saturation_level: f32,
    gained: f32,
    alpha: f32,
) {
    if saturation_level + gained < 0.0 {
        return;
    }
    let modified = (saturation_level + gained).clamp(0.0, 20.0);
    let end = (modified / 2.0).ceil() as i32;
    let start = if gained == 0.0 {
        0
    } else {
        (saturation_level / 2.0).max(0.0) as i32
    };
    for i in start..end.min(MAX_ICONS) {
        let effective = modified / 2.0 - i as f32;
        let u = if effective >= 1.0 {
            3 * ICON
        } else if effective > 0.5 {
            2 * ICON
        } else if effective > 0.25 {
            ICON
        } else {
            0
        };
        let x = origin.0 - i * FOOD_ICON_STRIDE - ICON;
        context.blit_region(
            ICONS,
            [x, origin.1, ICON, ICON],
            icon_uv(u, 0, ICON),
            with_alpha(alpha),
        );
    }
}

fn hunger_overlay(
    context: &mut DrawContext<'_>,
    origin: (i32, i32),
    food_level: u32,
    restored: i32,
    rotten: bool,
    alpha: f32,
) {
    if restored <= 0 {
        return;
    }
    let level = i32::try_from(food_level).unwrap_or(0);
    let modified = (level + restored).clamp(0, 20);
    let start = (level / 2).max(0);
    let end = (modified as f32 / 2.0).ceil() as i32;
    for i in start..end.min(MAX_ICONS) {
        let x = origin.0 - i * FOOD_ICON_STRIDE - ICON;
        let rect = [x, origin.1, ICON, ICON];
        let uv = [0.0, 0.0, 1.0, 1.0];
        context.blit_region(
            &food_sprite(rotten, "empty"),
            rect,
            uv,
            with_alpha(alpha * BACKGROUND_FRACTION),
        );
        let kind = if i * 2 + 1 == modified {
            "half"
        } else {
            "full"
        };
        context.blit_region(&food_sprite(rotten, kind), rect, uv, with_alpha(alpha));
    }
}

fn exhaustion_underlay(context: &mut DrawContext<'_>, origin: (i32, i32), exhaustion: f32) {
    let ratio = (exhaustion / MAX_EXHAUSTION).clamp(0.0, 1.0);
    let width = (ratio * FOOD_BAR_WIDTH as f32) as i32;
    if width <= 0 {
        return;
    }
    let u = FOOD_BAR_WIDTH - width;
    let uv = [
        u as f32 / TEXTURE_SIZE,
        18.0 / TEXTURE_SIZE,
        FOOD_BAR_WIDTH as f32 / TEXTURE_SIZE,
        27.0 / TEXTURE_SIZE,
    ];
    context.blit_region(
        ICONS,
        [origin.0 - width, origin.1, width, ICON],
        uv,
        EXHAUSTION_ALPHA << 24 | WHITE,
    );
}

fn health_overlay(context: &mut DrawContext<'_>, player: &LocalPlayer, food: &Food, alpha: f32) {
    let Some(bounds) = context.layer_bounds(VanillaHudElements::HEALTH_BAR) else {
        return;
    };
    let effects: Vec<&str> = player.effects.iter().map(|e| e.id.as_str()).collect();
    if !food::shows_estimated_health(player.food_level, &effects) {
        return;
    }
    let increment = food::estimated_health_increment(
        player.health,
        player.max_health,
        player.food_level,
        player.saturation,
        player.exhaustion_estimate,
        food,
    );
    let modified = (player.health + increment).min(player.max_health);
    if modified <= player.health {
        return;
    }
    let offsets = food::heart_offsets(player.max_health, player.absorption);
    let start = (player.health.ceil() / 2.0).max(0.0) as usize;
    let end = (modified / 2.0).ceil().max(0.0) as usize;
    let fixed = modified.ceil() as i32;
    for (i, &(dx, dy)) in offsets.iter().enumerate().take(end).skip(start) {
        let wobble = bounds.icon_offsets.get(i).copied().unwrap_or(0);
        let rect = [bounds.x + dx, bounds.y + dy + wobble, ICON, ICON];
        let uv = [0.0, 0.0, 1.0, 1.0];
        context.blit_region(
            &heart_sprite(player.hardcore, "container"),
            rect,
            uv,
            with_alpha(alpha * BACKGROUND_FRACTION),
        );
        let kind = if i as i32 * 2 + 1 == fixed {
            "half"
        } else {
            "full"
        };
        context.blit_region(
            &heart_sprite(player.hardcore, kind),
            rect,
            uv,
            with_alpha(alpha),
        );
    }
}

fn exhaustion_layer(context: &mut DrawContext<'_>) {
    if !ids::SETTING_EXHAUSTION_UNDERLAY.get() {
        return;
    }
    let (Some(player), Some(origin)) = (LocalPlayer::get(), food_origin(context)) else {
        return;
    };
    if player.exhaustion_estimate > 0.0 {
        exhaustion_underlay(context, origin, player.exhaustion_estimate);
    }
}

fn food_layer(context: &mut DrawContext<'_>) {
    let (Some(player), Some(origin)) = (LocalPlayer::get(), food_origin(context)) else {
        return;
    };
    if ids::SETTING_SATURATION_OVERLAY.get() {
        saturation_overlay(context, origin, player.saturation, 0.0, 1.0);
    }
    if !ids::SETTING_HELD_FOOD_PREVIEW.get() {
        return;
    }
    let Some(held) = held_food(&player) else {
        return;
    };
    let alpha = food::flash_alpha(context.ticks());
    hunger_overlay(
        context,
        origin,
        player.food_level,
        held.nutrition,
        food::is_rotten(&held),
        alpha,
    );
    if ids::SETTING_SATURATION_OVERLAY.get() {
        let level = player.food_level as f32 + held.nutrition as f32;
        let new_saturation = player.saturation + held.saturation;
        let gained = if new_saturation > level {
            level - player.saturation
        } else {
            held.saturation
        };
        saturation_overlay(context, origin, player.saturation, gained, alpha);
    }
}

fn health_layer(context: &mut DrawContext<'_>) {
    if !ids::SETTING_HELD_FOOD_PREVIEW.get() {
        return;
    }
    let Some(player) = LocalPlayer::get() else {
        return;
    };
    if let Some(held) = held_food(&player) {
        health_overlay(context, &player, &held, food::flash_alpha(context.ticks()));
    }
}

/// How many icons `value` takes at `per_icon` each: past ten, one icon with the
/// count as text.
fn icons(value: f32, per_icon: f32, force_text: bool) -> (i32, Option<String>) {
    let count = (value.abs() / per_icon).ceil() as i32;
    if count > MAX_ICONS || (force_text && count == 0) {
        (
            1,
            Some(format!("x{}", if value < 0.0 { -count } else { count })),
        )
    } else {
        (count, None)
    }
}

fn text_width(text: &Option<String>) -> i32 {
    text.as_deref().map_or(0, pomme_sdk::text::width)
}

fn food_kind(half: bool) -> &'static str {
    if half { "half" } else { "full" }
}

fn tooltip_hunger(food: &Food, block: &mut BlockContext, bars: i32, text: &Option<String>) {
    let rotten = food::is_rotten(food);
    let uv = [0.0, 0.0, 1.0, 1.0];
    for slot in 0..bars {
        let i = slot * 2;
        let rect = [(bars - 1 - slot) * ICON, 0, ICON, ICON];
        block.blit_region(&food_sprite(false, "empty"), rect, uv, with_alpha(1.0));
        let outline = FoodOutline::of(food.nutrition, i);
        if outline != FoodOutline::Normal {
            block.blit_region(HUNGER_OUTLINE, rect, uv, outline.argb());
        }
        let sprite = food_sprite(rotten, food_kind(food.nutrition - 1 == i));
        block.blit_region(&sprite, rect, uv, with_alpha(BACKGROUND_FRACTION));
        if food.nutrition > i {
            block.blit_region(&sprite, rect, uv, with_alpha(1.0));
        }
    }
    if let Some(text) = text {
        block.draw_text(text, bars * ICON + 1, 1, TEXT_COLOR, true);
    }
}

fn tooltip_saturation(food: &Food, block: &mut BlockContext, bars: i32, text: &Option<String>) {
    let amount = food.saturation.abs();
    let v = if food.saturation >= 0.0 { 27 } else { 34 };
    for slot in 0..bars {
        let i = (slot * 2) as f32;
        let effective = (amount - i) / 2.0;
        let u = if effective >= 1.0 {
            21
        } else if effective > 0.5 {
            14
        } else if effective > 0.25 {
            7
        } else if effective > 0.0 {
            0
        } else {
            28
        };
        let alpha = if amount <= i { 0.5 } else { 1.0 };
        block.blit_region(
            ICONS,
            [
                (bars - 1 - slot) * SMALL_ICON,
                ICON + 1,
                SMALL_ICON,
                SMALL_ICON,
            ],
            icon_uv(u, v, SMALL_ICON),
            with_alpha(alpha),
        );
    }
    if let Some(text) = text {
        block.draw_text(text, bars * SMALL_ICON + 1, ICON + 1, TEXT_COLOR, true);
    }
}

fn food_tooltip(stack: &ItemStack, show_key: KeyMapping, lines: &mut TooltipLines) {
    let shown = ids::SETTING_TOOLTIPS.get()
        && (!ids::SETTING_TOOLTIPS_NEED_KEY.get() || show_key.is_down());
    let Some(food) = stack.food.clone().filter(|_| shown) else {
        return;
    };
    let (hunger_bars, hunger_text) = icons(food.nutrition as f32, 2.0, false);
    if hunger_bars == 0 {
        return;
    }
    let (saturation_bars, saturation_text) = icons(food.saturation, 2.0, true);
    let width = (hunger_bars * ICON + text_width(&hunger_text))
        .max(saturation_bars * SMALL_ICON + text_width(&saturation_text));
    lines.add_block(width, BLOCK_HEIGHT, |block| {
        tooltip_hunger(&food, block, hunger_bars, &hunger_text);
        tooltip_saturation(&food, block, saturation_bars, &saturation_text);
    });
}

#[lifecycle(register)]
fn register() {
    let show_key = KeyMappingHelper::register_key_mapping(ids::KEY_SHOW_VALUES);
    HudElementRegistry::attach_element_before(
        VanillaHudElements::FOOD_BAR,
        Identifier::new(ids::MOD_ID, "exhaustion"),
        exhaustion_layer,
    );
    HudElementRegistry::attach_element_after(
        VanillaHudElements::FOOD_BAR,
        Identifier::new(ids::MOD_ID, "food"),
        food_layer,
    );
    HudElementRegistry::attach_element_after(
        VanillaHudElements::HEALTH_BAR,
        Identifier::new(ids::MOD_ID, "health"),
        health_layer,
    );
    ItemTooltipCallback::register(move |stack, _advanced, lines| {
        food_tooltip(stack, show_key, lines);
    });
}
