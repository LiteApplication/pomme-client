//! The blocks mods declare in `blocks/*.json`: registered with the dynamic
//! blocks, with their assets served to the resource manager as a pack.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use pomme_item::dynamic::ModItems;
use pomme_mods::{
    BlockCache, BlockDef, BlockEntityModel, ModHost, ModPackage, PushReaction as ModPushReaction,
    SoundEvents, StateShape as ModStateShape,
};

use crate::app::core::AppCore;
use crate::app::mod_items;
use crate::app::phases::in_game::GameState;
use crate::physics::block_shape::LocalBox;
use crate::resources::packs::{ModAssets, ModRepositorySource};
use crate::world::block::dynamic_blocks::{
    BlockDefinition, BlockReload, DynamicBlockData, SoundOverrides, StateShape,
};
use crate::world::block::model::BLOCK_TINTS_FILE;
use crate::world::block::{BlockData, BlockDefinitions, PushReaction};

const BLOCKSTATES_DIR: &str = "blockstates";

/// What the mods' blocks currently are in the client.
#[derive(Default)]
pub struct ModBlocks {
    revision: Option<u64>,
    registered: HashMap<String, Vec<String>>,
    assets: Option<u64>,
    shapes: HashMap<String, &'static [LocalBox]>,
    sounds: HashMap<String, &'static str>,
    sound_events: HashMap<String, &'static SoundOverrides>,
    tag_lists: HashMap<String, &'static [&'static str]>,
    state_shapes: HashMap<String, &'static [StateShape]>,
    caches: HashMap<String, &'static BlockCache>,
    entity_models: HashMap<String, &'static BlockEntityModel>,
}

/// What a sync changed.
pub struct BlocksSynced {
    /// The packs of the mods' assets differ, so the resources should reload.
    pub assets_changed: bool,
    /// Something the player has to know, such as to rejoin the world.
    pub notice: Option<String>,
}

struct OwnedDefinition {
    name: String,
    properties: Vec<(String, Vec<String>)>,
    data: DynamicBlockData,
}

fn block_pack_mods(mods: &ModHost) -> impl Iterator<Item = &ModPackage> {
    mods.enabled_packages()
        .filter(|package| !package.blocks.blocks.is_empty() || !package.items.items.is_empty())
}

fn push_reaction(reaction: ModPushReaction) -> PushReaction {
    match reaction {
        ModPushReaction::Normal => PushReaction::Normal,
        ModPushReaction::Destroy => PushReaction::Destroy,
        ModPushReaction::Block => PushReaction::Block,
        ModPushReaction::Ignore => PushReaction::Ignore,
        ModPushReaction::PushOnly => PushReaction::PushOnly,
    }
}

/// The blockstate a block that names its `model` and has no blockstate file
/// of its own gets: that model for every state.
fn model_blockstate(model: &str) -> Vec<u8> {
    serde_json::json!({ "variants": { "": { "model": model } } })
        .to_string()
        .into_bytes()
}

/// The pack file that gives the blocks' tints to the model loader, by name.
fn tints_file(package: &ModPackage) -> Option<Vec<u8>> {
    let tints: BTreeMap<String, &str> = package
        .blocks
        .blocks
        .iter()
        .filter_map(|block| {
            let name = format!("{}:{}", package.manifest.id, block.id);
            Some((name, block.tint?.name()))
        })
        .collect();
    serde_json::to_vec(&tints)
        .ok()
        .filter(|_| !tints.is_empty())
}

fn assets_of(package: &ModPackage) -> ModAssets {
    let mut files = package.read_namespace_assets();
    for block in &package.blocks.blocks {
        let path = format!("{BLOCKSTATES_DIR}/{}.json", block.id);
        if let Some(model) = &block.model
            && files.iter().all(|(known, _)| *known != path)
        {
            files.push((path, model_blockstate(model)));
        }
    }
    let item_files = mod_items::assets(package, &files);
    files.extend(item_files);
    if let Some(tints) = tints_file(package) {
        files.push((BLOCK_TINTS_FILE.to_owned(), tints));
    }
    ModAssets {
        mod_id: package.manifest.id.clone(),
        title: package
            .manifest
            .name
            .clone()
            .unwrap_or_else(|| package.manifest.id.clone()),
        files,
    }
}

fn fingerprint(assets: &[ModAssets]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for pack in assets {
        pack.mod_id.hash(&mut hasher);
        pack.files.hash(&mut hasher);
    }
    hasher.finish()
}

