use pomme_sdk::mod_main;
use pomme_sdk::worker::worker;

mod_main!("worker_undeclared.json");

#[worker(audio, manifest = "worker_undeclared.json")]
fn audio(_sender: &str, _data: &[u8]) {}

fn main() {}
