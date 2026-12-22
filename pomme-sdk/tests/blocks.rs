use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{CacheQuery, CacheValue, Neighbour};

mod common;

use common::{Installed, build, install};

const EXAMPLE: &str = "pipes";
const PIPE: &str = "pipes:pipe";

fn built_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(EXAMPLE, ""))
}

fn neighbour(block: &str, properties: &[(&str, &str)]) -> Option<Neighbour> {
    Some(Neighbour {
        block: block.to_owned(),
        properties: properties
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    })
}

fn query(block: &str, neighbours: [Option<Neighbour>; 6]) -> CacheQuery {
    CacheQuery {
        block: block.to_owned(),
        x: 0,
        y: 64,
        z: 0,
        properties: vec![("axis".to_owned(), "y".to_owned())],
        neighbours: neighbours.into(),
        diagonals: vec![None; pomme_mods::DIAGONALS.len()],
        block_entity: None,
    }
}

#[test]
fn the_sdk_and_the_host_order_the_diagonals_alike() {
    assert_eq!(pomme_sdk::blocks::DIAGONALS, pomme_mods::DIAGONALS);
}

fn values(block: &str, neighbours: [Option<Neighbour>; 6]) -> Vec<CacheValue> {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm());
    host.compute_block_cache("pipes", &query(block, neighbours))
        .and_then(Result::ok)
        .unwrap_or_default()
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_handler_counts_pipe_neighbours_and_reads_the_lamp_above() {
    let found = values(
        PIPE,
        [
            neighbour(PIPE, &[]),
            neighbour("redstone_lamp", &[("lit", "true")]),
            neighbour(PIPE, &[]),
            None,
            neighbour("stone", &[]),
            neighbour(PIPE, &[]),
        ],
    );
    assert!(matches!(
        found.as_slice(),
        [CacheValue::Number(0b10_0101), CacheValue::Flag(true), CacheValue::Choice(mode)]
            if mode == "ribbed"
    ));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_rotor_tilts_toward_pipes_and_spins_fast_over_a_lit_lamp() {
    let found = values(
        "pipes:rotor",
        [
            neighbour("redstone_lamp", &[("lit", "true")]),
            None,
            neighbour(PIPE, &[]),
            neighbour(PIPE, &[]),
            None,
            neighbour("stone", &[]),
        ],
    );
    assert!(matches!(
        found.as_slice(),
        [CacheValue::Number(2), CacheValue::Number(4)]
    ));
    let idle = values("pipes:rotor", [None, None, None, None, None, None]);
    assert!(matches!(
        idle.as_slice(),
        [CacheValue::Number(0), CacheValue::Number(1)]
    ));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_lone_pipe_gets_the_default_looking_state() {
    let found = values(PIPE, [None, None, None, None, None, None]);
    assert!(matches!(
        found.as_slice(),
        [CacheValue::Number(0), CacheValue::Flag(false), CacheValue::Choice(mode)]
            if mode == "plain"
    ));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_block_the_mod_has_no_handler_for_is_an_error() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm());
    let answer = host.compute_block_cache(
        "pipes",
        &query("pipes:other", [None, None, None, None, None, None]),
    );
    assert!(matches!(answer, Some(Err(_))));
}
