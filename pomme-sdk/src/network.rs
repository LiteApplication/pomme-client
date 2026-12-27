//! Custom payloads: messages a mod exchanges with its companion server mod on
//! the channels its manifest declares under `server`, Fabric style. A channel
//! is the `ids::CHANNEL_*` constant of a declared path.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::Identifier;
use crate::bindings::pomme::mods::payload;
use crate::convert::Cross;

mirror_error! {
    payload::SendError =>
    pub enum SendError {
        NotConnected = "not-connected",
        NotDeclared = "not-declared",
        TooLarge = "too-large",
        RateLimited = "rate-limited",
    }
}

type Receiver = Box<dyn FnMut(&[u8])>;

thread_local! {
    static RECEIVERS: RefCell<HashMap<&'static str, Receiver>> = RefCell::new(HashMap::new());
}

pub struct ClientPlayNetworking;

impl ClientPlayNetworking {
    /// Runs `receiver` with the bytes of every payload the server sends on
    /// `channel`, in play and configuration alike. A second receiver for the
    /// channel replaces the first.
    pub fn register_global_receiver(channel: Identifier, receiver: impl FnMut(&[u8]) + 'static) {
        RECEIVERS.with(|receivers| {
            receivers
                .borrow_mut()
                .insert(channel.path, Box::new(receiver));
        });
    }

    /// Sends `data` to the server on `channel`. Payloads go out at the end of
    /// the tick; one over 32767 bytes, one for an undeclared channel and one
    /// while not connected are refused.
    pub fn send(channel: Identifier, data: &[u8]) -> Result<(), SendError> {
        payload::send(channel.path, data).cross()
    }

    /// Whether the server announced that it listens on `channel`.
    #[must_use]
    pub fn can_send(channel: Identifier) -> bool {
        payload::is_registered(channel.path)
    }
}

pub(crate) fn dispatch(path: &str, data: &[u8]) {
    let Some((key, mut receiver)) =
        RECEIVERS.with(|receivers| receivers.borrow_mut().remove_entry(path))
    else {
        return;
    };
    receiver(data);
    RECEIVERS.with(|receivers| {
        receivers.borrow_mut().entry(key).or_insert(receiver);
    });
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    const PIPES: Identifier = Identifier::new("copperworks", "pipes");

    #[test]
    fn a_payload_reaches_the_receiver_of_its_channel_only() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&seen);
        ClientPlayNetworking::register_global_receiver(PIPES, move |data| {
            sink.borrow_mut().push(data.to_vec());
        });
        dispatch("pipes", &[1, 2]);
        dispatch("other", &[3]);
        dispatch("pipes", &[]);
        assert_eq!(*seen.borrow(), [vec![1, 2], vec![]]);
    }

    #[test]
    fn a_receiver_may_replace_itself() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let first = Rc::clone(&seen);
        ClientPlayNetworking::register_global_receiver(PIPES, move |_| {
            first.borrow_mut().push("first");
            let second = Rc::clone(&first);
            ClientPlayNetworking::register_global_receiver(PIPES, move |_| {
                second.borrow_mut().push("second");
            });
        });
        dispatch("pipes", &[]);
        dispatch("pipes", &[]);
        assert_eq!(*seen.borrow(), ["first", "second"]);
    }
}
