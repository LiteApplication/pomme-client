//! Where a vanilla container screen's panel, slots and player inventory sit, in
//! GUI units relative to the panel: the numbers of vanilla's `*Menu` slot
//! constructors and `*Screen` image sizes, for the widgets mods add on top.

use super::common::{FONT_SIZE, SLOT_STRIDE};
use super::container::centred_title_x;
use crate::player::menu_click::ContainerKind;

const PANEL_WIDTH: i32 = 176;
const MERCHANT_WIDTH: i32 = 276;
const STANDARD_HEIGHT: i32 = 166;
const SHULKER_HEIGHT: i32 = 167;
const HOPPER_HEIGHT: i32 = 133;
const CHEST_BASE_HEIGHT: i32 = 114;
const CHEST_INVENTORY_TOP: i32 = 31;
const STANDARD_INVENTORY: (i32, i32) = (8, 84);
const MERCHANT_INVENTORY: (i32, i32) = (108, 84);
const HOPPER_INVENTORY: (i32, i32) = (8, 51);
const INVENTORY_COLUMNS: i32 = 9;
const INVENTORY_ROWS: i32 = 3;
const HOTBAR_OFFSET: i32 = 58;
const SLOT_SIZE: i32 = 16;

pub const DEFAULT_TITLE: (f32, f32) = (8.0, 6.0);
pub const CRAFTING_TABLE_TITLE: (f32, f32) = (29.0, 6.0);
pub const ANVIL_TITLE: (f32, f32) = (60.0, 6.0);
pub const SMITHING_TITLE: (f32, f32) = (44.0, 15.0);
/// `titleLabelY`, a unit above the other screens'.
pub const STONECUTTER_TITLE: (f32, f32) = (8.0, 5.0);
pub const CENTRED_TITLE_Y: f32 = 6.0;
const MERCHANT_TITLE_CENTRE: f32 = 49.0 + (MERCHANT_WIDTH / 2) as f32;

const FURNACE_SLOTS: [(i32, i32); 3] = [(56, 17), (56, 53), (116, 35)];
const BREWING_SLOTS: [(i32, i32); 5] = [(56, 51), (79, 58), (102, 51), (79, 17), (17, 17)];
const ANVIL_SLOTS: [(i32, i32); 3] = [(27, 47), (76, 47), (134, 47)];
const SMITHING_SLOTS: [(i32, i32); 4] = [(8, 48), (26, 48), (44, 48), (98, 48)];
const STONECUTTER_SLOTS: [(i32, i32); 2] = [(20, 33), (143, 33)];
const MERCHANT_SLOTS: [(i32, i32); 3] = [(136, 37), (162, 37), (220, 37)];
const ENCHANTMENT_SLOTS: [(i32, i32); 2] = [(15, 47), (35, 47)];
const CARTOGRAPHY_SLOTS: [(i32, i32); 3] = [(15, 15), (15, 52), (145, 39)];
const CRAFTING_RESULT: (i32, i32) = (124, 35);
const CRAFTING_GRID: (i32, i32) = (30, 17);
const CRAFTER_GRID: (i32, i32) = (26, 17);
const CRAFTER_RESULT: (i32, i32) = (134, 35);
const CRAFTER_RESULT_INDEX: u16 = 45;
const CHEST_GRID: (i32, i32) = (8, 18);
const DISPENSER_GRID: (i32, i32) = (62, 17);
const HOPPER_ROW: (i32, i32) = (44, 20);

/// A slot's top-left corner, with the menu slot index it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedSlot {
    pub index: u16,
    pub x: i32,
    pub y: i32,
    pub inventory: bool,
}

/// Where a screen puts its title, relative to the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TitlePlace {
    At(f32, f32),
    Centred,
    Merchant,
}

impl TitlePlace {
    /// The top-left corner of `title`, in GUI units.
    pub fn position(self, title: &str, text_width: &dyn Fn(&str, f32) -> f32) -> (f32, f32) {
        match self {
            Self::At(x, y) => (x, y),
            Self::Centred => (centred_title_x(title, text_width), CENTRED_TITLE_Y),
            Self::Merchant => (
                MERCHANT_TITLE_CENTRE - (text_width(title, FONT_SIZE).floor() / 2.0).floor(),
                CENTRED_TITLE_Y,
            ),
        }
    }
}

