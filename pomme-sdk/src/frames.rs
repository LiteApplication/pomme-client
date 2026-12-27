//! Frames: a mod with the `frames_in` or `frames_out` hook is shown the
//! game and configuration phase packets as the connection reads and writes
//! them, in the server's wire version, and may drop or replace each with a
//! function marked `#[frames(inbound)]` or `#[frames(outbound)]` (game phase)
//! and `#[frames(config_inbound)]` or `#[frames(config_outbound)]`
//! (configuration phase, never called for a server older than 1.20.2). The
//! handlers run on the mod's `frames` instance: it is the mod again, with its
//! own memory, and it does not run `register`, so a handler keeps what it needs
//! in its own statics and talks to the main instance with `worker::post`.

mirror! {
    crate::bindings::exports::pomme::mods::frames::FrameVerdict =>
    /// What a handler makes of a frame: `Pass` leaves it, `Drop` removes it
    /// and `Replace` stands zero or more frames in its place.
    #[derive(Debug, Clone, PartialEq)]
    pub enum FrameVerdict {
        Pass,
        Drop,
        Replace(frames: Vec<Vec<u8>>),
    }
}

/// What a mod with no handler for a direction does: lets the frame through.
#[doc(hidden)]
pub trait Defaults {
    const __POMME_HAS_FRAMES_IN: bool = false;
    const __POMME_HAS_FRAMES_OUT: bool = false;
    const __POMME_HAS_CONFIG_FRAMES_IN: bool = false;
    const __POMME_HAS_CONFIG_FRAMES_OUT: bool = false;

    fn __pomme_frames_in(_: &[u8]) -> FrameVerdict {
        FrameVerdict::Pass
    }

    fn __pomme_frames_out(_: &[u8]) -> FrameVerdict {
        FrameVerdict::Pass
    }

    fn __pomme_config_frames_in(_: &[u8]) -> FrameVerdict {
        FrameVerdict::Pass
    }

    fn __pomme_config_frames_out(_: &[u8]) -> FrameVerdict {
        FrameVerdict::Pass
    }
}

impl<T> Defaults for T {}

/// The packet id at the start of a frame, and the rest of it.
#[must_use]
pub fn split_id(frame: &[u8]) -> Option<(u32, &[u8])> {
    let mut id = 0u32;
    for (index, byte) in frame.iter().take(5).enumerate() {
        id |= u32::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Some((id, &frame[index + 1..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packet_id_is_a_varint_before_the_fields() {
        assert_eq!(split_id(&[0x2a, 1, 2]), Some((42, &[1, 2][..])));
        assert_eq!(split_id(&[0x80, 0x01, 9]), Some((128, &[9][..])));
        assert_eq!(split_id(&[]), None);
        assert_eq!(split_id(&[0x80]), None);
        assert_eq!(split_id(&[0xff; 6]), None);
    }
}
