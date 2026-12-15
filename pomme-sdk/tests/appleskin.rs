use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{
    DrawOp, Food, FoodEffect, HudElement, HudFrame, HudLayer, ItemView, KeyState, LayerBounds,
    ModHost, Placement, PlayerView, SettingValue, TooltipLine,
};

mod common;

use common::{Installed, build, install as install_example, load};

const EXAMPLE: &str = "appleskin";
const ICONS: &str = "appleskin:textures/icons.png";
const FOOD_BAR: LayerBounds = LayerBounds {
    layer: HudLayer::FoodBar,
    x: 100,
    y: 200,
    w: 81,
    h: 9,
    icon_offsets: Vec::new(),
};
const HEALTH_BAR: LayerBounds = LayerBounds {
    layer: HudLayer::HealthBar,
    x: 10,
    y: 200,
    w: 81,
    h: 9,
    icon_offsets: Vec::new(),
};

fn built_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(EXAMPLE, ""))
}

fn install() -> Installed {
    install_example(EXAMPLE, built_wasm())
}

fn food(nutrition: i32, saturation: f32, effects: Vec<FoodEffect>) -> Food {
    Food {
        nutrition,
        saturation,
        can_always_eat: false,
        effects,
    }
}

fn stack(id: &str, food: Option<Food>) -> ItemView {
    ItemView {
        id: id.into(),
        count: 1,
        food,
    }
}

fn player(food_level: u32, saturation: f32, main_hand: Option<ItemView>) -> PlayerView {
    PlayerView {
        health: 10.0,
        max_health: 20.0,
        absorption: 0.0,
        food_level,
        saturation,
        exhaustion_estimate: 0.0,
        armor: 0,
        game_mode: 0,
        hardcore: false,
        x: 0.0,
        y: 64.0,
        z: 0.0,
        selected_slot: 0,
        main_hand,
        off_hand: None,
        effects: Vec::new(),
    }
}

fn frame(ticks: u64) -> HudFrame {
    HudFrame {
        width: 320,
        height: 240,
        ticks,
        gui_hidden: false,
        layers: vec![FOOD_BAR, HEALTH_BAR],
    }
}

fn set(host: &mut ModHost, setting: &str, value: bool) {
    host.set_setting(EXAMPLE, setting, SettingValue::Bool(value))
        .expect("a declared setting");
}

fn draw(host: &mut ModHost, view: &PlayerView, ticks: u64) -> Vec<HudElement> {
    host.sync_player(Some(view));
    host.draw_hud(&frame(ticks)).elements
}

fn sprites(element: &HudElement) -> Vec<(&str, i32, i32, i32)> {
    element
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Sprite(sprite) => Some((sprite.texture.as_str(), sprite.x, sprite.y, sprite.w)),
            _ => None,
        })
        .collect()
}

fn after(elements: &[HudElement], layer: HudLayer) -> Vec<&HudElement> {
    elements
        .iter()
        .filter(|e| e.layer == layer && e.placement == Placement::After)
        .collect()
}