/// A panel's size, its slots and the rectangle the player's inventory fills.
#[derive(Clone, Debug, PartialEq)]
pub struct ContainerGeometry {
    pub size: [i32; 2],
    pub title: TitlePlace,
    pub slots: Vec<PlacedSlot>,
    pub inventory: [i32; 4],
}

fn grid(first: u16, origin: (i32, i32), columns: i32, count: i32) -> Vec<PlacedSlot> {
    let stride = SLOT_STRIDE as i32;
    (0..count)
        .map(|i| PlacedSlot {
            index: first + i as u16,
            x: origin.0 + i % columns * stride,
            y: origin.1 + i / columns * stride,
            inventory: false,
        })
        .collect()
}

fn listed(first: u16, positions: &[(i32, i32)]) -> Vec<PlacedSlot> {
    positions
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| PlacedSlot {
            index: first + i as u16,
            x,
            y,
            inventory: false,
        })
        .collect()
}

/// The player's three rows and hotbar from slot `first`, and the rectangle
/// they fill, hotbar gap included.
fn inventory(first: u16, origin: (i32, i32)) -> (Vec<PlacedSlot>, [i32; 4]) {
    let stride = SLOT_STRIDE as i32;
    let rows = grid(
        first,
        origin,
        INVENTORY_COLUMNS,
        INVENTORY_ROWS * INVENTORY_COLUMNS,
    );
    let hotbar = grid(
        first + (INVENTORY_ROWS * INVENTORY_COLUMNS) as u16,
        (origin.0, origin.1 + HOTBAR_OFFSET),
        INVENTORY_COLUMNS,
        INVENTORY_COLUMNS,
    );
    let area = [
        origin.0,
        origin.1,
        (INVENTORY_COLUMNS - 1) * stride + SLOT_SIZE,
        HOTBAR_OFFSET + SLOT_SIZE,
    ];
    let slots = rows
        .into_iter()
        .chain(hotbar)
        .map(|slot| PlacedSlot {
            inventory: true,
            ..slot
        })
        .collect();
    (slots, area)
}

