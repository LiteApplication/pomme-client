use pomme_sdk::state::state;
use pomme_sdk::worker::{post, worker};
use pomme_sdk::{lifecycle, mod_main};

mod_main!("pomme.mod.json");

const SPIN_TICK: u64 = 5;

#[state]
pub struct Totals {
    pub ticks: u64,
    pub sum: u64,
    pub label: Vec<u8>,
}

#[lifecycle(tick_end)]
fn tick_end() {
    let Ok(ticks) = Totals::update(|totals| {
        totals.ticks += 1;
        totals.ticks
    }) else {
        return;
    };
    let message: &[u8] = if ticks == SPIN_TICK {
        b"spin"
    } else {
        &ticks.to_le_bytes()
    };
    let _ = post("crunch", message);
}

#[worker(crunch)]
fn crunch(_sender: &str, data: &[u8]) {
    match data {
        b"spin" => loop {
            std::hint::spin_loop();
        },
        [..] => {
            let added = data.iter().map(|byte| u64::from(*byte)).sum::<u64>();
            let _ = Totals::update(|totals| totals.sum += added);
            let _ = post("main", b"done");
        }
    }
}

#[worker(main)]
fn from_workers(sender: &str, data: &[u8]) {
    let label = [sender.as_bytes(), b":", data].concat();
    let _ = Totals::update(|totals| totals.label.clone_from(&label));
}
