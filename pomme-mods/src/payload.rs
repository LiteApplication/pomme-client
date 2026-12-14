//! Custom payloads: the plugin messages a mod exchanges with a companion
//! server mod, on channels under the namespace its manifest declares.

use std::collections::{HashSet, VecDeque};

use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, Lower};

use crate::host::{ModState, interface};
use crate::manifest::ServerRequirement;

/// The channel on which each side lists the channels it listens on.
pub const REGISTER_CHANNEL: &str = "minecraft:register";
pub const UNREGISTER_CHANNEL: &str = "minecraft:unregister";
/// What vanilla accepts in a serverbound payload.
pub const MAX_SERVERBOUND_BYTES: usize = 32_767;
/// What vanilla accepts in a clientbound payload.
pub const MAX_CLIENTBOUND_BYTES: usize = 1 << 20;
const MAX_SENDS_PER_CALL: u32 = 64;
const MAX_QUEUED: usize = 1024;

/// A payload a mod sent, for the client to write to the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingPayload {
    pub channel: String,
    pub data: Vec<u8>,
}

/// The channel ids a `minecraft:register` or `minecraft:unregister` payload
/// carries: NUL separated.
#[must_use]
pub fn decode_channels(data: &[u8]) -> Vec<String> {
    data.split(|byte| *byte == 0)
        .filter(|id| !id.is_empty())
        .filter_map(|id| std::str::from_utf8(id).ok())
        .map(str::to_owned)
        .collect()
}

#[must_use]
pub fn encode_channels(ids: &[String]) -> Vec<u8> {
    ids.join("\0").into_bytes()
}

#[derive(ComponentType, Lift, Lower, Debug, Clone, Copy, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
pub(crate) enum SendError {
    #[component(name = "not-connected")]
    NotConnected,
    #[component(name = "not-declared")]
    NotDeclared,
    #[component(name = "too-large")]
    TooLarge,
    #[component(name = "rate-limited")]
    RateLimited,
}

/// A mod's channels as its instance sees them.
#[derive(Default)]
pub(crate) struct ModPayloads {
    server: Option<ServerRequirement>,
    registered: HashSet<String>,
    connected: bool,
    sent_this_call: u32,
    queued: VecDeque<OutgoingPayload>,
}

impl ModPayloads {
    pub(crate) fn new(server: Option<ServerRequirement>) -> Self {
        Self {
            server,
            ..Self::default()
        }
    }

    fn declares(&self, path: &str) -> bool {
        self.server
            .as_ref()
            .is_some_and(|server| server.channels.iter().any(|channel| channel == path))
    }

