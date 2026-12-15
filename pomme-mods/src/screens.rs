//! Screen layouts: `screens/<name>.json` in a mod package, one container menu
//! each.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::blocks::{is_name, is_resource_id};

pub const SCREENS_DIR: &str = "screens";
pub const MAX_SCREEN_FILE_BYTES: u64 = 64 << 10;
pub const MAX_SCREENS: usize = 256;
pub const MAX_CONTAINER_SLOTS: usize = 256;
pub const DEFAULT_SIZE: [i32; 2] = [176, 166];
pub const DEFAULT_TITLE: [i32; 2] = [8, 6];
/// The distance between two slots of a grid, in gui units.
pub const SLOT_STRIDE: i32 = 18;
/// How far the hotbar row sits below the first row of the inventory.
pub const HOTBAR_OFFSET: i32 = 58;
/// The inventory label sits this far above the inventory unless the layout
/// moves it.
const LABEL_RISE: i32 = 12;
const MAX_PANEL: i32 = 512;
const MAX_GROUP_SIDE: u32 = 64;
const MAX_STACK_LIMIT: u8 = 99;
const MAIN_INVENTORY_COLUMNS: i32 = 9;
const MAIN_INVENTORY_ROWS: i32 = 3;

#[derive(Clone, Debug, Error, PartialEq)]
pub enum ScreenError {
    #[error("not valid JSON: {0}")]
    Json(String),
    #[error("{0} is larger than the {MAX_SCREEN_FILE_BYTES} bytes a screen file may have")]
    TooLarge(String),
    #[error("invalid menu {0:?}")]
    InvalidMenu(String),
    #[error("the menu {menu:?} is not in the namespace of the mod {mod_id:?}")]
    ForeignMenu { menu: String, mod_id: String },
    #[error("the size {0:?} is not from 1 to {MAX_PANEL} units each way")]
    InvalidSize([i32; 2]),
    #[error("invalid {what} {id:?}")]
    InvalidResource { what: &'static str, id: String },
    #[error("invalid colour {0:?}, expected #RRGGBB or #AARRGGBB")]
    InvalidColor(String),
    #[error("the background has both a texture and a colour")]
    ConflictingBackground,
    #[error("the background has no texture or colour")]
    EmptyBackground,
    #[error("the background has a uv or a texture_size without a texture")]
    TextureOptionsWithoutTexture,
    #[error("the texture size {0:?} is not from 1 to 4096 pixels each way")]
    InvalidTextureSize([i32; 2]),
    #[error("the uv region {uv:?} does not lie inside a texture of {texture_size:?} pixels")]
    InvalidUv {
        uv: [i32; 4],
        texture_size: [i32; 2],
    },
    #[error(
        "a slot group of {columns} columns and {rows} rows is not from 1 to {MAX_GROUP_SIDE} each way"
    )]
    InvalidGroup { columns: u32, rows: u32 },
    #[error("the slot groups make more than {MAX_CONTAINER_SLOTS} container slots")]
    TooManySlots,
    #[error("a max_stack of {0} is not from 1 to {MAX_STACK_LIMIT}")]
    InvalidMaxStack(u8),
    #[error("a layout has more than {MAX_GROUPS} slot groups")]
    TooManyGroups,
    #[error("the quick_move target {0:?} is neither a slot group of the layout nor \"inventory\"")]
    InvalidQuickMove(String),
    #[error("the menu {0:?} is declared twice")]
    DuplicateMenu(String),
    #[error("a package has more than {MAX_SCREENS} screens")]
    TooManyScreens,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTexture {
    /// `namespace:path`, read as a draw sprite's texture is.
    pub texture: String,
    /// The region as `[u, v, width, height]` in pixels.
    pub uv: [i32; 4],
    pub texture_size: [i32; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenBackground {
    /// The client draws its own container panel.
    Vanilla,
    /// ARGB.
    Color(u32),
    Texture(BackgroundTexture),
}

/// A block of container slots of `columns` by `rows`, the first slot at
/// `(x, y)`, numbered row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotGroup {
    pub x: i32,
    pub y: i32,
    pub columns: u32,
    pub rows: u32,
    pub take_only: bool,
    pub max_stack: Option<u8>,
    pub quick_move: Option<u32>,
    pub from_inventory: bool,
}

/// What a container slot allows beyond the menu's own rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRule {
    pub take_only: bool,
    pub max_stack: Option<u8>,
    /// The index of the slot group this slot belongs to.
    pub group: u8,
    /// Where a shift click sends this slot's stack: bit `n` is slot group `n`
    /// and `INVENTORY_TARGET` the player's inventory, tried in that order. None
    /// is the inventory.
    pub quick_move: Option<u32>,
    /// Whether a shift click on a player's stack may fill this slot.
    pub from_inventory: bool,
}