/// Registers the mods' blocks and hands their assets to the resource
/// manager; the resources reload on the frame's next resource options pass.
pub fn sync_mod_blocks(core: &mut AppCore) {
    let Some(synced) =
        core.mod_blocks
            .sync(&core.mods, &core.block_definitions, &core.mod_resources)
    else {
        return;
    };
    if synced.assets_changed {
        core.menu.request_asset_reload();
    }
    if let Some(notice) = synced.notice {
        tracing::warn!("{notice}");
        core.menu.set_mod_notice(Some(notice));
    }
}

/// Binds the blocks a bridge mod learned the server's state ids of, and has
/// the world take them up.
pub fn apply_block_bindings(
    mods: &mut ModHost,
    definitions: &BlockDefinitions,
    game: &mut GameState,
) {
    let state_count = mods.take_state_count();
    if let Some(count) = state_count {
        definitions.set_server_state_count(count);
    }
    let bindings = mods.take_block_bindings();
    if bindings.is_empty() {
        if state_count.is_some() {
            game.sync_dynamic_blocks();
        }
        return;
    }
    for binding in bindings {
        if let Err(error) = definitions.bind_block(&binding.block, binding.first_state) {
            tracing::warn!(
                "Cannot bind {} at state {}: {error:?}",
                binding.block,
                binding.first_state
            );
        }
    }
    game.sync_dynamic_blocks();
}

