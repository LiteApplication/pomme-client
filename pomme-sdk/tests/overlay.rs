use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{
    DrawOp, HudFrame, HudLayer, ItemView, LayerBounds, ModHost, PlayerAction, TooltipLine,
};

mod common;

use common::{Installed, build, install as install_example};

const EXAMPLE: &str = "overlay";
const LABEL: &str = "Overlay";
const MEASURED_WIDTH: i32 = 41;

fn built_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(EXAMPLE, ""))
}

fn install() -> Installed {
    install_example(EXAMPLE, built_wasm())
}

fn stack() -> ItemView {
    ItemView {
        id: "minecraft:stick".to_owned(),
        count: 1,
        food: None,
    }
}

fn frame(ticks: u64, gui_hidden: bool) -> HudFrame {
    HudFrame {
        width: 320,
        height: 240,
        ticks,
        gui_hidden,
        layers: vec![LayerBounds {
            layer: HudLayer::Crosshair,
            x: 152,
            y: 112,
            w: 15,
            h: 15,
            icon_offsets: Vec::new(),
        }],
    }
}

fn label_width(host: &mut ModHost) -> Option<i32> {
    host.draw_hud(&frame(0, false))
        .elements
        .iter()
        .flat_map(|element| &element.ops)
        .find_map(|op| match op {
            DrawOp::Rect(rect) => Some(rect.w),
            _ => None,
        })
}

#[test]
fn a_mod_replaces_a_vanilla_layer() {
    let mut installed = install();
    let drawn = installed.host.draw_hud(&frame(0, false));
    assert_eq!(drawn.hide_layers, [HudLayer::Crosshair, HudLayer::Effects]);
    assert_eq!(drawn.elements.len(), 1);
    assert_eq!(drawn.elements[0].layer, HudLayer::Crosshair);
}

#[test]
fn text_widths_are_estimated_until_the_client_measures_them() {
    let mut installed = install();
    let estimated = label_width(&mut installed.host).expect("the label background");
    assert_ne!(estimated, MEASURED_WIDTH);
    assert_eq!(installed.host.unmeasured_text(), [LABEL]);
    installed
        .host
        .set_text_widths([(LABEL.to_owned(), MEASURED_WIDTH)]);
    assert_eq!(label_width(&mut installed.host), Some(MEASURED_WIDTH));
    assert!(installed.host.unmeasured_text().is_empty());
    installed.host.forget_text_widths();
    assert_eq!(label_width(&mut installed.host), Some(estimated));
}

#[test]
fn with_the_gui_hidden_only_elements_that_ask_are_kept_and_no_layer_is_replaced() {
    let mut installed = install();
    let drawn = installed.host.draw_hud(&frame(0, true));
    assert_eq!(drawn.elements.len(), 1);
    assert!(drawn.elements[0].when_hidden);
    assert!(drawn.hide_layers.is_empty());
}

#[test]
fn a_mod_with_local_player_acts_as_the_player() {
    let mut installed = install();
    installed.host.draw_hud(&frame(0, false));
    assert!(installed.host.take_player_actions().is_empty());
    installed.host.draw_hud(&frame(1, false));
    assert_eq!(
        installed.host.take_player_actions(),
        [
            PlayerAction::SelectSlot(4),
            PlayerAction::Say("hello".to_owned()),
            PlayerAction::Command("time set day".to_owned()),
        ]
    );
    assert!(installed.host.take_player_actions().is_empty());
}

#[test]
fn a_mod_adds_tooltip_text_and_hides_layers_through_imports() {
    let mut installed = install();
    let lines = installed.host.item_tooltip(&stack(), false);
    assert_eq!(lines.len(), 1);
    let TooltipLine::Text(spans) = &lines[0] else {
        panic!("a text line");
    };
    assert_eq!(spans[0].text, "seen by overlay");
    assert_eq!(spans[0].color, Some(0xFFFF_AA00));
    let drawn = installed.host.draw_hud(&frame(0, false));
    assert!(drawn.hide_layers.contains(&HudLayer::Effects));
}