/// The bit of a quick move target mask that names the player's inventory.
pub const INVENTORY_TARGET: u32 = 31;
/// The most slot groups a layout may have, so a target mask names each one.
const MAX_GROUPS: usize = 31;

/// Where the player's inventory sits: the 27 main slots as 3 rows of 9 at
/// `(x, y)`, then the hotbar `HOTBAR_OFFSET` units below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryGrid {
    pub x: i32,
    pub y: i32,
    pub label: Option<[i32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenLayout {
    /// `<mod id>:<name>`.
    pub menu: String,
    pub size: [i32; 2],
    pub title: Option<[i32; 2]>,
    pub background: ScreenBackground,
    pub slots: Vec<SlotGroup>,
    pub inventory: InventoryGrid,
}

impl ScreenLayout {
    /// The number of container slots, not counting the player's inventory.
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.slots
            .iter()
            .map(|group| (group.columns * group.rows) as usize)
            .sum()
    }

    /// Where each container slot is, in the order of the menu's slot numbers.
    #[must_use]
    pub fn contents(&self) -> Vec<[i32; 2]> {
        self.slots
            .iter()
            .flat_map(|group| grid(group.x, group.y, group.columns as i32, group.rows as i32))
            .collect()
    }

    /// What each container slot allows, in the order of the menu's slot
    /// numbers.
    #[must_use]
    pub fn slot_rules(&self) -> Vec<SlotRule> {
        self.slots
            .iter()
            .enumerate()
            .flat_map(|(index, group)| {
                let rule = SlotRule {
                    take_only: group.take_only,
                    max_stack: group.max_stack,
                    group: index as u8,
                    quick_move: group.quick_move,
                    from_inventory: group.from_inventory,
                };
                std::iter::repeat_n(rule, (group.columns * group.rows) as usize)
            })
            .collect()
    }

    /// Where the player's 27 main slots and then the 9 hotbar slots are.
    #[must_use]
    pub fn inventory_slots(&self) -> Vec<[i32; 2]> {
        let InventoryGrid { x, y, .. } = self.inventory;
        grid(x, y, MAIN_INVENTORY_COLUMNS, MAIN_INVENTORY_ROWS)
            .chain(grid(x, y + HOTBAR_OFFSET, MAIN_INVENTORY_COLUMNS, 1))
            .collect()
    }

    /// Reads and checks one layout file of the mod `mod_id`.
    pub fn parse(mod_id: &str, json: &str) -> Result<Self, ScreenError> {
        let raw: RawLayout =
            serde_json::from_str(json).map_err(|error| ScreenError::Json(error.to_string()))?;
        let menu = menu_name(mod_id, &raw.menu)?;
        if !raw.size.iter().all(|side| (1..=MAX_PANEL).contains(side)) {
            return Err(ScreenError::InvalidSize(raw.size));
        }
        let background = raw
            .background
            .map_or(Ok(ScreenBackground::Vanilla), RawBackground::check)?;
        if raw.slots.len() > MAX_GROUPS {
            return Err(ScreenError::TooManyGroups);
        }
        let groups = raw.slots.len();
        let mut total = 0usize;
        let mut slots = Vec::with_capacity(groups);
        for group in raw.slots {
            let side = 1..=MAX_GROUP_SIDE;
            if !side.contains(&group.columns) || !side.contains(&group.rows) {
                return Err(ScreenError::InvalidGroup {
                    columns: group.columns,
                    rows: group.rows,
                });
            }
            if let Some(stack) = group
                .max_stack
                .filter(|stack| !(1..=MAX_STACK_LIMIT).contains(stack))
            {
                return Err(ScreenError::InvalidMaxStack(stack));
            }
            total += (group.columns * group.rows) as usize;
            if total > MAX_CONTAINER_SLOTS {
                return Err(ScreenError::TooManySlots);
            }
            slots.push(SlotGroup {
                x: group.x,
                y: group.y,
                columns: group.columns,
                rows: group.rows,
                take_only: group.take_only,
                max_stack: group.max_stack,
                quick_move: group
                    .quick_move
                    .map(|targets| {
                        targets.iter().try_fold(0u32, |mask, target| {
                            Ok::<_, ScreenError>(mask | target.bit(groups)?)
                        })
                    })
                    .transpose()?,
                from_inventory: group.from_inventory,
            });
        }
        let inventory = InventoryGrid {
            x: raw.inventory.x,
            y: raw.inventory.y,
            label: raw
                .inventory
                .label
                .unwrap_or(Some([raw.inventory.x, raw.inventory.y - LABEL_RISE])),
        };
        Ok(Self {
            menu,
            size: raw.size,
            title: raw.title.unwrap_or(Some(DEFAULT_TITLE)),
            background,
            slots,
            inventory,
        })
    }
}

