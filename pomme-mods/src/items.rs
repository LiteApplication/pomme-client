//! The items a mod declares in `items/*.json`, and the block items of its
//! blocks.

use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use thiserror::Error;

use crate::blocks::{BlockDef, is_name, is_resource_id};

pub const ITEMS_DIR: &str = "items";
pub const MAX_ITEM_FILE_BYTES: u64 = 64 << 10;
pub const MAX_ITEMS: usize = 1024;
pub const MAX_STACK_SIZE: u8 = 99;
pub const MAX_TOOLTIP_LINES: usize = 16;
pub const MAX_TOOLTIP_LINE_CHARS: usize = 256;
pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_DURABILITY: u32 = 32767;

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ItemRarity {
    #[default]
    Common,
    Uncommon,
    Rare,
    Epic,
}

impl ItemRarity {
    pub fn name(self) -> &'static str {
        match self {
            Self::Common => "common",
            Self::Uncommon => "uncommon",
            Self::Rare => "rare",
            Self::Epic => "epic",
        }
    }
}

/// The creative tab a mod item shows in.
pub const DEFAULT_TAB: &str = "ingredients";
pub const BLOCK_TAB: &str = "building_blocks";
const TABS: [&str; 6] = [
    "building_blocks",
    "colored_blocks",
    "natural_blocks",
    "functional_blocks",
    "redstone_blocks",
    "tools_and_utilities",
];
const OTHER_TABS: [&str; 5] = [
    "combat",
    "food_and_drinks",
    "ingredients",
    "spawn_eggs",
    "op_blocks",
];

#[derive(Debug, Clone, PartialEq)]
pub struct ItemDef {
    /// The item's name within its mod.
    pub id: String,
    /// The name shown, else the id with its words capitalised.
    pub name: Option<String>,
    /// A texture, `<namespace>:<path>` under `textures/`: a flat item.
    pub texture: Option<String>,
    /// A model, `<namespace>:<path>` under `models/`.
    pub model: Option<String>,
    /// The block of the same mod this item places, drawn with its model.
    pub block: Option<String>,
    pub stack_size: u8,
    pub durability: Option<u32>,
    pub rarity: ItemRarity,
    pub tooltip: Vec<String>,
    pub creative_tab: String,
}

impl ItemDef {
    /// The name shown for the item.
    #[must_use]
    pub fn display_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| title_case(&self.id))
    }

    fn block_item(block: &BlockDef) -> Self {
        Self {
            id: block.id.clone(),
            name: None,
            texture: None,
            model: None,
            block: Some(block.id.clone()),
            stack_size: 64,
            durability: None,
            rarity: ItemRarity::Common,
            tooltip: Vec::new(),
            creative_tab: BLOCK_TAB.to_owned(),
        }
    }
}

