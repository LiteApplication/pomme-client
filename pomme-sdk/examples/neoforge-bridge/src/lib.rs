//! Binds the blocks, items and menus of a NeoForge server's registry sync to the mods the player has installed.

use pomme_sdk::loader::neoforge;
use pomme_sdk::{lifecycle, mod_main};

mod_main!("pomme.mod.json");

#[lifecycle(register)]
fn register() {
    neoforge::install();
}
