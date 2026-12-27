//! NeoForge's frozen registry sync, read from the layouts its source writes
//! (`FrozenRegistrySyncStartPayload`, `FrozenRegistryPayload`,
//! `RegistrySnapshot`). It runs in the configuration phase as the server's
//! `SyncRegistries` task, which ends when the client sends
//! `neoforge:frozen_registry_sync_completed` back.
//!
//! `neoforge:frozen_registry_sync_start` is a varint count and that many
//! identifiers: the registries to expect. `neoforge:frozen_registry` is one
//! registry: its identifier, then a varint count and pairs of (varint raw id,
//! identifier) for its entries, then a varint count and pairs of
//! (alias identifier, identifier it stands for).
//! `neoforge:frozen_registry_sync_completed` is empty. An identifier is a
//! string (`ns:path`).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::plan;
use super::wire::{Entries, Reader, Registries, WireError, insert, raw_id};
use crate::network::ClientPlayNetworking;
use crate::{Identifier, warn};

pub const NAMESPACE: &str = "neoforge";
pub const SYNC_START: &str = "frozen_registry_sync_start";
pub const FROZEN_REGISTRY: &str = "frozen_registry";
pub const SYNC_COMPLETED: &str = "frozen_registry_sync_completed";

#[must_use]
pub const fn channel(path: &'static str) -> Identifier {
    Identifier::new(NAMESPACE, path)
}

/// One registry of the sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    pub registry: String,
    pub entries: Entries,
    /// Old names of entries, by the name they stand for.
    pub aliases: BTreeMap<String, String>,
}

/// The registries the server is about to send.
pub fn parse_sync_start(body: &[u8]) -> Result<Vec<String>, WireError> {
    let mut reader = Reader::new(body);
    let names = (0..reader.count()?)
        .map(|_| reader.identifier())
        .collect::<Result<_, _>>()?;
    reader.finish()?;
    Ok(names)
}

pub fn parse_frozen(body: &[u8]) -> Result<Frozen, WireError> {
    let mut reader = Reader::new(body);
    let registry = reader.identifier()?;
    let mut entries = Entries::new();
    for _ in 0..reader.count()? {
        let id = raw_id(i64::from(reader.varint()?))?;
        insert(&mut entries, &registry, id, reader.identifier()?)?;
    }
    let mut aliases = BTreeMap::new();
    for _ in 0..reader.count()? {
        let alias = reader.identifier()?;
        aliases.insert(alias, reader.identifier()?);
    }
    reader.finish()?;
    Ok(Frozen {
        registry,
        entries,
        aliases,
    })
}

/// Collects the registries the server sends, binds them when it says it is done
/// and answers it. The manifest declares `SYNC_START`, `FROZEN_REGISTRY` and
/// `SYNC_COMPLETED` under the `neoforge` namespace.
pub fn install() {
    let received = Rc::new(RefCell::new(Registries::new()));
    let start = Rc::clone(&received);
    ClientPlayNetworking::register_global_receiver(channel(SYNC_START), move |body| {
        start.borrow_mut().clear();
        if let Err(error) = parse_sync_start(body) {
            warn(&format!("the registry sync start cannot be read: {error}"));
        }
    });
    let frozen = Rc::clone(&received);
    ClientPlayNetworking::register_global_receiver(channel(FROZEN_REGISTRY), move |body| {
        match parse_frozen(body) {
            Ok(registry) => {
                frozen
                    .borrow_mut()
                    .insert(registry.registry, registry.entries);
            }
            Err(error) => warn(&format!("a frozen registry cannot be read: {error}")),
        }
    });
    ClientPlayNetworking::register_global_receiver(channel(SYNC_COMPLETED), move |_| {
        plan::bind(&received.borrow());
        if let Err(error) = ClientPlayNetworking::send(channel(SYNC_COMPLETED), &[]) {
            warn(&format!("the registry sync was not answered: {error:?}"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::wire::hex;
    use super::*;

    const START: &str = include_str!("../../tests/fixtures/loader/neoforge_start.hex");
    const BLOCK: &str = include_str!("../../tests/fixtures/loader/neoforge_frozen_block.hex");
    const ITEM: &str = include_str!("../../tests/fixtures/loader/neoforge_frozen_item.hex");
    const MENU: &str = include_str!("../../tests/fixtures/loader/neoforge_frozen_menu.hex");

    #[test]
    fn the_start_lists_the_registries_to_expect() {
        assert_eq!(
            parse_sync_start(&hex(START)).unwrap(),
            ["minecraft:block", "minecraft:item", "minecraft:menu"]
        );
        assert!(parse_sync_start(&[0x01]).is_err());
    }

    #[test]
    fn a_frozen_registry_has_its_entries_by_raw_id_and_its_aliases() {
        let block = parse_frozen(&hex(BLOCK)).unwrap();
        assert_eq!(block.registry, "minecraft:block");
        assert_eq!(block.entries.len(), 7);
        assert_eq!(block.entries[&0], "minecraft:air");
        assert_eq!(block.entries[&3], "gems:ruby_block");
        assert_eq!(block.entries[&6], "minecraft:dirt");
        assert_eq!(
            block.aliases.get("gems:old_ruby_block").map(String::as_str),
            Some("gems:ruby_block")
        );
        let item = parse_frozen(&hex(ITEM)).unwrap();
        assert_eq!(item.entries[&3], "gems:ruby");
        assert!(item.aliases.is_empty());
        let menu = parse_frozen(&hex(MENU)).unwrap();
        assert_eq!(menu.entries[&2], "gems:crusher");
    }

    #[test]
    fn a_frozen_registry_that_is_cut_or_padded_is_refused() {
        let body = hex(BLOCK);
        assert!(parse_frozen(&body[..body.len() - 3]).is_err());
        let mut padded = body;
        padded.push(0);
        assert!(parse_frozen(&padded).is_err());
    }
}
