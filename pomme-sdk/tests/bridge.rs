use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::BlockBinding;

mod common;

use common::{Installed, build, install, load, put};

const SYNC: &str = "bridge:sync";

fn built(example: &'static str, cell: &'static OnceLock<PathBuf>) -> &'static Path {
    cell.get_or_init(|| build(example, ""))
}

fn wasm() -> (&'static Path, &'static Path) {
    static BRIDGE: OnceLock<PathBuf> = OnceLock::new();
    static PIPES: OnceLock<PathBuf> = OnceLock::new();
    (built("bridge", &BRIDGE), built("pipes", &PIPES))
}

fn synced(lines: &str) -> (Vec<BlockBinding>, Vec<(String, String)>) {
    let (bridge, pipes) = wasm();
    let Installed { dir, host } = install("bridge", bridge);
    drop(host);
    put(&dir, "pipes", pipes);
    let mut host = load(&dir);
    host.connection_started();
    host.server_registered([SYNC.to_owned()]);
    host.receive_payload(SYNC, lines.as_bytes());
    let bindings = host.take_block_bindings();
    let refusals = host
        .refusals()
        .map(|(id, reason)| (id.to_owned(), reason.to_owned()))
        .collect();
    (bindings, refusals)
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_bridge_binds_a_block_whose_layout_matches_the_mods_file() {
    let (bindings, refusals) = synced("pipes:pipe;40000;axis=x,y,z");
    assert!(refusals.is_empty(), "{refusals:?}");
    assert_eq!(
        bindings,
        [BlockBinding {
            block: "pipes:pipe".to_owned(),
            first_state: 40000,
            properties: vec![(
                "axis".to_owned(),
                vec!["x".to_owned(), "y".to_owned(), "z".to_owned()]
            )],
        }]
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_layout_that_differs_is_refused_with_the_mod_and_the_block_named() {
    let (bindings, refusals) = synced("pipes:pipe;40000;axis=y,x,z");
    assert!(bindings.is_empty());
    let [(owner, reason)] = refusals.as_slice() else {
        panic!("one refusal, got {refusals:?}");
    };
    assert_eq!(owner, "pipes");
    assert!(reason.contains("pipes:pipe") && reason.contains("axis [y, x, z]"));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_block_no_mod_declares_is_dropped() {
    let (bindings, refusals) = synced("stone:pipe;1;\nother:block;2;");
    assert!(bindings.is_empty() && refusals.is_empty());
}