impl ModBlocks {
    fn shape(&mut self, boxes: &[[f64; 6]]) -> &'static [LocalBox] {
        let key = format!("{boxes:?}");
        if let Some(known) = self.shapes.get(&key) {
            return known;
        }
        let leaked: &'static [LocalBox] = Box::leak(boxes.to_vec().into_boxed_slice());
        self.shapes.insert(key, leaked);
        leaked
    }

    fn sound_source(&mut self, name: &str) -> &'static str {
        if let Some(known) = self.sounds.get(name) {
            return known;
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        self.sounds.insert(name.to_owned(), leaked);
        leaked
    }

    fn sound_events(&mut self, events: &SoundEvents) -> &'static SoundOverrides {
        let key = format!("{events:?}");
        if let Some(known) = self.sound_events.get(&key) {
            return known;
        }
        let mut event = |name: &Option<String>| name.as_deref().map(|name| self.sound_source(name));
        let overrides = SoundOverrides {
            volume: events.volume,
            pitch: events.pitch,
            break_event: event(&events.break_event),
            step_event: event(&events.step_event),
            place_event: event(&events.place_event),
            hit_event: event(&events.hit_event),
            fall_event: event(&events.fall_event),
        };
        let leaked: &'static SoundOverrides = Box::leak(Box::new(overrides));
        self.sound_events.insert(key, leaked);
        leaked
    }

    fn tags(&mut self, tags: &[String]) -> &'static [&'static str] {
        let key = tags.join(",");
        if let Some(known) = self.tag_lists.get(&key) {
            return known;
        }
        let interned: Vec<&'static str> = tags.iter().map(|tag| self.sound_source(tag)).collect();
        let leaked: &'static [&'static str] = Box::leak(interned.into_boxed_slice());
        self.tag_lists.insert(key, leaked);
        leaked
    }

    fn state_shapes(&mut self, shapes: &[ModStateShape]) -> &'static [StateShape] {
        let key = format!("{shapes:?}");
        if let Some(known) = self.state_shapes.get(&key) {
            return known;
        }
        let built: Vec<StateShape> = shapes
            .iter()
            .map(|shape| StateShape {
                when: Box::leak(
                    shape
                        .when
                        .iter()
                        .map(|(property, value)| {
                            let leak = |text: &str| -> &'static str {
                                Box::leak(text.to_owned().into_boxed_str())
                            };
                            (leak(property), leak(value))
                        })
                        .collect::<Vec<_>>()
                        .into_boxed_slice(),
                ),
                collision: shape.collision.as_deref().map(|boxes| self.shape(boxes)),
                outline: shape.outline.as_deref().map(|boxes| self.shape(boxes)),
                light: shape.light,
                light_dampening: shape.light_dampening,
            })
            .collect();
        let leaked: &'static [StateShape] = Box::leak(built.into_boxed_slice());
        self.state_shapes.insert(key, leaked);
        leaked
    }

    fn cache(&mut self, cache: &BlockCache) -> &'static BlockCache {
        let key = format!("{cache:?}");
        self.caches
            .entry(key)
            .or_insert_with(|| Box::leak(Box::new(cache.clone())))
    }

    fn entity_model(&mut self, model: &BlockEntityModel) -> &'static BlockEntityModel {
        let key = format!("{model:?}");
        self.entity_models
            .entry(key)
            .or_insert_with(|| Box::leak(Box::new(model.clone())))
    }

    fn data(&mut self, block: &BlockDef) -> DynamicBlockData {
        DynamicBlockData {
            block: BlockData {
                destroy_time: block.hardness,
                requires_correct_tool_for_drops: block.requires_correct_tool,
            },
            light_emission: block.light,
            light_dampening: block.light_dampening,
            can_occlude: block.occludes.unwrap_or(true),
            collision: block.collision.as_deref().map(|boxes| self.shape(boxes)),
            outline: block.outline.as_deref().map(|boxes| self.shape(boxes)),
            push_reaction: push_reaction(block.push_reaction),
            sounds: block.sounds.as_deref().map(|name| self.sound_source(name)),
            sound_events: block
                .sound_events
                .as_ref()
                .map(|events| self.sound_events(events)),
            tags: self.tags(&block.tags),
            state_shapes: self.state_shapes(&block.shapes),
            cache: block.cache.as_ref().map(|cache| self.cache(cache)),
            entity_model: block
                .entity_model
                .as_ref()
                .map(|model| self.entity_model(model)),
        }
    }

    fn definitions(&mut self, package: &ModPackage) -> Vec<OwnedDefinition> {
        let mod_id = &package.manifest.id;
        package
            .blocks
            .blocks
            .iter()
            .map(|block| OwnedDefinition {
                name: format!("{mod_id}:{}", block.id),
                properties: block
                    .properties
                    .iter()
                    .map(|property| (property.name.clone(), property.values.clone()))
                    .collect(),
                data: self.data(block),
            })
            .collect()
    }

    /// Registers the blocks of the mods that are on, unloads the ones of mods
    /// that went, and gives the mods' assets to `assets`. Does nothing while
    /// the mods are the same as at the last call.
    pub fn sync(
        &mut self,
        mods: &ModHost,
        definitions: &BlockDefinitions,
        assets: &ModRepositorySource,
    ) -> Option<BlocksSynced> {
        let revision = mods.packages_revision();
        if self.revision == Some(revision) {
            return None;
        }
        let first = self.revision.is_none();
        self.revision = Some(revision);

        let pack_assets: Vec<ModAssets> = block_pack_mods(mods).map(assets_of).collect();
        let print = fingerprint(&pack_assets);
        let assets_changed = self.assets != Some(print);
        if assets_changed {
            assets.set_mods(pack_assets);
            self.assets = Some(print);
        }

        let wanted: Vec<(String, Vec<OwnedDefinition>)> = block_pack_mods(mods)
            .map(|package| (package.manifest.id.clone(), self.definitions(package)))
            .collect();
        ModItems::register(&mod_items::definitions(block_pack_mods(mods)));
        let reload = self.register(definitions, wanted);
        let notice = reload.needs_rejoin();
        for (name, error) in &reload.rejected {
            tracing::warn!("Block {name} was not registered: {error:?}");
        }
        Some(BlocksSynced {
            assets_changed: assets_changed && !first,
            notice,
        })
    }

    fn register(
        &mut self,
        definitions: &BlockDefinitions,
        wanted: Vec<(String, Vec<OwnedDefinition>)>,
    ) -> BlockReload {
        let mut total = BlockReload::default();
        let present: HashSet<&str> = wanted.iter().map(|(id, _)| id.as_str()).collect();
        let gone: Vec<String> = self
            .registered
            .keys()
            .filter(|id| !present.contains(id.as_str()))
            .cloned()
            .collect();
        let mut merge = |reload: BlockReload| {
            total.reloaded.extend(reload.reloaded);
            total.unloaded.extend(reload.unloaded);
            total.rejoin.extend(reload.rejoin);
            total.rejected.extend(reload.rejected);
        };
        for id in gone {
            let previous = self.registered.remove(&id).unwrap_or_default();
            let previous: Vec<&str> = previous.iter().map(String::as_str).collect();
            merge(definitions.reload_blocks(&previous, &[]));
        }
        for (id, owned) in wanted {
            let previous = self.registered.get(&id).cloned().unwrap_or_default();
            let previous: Vec<&str> = previous.iter().map(String::as_str).collect();
            let values: Vec<Vec<Vec<&str>>> = owned
                .iter()
                .map(|block| {
                    block
                        .properties
                        .iter()
                        .map(|(_, values)| values.iter().map(String::as_str).collect())
                        .collect()
                })
                .collect();
            let properties: Vec<Vec<(&str, &[&str])>> = owned
                .iter()
                .zip(&values)
                .map(|(block, values)| {
                    block
                        .properties
                        .iter()
                        .zip(values)
                        .map(|((name, _), values)| (name.as_str(), values.as_slice()))
                        .collect()
                })
                .collect();
            let next: Vec<BlockDefinition> = owned
                .iter()
                .zip(&properties)
                .map(|(block, properties)| BlockDefinition {
                    name: &block.name,
                    properties,
                    data: block.data,
                })
                .collect();
            merge(definitions.reload_blocks(&previous, &next));
            self.registered
                .insert(id, owned.iter().map(|block| block.name.clone()).collect());
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;

    use pomme_mods::{ModStorage, discover};
    use pomme_protocol::version::NATIVE;

    use super::*;
    use crate::world::block::block_registry::BlockRegistry;
    use crate::world::block::render_assets::BlockRenderAssets;
    use crate::world::block::sound::block_sounds_for_id;

    fn write_mod(root: &Path, id: &str, blocks: &[(&str, &str)]) {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("blocks")).unwrap();
        std::fs::write(
            dir.join("pomme.mod.json"),
            format!(r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0"}}"#),
        )
        .unwrap();
        for (name, json) in blocks {
            std::fs::write(dir.join("blocks").join(format!("{name}.json")), json).unwrap();
        }
    }

    fn host(root: &Path) -> ModHost {
        let storage = ModStorage::new(root.join("data"), root.join("config"));
        ModHost::new(discover(&root.join("mods")).mods, &storage)
    }

    #[test]
    fn a_data_only_mod_registers_its_blocks_under_its_namespace() {
        let root = tempfile::tempdir().unwrap();
        write_mod(
            &root.path().join("mods"),
            "pipes",
            &[(
                "pipe",
                r#"{"id":"pipe","hardness":2,"light":5,"properties":[{"name":"axis","values":["x","y"]}],"sounds":"copper_block"}"#,
            )],
        );
        let definitions = BlockDefinitions::native();
        let source = ModRepositorySource::default();
        let mut blocks = ModBlocks::default();
        let synced = blocks
            .sync(&host(root.path()), &definitions, &source)
            .unwrap();
        assert!(!synced.assets_changed);
        assert!(definitions.block_id("pipes:pipe").is_some());
        assert!(!definitions.is_block_available("pipes:pipe"));
        definitions.bind_block("pipes:pipe", 40_000).unwrap();
        assert!(definitions.is_block_available("pipes:pipe"));
    }

    #[test]
    fn a_block_file_gives_its_block_sound_events_and_tags() {
        let root = tempfile::tempdir().unwrap();
        write_mod(
            &root.path().join("mods"),
            "pipes",
            &[(
                "pipe",
                r#"{"id":"pipe","sounds":"copper_block","sound_events":{"step":"pipes:block.pipe.step","hit":"","volume":0.5},"tags":["minecraft:climbable"]}"#,
            )],
        );
        let definitions = Rc::new(BlockDefinitions::native());
        ModBlocks::default()
            .sync(
                &host(root.path()),
                &definitions,
                &ModRepositorySource::default(),
            )
            .unwrap();
        definitions.bind_block("pipes:pipe", 40_000).unwrap();
        let registry = BlockRegistry::new(
            Rc::clone(&definitions),
            Arc::new(BlockRenderAssets::default()),
            NATIVE.protocol,
        );
        let table = registry.block_state_table();
        let sounds = block_sounds_for_id(table, "pipes:pipe");
        let copper = block_sounds_for_id(table, "copper_block");
        assert_eq!(sounds.step_event, "pipes:block.pipe.step");
        assert_eq!(sounds.hit_event, "");
        assert_eq!(sounds.break_event, copper.break_event);
        assert_eq!((sounds.volume, sounds.pitch), (0.5, copper.pitch));
        assert!(
            registry
                .tags()
                .contains("minecraft:climbable", "pipes:pipe")
        );
        assert!(
            !registry
                .tags()
                .contains("minecraft:climbable", "pipes:other")
        );
    }

    #[test]
    fn a_block_with_a_model_and_no_blockstate_gets_that_model_for_every_state() {
        let root = tempfile::tempdir().unwrap();
        write_mod(
            &root.path().join("mods"),
            "pipes",
            &[("twin", r#"{"id":"twin","model":"minecraft:block/stone"}"#)],
        );
        let host = host(root.path());
        let assets = host.enabled_packages().map(assets_of).next().unwrap();
        let blockstate = assets
            .files
            .iter()
            .find(|(path, _)| path == "blockstates/twin.json")
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&blockstate.1).unwrap();
        assert_eq!(json["variants"][""]["model"], "minecraft:block/stone");
    }

    #[test]
    fn a_blocks_tint_goes_to_the_pack_and_its_shapes_and_cache_to_its_data() {
        let root = tempfile::tempdir().unwrap();
        write_mod(
            &root.path().join("mods"),
            "pipes",
            &[("leafy", r#"{"id":"leafy","tint":"foliage"}"#)],
        );
        let host = host(root.path());
        let assets = host.enabled_packages().map(assets_of).next().unwrap();
        let tints = assets
            .files
            .iter()
            .find(|(path, _)| path == BLOCK_TINTS_FILE)
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&tints.1).unwrap();
        assert_eq!(json["pipes:leafy"], "foliage");

        let block = BlockDef::parse(
            r#"{"id":"pipe","properties":[{"name":"axis","values":["x","y"]}],
            "shapes":[{"when":{"axis":"x"},"collision":[[0,0,0,16,8,16]]}],
            "cache":{"fields":[{"name":"arms","type":"u8","max":3}]}}"#,
        )
        .unwrap();
        let mut blocks = ModBlocks::default();
        let data = blocks.data(&block);
        assert_eq!(data.state_shapes.len(), 1);
        assert_eq!(data.state_shapes[0].when, [("axis", "x")]);
        assert_eq!(
            data.state_shapes[0].collision,
            Some(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]][..])
        );
        assert_eq!(data.cache.map(|cache| cache.combinations()), Some(4));
        let again = blocks.data(&block);
        assert!(std::ptr::eq(data.cache.unwrap(), again.cache.unwrap()));
        assert!(std::ptr::eq(data.state_shapes, again.state_shapes));
    }

    #[test]
    fn syncing_the_same_mods_again_changes_nothing_and_turning_a_mod_off_unloads_its_blocks() {
        let root = tempfile::tempdir().unwrap();
        let mods = root.path().join("mods");
        write_mod(&mods, "pipes", &[("pipe", r#"{"id":"pipe"}"#)]);
        let definitions = BlockDefinitions::native();
        let source = ModRepositorySource::default();
        let mut blocks = ModBlocks::default();
        let mut host = host(root.path());
        blocks.sync(&host, &definitions, &source).unwrap();
        assert!(blocks.sync(&host, &definitions, &source).is_none());
        assert!(definitions.block_id("pipes:pipe").is_some());
        host.set_turned_off("pipes", true).unwrap();
        blocks.sync(&host, &definitions, &source).unwrap();
        definitions.bind_block("pipes:pipe", 40_000).unwrap();
        assert!(!definitions.is_block_available("pipes:pipe"));
    }

    #[test]
    fn a_rejected_property_layout_change_asks_to_rejoin() {
        let root = tempfile::tempdir().unwrap();
        let mods = root.path().join("mods");
        let two = r#"{"id":"pipe","properties":[{"name":"axis","values":["x","y"]}]}"#;
        let three = r#"{"id":"pipe","properties":[{"name":"axis","values":["x","y","z"]}]}"#;
        write_mod(&mods, "pipes", &[("pipe", two)]);
        let definitions = BlockDefinitions::native();
        let source = ModRepositorySource::default();
        let mut blocks = ModBlocks::default();
        blocks
            .sync(&host(root.path()), &definitions, &source)
            .unwrap();
        write_mod(&mods, "pipes", &[("pipe", three)]);
        blocks.revision = None;
        let synced = blocks
            .sync(&host(root.path()), &definitions, &source)
            .unwrap();
        assert!(synced.notice.is_some());
    }
}
