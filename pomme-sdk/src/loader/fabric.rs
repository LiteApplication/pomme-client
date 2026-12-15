//! Fabric API's registry sync (`fabric-registry-sync-v0`), read from the
//! layouts its source writes.
//!
//! Fabric 1.20.5 to 1.21.x sends the body in slices on
//! `fabric:registry/sync/direct`, 1 MiB at most, and ends it with an empty
//! slice; 26.x sends it whole on `fabric:registry/sync`. Either way the client
//! answers `fabric:registry/sync/complete` with an empty payload, and the
//! server waits for that before it ends the configuration phase.
//!
//! The body is a varint count of registry namespaces. Each has its namespace
//! (the empty string for `minecraft`), a varint count of registries, and per
//! registry: its path, an attribute byte (bit 0 is `OPTIONAL`; the 1.21.1
//! layout has none), a varint count of entry namespaces, and
//! per entry namespace its name, a varint count of bulks, and per bulk the raw
//! id of its first entry minus the raw id of the last entry before it (the
//! previous bulk's, in any entry namespace of the registry, 0 at the start of a
//! registry; it may be negative), a varint size and the entries' paths in raw
//! id order.

use std::cell::RefCell;

use super::plan;
use super::wire::{Entries, Reader, Registries, WireError, insert, named, raw_id};
use crate::network::ClientPlayNetworking;
use crate::{Identifier, warn};

pub const NAMESPACE: &str = "fabric";
/// The whole sync in one payload (26.x).
pub const SYNC: &str = "registry/sync";
/// The sync in slices (1.20.5 to 1.21.x).
pub const DIRECT: &str = "registry/sync/direct";
/// What the client answers when it has the sync.
pub const COMPLETE: &str = "registry/sync/complete";

/// The most a sync may add up to; a registry of a heavily modded server is a
/// few hundred KiB.
pub const MAX_BODY_BYTES: usize = 16 << 20;

#[must_use]
pub const fn channel(path: &'static str) -> Identifier {
    Identifier::new(NAMESPACE, path)
}

/// Reads a sync body, with or without the attribute byte after each registry's
/// path: the layout with it is tried first, and the one without it only when
/// that fails to read every byte.
pub fn parse_sync(body: &[u8]) -> Result<Registries, WireError> {
    parse_with(body, true).or_else(|_| parse_with(body, false))
}

fn parse_with(body: &[u8], attributes: bool) -> Result<Registries, WireError> {
    let mut reader = Reader::new(body);
    let mut registries = Registries::new();
    for _ in 0..reader.count()? {
        let namespace = reader.utf()?.to_owned();
        for _ in 0..reader.count()? {
            let path = reader.utf()?.to_owned();
            if attributes {
                reader.byte()?;
            }
            let registry = named(&namespace, &path);
            let entries = read_entries(&mut reader, &registry)?;
            registries.insert(registry, entries);
        }
    }
    reader.finish()?;
    Ok(registries)
}

fn read_entries(reader: &mut Reader<'_>, registry: &str) -> Result<Entries, WireError> {
    let mut entries = Entries::new();
    let mut last = 0i64;
    for _ in 0..reader.count()? {
        let namespace = reader.utf()?.to_owned();
        for _ in 0..reader.count()? {
            let start_diff = i64::from(reader.varint()?);
            let size = reader.count()?;
            let mut current = last + start_diff - 1;
            for _ in 0..size {
                current += 1;
                let path = reader.utf()?;
                insert(
                    &mut entries,
                    registry,
                    raw_id(current)?,
                    named(&namespace, path),
                )?;
            }
            last = current;
        }
    }
    Ok(entries)
}

/// Puts the slices of `fabric:registry/sync/direct` back together.
#[derive(Default)]
pub struct DirectAssembler {
    body: Vec<u8>,
}

impl DirectAssembler {
    /// Takes one slice. An empty one ends the sync, which is then read; the
    /// assembler starts over.
    pub fn push(&mut self, slice: &[u8]) -> Result<Option<Registries>, WireError> {
        if !slice.is_empty() {
            if self.body.len() + slice.len() > MAX_BODY_BYTES {
                self.body.clear();
                return Err(WireError::StringTooLong);
            }
            self.body.extend_from_slice(slice);
            return Ok(None);
        }
        parse_sync(&std::mem::take(&mut self.body)).map(Some)
    }
}

/// Listens for the sync on both channels, binds it and answers the server. The
/// manifest declares `SYNC`, `DIRECT` and `COMPLETE` under the `fabric`
/// namespace.
pub fn install() {
    ClientPlayNetworking::register_global_receiver(channel(SYNC), |body| {
        finish(parse_sync(body));
    });
    let assembler = RefCell::new(DirectAssembler::default());
    ClientPlayNetworking::register_global_receiver(channel(DIRECT), move |slice| {
        match assembler.borrow_mut().push(slice) {
            Ok(None) => {}
            Ok(Some(registries)) => finish(Ok(registries)),
            Err(error) => finish(Err(error)),
        }
    });
}

