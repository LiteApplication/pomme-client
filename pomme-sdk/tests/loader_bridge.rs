//! The Fabric and NeoForge bridges, fed the registry sync the loaders' own
//! encoders wrote (the fixtures are the output of
//! `tests/fixtures/loader/Gen.java`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{BlockBinding, ItemBinding, ModHost, OutgoingPayload};

mod common;

use common::{Installed, build, install, put};

const FABRIC_SYNC: &str = include_str!("fixtures/loader/fabric_sync.hex");
const FABRIC_DIRECT_1_21_1: &str = include_str!("fixtures/loader/fabric_direct_legacy.hex");
const NEOFORGE_START: &str = include_str!("fixtures/loader/neoforge_start.hex");
const NEOFORGE_BLOCK: &str = include_str!("fixtures/loader/neoforge_frozen_block.hex");
const NEOFORGE_ITEM: &str = include_str!("fixtures/loader/neoforge_frozen_item.hex");
const NEOFORGE_MENU: &str = include_str!("fixtures/loader/neoforge_frozen_menu.hex");

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
        .collect()
}

fn built(example: &'static str, cell: &'static OnceLock<PathBuf>) -> &'static Path {
    cell.get_or_init(|| build(example, ""))
}

fn bridge(example: &'static str) -> &'static Path {
    static FABRIC: OnceLock<PathBuf> = OnceLock::new();
    static NEOFORGE: OnceLock<PathBuf> = OnceLock::new();
    match example {
        "fabric-bridge" => built(example, &FABRIC),
        _ => built(example, &NEOFORGE),
    }
}

fn content() -> (&'static Path, &'static Path) {
    static PIPES: OnceLock<PathBuf> = OnceLock::new();
    static GEMS: OnceLock<PathBuf> = OnceLock::new();
    (built("pipes", &PIPES), built("gems", &GEMS))
}

/// The vanilla blocks of the fixture's registry, one state each, as the client
/// reports them.
fn connected(example: &'static str, channels: &[&str]) -> Installed {
    let Installed { dir, host } = install(example, bridge(example));
    let (pipes, gems) = content();
    drop(host);
    put(&dir, "pipes", pipes);
    put(&dir, "gems", gems);
    let mut host = common::load(&dir);
    host.set_vanilla_state_counts(
        ["air", "stone", "granite", "dirt"]
            .iter()
            .map(|name| (format!("minecraft:{name}"), 1))
            .collect(),
    );
    host.connection_started();
    host.server_registered(channels.iter().map(|channel| (*channel).to_owned()));
    Installed { dir, host }
}

fn block(name: &str, first_state: u32, properties: &[(&str, &[&str])]) -> BlockBinding {
    BlockBinding {
        block: name.to_owned(),
        first_state,
        properties: properties
            .iter()
            .map(|(property, values)| {
                (
                    (*property).to_owned(),
                    values.iter().map(|value| (*value).to_owned()).collect(),
                )
            })
            .collect(),
    }
}

fn expected_blocks() -> Vec<BlockBinding> {
    vec![
        block("gems:ruby_block", 3, &[]),
        block("pipes:pipe", 4, &[("axis", &["x", "y", "z"])]),
        block("pipes:rotor", 7, &[]),
    ]
}

fn expected_items() -> Vec<ItemBinding> {
    ["gems:ruby", "gems:ruby_block", "pipes:pipe"]
        .iter()
        .zip(3..)
        .map(|(item, id)| ItemBinding {
            item: (*item).to_owned(),
            id,
        })
        .collect()
}

fn sent(host: &mut ModHost) -> Vec<(String, Vec<u8>)> {
    host.take_payloads()
        .into_iter()
        .map(|OutgoingPayload { channel, data }| (channel, data))
        .collect()
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_fabric_26_sync_binds_blocks_items_and_the_state_count_and_is_answered() {
    let Installed { mut host, .. } = connected("fabric-bridge", &["fabric:registry/sync/complete"]);
    host.receive_payload("fabric:registry/sync", &hex(FABRIC_SYNC));
    assert_eq!(host.take_block_bindings(), expected_blocks());
    assert_eq!(host.take_item_bindings(), expected_items());
    assert_eq!(host.take_state_count(), Some(9));
    assert_eq!(
        sent(&mut host),
        [("fabric:registry/sync/complete".to_owned(), Vec::new())]
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_fabric_sync_in_slices_binds_when_the_empty_slice_ends_it() {
    let Installed { mut host, .. } = connected("fabric-bridge", &["fabric:registry/sync/complete"]);
    for slice in hex(FABRIC_DIRECT_1_21_1).chunks(41) {
        host.receive_payload("fabric:registry/sync/direct", slice);
        assert!(host.take_block_bindings().is_empty());
        assert!(sent(&mut host).is_empty());
    }
    host.receive_payload("fabric:registry/sync/direct", &[]);
    assert_eq!(host.take_block_bindings(), expected_blocks());
    assert_eq!(host.take_state_count(), Some(9));
    assert_eq!(
        sent(&mut host),
        [("fabric:registry/sync/complete".to_owned(), Vec::new())]
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_fabric_sync_that_cannot_be_read_is_still_answered() {
    let Installed { mut host, .. } = connected("fabric-bridge", &["fabric:registry/sync/complete"]);
    host.receive_payload("fabric:registry/sync", &[1, 2, 3]);
    assert!(host.take_block_bindings().is_empty());
    assert_eq!(
        sent(&mut host),
        [("fabric:registry/sync/complete".to_owned(), Vec::new())]
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_neoforge_sync_binds_when_the_server_says_it_is_done_and_is_answered() {
    let Installed { mut host, .. } = connected("neoforge-bridge", &[]);
    host.receive_payload("neoforge:frozen_registry_sync_start", &hex(NEOFORGE_START));
    for registry in [NEOFORGE_BLOCK, NEOFORGE_ITEM, NEOFORGE_MENU] {
        host.receive_payload("neoforge:frozen_registry", &hex(registry));
        assert!(host.take_block_bindings().is_empty());
    }
    assert!(sent(&mut host).is_empty());
    host.receive_payload("neoforge:frozen_registry_sync_completed", &[]);
    assert_eq!(host.take_block_bindings(), expected_blocks());
    assert_eq!(host.take_item_bindings(), expected_items());
    assert_eq!(host.take_state_count(), Some(9));
    assert_eq!(
        sent(&mut host),
        [(
            "neoforge:frozen_registry_sync_completed".to_owned(),
            Vec::new()
        )]
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_block_before_the_mods_blocks_that_the_client_cannot_count_leaves_them_unbound() {
    let Installed { mut host, .. } = connected("fabric-bridge", &[]);
    host.set_vanilla_state_counts(vec![("minecraft:air".to_owned(), 1)]);
    host.receive_payload("fabric:registry/sync", &hex(FABRIC_SYNC));
    assert!(host.take_block_bindings().is_empty());
    assert_eq!(host.take_state_count(), None);
}