fn title_case(id: &str) -> String {
    id.split(['_', '/'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, Error, PartialEq)]
pub enum ItemError {
    #[error("not valid JSON: {0}")]
    Json(String),
    #[error("invalid id {0:?}")]
    InvalidId(String),
    #[error("invalid {what} {id:?}")]
    InvalidResource { what: &'static str, id: String },
    #[error("the item needs a texture, a model or a block")]
    NoLook,
    #[error("the stack size {0} is not from 1 to {MAX_STACK_SIZE}")]
    InvalidStackSize(u8),
    #[error("the durability {0} is not from 1 to {MAX_DURABILITY}")]
    InvalidDurability(u32),
    #[error("a durable item stacks to 1, not {0}")]
    DurableStack(u8),
    #[error("the name is empty or longer than {MAX_NAME_CHARS} characters")]
    InvalidName,
    #[error(
        "the tooltip has more than {MAX_TOOLTIP_LINES} lines or a line over {MAX_TOOLTIP_LINE_CHARS} characters"
    )]
    InvalidTooltip,
    #[error("{0:?} is not a creative tab")]
    InvalidTab(String),
    #[error("the block {0:?} is not one of the mod's blocks")]
    UnknownBlock(String),
    #[error("{0} is larger than {MAX_ITEM_FILE_BYTES} bytes")]
    TooLarge(String),
    #[error("more than {MAX_ITEMS} items")]
    TooManyItems,
    #[error("the item {0:?} is declared twice")]
    DuplicateItem(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawItem {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    texture: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    block: Option<String>,
    #[serde(default = "default_stack_size")]
    stack_size: u8,
    #[serde(default)]
    durability: Option<u32>,
    #[serde(default)]
    rarity: ItemRarity,
    #[serde(default)]
    tooltip: Vec<String>,
    #[serde(default)]
    creative_tab: Option<String>,
}

fn default_stack_size() -> u8 {
    64
}

impl ItemDef {
    /// Reads and checks one item file.
    pub fn parse(json: &str) -> Result<Self, ItemError> {
        let raw: RawItem =
            serde_json::from_str(json).map_err(|error| ItemError::Json(error.to_string()))?;
        if !is_name(&raw.id) {
            return Err(ItemError::InvalidId(raw.id));
        }
        for (what, id) in [("texture", &raw.texture), ("model", &raw.model)] {
            if let Some(id) = id.as_ref().filter(|id| !is_resource_id(id)) {
                return Err(ItemError::InvalidResource {
                    what,
                    id: id.clone(),
                });
            }
        }
        if raw.block.as_deref().is_some_and(|block| !is_name(block)) {
            return Err(ItemError::InvalidId(raw.block.unwrap_or_default()));
        }
        if raw.texture.is_none() && raw.model.is_none() && raw.block.is_none() {
            return Err(ItemError::NoLook);
        }
        if !(1..=MAX_STACK_SIZE).contains(&raw.stack_size) {
            return Err(ItemError::InvalidStackSize(raw.stack_size));
        }
        if let Some(durability) = raw.durability {
            if !(1..=MAX_DURABILITY).contains(&durability) {
                return Err(ItemError::InvalidDurability(durability));
            }
            if raw.stack_size != 1 && raw.stack_size != default_stack_size() {
                return Err(ItemError::DurableStack(raw.stack_size));
            }
        }
        if raw
            .name
            .as_ref()
            .is_some_and(|name| name.is_empty() || name.chars().count() > MAX_NAME_CHARS)
        {
            return Err(ItemError::InvalidName);
        }
        if raw.tooltip.len() > MAX_TOOLTIP_LINES
            || raw
                .tooltip
                .iter()
                .any(|line| line.chars().count() > MAX_TOOLTIP_LINE_CHARS)
        {
            return Err(ItemError::InvalidTooltip);
        }
        let creative_tab = match raw.creative_tab {
            Some(tab) if TABS.contains(&tab.as_str()) || OTHER_TABS.contains(&tab.as_str()) => tab,
            Some(tab) => return Err(ItemError::InvalidTab(tab)),
            None if raw.block.is_some() => BLOCK_TAB.to_owned(),
            None => DEFAULT_TAB.to_owned(),
        };
        Ok(Self {
            id: raw.id,
            name: raw.name,
            texture: raw.texture,
            model: raw.model,
            block: raw.block,
            stack_size: if raw.durability.is_some() {
                1
            } else {
                raw.stack_size
            },
            durability: raw.durability,
            rarity: raw.rarity,
            tooltip: raw.tooltip,
            creative_tab,
        })
    }
}

/// The items of a package and what was wrong with the files that gave none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemSet {
    pub items: Vec<ItemDef>,
    pub problems: Vec<ItemProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemProblem {
    pub file: String,
    pub error: String,
}

impl fmt::Display for ItemProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.error)
    }
}

impl ItemSet {
    /// Checks the files in name order, then adds the block item of each of
    /// `blocks` that has no item of its own id. A file that fails is a
    /// problem and gives no item.
    #[must_use]
    pub fn from_files<'a>(
        files: impl IntoIterator<Item = (&'a str, Result<String, ItemError>)>,
        blocks: &[BlockDef],
    ) -> Self {
        let mut set = Self::default();
        let mut ids = HashSet::new();
        for (file, text) in files {
            if set.items.len() >= MAX_ITEMS {
                set.problem(file, ItemError::TooManyItems);
                break;
            }
            let item = text
                .and_then(|text| ItemDef::parse(&text))
                .and_then(|item| {
                    match item
                        .block
                        .as_ref()
                        .filter(|id| !blocks.iter().any(|b| &b.id == *id))
                    {
                        Some(block) => Err(ItemError::UnknownBlock(block.clone())),
                        None => Ok(item),
                    }
                });
            match item {
                Ok(item) if ids.insert(item.id.clone()) => set.items.push(item),
                Ok(item) => set.problem(file, ItemError::DuplicateItem(item.id)),
                Err(error) => set.problem(file, error),
            }
        }
        for block in blocks.iter().filter(|block| block.item) {
            if set.items.len() < MAX_ITEMS && ids.insert(block.id.clone()) {
                set.items.push(ItemDef::block_item(block));
            }
        }
        set
    }