fn grid(x: i32, y: i32, columns: i32, rows: i32) -> impl Iterator<Item = [i32; 2]> {
    (0..rows).flat_map(move |row| {
        (0..columns).map(move |column| [x + column * SLOT_STRIDE, y + row * SLOT_STRIDE])
    })
}

fn menu_name(mod_id: &str, menu: &str) -> Result<String, ScreenError> {
    let name = match menu.split_once(':') {
        Some((namespace, name)) if namespace == mod_id => name,
        Some(_) => {
            return Err(ScreenError::ForeignMenu {
                menu: menu.to_owned(),
                mod_id: mod_id.to_owned(),
            });
        }
        None => menu,
    };
    if is_name(name) {
        Ok(format!("{mod_id}:{name}"))
    } else {
        Err(ScreenError::InvalidMenu(menu.to_owned()))
    }
}

fn default_size() -> [i32; 2] {
    DEFAULT_SIZE
}

fn default_dimension() -> u32 {
    1
}

/// Tells a field that is absent (`None`) from one that is `null`
/// (`Some(None)`).
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLayout {
    menu: String,
    #[serde(default = "default_size")]
    size: [i32; 2],
    #[serde(default, deserialize_with = "present")]
    title: Option<Option<[i32; 2]>>,
    #[serde(default)]
    background: Option<RawBackground>,
    #[serde(default)]
    slots: Vec<RawGroup>,
    inventory: RawInventory,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBackground {
    #[serde(default)]
    texture: Option<String>,
    #[serde(default)]
    uv: Option<[i32; 4]>,
    #[serde(default)]
    texture_size: Option<[i32; 2]>,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGroup {
    x: i32,
    y: i32,
    #[serde(default = "default_dimension")]
    columns: u32,
    #[serde(default = "default_dimension")]
    rows: u32,
    #[serde(default)]
    take_only: bool,
    #[serde(default)]
    max_stack: Option<u8>,
    #[serde(default)]
    quick_move: Option<Vec<RawTarget>>,
    #[serde(default = "default_from_inventory")]
    from_inventory: bool,
}

/// A slot group by index, or `"inventory"`.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawTarget {
    Group(u32),
    Named(String),
}

impl RawTarget {
    fn bit(&self, groups: usize) -> Result<u32, ScreenError> {
        match self {
            Self::Group(index) if (*index as usize) < groups => Ok(1 << index),
            Self::Named(name) if name == "inventory" => Ok(1 << INVENTORY_TARGET),
            Self::Group(index) => Err(ScreenError::InvalidQuickMove(index.to_string())),
            Self::Named(name) => Err(ScreenError::InvalidQuickMove(name.clone())),
        }
    }
}

fn default_from_inventory() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInventory {
    x: i32,
    y: i32,
    #[serde(default, deserialize_with = "present")]
    label: Option<Option<[i32; 2]>>,
}

const DEFAULT_TEXTURE_SIZE: [i32; 2] = [256, 256];
const MAX_TEXTURE_SIDE: i32 = 4096;

impl RawBackground {
    fn check(self) -> Result<ScreenBackground, ScreenError> {
        match (self.texture, self.color) {
            (Some(_), Some(_)) => Err(ScreenError::ConflictingBackground),
            (None, None) => Err(ScreenError::EmptyBackground),
            (None, Some(color)) => {
                if self.uv.is_some() || self.texture_size.is_some() {
                    return Err(ScreenError::TextureOptionsWithoutTexture);
                }
                parse_color(&color).map(ScreenBackground::Color)
            }
            (Some(texture), None) => {
                if !texture.contains(':') || !is_resource_id(&texture) {
                    return Err(ScreenError::InvalidResource {
                        what: "texture",
                        id: texture,
                    });
                }
                let texture_size = self.texture_size.unwrap_or(DEFAULT_TEXTURE_SIZE);
                if !texture_size
                    .iter()
                    .all(|side| (1..=MAX_TEXTURE_SIDE).contains(side))
                {
                    return Err(ScreenError::InvalidTextureSize(texture_size));
                }
                let uv = self.uv.unwrap_or([0, 0, texture_size[0], texture_size[1]]);
                let [u, v, w, h] = uv;
                let inside = u >= 0
                    && v >= 0
                    && w > 0
                    && h > 0
                    && i64::from(u) + i64::from(w) <= i64::from(texture_size[0])
                    && i64::from(v) + i64::from(h) <= i64::from(texture_size[1]);
                if !inside {
                    return Err(ScreenError::InvalidUv { uv, texture_size });
                }
                Ok(ScreenBackground::Texture(BackgroundTexture {
                    texture,
                    uv,
                    texture_size,
                }))
            }
        }
    }
}

fn parse_color(text: &str) -> Result<u32, ScreenError> {
    let invalid = || ScreenError::InvalidColor(text.to_owned());
    let digits = text.strip_prefix('#').ok_or_else(invalid)?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let value = u32::from_str_radix(digits, 16).map_err(|_| invalid())?;
    match digits.len() {
        6 => Ok(0xFF00_0000 | value),
        8 => Ok(value),
        _ => Err(invalid()),
    }
}

/// What was wrong with a screen file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenProblem {
    pub file: String,
    pub error: String,
}