/// The geometry of `kind`'s screen; none for the player's own inventory and
/// for a mod's container, whose layout the mod gave.
pub fn geometry(kind: ContainerKind) -> Option<ContainerGeometry> {
    let title = match kind {
        ContainerKind::Player | ContainerKind::Lectern | ContainerKind::Mod(_) => return None,
        ContainerKind::CraftingTable => {
            TitlePlace::At(CRAFTING_TABLE_TITLE.0, CRAFTING_TABLE_TITLE.1)
        }
        ContainerKind::Anvil => TitlePlace::At(ANVIL_TITLE.0, ANVIL_TITLE.1),
        ContainerKind::Smithing(_) => TitlePlace::At(SMITHING_TITLE.0, SMITHING_TITLE.1),
        ContainerKind::Stonecutter(_) => TitlePlace::At(STONECUTTER_TITLE.0, STONECUTTER_TITLE.1),
        ContainerKind::Furnace
        | ContainerKind::Dispenser
        | ContainerKind::BrewingStand(_)
        | ContainerKind::Crafter { .. } => TitlePlace::Centred,
        ContainerKind::Merchant => TitlePlace::Merchant,
        ContainerKind::Chest { .. }
        | ContainerKind::ShulkerBox
        | ContainerKind::Enchantment
        | ContainerKind::CartographyTable
        | ContainerKind::Hopper => TitlePlace::At(DEFAULT_TITLE.0, DEFAULT_TITLE.1),
    };
    let (width, height, contents, inventory_origin) = match kind {
        ContainerKind::Player | ContainerKind::Lectern | ContainerKind::Mod(_) => return None,
        ContainerKind::CartographyTable => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &CARTOGRAPHY_SLOTS),
            STANDARD_INVENTORY,
        ),
        ContainerKind::CraftingTable => {
            let mut slots = listed(0, &[CRAFTING_RESULT]);
            slots.extend(grid(1, CRAFTING_GRID, 3, 9));
            (PANEL_WIDTH, STANDARD_HEIGHT, slots, STANDARD_INVENTORY)
        }
        ContainerKind::Furnace => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &FURNACE_SLOTS),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Chest { rows } => {
            let rows = i32::from(rows);
            let stride = SLOT_STRIDE as i32;
            (
                PANEL_WIDTH,
                CHEST_BASE_HEIGHT + rows * stride,
                grid(0, CHEST_GRID, INVENTORY_COLUMNS, rows * INVENTORY_COLUMNS),
                (8, rows * stride + CHEST_INVENTORY_TOP),
            )
        }
        ContainerKind::ShulkerBox => (
            PANEL_WIDTH,
            SHULKER_HEIGHT,
            grid(0, CHEST_GRID, INVENTORY_COLUMNS, 27),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Anvil => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &ANVIL_SLOTS),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Enchantment => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &ENCHANTMENT_SLOTS),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Hopper => (
            PANEL_WIDTH,
            HOPPER_HEIGHT,
            grid(0, HOPPER_ROW, 5, 5),
            HOPPER_INVENTORY,
        ),
        ContainerKind::Dispenser => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            grid(0, DISPENSER_GRID, 3, 9),
            STANDARD_INVENTORY,
        ),
        ContainerKind::BrewingStand(_) => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &BREWING_SLOTS),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Crafter { .. } => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            grid(0, CRAFTER_GRID, 3, 9),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Smithing(_) => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &SMITHING_SLOTS),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Stonecutter(_) => (
            PANEL_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &STONECUTTER_SLOTS),
            STANDARD_INVENTORY,
        ),
        ContainerKind::Merchant => (
            MERCHANT_WIDTH,
            STANDARD_HEIGHT,
            listed(0, &MERCHANT_SLOTS),
            MERCHANT_INVENTORY,
        ),
    };
    let (player, area) = inventory(kind.inv_start() as u16, inventory_origin);
    let mut slots = contents;
    slots.extend(player);
    if matches!(kind, ContainerKind::Crafter { .. }) {
        slots.push(PlacedSlot {
            index: CRAFTER_RESULT_INDEX,
            x: CRAFTER_RESULT.0,
            y: CRAFTER_RESULT.1,
            inventory: false,
        });
    }
    Some(ContainerGeometry {
        size: [width, height],
        title,
        slots,
        inventory: area,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(geometry: &ContainerGeometry, index: u16) -> (i32, i32) {
        geometry
            .slots
            .iter()
            .find(|slot| slot.index == index)
            .map(|slot| (slot.x, slot.y))
            .unwrap()
    }

    #[test]
    fn a_chest_grows_by_a_row_and_keeps_the_inventory_below_it() {
        let three = geometry(ContainerKind::Chest { rows: 3 }).unwrap();
        let six = geometry(ContainerKind::Chest { rows: 6 }).unwrap();
        assert_eq!(three.size, [176, 168]);
        assert_eq!(six.size, [176, 222]);
        assert_eq!(at(&three, 26), (8 + 8 * 18, 18 + 2 * 18));
        assert_eq!(at(&three, 27), (8, 85));
        assert_eq!(at(&six, 54), (8, 139));
        assert_eq!(at(&three, 54), (8, 143));
        assert_eq!(three.inventory, [8, 85, 160, 74]);
    }

    #[test]
    fn the_standard_screens_put_the_player_rows_at_84() {
        for kind in [
            ContainerKind::Furnace,
            ContainerKind::Anvil,
            ContainerKind::Enchantment,
            ContainerKind::Dispenser,
        ] {
            let geometry = geometry(kind).unwrap();
            assert_eq!(geometry.size, [176, 166]);
            assert_eq!(at(&geometry, kind.inv_start() as u16), (8, 84));
            assert_eq!(at(&geometry, kind.inv_start() as u16 + 27), (8, 142));
        }
    }

    #[test]
    fn each_kind_has_its_own_vanilla_contents_slots() {
        let furnace = geometry(ContainerKind::Furnace).unwrap();
        assert_eq!(
            [at(&furnace, 0), at(&furnace, 1), at(&furnace, 2)],
            [(56, 17), (56, 53), (116, 35)]
        );
        let crafting = geometry(ContainerKind::CraftingTable).unwrap();
        assert_eq!(at(&crafting, 0), (124, 35));
        assert_eq!(at(&crafting, 9), (30 + 2 * 18, 17 + 2 * 18));
        let hopper = geometry(ContainerKind::Hopper).unwrap();
        assert_eq!(hopper.size, [176, 133]);
        assert_eq!(at(&hopper, 4), (44 + 4 * 18, 20));
        assert_eq!(at(&hopper, 5), (8, 51));
        let brewing = geometry(ContainerKind::BrewingStand(None)).unwrap();
        assert_eq!([at(&brewing, 3), at(&brewing, 4)], [(79, 17), (17, 17)]);
        let crafter = geometry(ContainerKind::Crafter { disabled: 0 }).unwrap();
        assert_eq!(at(&crafter, 8), (26 + 2 * 18, 17 + 2 * 18));
        assert_eq!(at(&crafter, 45), (134, 35));
        let smithing = geometry(ContainerKind::Smithing(None)).unwrap();
        assert_eq!(at(&smithing, 3), (98, 48));
        assert_eq!(at(&smithing, 4), (8, 84));
    }

    #[test]
    fn the_merchant_is_wider_and_its_inventory_sits_right() {
        let merchant = geometry(ContainerKind::Merchant).unwrap();
        assert_eq!(merchant.size, [276, 166]);
        assert_eq!(at(&merchant, 2), (220, 37));
        assert_eq!(at(&merchant, 3), (108, 84));
        assert_eq!(merchant.inventory[0], 108);
    }

    #[test]
    fn the_players_own_inventory_and_a_mod_container_have_none() {
        assert!(geometry(ContainerKind::Player).is_none());
        assert!(geometry(ContainerKind::Mod(&[])).is_none());
    }

    #[test]
    fn every_kind_lists_each_slot_once() {
        for kind in [
            ContainerKind::CraftingTable,
            ContainerKind::Furnace,
            ContainerKind::Chest { rows: 4 },
            ContainerKind::ShulkerBox,
            ContainerKind::Anvil,
            ContainerKind::Enchantment,
            ContainerKind::Hopper,
            ContainerKind::Dispenser,
            ContainerKind::BrewingStand(None),
            ContainerKind::Smithing(None),
            ContainerKind::Stonecutter(None),
            ContainerKind::Merchant,
        ] {
            let geometry = geometry(kind).unwrap();
            let mut indices: Vec<_> = geometry.slots.iter().map(|slot| slot.index).collect();
            indices.sort_unstable();
            let expected: Vec<u16> = (0..kind.slot_count() as u16).collect();
            assert_eq!(indices, expected, "{} slots", kind.slot_count());
        }
    }

    #[test]
    fn each_kind_places_its_title_where_its_screen_draws_it() {
        let width = |text: &str, _: f32| text.len() as f32;
        let place = |kind| geometry(kind).unwrap().title.position("Title", &width);
        assert_eq!(place(ContainerKind::Chest { rows: 3 }), (8.0, 6.0));
        assert_eq!(place(ContainerKind::Anvil), (60.0, 6.0));
        assert_eq!(place(ContainerKind::Smithing(None)), (44.0, 15.0));
        assert_eq!(place(ContainerKind::Stonecutter(None)), (8.0, 5.0));
        assert_eq!(place(ContainerKind::CraftingTable), (29.0, 6.0));
        assert_eq!(place(ContainerKind::Furnace), (85.0, 6.0));
        assert_eq!(place(ContainerKind::Merchant), (187.0 - 2.0, 6.0));
    }
}
