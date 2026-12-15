use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{
    ActionResult, Hand, Interaction, ItemBinding, ItemRarity, ItemView, TooltipLine, UseItemEvent,
    discover,
};

mod common;

use common::{Installed, build, install, put};

const RUBY: &str = "gems:ruby";
const SYNC: &str = "bridge:sync";

fn gems() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build("gems", ""))
}

fn view(id: &str) -> ItemView {
    ItemView {
        id: id.to_owned(),
        count: 1,
        food: None,
    }
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_mod_declares_items_and_a_block_item() {
    let Installed { dir, host } = install("gems", gems());
    drop(host);
    let discovery = discover(&dir.path().join("mods"));
    let package = &discovery.mods[0];
    assert!(
        package.items.problems.is_empty(),
        "{:?}",
        package.items.problems
    );
    let ids: Vec<&str> = package
        .items
        .items
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(ids, ["ruby", "ruby_pickaxe", "ruby_block"]);
    let ruby = &package.items.items[0];
    assert_eq!((ruby.stack_size, ruby.rarity), (16, ItemRarity::Rare));
    let pickaxe = &package.items.items[1];
    assert_eq!((pickaxe.stack_size, pickaxe.durability), (1, Some(100)));
    assert_eq!(package.items.items[2].block.as_deref(), Some("ruby_block"));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_mod_adds_a_tooltip_line_to_its_items_and_sees_their_use() {
    let Installed { mut host, .. } = install("gems", gems());
    let lines = host.item_tooltip(&view(RUBY), false);
    let [TooltipLine::Text(spans)] = lines.as_slice() else {
        panic!("one text line, got {lines:?}");
    };
    assert_eq!(spans[0].text, "From the Gems mod");
    assert!(
        host.item_tooltip(&view("minecraft:stick"), false)
            .is_empty()
    );
    let used = host.interact(&Interaction::UseItem(UseItemEvent {
        hand: Hand::MainHand,
        item: Some(RUBY.to_owned()),
    }));
    assert_eq!(used.result, ActionResult::Pass);
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_bridge_binds_the_items_a_mod_declares_and_drops_the_rest() {
    static BRIDGE: OnceLock<PathBuf> = OnceLock::new();
    let bridge = BRIDGE.get_or_init(|| build("bridge", ""));
    let Installed { dir, host } = install("bridge", bridge);
    drop(host);
    put(&dir, "gems", gems());
    let mut host = common::load(&dir);
    host.connection_started();
    host.server_registered([SYNC.to_owned()]);
    host.receive_payload(
        SYNC,
        b"item gems:ruby 1048576\nitem gems:ghost 1048577\nitem stone:thing 3",
    );
    assert_eq!(
        host.take_item_bindings(),
        [ItemBinding {
            item: RUBY.to_owned(),
            id: 1_048_576
        }]
    );
    assert!(host.take_item_bindings().is_empty());
}
