//! From a registry sync to the bindings of the client's registry.
//!
//! A loader's sync gives each entry of a registry its raw id and nothing else.
//! An item or a menu binds by that id. A block's raw id is not a state id:
//! vanilla numbers the states of the blocks in raw id order, so the first state
//! of a block is the number of states of the blocks before it, and the sync
//! only holds the names. The client knows how many states each vanilla block
//! and each block of its installed mods has (`registry::state_counts`); a block
//! of a server mod it has not installed has no count the sync can tell, so the
//! blocks after it cannot be placed.

use std::collections::HashMap;

use super::wire::Registries;
use crate::registry::{self, BindError};

pub const BLOCKS: &str = "minecraft:block";
pub const ITEMS: &str = "minecraft:item";
pub const MENUS: &str = "minecraft:menu";
const VANILLA_PREFIX: &str = "minecraft:";

/// A block of an installed mod and where the server numbers its states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockBind {
    pub name: String,
    pub first_state: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub blocks: Vec<BlockBind>,
    pub items: Vec<(String, u32)>,
    pub menus: Vec<(String, u32)>,
    /// The server's highest state id plus one, when every block before the end
    /// was placed.
    pub state_count: Option<u32>,
    /// The first block the client has no state count for, and every block of an
    /// installed mod after it: those cannot be bound.
    pub unplaced: Vec<String>,
}

/// What the plan needs to ask the client.
pub trait Known {
    /// How many states the client's block `name` has.
    fn state_count(&self, name: &str) -> Option<u32>;
    /// Whether an installed mod declares the block.
    fn declares_block(&self, name: &str) -> bool;
}

/// The client's answers, from the host imports.
pub struct Host(HashMap<String, u32>);

impl Host {
    #[must_use]
    pub fn ask() -> Self {
        Self(registry::state_counts().into_iter().collect())
    }
}

impl Known for Host {
    fn state_count(&self, name: &str) -> Option<u32> {
        self.0.get(name).copied()
    }

    fn declares_block(&self, name: &str) -> bool {
        !name.starts_with(VANILLA_PREFIX) && registry::declared_layout(name).is_some()
    }
}

/// Plans the bindings of the blocks, items and menus a sync holds. Only entries
/// of a mod (not of `minecraft`) are bound; the client ignores the ones no
/// installed mod declares.
#[must_use]
pub fn plan(registries: &Registries, known: &impl Known) -> Plan {
    let mut plan = Plan::default();
    let mut next = 0u32;
    let mut placed = true;
    for name in registries
        .get(BLOCKS)
        .into_iter()
        .flat_map(|entries| entries.values())
    {
        if placed {
            if let Some(count) = known.state_count(name) {
                if known.declares_block(name) {
                    plan.blocks.push(BlockBind {
                        name: name.clone(),
                        first_state: next,
                    });
                }
                next = next.saturating_add(count);
                continue;
            }
            placed = false;
            plan.unplaced.push(name.clone());
        } else if known.declares_block(name) {
            plan.unplaced.push(name.clone());
        }
    }
    if registries.contains_key(BLOCKS) && placed {
        plan.state_count = Some(next);
    }
    plan.items = modded(registries, ITEMS);
    plan.menus = modded(registries, MENUS);
    plan
}

fn modded(registries: &Registries, registry: &str) -> Vec<(String, u32)> {
    registries
        .get(registry)
        .into_iter()
        .flatten()
        .filter(|(_, name)| !name.starts_with(VANILLA_PREFIX))
        .map(|(id, name)| (name.clone(), *id))
        .collect()
}

/// What happened when a plan was handed to the client.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub blocks: usize,
    pub items: usize,
    pub menus: usize,
    pub refused: Vec<(String, BindError)>,
}

/// Binds what the plan holds. A block takes the layout its installed mod
/// declares: the sync does not carry property layouts, so the client's own
/// comparison of layouts passes by construction.
pub fn apply(plan: &Plan) -> Applied {
    let mut applied = Applied::default();
    for block in &plan.blocks {
        let Some(layout) = registry::declared_layout(&block.name) else {
            continue;
        };
        let layout: Vec<(&str, Vec<&str>)> = layout
            .iter()
            .map(|(name, values)| (name.as_str(), values.iter().map(String::as_str).collect()))
            .collect();
        let borrowed: Vec<registry::PropertyLayout<'_>> = layout
            .iter()
            .map(|(name, values)| (*name, values.as_slice()))
            .collect();
        match registry::bind_block(&block.name, block.first_state, &borrowed) {
            Ok(()) => applied.blocks += 1,
            Err(error) => applied.refused.push((block.name.clone(), error)),
        }
    }
    for (item, id) in &plan.items {
        match registry::bind_item(item, *id) {
            Ok(()) => applied.items += 1,
            Err(error) => applied.refused.push((item.clone(), error)),
        }
    }
    for (menu, id) in &plan.menus {
        match registry::bind_menu(menu, *id) {
            Ok(()) => applied.menus += 1,
            Err(error) => applied.refused.push((menu.clone(), error)),
        }
    }
    if let Some(count) = plan.state_count
        && let Err(error) = registry::declare_state_count(count)
    {
        applied.refused.push(("the state count".to_owned(), error));
    }
    applied
}

