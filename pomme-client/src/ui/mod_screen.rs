//! A container screen built from a mod's layout (`screens/<name>.json`): the
//! mod's slot groups and the player's inventory over a background the layout
//! picks, with the click gestures every container screen shares.

use std::sync::Arc;
use std::time::Instant;

use pomme_item::ItemStack;
use pomme_mods::{ScreenLayout, SlotRule};

use super::common::WHITE;
use super::container::{
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, gesture_result, panel_at,
    push_cursor_stack, push_transparent_background,
};
use super::text::argb32;
use crate::player::menu_click::ContainerKind;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};

const PANEL_BLACK: u32 = 0xFF00_0000;
const PANEL_WHITE: u32 = 0xFFFF_FFFF;
const PANEL_SHADE: u32 = 0xFF55_5555;
const PANEL_FILL: u32 = 0xFFC6_C6C6;
const SLOT_DARK: u32 = 0xFF37_3737;
const SLOT_FILL: u32 = 0xFF8B_8B8B;
const SLOT_FRAME: f32 = 18.0;

/// A container menu a mod's layout describes.
#[derive(Clone)]
pub struct ModMenu {
    pub name: String,
    pub layout: Arc<ScreenLayout>,
    pub rules: Arc<[SlotRule]>,
}

impl ModMenu {
    pub fn new(name: String, layout: Arc<ScreenLayout>) -> Self {
        let rules = layout.slot_rules().into();
        Self {
            name,
            layout,
            rules,
        }
    }

    pub fn kind(&self) -> ContainerKind<'_> {
        ContainerKind::Mod(&self.rules)
    }
}

/// What the panel behind the slots is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PanelBackground {
    /// The game's grey container panel and its slot frames.
    Vanilla,
    /// A flat ARGB colour, over which the slot frames are drawn.
    Color([f32; 4]),
    /// A region of a texture, which draws its own slots.
    Texture {
        sprite: SpriteId,
        src_rect: [f32; 4],
    },
}

/// Everything one frame of a mod container reads.
pub struct ModContainerView<'a> {
    pub screen: (f32, f32),
    pub cursor: (f32, f32),
    pub menu: &'a ModMenu,
    pub background: PanelBackground,
    pub title: &'a str,
    pub slots: &'a [ItemStack],
    pub cursor_item: &'a ItemStack,
}

/// Where the menu's panel sits on screen.
pub fn panel(screen_w: f32, screen_h: f32, gs: f32, layout: &ScreenLayout) -> Panel {
    let [w, h] = layout.size;
    panel_at(screen_w, screen_h, gs, w as f32, h as f32, 0.0)
}

/// The dimmed backdrop, the panel, the slots, `widgets` the mods drew over
/// them and the carried stack on top, with the frame's gesture.
pub fn build_mod_container(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    view: &ModContainerView,
    input: &ContainerInput,
    widgets: Vec<MenuElement>,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
) -> ContainerResult {
    let layout = &view.menu.layout;
    push_transparent_background(elements, view.screen.0, view.screen.1);
    let contents = layout.contents();
    let inventory = layout.inventory_slots();
    match view.background {
        PanelBackground::Vanilla => {
            push_vanilla_panel(elements, panel, layout.size);
            push_slot_frames(elements, panel, contents.iter().chain(&inventory));
        }
        PanelBackground::Color(color) => {
            let [w, h] = layout.size;
            panel_rect(elements, panel, [0, 0, w, h], color);
            push_slot_frames(elements, panel, contents.iter().chain(&inventory));
        }
        PanelBackground::Texture { sprite, src_rect } => {
            let [x, y, w, h] = panel.rect([0.0, 0.0, layout.size[0] as f32, layout.size[1] as f32]);
            elements.push(MenuElement::SubImage {
                x,
                y,
                w,
                h,
                sprite,
                src_rect,
                tint: WHITE,
            });
        }
    }
    if let Some([x, y]) = layout.title {
        panel.label(elements, x as f32, y as f32, view.title);
    }
    if let Some([x, y]) = layout.inventory.label {
        panel.inventory_label_at(elements, x as f32, y as f32);
    }

    let kind = view.menu.kind();
    let mut ctx = SlotCtx::new(
        elements,
        panel,
        view.cursor,
        kind,
        view.slots,
        view.cursor_item,
        drag,
    );
    for (num, [x, y]) in contents.iter().enumerate() {
        let item = view.slots.get(num).unwrap_or(&ItemStack::Empty);
        ctx.slot(*x as f32, *y as f32, item, None, num as u16);
    }
    let main = kind.inv_start() as u16;
    ctx.player_rows_at(
        view.slots,
        main,
        main + 27,
        layout.inventory.x as f32,
        layout.inventory.y as f32,
    );
    let (hovered, shown_cursor) = ctx.finish(view.cursor_item);
    elements.extend(widgets);
    push_cursor_stack(elements, view.cursor, panel.scale, &shown_cursor);

    gesture_result(
        input,
        hovered,
        panel,
        view.cursor,
        kind,
        view.slots,
        view.cursor_item,
        drag,
        last_click,
    )
}

/// A solid `[x, y, w, h]` in panel units.
fn panel_rect(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    [x, y, w, h]: [i32; 4],
    color: impl Into<Fill>,
) {
    let [x, y, w, h] = panel.rect([x as f32, y as f32, w as f32, h as f32]);
    elements.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color: color.into().0,
    });
}

struct Fill([f32; 4]);