    /// The path of a channel id under the mod's namespace, if the mod declares
    /// the channel.
    pub(crate) fn path_of<'a>(&self, id: &'a str) -> Option<&'a str> {
        let server = self.server.as_ref()?;
        let path = id
            .strip_prefix(server.namespace.as_str())?
            .strip_prefix(':')?;
        self.declares(path).then_some(path)
    }

    pub(crate) fn set_registered(&mut self, ids: &HashSet<String>) {
        let Some(server) = &self.server else {
            return;
        };
        self.registered = server
            .channels
            .iter()
            .filter(|path| ids.contains(&server.channel_id(path)))
            .cloned()
            .collect();
    }

    pub(crate) fn set_connected(&mut self, connected: bool) {
        self.connected = connected;
        if !connected {
            self.queued.clear();
        }
    }

    pub(crate) fn reset_call(&mut self) {
        self.sent_this_call = 0;
    }

    fn is_registered(&self, path: &str) -> bool {
        self.registered.contains(path)
    }

    fn send(&mut self, path: &str, data: Vec<u8>) -> Result<(), SendError> {
        let id = match &self.server {
            Some(server) if self.declares(path) => server.channel_id(path),
            _ => return Err(SendError::NotDeclared),
        };
        if !self.connected {
            return Err(SendError::NotConnected);
        }
        if data.len() > MAX_SERVERBOUND_BYTES {
            return Err(SendError::TooLarge);
        }
        if self.sent_this_call >= MAX_SENDS_PER_CALL || self.queued.len() >= MAX_QUEUED {
            return Err(SendError::RateLimited);
        }
        self.sent_this_call += 1;
        self.queued.push_back(OutgoingPayload { channel: id, data });
        Ok(())
    }

    pub(crate) fn take(&mut self) -> impl Iterator<Item = OutgoingPayload> + '_ {
        self.queued.drain(..)
    }

    pub(crate) fn channel_ids(&self) -> impl Iterator<Item = String> + '_ {
        self.server
            .iter()
            .flat_map(|server| server.channels.iter().map(|path| server.channel_id(path)))
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut payload = linker.instance(&interface("payload"))?;
    payload.func_wrap(
        "send",
        |mut store: StoreContextMut<'_, ModState>, (channel, data): (String, Vec<u8>)| {
            Ok((store.data_mut().payloads.send(&channel, data),))
        },
    )?;
    payload.func_wrap(
        "is-registered",
        |store: StoreContextMut<'_, ModState>, (channel,): (String,)| {
            Ok((store.data().payloads.is_registered(&channel),))
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payloads() -> ModPayloads {
        let server = ServerRequirement {
            requires: true,
            namespace: "copperworks".into(),
            channels: vec!["pipes".into(), "ping".into()],
        };
        let mut payloads = ModPayloads::new(Some(server));
        payloads.set_connected(true);
        payloads
    }

    #[test]
    fn channel_lists_are_nul_separated() {
        let ids = vec!["copperworks:pipes".to_owned(), "other:x".to_owned()];
        let bytes = encode_channels(&ids);
        assert_eq!(bytes, b"copperworks:pipes\0other:x");
        assert_eq!(decode_channels(&bytes), ids);
        assert_eq!(decode_channels(b"\0a:b\0\0\xff\0c:d\0"), ["a:b", "c:d"]);
        assert!(decode_channels(b"").is_empty());
    }

    #[test]
    fn only_declared_channels_under_the_namespace_are_the_mods() {
        let payloads = payloads();
        assert_eq!(payloads.path_of("copperworks:pipes"), Some("pipes"));
        assert_eq!(payloads.path_of("copperworks:other"), None);
        assert_eq!(payloads.path_of("minecraft:pipes"), None);
        assert_eq!(payloads.path_of("copperworksx:pipes"), None);
        assert_eq!(payloads.path_of("pipes"), None);
        assert_eq!(ModPayloads::default().path_of("copperworks:pipes"), None);
    }

    #[test]
    fn a_send_is_checked_and_queued_under_the_full_id() {
        let mut payloads = payloads();
        assert_eq!(payloads.send("pipes", vec![1, 2]), Ok(()));
        assert_eq!(payloads.send("other", vec![]), Err(SendError::NotDeclared));
        assert_eq!(
            payloads.send("pipes", vec![0; MAX_SERVERBOUND_BYTES + 1]),
            Err(SendError::TooLarge)
        );
        assert_eq!(
            payloads.send("pipes", vec![0; MAX_SERVERBOUND_BYTES]),
            Ok(())
        );
        let taken: Vec<_> = payloads.take().collect();
        assert_eq!(taken[0].channel, "copperworks:pipes");
        assert_eq!(taken[0].data, [1, 2]);
        assert_eq!(taken.len(), 2);
        assert_eq!(payloads.take().count(), 0);
    }

    #[test]
    fn sends_are_limited_per_call_and_in_total() {
        let mut payloads = payloads();
        for _ in 0..MAX_SENDS_PER_CALL {
            assert_eq!(payloads.send("ping", vec![]), Ok(()));
        }
        assert_eq!(payloads.send("ping", vec![]), Err(SendError::RateLimited));
        payloads.reset_call();
        assert_eq!(payloads.send("ping", vec![]), Ok(()));
        let mut full = ModPayloads::new(payloads.server.clone());
        full.set_connected(true);
        for _ in 0..MAX_QUEUED / MAX_SENDS_PER_CALL as usize {
            full.reset_call();
            for _ in 0..MAX_SENDS_PER_CALL {
                assert_eq!(full.send("ping", vec![]), Ok(()));
            }
        }
        full.reset_call();
        assert_eq!(full.send("ping", vec![]), Err(SendError::RateLimited));
    }

    #[test]
    fn nothing_is_sent_while_disconnected_and_a_disconnect_drops_the_queue() {
        let mut payloads = payloads();
        assert_eq!(payloads.send("ping", vec![]), Ok(()));
        payloads.set_connected(false);
        assert_eq!(payloads.take().count(), 0);
        assert_eq!(payloads.send("ping", vec![]), Err(SendError::NotConnected));
    }

    #[test]
    fn the_server_announcing_a_channel_marks_it_registered() {
        let mut payloads = payloads();
        payloads.set_registered(&HashSet::from([
            "copperworks:ping".to_owned(),
            "other:pipes".to_owned(),
        ]));
        assert!(payloads.is_registered("ping"));
        assert!(!payloads.is_registered("pipes"));
    }
}