    fn problem(&mut self, file: &str, error: ItemError) {
        self.problems.push(ItemProblem {
            file: file.to_owned(),
            error: error.to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(id: &str, item: bool) -> BlockDef {
        let json = format!(r#"{{"id":"{id}","item":{item}}}"#);
        BlockDef::parse(&json).unwrap()
    }

    fn item(json: &str) -> Result<ItemDef, ItemError> {
        ItemDef::parse(json)
    }

    #[test]
    fn an_item_has_defaults_and_a_display_name() {
        let ruby = item(r#"{"id":"cut_ruby","texture":"gems:item/ruby"}"#).unwrap();
        assert_eq!(ruby.stack_size, 64);
        assert_eq!(ruby.display_name(), "Cut Ruby");
        assert_eq!(ruby.creative_tab, DEFAULT_TAB);
        assert_eq!(ruby.rarity, ItemRarity::Common);
        let named = item(r#"{"id":"r","texture":"gems:item/ruby","name":"A Ruby"}"#).unwrap();
        assert_eq!(named.display_name(), "A Ruby");
    }

    #[test]
    fn a_durable_item_stacks_to_one() {
        let pick = item(r#"{"id":"pick","texture":"a:b","durability":100}"#).unwrap();
        assert_eq!((pick.stack_size, pick.durability), (1, Some(100)));
        assert_eq!(
            item(r#"{"id":"pick","texture":"a:b","durability":100,"stack_size":16}"#),
            Err(ItemError::DurableStack(16))
        );
        assert_eq!(
            item(r#"{"id":"pick","texture":"a:b","durability":0}"#),
            Err(ItemError::InvalidDurability(0))
        );
    }

    #[test]
    fn bad_files_are_named() {
        assert_eq!(item(r#"{"id":"x"}"#), Err(ItemError::NoLook));
        assert_eq!(
            item(r#"{"id":"X","texture":"a:b"}"#),
            Err(ItemError::InvalidId("X".into()))
        );
        assert_eq!(
            item(r#"{"id":"x","texture":"a:b","stack_size":100}"#),
            Err(ItemError::InvalidStackSize(100))
        );
        assert_eq!(
            item(r#"{"id":"x","texture":"a:b","creative_tab":"mods"}"#),
            Err(ItemError::InvalidTab("mods".into()))
        );
        assert!(matches!(item("{"), Err(ItemError::Json(_))));
        let long = "x".repeat(MAX_TOOLTIP_LINE_CHARS + 1);
        assert_eq!(
            item(&format!(
                r#"{{"id":"x","texture":"a:b","tooltip":["{long}"]}}"#
            )),
            Err(ItemError::InvalidTooltip)
        );
    }

    #[test]
    fn a_block_has_a_block_item_unless_it_has_its_own_or_opts_out() {
        let blocks = [
            block("lamp", true),
            block("pipe", true),
            block("rock", false),
        ];
        let set = ItemSet::from_files(
            [
                (
                    "pipe.json",
                    Ok(r#"{"id":"pipe","block":"pipe","name":"Pipe!"}"#.to_owned()),
                ),
                (
                    "bad.json",
                    Ok(r#"{"id":"orphan","block":"nothing"}"#.to_owned()),
                ),
            ],
            &blocks,
        );
        let ids: Vec<_> = set.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["pipe", "lamp"]);
        assert_eq!(set.items[0].name.as_deref(), Some("Pipe!"));
        assert_eq!(set.items[1].creative_tab, BLOCK_TAB);
        assert_eq!(set.problems.len(), 1);
        assert!(set.problems[0].error.contains("nothing"));
    }

    #[test]
    fn an_item_declared_twice_is_a_problem() {
        let file = |name| (name, Ok(r#"{"id":"x","texture":"a:b"}"#.to_owned()));
        let set = ItemSet::from_files([file("a.json"), file("b.json")], &[]);
        assert_eq!(set.items.len(), 1);
        assert_eq!(set.problems[0].file, "b.json");
    }
}
