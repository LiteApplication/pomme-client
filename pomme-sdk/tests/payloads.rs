use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{Lifecycle, MAX_SERVERBOUND_BYTES, ModHost, OutgoingPayload, WorldKey};

mod common;

use common::{Installed, build, install};

const EXAMPLE: &str = "payloads";

fn built_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(EXAMPLE, ""))
}

fn connected(host: &mut ModHost) {
    host.connection_started();
    host.server_registered(["payloads:echo".to_owned(), "payloads:ping".to_owned()]);
}

fn sent(channel: &str, data: &[u8]) -> OutgoingPayload {
    OutgoingPayload {
        channel: channel.to_owned(),
        data: data.to_vec(),
    }
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_mod_announces_its_channels_and_echoes_what_the_server_sends() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm());
    let host = &mut host;
    assert_eq!(host.payload_channels(), ["payloads:echo", "payloads:ping"]);
    connected(host);
    assert!(host.refuse_for_server(false).is_empty());
    host.receive_payload("payloads:echo", &[1, 2, 3]);
    host.receive_payload("payloads:unknown", &[9]);
    host.receive_payload("other:echo", &[9]);
    assert_eq!(host.take_payloads(), [sent("payloads:echo", &[3, 2, 1])]);
    assert!(host.take_payloads().is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_channel_the_server_announced_can_be_sent_on_and_one_it_did_not_cannot() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm());
    let host = &mut host;
    host.connection_started();
    host.server_registered(["payloads:echo".to_owned()]);
    host.join(&WorldKey::server("play.example.com"));
    assert!(host.take_payloads().is_empty());
    host.server_registered(["payloads:ping".to_owned()]);
    host.join(&WorldKey::server("play.example.com"));
    assert_eq!(host.take_payloads(), [sent("payloads:ping", b"hello")]);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn nothing_is_sent_while_disconnected_and_oversized_echoes_are_refused() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm());
    let host = &mut host;
    host.server_registered(["payloads:echo".to_owned(), "payloads:ping".to_owned()]);
    host.receive_payload("payloads:echo", &[1]);
    assert!(host.take_payloads().is_empty());
    host.connection_started();
    host.receive_payload("payloads:echo", &vec![0; MAX_SERVERBOUND_BYTES + 1]);
    assert!(host.take_payloads().is_empty());
    assert!(
        host.entries()
            .next()
            .is_some_and(|entry| entry.disabled.is_none())
    );
    host.receive_payload("payloads:echo", &vec![0; MAX_SERVERBOUND_BYTES]);
    assert_eq!(host.take_payloads().len(), 1);
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_server_without_the_channels_refuses_the_mod_naming_the_check() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm());
    let host = &mut host;
    host.connection_started();
    host.server_registered(["payloads:echo".to_owned()]);
    assert_eq!(host.refuse_for_server(false), ["payloads"]);
    let (id, reason) = host.refusals().next().expect("a refusal");
    assert_eq!(id, "payloads");
    assert!(reason.contains("payloads:ping"), "{reason}");
    host.notify(Lifecycle::TickEnd);
    host.receive_payload("payloads:echo", &[1]);
    assert!(host.take_payloads().is_empty());
    assert_eq!(host.entries().count(), 0);
    assert!(host.end_connection());
    assert_eq!(host.load_enabled(), ["payloads"]);
}
