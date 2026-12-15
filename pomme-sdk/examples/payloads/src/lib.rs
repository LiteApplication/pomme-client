use pomme_sdk::network::ClientPlayNetworking;
use pomme_sdk::{lifecycle, mod_main};

mod_main!("pomme.mod.json");

#[lifecycle(register)]
fn register() {
    ClientPlayNetworking::register_global_receiver(ids::CHANNEL_ECHO, |data| {
        let reversed: Vec<u8> = data.iter().rev().copied().collect();
        if let Err(error) = ClientPlayNetworking::send(ids::CHANNEL_ECHO, &reversed) {
            pomme_sdk::warn(&format!("echo not sent: {error:?}"));
        }
    });
}

#[lifecycle(join)]
fn join() {
    if ClientPlayNetworking::can_send(ids::CHANNEL_PING) {
        let _ = ClientPlayNetworking::send(ids::CHANNEL_PING, b"hello");
    }
}
