use pomme_sdk::mod_main;
use pomme_sdk::state::state;

mod_main!("state_layout_mismatch.json");

#[state(manifest = "state_layout_mismatch.json")]
struct Camera {
    x: f32,
    session: Vec<u8>,
}

fn main() {}
