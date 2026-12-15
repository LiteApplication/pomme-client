//! The items mods declare in `items/*.json` (and the block items of their
//! blocks): registered as mod items, with the item models their assets need
//! and the server ids bridges bind.

use pomme_item::components::{
    Damage, ItemModel, ItemName, Lore, MaxDamage, MaxStackSize, Rarity, Text,
};
use pomme_item::dynamic::{ItemBindError, ModItemDefinition, ModItems};
use pomme_mods::{ItemBinding, ItemDef, ItemRarity, ModHost, ModPackage};
use pomme_registry::Identifier;

const ITEM_DEFINITIONS_DIR: &str = "items";
const ITEM_MODELS_DIR: &str = "models/item";
const GENERATED_PARENT: &str = "minecraft:item/generated";

fn rarity(rarity: ItemRarity) -> Rarity {
    match rarity {
        ItemRarity::Common => Rarity::Common,
        ItemRarity::Uncommon => Rarity::Uncommon,
        ItemRarity::Rare => Rarity::Rare,
        ItemRarity::Epic => Rarity::Epic,
    }
}

fn definition(mod_id: &str, item: &ItemDef) -> ModItemDefinition {
    let name = format!("{mod_id}:{}", item.id);
    let mut definition = ModItemDefinition::new(name.clone())
        .in_tab(&item.creative_tab)
        .with(&MaxStackSize {
            count: i32::from(item.stack_size),
        })
        .with(&rarity(item.rarity))
        .with(&ItemModel {
            id: Identifier::new(&name),
        })
        .with(&ItemName {
            name: Text::literal(&item.display_name()),
        });
    if let Some(durability) = item.durability {
        definition = definition
            .with(&MaxDamage {
                amount: durability as i32,
            })
            .with(&Damage { amount: 0 });
    }
    if !item.tooltip.is_empty() {
        definition = definition.with(&Lore {
            lines: item
                .tooltip
                .iter()
                .map(|line| Text::literal(line))
                .collect(),
        });
    }
    definition
}

/// The mod items of the packages of the mods that are on.
pub fn definitions<'a>(packages: impl Iterator<Item = &'a ModPackage>) -> Vec<ModItemDefinition> {
    packages
        .flat_map(|package| {
            package
                .items
                .items
                .iter()
                .map(|item| definition(&package.manifest.id, item))
        })
        .collect()
}

/// The model an item draws with, `<namespace>:<path>` under `models/`.
fn model_of(package: &ModPackage, item: &ItemDef) -> String {
    let mod_id = &package.manifest.id;
    if let Some(model) = &item.model {
        return model.clone();
    }
    match &item.block {
        Some(block) => package
            .blocks
            .blocks
            .iter()
            .find(|candidate| &candidate.id == block)
            .and_then(|block| block.model.clone())
            .unwrap_or_else(|| format!("{mod_id}:block/{block}")),
        None => format!("{mod_id}:item/{}", item.id),
    }
}

/// The pack files that draw the package's items: an item definition for each
/// and, for a flat item, its generated model. A file the package ships itself
/// is kept.
pub fn assets(package: &ModPackage, files: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    let shipped = |path: &str| files.iter().any(|(known, _)| known == path);
    let mut added = Vec::new();
    for item in &package.items.items {
        let definition_path = format!("{ITEM_DEFINITIONS_DIR}/{}.json", item.id);
        if !shipped(&definition_path) {
            let definition = serde_json::json!({
                "model": { "type": "minecraft:model", "model": model_of(package, item) }
            });
            added.push((definition_path, definition.to_string().into_bytes()));
        }
        let model_path = format!("{ITEM_MODELS_DIR}/{}.json", item.id);
        if let Some(texture) = item
            .texture
            .as_ref()
            .filter(|_| item.model.is_none() && item.block.is_none() && !shipped(&model_path))
        {
            let model = serde_json::json!({
                "parent": GENERATED_PARENT,
                "textures": { "layer0": texture },
            });
            added.push((model_path, model.to_string().into_bytes()));
        }
    }
    added
}

/// Binds the items a bridge mod learned the server's ids of. An id of a
/// vanilla item or of another mod item is refused, and the Mods screen says
/// so.
pub fn apply_item_bindings(mods: &mut ModHost) {
    for binding in mods.take_item_bindings() {
        let Err(error) = ModItems::bind(&binding.item, binding.id) else {
            continue;
        };
        let owner = binding.item.split_once(':').map_or("", |(id, _)| id);
        if let Some(reason) = refusal(&binding, &error) {
            mods.refuse_content(owner, reason);
        }
    }
}

