use pomme_sdk::mod_main;
use pomme_sdk::state::state;
use pomme_sdk::worker::worker;

mod_main!("pass_state.json");

#[state(manifest = "pass_state.json")]
struct Camera {
    x: f64,
    session: Vec<u8>,
}

#[state(owner = "other", name = "totals", manifest = "pass_state.json")]
struct Totals {
    ticks: u64,
}

#[worker(voice, manifest = "pass_state.json")]
fn voice(_sender: &str, _data: &[u8]) {}

#[worker(main, manifest = "pass_state.json")]
fn main_instance(_sender: &str, _data: &[u8]) {}

#[allow(dead_code)]
fn only_compiled() {
    let _ = (Camera::read(), Totals::read());
}

fn main() {}