impl fmt::Display for ScreenProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.error)
    }
}

/// The screens of a package and what was wrong with the files that gave none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenSet {
    pub layouts: Vec<Arc<ScreenLayout>>,
    pub problems: Vec<ScreenProblem>,
}

impl ScreenSet {
    /// Checks the files of the mod `mod_id` in name order. A file that fails
    /// is a problem and gives no screen; a second layout for a menu is a
    /// problem too.
    #[must_use]
    pub fn from_files<'a>(
        mod_id: &str,
        files: impl IntoIterator<Item = (&'a str, Result<String, ScreenError>)>,
    ) -> Self {
        let mut set = Self::default();
        let mut menus = HashSet::new();
        for (file, text) in files {
            if set.layouts.len() >= MAX_SCREENS {
                set.problem(file, &ScreenError::TooManyScreens);
                break;
            }
            match text.and_then(|text| ScreenLayout::parse(mod_id, &text)) {
                Ok(layout) if menus.insert(layout.menu.clone()) => {
                    set.layouts.push(Arc::new(layout));
                }
                Ok(layout) => set.problem(file, &ScreenError::DuplicateMenu(layout.menu)),
                Err(error) => set.problem(file, &error),
            }
        }
        set
    }

    fn problem(&mut self, file: &str, error: &ScreenError) {
        self.problems.push(ScreenProblem {
            file: file.to_owned(),
            error: error.to_string(),
        });
    }

