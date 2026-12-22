use pomme_sdk::mod_main;
use pomme_sdk::state::state;

mod_main!("state_undeclared.json");

#[state(manifest = "state_undeclared.json")]
struct Zoom {
    level: f32,
}

fn main() {}
