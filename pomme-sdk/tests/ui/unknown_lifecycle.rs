use pomme_sdk::{lifecycle, mod_main};

mod_main!("unknown_lifecycle.json");

#[lifecycle(tick)]
fn tick() {}

fn main() {}