/// The server holds the configuration phase until it hears `COMPLETE`, so it is
/// sent even when the sync could not be read: the player joins, and the mod
/// blocks stay unavailable.
fn finish(sync: Result<Registries, WireError>) {
    match sync {
        Ok(registries) => plan::bind(&registries),
        Err(error) => warn(&format!("the registry sync cannot be read: {error}")),
    }
    if let Err(error) = ClientPlayNetworking::send(channel(COMPLETE), &[]) {
        warn(&format!("the registry sync was not answered: {error:?}"));
    }
}

#[cfg(test)]
mod tests {
    use super::super::wire::hex;
    use super::*;

    const SYNC_26: &str = include_str!("../../tests/fixtures/loader/fabric_sync.hex");
    const DIRECT_1_21_1: &str =
        include_str!("../../tests/fixtures/loader/fabric_direct_legacy.hex");

    fn names(registries: &Registries, registry: &str) -> Vec<(u32, String)> {
        registries[registry]
            .iter()
            .map(|(id, name)| (*id, name.clone()))
            .collect()
    }

    fn expected_blocks() -> Vec<(u32, String)> {
        [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:granite",
            "gems:ruby_block",
            "pipes:pipe",
            "pipes:rotor",
            "minecraft:dirt",
        ]
        .iter()
        .zip(0u32..)
        .map(|(name, id)| (id, (*name).to_owned()))
        .collect()
    }

    #[test]
    fn the_sync_fabric_writes_is_read_back() {
        let registries = parse_sync(&hex(SYNC_26)).unwrap();
        assert_eq!(
            registries.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "gems:kind",
                "minecraft:block",
                "minecraft:item",
                "minecraft:menu"
            ]
        );
        assert_eq!(names(&registries, "minecraft:block"), expected_blocks());
        assert_eq!(
            names(&registries, "minecraft:menu"),
            [
                (0, "minecraft:generic_9x1".to_owned()),
                (1, "minecraft:furnace".to_owned()),
                (2, "gems:crusher".to_owned()),
            ]
        );
        assert_eq!(
            names(&registries, "gems:kind"),
            [(0, "gems:ruby".to_owned())]
        );
    }

    #[test]
    fn a_namespace_after_a_higher_raw_id_starts_with_a_negative_diff() {
        let body = hex(SYNC_26);
        assert!(
            body.windows(5)
                .any(|window| window == [0xfd, 0xff, 0xff, 0xff, 0x0f]),
            "the fixture was meant to hold the diff -3"
        );
        assert_eq!(
            parse_sync(&body).unwrap()["minecraft:block"][&3],
            "gems:ruby_block"
        );
    }

    #[test]
    fn the_layout_without_attributes_is_read_when_the_other_does_not_fit() {
        let legacy = parse_sync(&hex(DIRECT_1_21_1)).unwrap();
        assert_eq!(legacy, parse_sync(&hex(SYNC_26)).unwrap());
    }

    #[test]
    fn slices_are_put_together_and_an_empty_one_ends_the_sync() {
        let body = hex(SYNC_26);
        let mut assembler = DirectAssembler::default();
        for slice in body.chunks(37) {
            assert_eq!(assembler.push(slice), Ok(None));
        }
        let registries = assembler.push(&[]).unwrap().unwrap();
        assert_eq!(names(&registries, "minecraft:block"), expected_blocks());
        assert!(assembler.push(&[]).is_err(), "an empty sync is not a body");
    }

    #[test]
    fn a_truncated_or_padded_body_is_an_error() {
        let body = hex(SYNC_26);
        assert!(parse_sync(&body[..body.len() - 1]).is_err());
        let mut padded = body;
        padded.push(0);
        assert!(parse_sync(&padded).is_err());
        assert!(parse_sync(&[]).is_err());
    }

    #[test]
    fn two_entries_with_one_raw_id_are_refused() {
        let body = [
            1, 0, 1, 5, b'b', b'l', b'o', b'c', b'k', 0, 1, 0, 1, 1, 2, 1, b'a', 1, b'b',
        ];
        assert!(parse_with(&body, true).is_ok());
        let clash = [
            1, 0, 1, 5, b'b', b'l', b'o', b'c', b'k', 0, 1, 0, 2, 1, 1, 1, b'a', 0, 1, 1, b'b',
        ];
        assert!(matches!(
            parse_with(&clash, true),
            Err(WireError::DuplicateId { id: 1, .. })
        ));
    }
}
