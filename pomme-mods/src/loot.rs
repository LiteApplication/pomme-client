//! The loot tables a server needs for the drops the blocks of a mod declare.

use serde_json::{Value, json};
use thiserror::Error;

use crate::blocks::BlockDef;
use crate::discovery::ModPackage;

/// `pack_format` of the data pack the tables go in, the 26.3 server's.
pub const DATA_PACK_FORMAT: u32 = 121;
pub const PACK_META_FILE: &str = "pack.mcmeta";

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum LootError {
    #[error("the block {block:?} drops {item:?}, an item its mod does not declare")]
    UnknownItem { block: String, item: String },
}

fn item_name(mod_id: &str, item: &str) -> String {
    if item.contains(':') {
        item.to_owned()
    } else {
        format!("{mod_id}:{item}")
    }
}

fn pool(mod_id: &str, drop: &crate::blocks::BlockDrop) -> Value {
    let mut entry = json!({ "type": "minecraft:item", "name": item_name(mod_id, &drop.item) });
    if drop.max > 1 {
        let count = if drop.min == drop.max {
            json!(drop.max)
        } else {
            json!({ "type": "minecraft:uniform", "min": drop.min, "max": drop.max })
        };
        entry["modifier"] = json!([{ "type": "minecraft:set_count", "count": count }]);
    }
    json!({
        "rolls": 1,
        "condition": { "type": "minecraft:survives_explosion" },
        "entries": [entry],
    })
}

impl BlockDef {
    /// The block's loot table in the format of a 26.3 server, `None` for a
    /// block that drops nothing.
    #[must_use]
    pub fn loot_table(&self, mod_id: &str) -> Option<Value> {
        (!self.drops.is_empty()).then(|| {
            json!({
                "type": "minecraft:block",
                "pools": self.drops.iter().map(|drop| pool(mod_id, drop)).collect::<Vec<_>>(),
                "random_sequence": format!("{mod_id}:blocks/{}", self.id),
            })
        })
    }
}

/// The files of a data pack with the loot tables of the package's blocks, by
/// path, and none when no block drops anything. A drop of a bare item name
/// must be an item of the package.
pub fn loot_pack(package: &ModPackage) -> Result<Vec<(String, String)>, LootError> {
    let mod_id = &package.manifest.id;
    let mut files = Vec::new();
    for block in &package.blocks.blocks {
        if let Some(drop) = block.drops.iter().find(|drop| {
            !drop.item.contains(':') && !package.items.items.iter().any(|item| item.id == drop.item)
        }) {
            return Err(LootError::UnknownItem {
                block: block.id.clone(),
                item: drop.item.clone(),
            });
        }
        if let Some(table) = block.loot_table(mod_id) {
            files.push((
                format!("data/{mod_id}/loot_table/blocks/{}.json", block.id),
                format!("{table:#}\n"),
            ));
        }
    }
    if !files.is_empty() {
        let meta = json!({
            "pack": {
                "description": format!("Loot tables of {mod_id}"),
                "min_format": DATA_PACK_FORMAT,
                "max_format": DATA_PACK_FORMAT,
            }
        });
        files.push((PACK_META_FILE.to_owned(), format!("{meta:#}\n")));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(json: &str) -> BlockDef {
        BlockDef::parse(json).unwrap()
    }

    #[test]
    fn a_block_drops_become_a_pool_each() {
        let ore = block(
            r#"{"id":"ruby_ore","drops":[{"item":"ruby","count":[1,3]},{"item":"minecraft:stick","count":2}]}"#,
        );
        let table = ore.loot_table("gems").unwrap();
        assert_eq!(table["type"], "minecraft:block");
        assert_eq!(table["random_sequence"], "gems:blocks/ruby_ore");
        let first = &table["pools"][0]["entries"][0];
        assert_eq!(first["name"], "gems:ruby");
        assert_eq!(first["modifier"][0]["count"]["min"], 1);
        assert_eq!(first["modifier"][0]["count"]["max"], 3);
        let second = &table["pools"][1]["entries"][0];
        assert_eq!(second["name"], "minecraft:stick");
        assert_eq!(second["modifier"][0]["count"], 2);
        assert_eq!(
            table["pools"][1]["condition"]["type"],
            "minecraft:survives_explosion"
        );
    }

    #[test]
    fn one_item_has_no_count_function_and_no_drops_no_table() {
        let single = block(r#"{"id":"ruby_block","drops":"self"}"#);
        let table = single.loot_table("gems").unwrap();
        assert!(table["pools"][0]["entries"][0].get("modifier").is_none());
        assert_eq!(table["pools"][0]["entries"][0]["name"], "gems:ruby_block");
        assert!(block(r#"{"id":"glass"}"#).loot_table("gems").is_none());
    }
}