fn refusal(binding: &ItemBinding, error: &ItemBindError) -> Option<String> {
    let owner = binding.item.split_once(':').map_or("", |(id, _)| id);
    let why = match error {
        ItemBindError::Unknown => return None,
        ItemBindError::Vanilla(kind) => {
            format!("which is the vanilla item {kind}")
        }
        ItemBindError::Taken(other) => format!("which is already {other}"),
    };
    Some(format!(
        "Mod {owner} cannot use its item {}: the server numbers it {}, {why}",
        binding.item, binding.id
    ))
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::{DataComponentKind, ItemKind};

    use super::*;

    fn package(
        root: &tempfile::TempDir,
        items: &[(&str, &str)],
        blocks: &[(&str, &str)],
    ) -> ModPackage {
        let dir = root.path().join("gems");
        for (folder, files) in [("items", items), ("blocks", blocks)] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            for (name, json) in files {
                std::fs::write(dir.join(folder).join(format!("{name}.json")), json).unwrap();
            }
        }
        std::fs::write(
            dir.join("pomme.mod.json"),
            r#"{"schemaVersion":1,"id":"gems","version":"1.0.0"}"#,
        )
        .unwrap();
        let source = pomme_mods::ModSource::Folder(dir);
        pomme_mods::read_package(source).unwrap()
    }

    #[test]
    fn a_mod_items_files_give_it_its_components() {
        let root = tempfile::tempdir().unwrap();
        let package = package(
            &root,
            &[(
                "ruby",
                r#"{"id":"ruby","name":"Ruby","texture":"gems:item/ruby","stack_size":16,"rarity":"epic","tooltip":["Shiny"]}"#,
            )],
            &[],
        );
        let definitions = definitions(std::iter::once(&package));
        assert_eq!(definitions.len(), 1);
        assert_eq!(definitions[0].name, "gems:ruby");
        let set = |kind| {
            definitions[0]
                .components
                .iter()
                .find(|(known, _)| *known == kind)
                .map(|(_, bytes)| bytes.to_vec())
        };
        assert_eq!(set(DataComponentKind::MaxStackSize), Some(vec![16]));
        assert_eq!(set(DataComponentKind::Rarity), Some(vec![3]));
        assert!(set(DataComponentKind::ItemName).is_some());
        assert!(set(DataComponentKind::Lore).is_some());
        assert!(set(DataComponentKind::MaxDamage).is_none());
    }

    #[test]
    fn items_draw_with_a_definition_and_a_model_unless_the_package_ships_them() {
        let root = tempfile::tempdir().unwrap();
        let package = package(
            &root,
            &[
                ("ruby", r#"{"id":"ruby","texture":"gems:item/ruby"}"#),
                ("opal", r#"{"id":"opal","texture":"gems:item/opal"}"#),
            ],
            &[("lamp", r#"{"id":"lamp","model":"gems:block/lamp_on"}"#)],
        );
        let shipped = [("items/opal.json".to_owned(), Vec::new())];
        let added: Vec<String> = assets(&package, &shipped)
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        assert_eq!(
            added,
            [
                "models/item/opal.json",
                "items/ruby.json",
                "models/item/ruby.json",
                "items/lamp.json"
            ]
        );
        let lamp = &package.items.items[2];
        assert_eq!(model_of(&package, lamp), "gems:block/lamp_on");
    }

    #[test]
    fn a_refusal_names_the_mod_the_item_and_what_holds_the_id() {
        let binding = ItemBinding {
            item: "gems:ruby".to_owned(),
            id: 7,
        };
        assert_eq!(
            refusal(&binding, &ItemBindError::Vanilla(ItemKind::Stick)).as_deref(),
            Some(
                "Mod gems cannot use its item gems:ruby: the server numbers it 7, which is the vanilla item minecraft:stick"
            )
        );
        assert_eq!(
            refusal(&binding, &ItemBindError::Taken("gems:opal".to_owned())).as_deref(),
            Some(
                "Mod gems cannot use its item gems:ruby: the server numbers it 7, which is already gems:opal"
            )
        );
        assert_eq!(refusal(&binding, &ItemBindError::Unknown), None);
    }
}