    /// The layout of the menu `<mod id>:<name>`.
    #[must_use]
    pub fn layout(&self, menu: &str) -> Option<&Arc<ScreenLayout>> {
        self.layouts.iter().find(|layout| layout.menu == menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRATE: &str = r##"{
        "menu": "crate",
        "title": [8, 6],
        "background": { "texture": "pipes:textures/gui/crate.png", "uv": [0, 0, 176, 166] },
        "slots": [
            { "x": 8, "y": 18, "columns": 9, "rows": 3 },
            { "x": 152, "y": 60, "take_only": true, "max_stack": 16 }
        ],
        "inventory": { "x": 8, "y": 84 }
    }"##;

    fn parse(json: &str) -> Result<ScreenLayout, ScreenError> {
        ScreenLayout::parse("pipes", json)
    }

    fn with_inventory(fields: &str) -> String {
        format!(r#"{{ {fields}, "inventory": {{ "x": 8, "y": 84 }} }}"#)
    }

    fn bad(fields: &str) -> ScreenError {
        parse(&with_inventory(fields)).unwrap_err()
    }

    #[test]
    fn a_layout_numbers_the_container_slots_row_by_row_and_keeps_the_rules() {
        let layout = parse(CRATE).unwrap();
        assert_eq!(layout.menu, "pipes:crate");
        assert_eq!(layout.size, DEFAULT_SIZE);
        assert_eq!(layout.slot_count(), 28);
        let slots = layout.contents();
        assert_eq!(slots[0], [8, 18]);
        assert_eq!(slots[9], [8, 36]);
        assert_eq!(slots[27], [152, 60]);
        let rules = layout.slot_rules();
        assert_eq!(rules.len(), 28);
        assert!(rules[..27].iter().all(|rule| !rule.take_only));
        assert_eq!(
            rules[27],
            SlotRule {
                take_only: true,
                max_stack: Some(16),
                group: 1,
                quick_move: None,
                from_inventory: true,
            }
        );
        assert_eq!(
            layout.background,
            ScreenBackground::Texture(BackgroundTexture {
                texture: "pipes:textures/gui/crate.png".into(),
                uv: [0, 0, 176, 166],
                texture_size: DEFAULT_TEXTURE_SIZE,
            })
        );
    }

    #[test]
    fn a_group_names_where_its_shift_click_goes_and_whether_the_inventory_fills_it() {
        let layout = parse(
            r#"{ "menu": "crate", "slots": [
                { "x": 0, "y": 0, "quick_move": [1, "inventory"] },
                { "x": 0, "y": 18, "from_inventory": false, "quick_move": [] }
            ], "inventory": { "x": 8, "y": 84 } }"#,
        )
        .unwrap();
        let rules = layout.slot_rules();
        assert_eq!(rules[0].quick_move, Some(1 << 1 | 1 << INVENTORY_TARGET));
        assert!(rules[0].from_inventory);
        assert_eq!(rules[1].quick_move, Some(0));
        assert!(!rules[1].from_inventory);
        assert_eq!((rules[0].group, rules[1].group), (0, 1));
        assert_eq!(parse(CRATE).unwrap().slot_rules()[0].quick_move, None);
        for target in ["2", r#""hotbar""#] {
            let json = with_inventory(&format!(
                r#""menu": "box", "slots": [{{ "x": 0, "y": 0, "quick_move": [{target}] }}]"#
            ));
            assert!(matches!(
                parse(&json).unwrap_err(),
                ScreenError::InvalidQuickMove(_)
            ));
        }
    }

    #[test]
    fn the_inventory_is_27_main_slots_then_the_hotbar() {
        let slots = parse(CRATE).unwrap().inventory_slots();
        assert_eq!(slots.len(), 36);
        assert_eq!(slots[0], [8, 84]);
        assert_eq!(slots[26], [8 + 8 * SLOT_STRIDE, 84 + 2 * SLOT_STRIDE]);
        assert_eq!(slots[27], [8, 84 + HOTBAR_OFFSET]);
        assert_eq!(slots[35], [8 + 8 * SLOT_STRIDE, 84 + HOTBAR_OFFSET]);
    }

