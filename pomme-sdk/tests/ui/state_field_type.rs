use pomme_sdk::mod_main;
use pomme_sdk::state::state;

mod_main!("state_field_type.json");

#[state(manifest = "state_field_type.json")]
struct Camera {
    x: String,
}

fn main() {}
