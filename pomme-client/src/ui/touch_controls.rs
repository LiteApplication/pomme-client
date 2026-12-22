//! Draws the touch controls (`app::input::touch`) over the HUD: the move
//! stick, resting bottom-left until a press places it, and the buttons.

use glam::Vec2;

use crate::app::input::touch::{
    BUTTON_RADIUS, STICK_RADIUS, TouchButton, TouchControls, TouchLayout,
};
use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::ui::common::{FONT_SIZE, WHITE};

const BASE: [f32; 4] = [0.0, 0.0, 0.0, 0.35];
const KNOB: [f32; 4] = [1.0, 1.0, 1.0, 0.45];
const MOD_LABEL_CHARS: usize = 3;

pub fn build_touch_controls(
    elements: &mut Vec<MenuElement>,
    layout: &TouchLayout,
    touch: &TouchControls,
    mod_labels: &[String],
) {
    let gs = layout.gs;
    let radius = STICK_RADIUS * gs;
    let base = touch.stick_origin().unwrap_or_else(|| layout.stick_home());
    push_circle(elements, base, radius, BASE);
    let deflection = touch.stick().map_or(Vec2::ZERO, |v| Vec2::new(v.x, -v.y));
    push_circle(elements, base + deflection * radius, radius * 0.45, KNOB);

    let fixed = TouchButton::ALL
        .into_iter()
        .map(|button| (layout.button_centre(button), button.label()));
    let mods = mod_labels
        .iter()
        .take(layout.mod_actions)
        .enumerate()
        .map(|(index, label)| (layout.mod_button_centre(index), button_label(label)));
    for (centre, label) in fixed.chain(mods) {
        push_circle(elements, centre, BUTTON_RADIUS * gs, BASE);
        elements.push(MenuElement::Text {
            x: centre.x,
            y: centre.y - FONT_SIZE * gs / 2.0,
            text: label.to_owned(),
            scale: FONT_SIZE * gs,
            color: WHITE,
            centered: true,
        });
    }
}

/// The first letters of an action's name, as many as fit in a button.
fn button_label(name: &str) -> &str {
    let end = name
        .char_indices()
        .nth(MOD_LABEL_CHARS)
        .map_or(name.len(), |(index, _)| index);
    &name[..end]
}

fn push_circle(elements: &mut Vec<MenuElement>, centre: Vec2, radius: f32, color: [f32; 4]) {
    elements.push(MenuElement::Rect {
        x: centre.x - radius,
        y: centre.y - radius,
        w: 2.0 * radius,
        h: 2.0 * radius,
        corner_radius: radius,
        color,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_label_keeps_the_first_letters_whole() {
        assert_eq!(button_label("Toggle"), "Tog");
        assert_eq!(button_label("Go"), "Go");
        assert_eq!(button_label("ÉÉÉÉ"), "ÉÉÉ");
        assert_eq!(button_label(""), "");
    }
}