    #[test]
    fn absent_fields_take_the_defaults_and_null_hides_the_title_and_the_label() {
        let plain = parse(&with_inventory(r#""menu": "pipes:box""#)).unwrap();
        assert_eq!(plain.size, DEFAULT_SIZE);
        assert_eq!(plain.title, Some(DEFAULT_TITLE));
        assert_eq!(plain.background, ScreenBackground::Vanilla);
        assert_eq!(plain.slot_count(), 0);
        assert_eq!(plain.inventory.label, Some([8, 72]));
        let hidden =
            parse(r#"{"menu":"box","title":null,"inventory":{"x":8,"y":84,"label":null}}"#)
                .unwrap();
        assert_eq!(hidden.title, None);
        assert_eq!(hidden.inventory.label, None);
    }

    #[test]
    fn colours_take_six_or_eight_digits() {
        let colour = |text: &str| {
            parse(&with_inventory(&format!(
                r##""menu":"box","background":{{"color":"{text}"}}"##
            )))
        };
        assert_eq!(
            colour("#C6C6C6").unwrap().background,
            ScreenBackground::Color(0xFFC6_C6C6)
        );
        assert_eq!(
            colour("#80102030").unwrap().background,
            ScreenBackground::Color(0x8010_2030)
        );
        for wrong in ["C6C6C6", "#C6C6", "#GGGGGG", "#+C6C6C"] {
            assert!(matches!(colour(wrong), Err(ScreenError::InvalidColor(_))));
        }
    }

    #[test]
    fn bad_layouts_say_what_is_wrong() {
        assert!(matches!(parse("{").unwrap_err(), ScreenError::Json(_)));
        assert!(matches!(
            parse(r#"{"menu":"box"}"#).unwrap_err(),
            ScreenError::Json(_)
        ));
        assert!(matches!(
            parse(&with_inventory(r#""menu":"box","extra":1"#)).unwrap_err(),
            ScreenError::Json(_)
        ));
        assert!(matches!(
            bad(r#""menu":"Box""#),
            ScreenError::InvalidMenu(_)
        ));
        assert!(matches!(
            bad(r#""menu":"other:box""#),
            ScreenError::ForeignMenu { .. }
        ));
        assert_eq!(
            bad(r#""menu":"box","size":[0,10]"#),
            ScreenError::InvalidSize([0, 10])
        );
        assert_eq!(
            bad(r#""menu":"box","size":[176,513]"#),
            ScreenError::InvalidSize([176, 513])
        );
        assert_eq!(
            bad(r#""menu":"box","slots":[{"x":0,"y":0,"columns":65}]"#),
            ScreenError::InvalidGroup {
                columns: 65,
                rows: 1
            }
        );
        assert_eq!(
            bad(r#""menu":"box","slots":[{"x":0,"y":0,"rows":0}]"#),
            ScreenError::InvalidGroup {
                columns: 1,
                rows: 0
            }
        );
        assert_eq!(
            bad(r#""menu":"box","slots":[{"x":0,"y":0,"max_stack":100}]"#),
            ScreenError::InvalidMaxStack(100)
        );
        assert_eq!(
            bad(r#""menu":"box","slots":[{"x":0,"y":0,"max_stack":0}]"#),
            ScreenError::InvalidMaxStack(0)
        );
        assert_eq!(
            bad(r#""menu":"box","slots":[{"x":0,"y":0,"columns":16,"rows":16},{"x":0,"y":0}]"#),
            ScreenError::TooManySlots
        );
    }

    #[test]
    fn bad_backgrounds_say_what_is_wrong() {
        let background = |body: &str| bad(&format!(r#""menu":"box","background":{{{body}}}"#));
        assert_eq!(background(""), ScreenError::EmptyBackground);
        assert_eq!(
            background(r##""color":"#FFFFFF","texture":"pipes:a.png""##),
            ScreenError::ConflictingBackground
        );
        assert_eq!(
            background(r##""color":"#FFFFFF","uv":[0,0,1,1]"##),
            ScreenError::TextureOptionsWithoutTexture
        );
        assert!(matches!(
            background(r#""texture":"crate.png""#),
            ScreenError::InvalidResource { .. }
        ));
        assert_eq!(
            background(r#""texture":"pipes:a.png","uv":[0,0,300,10]"#),
            ScreenError::InvalidUv {
                uv: [0, 0, 300, 10],
                texture_size: DEFAULT_TEXTURE_SIZE
            }
        );
        assert_eq!(
            background(r#""texture":"pipes:a.png","uv":[250,0,10,10]"#),
            ScreenError::InvalidUv {
                uv: [250, 0, 10, 10],
                texture_size: DEFAULT_TEXTURE_SIZE
            }
        );
        assert_eq!(
            background(r#""texture":"pipes:a.png","texture_size":[0,16]"#),
            ScreenError::InvalidTextureSize([0, 16])
        );
        let whole = parse(&with_inventory(
            r#""menu":"box","background":{"texture":"pipes:a.png","texture_size":[64,32]}"#,
        ))
        .unwrap();
        let ScreenBackground::Texture(texture) = whole.background else {
            panic!("a texture background");
        };
        assert_eq!(texture.uv, [0, 0, 64, 32]);
    }

    #[test]
    fn a_set_reports_the_files_that_fail_and_keeps_the_rest() {
        let named = |menu: &str| Ok(with_inventory(&format!(r#""menu":"{menu}""#)));
        let set = ScreenSet::from_files(
            "pipes",
            [
                ("a.json", named("one")),
                ("b.json", Ok("nope".to_owned())),
                ("c.json", named("pipes:one")),
                ("d.json", Err(ScreenError::TooLarge("d.json".to_owned()))),
                ("e.json", named("two")),
            ],
        );
        let menus: Vec<_> = set.layouts.iter().map(|l| l.menu.as_str()).collect();
        assert_eq!(menus, ["pipes:one", "pipes:two"]);
        let files: Vec<_> = set.problems.iter().map(|p| p.file.as_str()).collect();
        assert_eq!(files, ["b.json", "c.json", "d.json"]);
        assert!(set.layout("pipes:two").is_some());
        assert!(set.layout("two").is_none());
    }
}