/// Logs what a sync gave the client, and what it could not place or bind.
pub fn report(plan: &Plan, applied: &Applied) {
    crate::info(&format!(
        "registry sync: {} blocks, {} items and {} menus bound",
        applied.blocks, applied.items, applied.menus
    ));
    if let [first, ..] = plan.unplaced.as_slice() {
        crate::warn(&format!(
            "{first} has no state count on this client, so it and {} later mod blocks cannot be placed; install the mod that adds it",
            plan.unplaced.len() - 1
        ));
    }
    for (name, error) in &applied.refused {
        crate::warn(&format!("{name} not bound: {error:?}"));
    }
}

/// Plans a sync against the client's own registry and binds it.
pub fn bind(registries: &Registries) {
    let plan = plan(registries, &Host::ask());
    let applied = apply(&plan);
    report(&plan, &applied);
}

#[cfg(test)]
mod tests {
    use super::super::fabric::parse_sync;
    use super::super::wire::hex;
    use super::*;

    struct Client {
        counts: Vec<(&'static str, u32)>,
        declared: Vec<&'static str>,
    }

    impl Known for Client {
        fn state_count(&self, name: &str) -> Option<u32> {
            self.counts
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, count)| *count)
        }

        fn declares_block(&self, name: &str) -> bool {
            self.declared.contains(&name)
        }
    }

    fn client() -> Client {
        Client {
            counts: vec![
                ("minecraft:air", 1),
                ("minecraft:stone", 1),
                ("minecraft:granite", 1),
                ("gems:ruby_block", 1),
                ("pipes:pipe", 3),
                ("pipes:rotor", 1),
                ("minecraft:dirt", 1),
            ],
            declared: vec!["gems:ruby_block", "pipes:pipe", "pipes:rotor"],
        }
    }

    fn synced() -> Registries {
        parse_sync(&hex(include_str!(
            "../../tests/fixtures/loader/fabric_sync.hex"
        )))
        .unwrap()
    }

    fn bind(name: &str, first_state: u32) -> BlockBind {
        BlockBind {
            name: name.to_owned(),
            first_state,
        }
    }

    #[test]
    fn a_blocks_first_state_is_the_states_of_the_blocks_with_lower_raw_ids() {
        let plan = plan(&synced(), &client());
        assert_eq!(
            plan.blocks,
            [
                bind("gems:ruby_block", 3),
                bind("pipes:pipe", 4),
                bind("pipes:rotor", 7)
            ]
        );
        assert_eq!(plan.state_count, Some(9));
        assert!(plan.unplaced.is_empty());
    }

    #[test]
    fn items_and_menus_bind_by_raw_id_and_only_a_mods_are_kept() {
        let plan = plan(&synced(), &client());
        assert_eq!(
            plan.items,
            [
                ("gems:ruby".to_owned(), 3),
                ("gems:ruby_block".to_owned(), 4),
                ("pipes:pipe".to_owned(), 5)
            ]
        );
        assert_eq!(plan.menus, [("gems:crusher".to_owned(), 2)]);
    }

    #[test]
    fn a_block_without_a_count_stops_the_placing_and_the_state_count() {
        let mut client = client();
        client.counts.retain(|(name, _)| *name != "gems:ruby_block");
        let plan = plan(&synced(), &client);
        assert!(plan.blocks.is_empty(), "{plan:?}");
        assert_eq!(plan.state_count, None);
        assert_eq!(
            plan.unplaced,
            ["gems:ruby_block", "pipes:pipe", "pipes:rotor"]
        );
    }

    #[test]
    fn a_server_block_the_client_does_not_declare_still_counts_when_it_is_known() {
        let mut client = client();
        client.declared = vec!["pipes:pipe"];
        let plan = plan(&synced(), &client);
        assert_eq!(plan.blocks, [bind("pipes:pipe", 4)]);
        assert_eq!(plan.state_count, Some(9));
    }

    #[test]
    fn a_sync_without_blocks_binds_no_blocks_and_declares_no_count() {
        let mut registries = synced();
        registries.remove(BLOCKS);
        let plan = plan(&registries, &client());
        assert!(plan.blocks.is_empty() && plan.state_count.is_none());
        assert_eq!(plan.items.len(), 3);
    }
}