fn tooltip_block(host: &mut ModHost, stack: &ItemView) -> Option<(i32, i32, usize)> {
    host.item_tooltip(stack, false)
        .into_iter()
        .find_map(|line| match line {
            TooltipLine::Block(block) => Some((block.width, block.height, block.ops.len())),
            TooltipLine::Text(_) => None,
        })
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_hooks_settings_and_keybind_are_declared_and_the_mod_registers() {
    let installed = install();
    let host = &installed.host;
    assert!(host.wants(pomme_mods::Hook::Hud));
    assert!(host.wants(pomme_mods::Hook::ItemTooltip));
    assert!(host.wants(pomme_mods::Hook::LocalPlayer));
    let entry = host.entries().next().expect("one mod");
    assert_eq!(entry.disabled, None);
    for id in [
        "tooltips",
        "saturation_overlay",
        "exhaustion_underlay",
        "held_food_preview",
    ] {
        assert_eq!(
            entry.settings.get(id),
            Some(&SettingValue::Bool(true)),
            "{id}"
        );
    }
    assert_eq!(
        entry.settings.get("tooltips_need_key"),
        Some(&SettingValue::Bool(false))
    );
    let keys: Vec<_> = host
        .keybinds()
        .map(|(mod_id, key)| (mod_id, key.id.as_str(), key.default.as_deref()))
        .collect();
    assert_eq!(keys, [("appleskin", "show_values", Some("Left Shift"))]);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn its_textures_are_package_assets() {
    let installed = install();
    let host = &installed.host;
    assert!(host.read_asset("appleskin", "textures/icons.png").is_some());
    assert!(host.read_asset("appleskin", "../mod.wasm").is_none());
    assert!(
        host.read_asset("appleskin", "textures/missing.png")
            .is_none()
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn without_a_player_nothing_is_drawn() {
    let mut installed = install();
    installed.host.sync_player(None);
    assert!(installed.host.draw_hud(&frame(0)).elements.is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn saturation_is_drawn_over_the_food_bar_icon_by_icon() {
    let mut installed = install();
    let elements = draw(&mut installed.host, &player(15, 5.0, None), 0);
    let food = after(&elements, HudLayer::FoodBar);
    assert_eq!(food.len(), 1);
    let icons = sprites(food[0]);
    assert_eq!(icons.len(), 3);
    assert!(icons.iter().all(|(texture, ..)| *texture == ICONS));
    assert_eq!(icons[0].1, 100 + 81 - 9);
    assert_eq!(icons[1].1, 100 + 81 - 8 - 9);
    assert!(icons.iter().all(|(_, _, y, w)| *y == 200 && *w == 9));
    assert!(after(&elements, HudLayer::HealthBar).is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_held_food_previews_hunger_saturation_and_health_and_pulses() {
    let mut installed = install();
    let apple = stack("minecraft:apple", Some(food(4, 2.4, Vec::new())));
    let view = PlayerView {
        health: 10.0,
        ..player(15, 0.0, Some(apple))
    };
    let elements = draw(&mut installed.host, &view, 16);
    let food_layer = after(&elements, HudLayer::FoodBar)[0];
    let restored: Vec<_> = sprites(food_layer)
        .into_iter()
        .filter(|(texture, ..)| texture.starts_with("minecraft:textures/gui/sprites/hud/food_"))
        .collect();
    assert_eq!(
        restored.len(),
        6,
        "three icons, each with its faint empty one"
    );
    assert_eq!(restored[0].1, 100 + 81 - 7 * 8 - 9);
    assert!(
        sprites(food_layer)
            .iter()
            .any(|(texture, ..)| *texture == ICONS)
    );
    let health = after(&elements, HudLayer::HealthBar);
    assert_eq!(health.len(), 1, "hurt, and the food reaches 18");
    assert!(
        sprites(health[0])
            .iter()
            .all(|(texture, ..)| texture.contains("/heart/"))
    );

    let mut tint = |ticks| {
        let elements = draw(&mut installed.host, &view, ticks);
        let layer = after(&elements, HudLayer::FoodBar)[0];
        layer.ops.iter().find_map(|op| match op {
            DrawOp::Sprite(sprite) if sprite.texture.ends_with("food_full.png") => {
                Some(sprite.tint >> 24)
            }
            _ => None,
        })
    };
    assert_eq!(tint(0), Some(0));
    assert!(tint(16) > tint(4));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_full_player_does_not_preview_food_and_toggles_switch_the_parts_off() {
    let mut installed = install();
    let apple = stack("minecraft:apple", Some(food(4, 2.4, Vec::new())));
    let full = player(20, 0.0, Some(apple.clone()));
    let elements = draw(&mut installed.host, &full, 16);
    assert!(elements.is_empty(), "{elements:?}");

    let hungry = player(10, 3.0, Some(apple));
    set(&mut installed.host, "held_food_preview", false);
    let elements = draw(&mut installed.host, &hungry, 16);
    assert!(after(&elements, HudLayer::HealthBar).is_empty());
    assert_eq!(sprites(after(&elements, HudLayer::FoodBar)[0]).len(), 2);
    set(&mut installed.host, "saturation_overlay", false);
    assert!(draw(&mut installed.host, &hungry, 16).is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_rotten_food_uses_the_hunger_sprites() {
    let mut installed = install();
    let rotten = stack(
        "minecraft:rotten_flesh",
        Some(food(
            4,
            0.8,
            vec![FoodEffect {
                id: "minecraft:hunger".into(),
                amplifier: 0,
                duration: 600,
                harmful: true,
            }],
        )),
    );
    let elements = draw(&mut installed.host, &player(10, 0.0, Some(rotten)), 16);
    assert!(
        sprites(after(&elements, HudLayer::FoodBar)[0])
            .iter()
            .any(|(texture, ..)| texture.ends_with("food_full_hunger.png"))
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_estimated_exhaustion_is_drawn_under_the_food_bar_once_it_is_above_zero() {
    let mut installed = install();
    let view = player(20, 0.0, None);
    assert!(draw(&mut installed.host, &view, 0).is_empty());

    let tracked = PlayerView {
        exhaustion_estimate: 2.0,
        ..view
    };
    let elements = draw(&mut installed.host, &tracked, 0);
    let under: Vec<_> = elements
        .iter()
        .filter(|e| e.layer == HudLayer::FoodBar && e.placement == Placement::Before)
        .collect();
    assert_eq!(under.len(), 1);
    let icons = sprites(under[0]);
    assert_eq!(icons, [(ICONS, 100 + 81 - 40, 200, 40)]);
    set(&mut installed.host, "exhaustion_underlay", false);
    assert!(draw(&mut installed.host, &tracked, 0).is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_food_tooltip_adds_a_block_sized_for_its_icons() {
    let mut installed = install();
    let apple = stack("minecraft:apple", Some(food(4, 2.4, Vec::new())));
    let (width, height, ops) = tooltip_block(&mut installed.host, &apple).expect("a block");
    assert_eq!((width, height), (18, 20));
    assert!(ops > 4);

    let feast = stack("minecraft:feast", Some(food(40, 30.0, Vec::new())));
    let (width, _, _) = tooltip_block(&mut installed.host, &feast).expect("a block");
    assert!(width > 9, "icons are replaced by a count: {width}");

    assert_eq!(
        tooltip_block(&mut installed.host, &stack("minecraft:stone", None)),
        None
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_turned_off_setting_stays_off_after_a_restart() {
    let mut installed = install();
    set(&mut installed.host, "saturation_overlay", false);
    let mut restarted = load(&installed.dir);
    let elements = draw(&mut restarted, &player(15, 5.0, None), 0);
    assert!(elements.is_empty(), "{elements:?}");
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_tooltip_toggle_and_key_gate_it() {
    let mut installed = install();
    let apple = stack("minecraft:apple", Some(food(4, 2.4, Vec::new())));
    set(&mut installed.host, "tooltips_need_key", true);
    assert_eq!(tooltip_block(&mut installed.host, &apple), None);
    installed.host.sync_keys(|_, _| KeyState {
        held: true,
        just_pressed: true,
        clicks: 0,
    });
    assert!(tooltip_block(&mut installed.host, &apple).is_some());
    set(&mut installed.host, "tooltips", false);
    assert_eq!(tooltip_block(&mut installed.host, &apple), None);
}