impl From<u32> for Fill {
    fn from(argb: u32) -> Self {
        Self(argb32(argb))
    }
}

impl From<[f32; 4]> for Fill {
    fn from(color: [f32; 4]) -> Self {
        Self(color)
    }
}

/// The edge of the game's container panels: black outside, white above and to
/// the left, grey below and to the right, the corners cut.
fn push_vanilla_panel(elements: &mut Vec<MenuElement>, panel: &Panel, [w, h]: [i32; 2]) {
    for rect in [[0, 2, w, h - 4], [2, 0, w - 4, h], [1, 1, w - 2, h - 2]] {
        panel_rect(elements, panel, rect, PANEL_BLACK);
    }
    panel_rect(elements, panel, [1, 1, w - 2, h - 2], PANEL_SHADE);
    panel_rect(elements, panel, [1, 1, w - 4, h - 4], PANEL_WHITE);
    panel_rect(elements, panel, [3, 3, w - 6, h - 6], PANEL_FILL);
}

/// The inset frame the game draws behind each slot, at the slot's own position.
fn push_slot_frames<'a>(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    slots: impl Iterator<Item = &'a [i32; 2]>,
) {
    let side = SLOT_FRAME as i32;
    for [x, y] in slots {
        let (x, y) = (x - 1, y - 1);
        panel_rect(elements, panel, [x, y, side, side], PANEL_WHITE);
        panel_rect(elements, panel, [x, y, side - 1, side - 1], SLOT_DARK);
        panel_rect(
            elements,
            panel,
            [x + 1, y + 1, side - 2, side - 2],
            SLOT_FILL,
        );
        panel_rect(elements, panel, [x + side - 1, y, 1, 1], SLOT_FILL);
        panel_rect(elements, panel, [x, y + side - 1, 1, 1], SLOT_FILL);
    }
}

#[cfg(test)]
mod tests {
    use pomme_mods::ScreenLayout;

    use super::*;

    fn vault() -> ScreenLayout {
        ScreenLayout::parse(
            "vault",
            r#"{
                "menu": "vault",
                "slots": [
                    { "x": 8, "y": 18, "columns": 9, "rows": 2 },
                    { "x": 80, "y": 54, "take_only": true, "max_stack": 16 }
                ],
                "inventory": { "x": 8, "y": 84 }
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn the_panel_sits_centred_at_the_layouts_size() {
        let layout = vault();
        let panel = panel(640.0, 480.0, 2.0, &layout);
        assert_eq!((panel.w, panel.h, panel.scale), (352.0, 332.0, 2.0));
        assert_eq!((panel.ox, panel.oy), (144.0, 74.0));
    }

    #[test]
    fn the_menu_numbers_its_slots_group_by_group_before_the_inventory() {
        let menu = ModMenu::new("vault:vault".into(), Arc::new(vault()));
        assert_eq!(menu.rules.len(), 19);
        assert!(menu.rules[18].take_only && menu.rules[18].max_stack == Some(16));
        assert_eq!(menu.kind().slot_count(), 19 + 36);
        assert_eq!(menu.layout.contents()[18], [80, 54]);
    }

    fn frame(
        background: PanelBackground,
        cursor: (f32, f32),
        input: &ContainerInput,
    ) -> ContainerResult {
        let menu = ModMenu::new("vault:vault".into(), Arc::new(vault()));
        let slots = vec![ItemStack::Empty; menu.kind().slot_count()];
        let view = ModContainerView {
            screen: (640.0, 480.0),
            cursor,
            menu: &menu,
            background,
            title: "Vault",
            slots: &slots,
            cursor_item: &ItemStack::Empty,
        };
        let panel = panel(640.0, 480.0, 2.0, &menu.layout);
        build_mod_container(
            &mut Vec::new(),
            &panel,
            &view,
            input,
            Vec::new(),
            &mut None,
            &mut None,
        )
    }

    fn pressed() -> ContainerInput {
        ContainerInput {
            left_pressed: true,
            right_pressed: false,
            middle_pressed: false,
            mouse_pressed: true,
            mouse_released: false,
            left_held: true,
            right_held: false,
            cursor_moved: false,
            shift: false,
            hotbar_swap: None,
            swap_offhand: false,
            throw: false,
            throw_all: false,
        }
    }

    #[test]
    fn a_click_lands_on_the_slot_the_layout_puts_under_the_cursor() {
        // The take-only slot, 16x16 at (80, 54) of a panel at (144, 74).
        let at = (144.0 + 88.0 * 2.0, 74.0 + 62.0 * 2.0);
        let result = frame(PanelBackground::Vanilla, at, &pressed());
        assert_eq!(result.hovered, Some(18));
        assert_eq!(result.ops.len(), 1);
        // The first row of the inventory follows the contents.
        let at = (144.0 + 16.0 * 2.0, 74.0 + 92.0 * 2.0);
        assert_eq!(
            frame(PanelBackground::Vanilla, at, &pressed()).hovered,
            Some(19)
        );
    }

    #[test]
    fn a_click_outside_the_panel_closes_and_between_slots_does_nothing() {
        let result = frame(PanelBackground::Vanilla, (2.0, 2.0), &pressed());
        assert!(result.clicked_outside && result.ops.is_empty());
        let between = (
            144.0 + 8.0 * 2.0 + 17.0 * 2.0,
            74.0 + 18.0 * 2.0 + 17.0 * 2.0,
        );
        let result = frame(PanelBackground::Vanilla, between, &pressed());
        assert!(!result.clicked_outside);
    }
}
