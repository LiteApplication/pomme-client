use pomme_sdk::state::state;
use pomme_sdk::{lifecycle, mod_main};

mod_main!("pomme.mod.json");

#[state(owner = "counter", name = "totals")]
pub struct Totals {
    pub ticks: u64,
    pub sum: u64,
    pub label: Vec<u8>,
}

#[lifecycle(tick_end)]
fn tick_end() {
    match Totals::update(|totals| totals.sum += 1000) {
        Ok(()) => {}
        Err(error) => pomme_sdk::warn(&format!("counter state: {error:?}")),
    }
}
