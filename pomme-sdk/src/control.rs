//! Acting as the local player: select a hotbar slot, send a chat line or a
//! command. The game runs each request as the player's own between frames. A
//! request is refused (`false`) without the `local_player` hook in the
//! manifest and past a few requests per call.

use crate::bindings::pomme::mods::player_control as host;

pub struct PlayerControl;

impl PlayerControl {
    /// Selects hotbar slot 0 to 8.
    pub fn select_slot(slot: u8) -> bool {
        host::select_slot(slot)
    }

    /// Sends a chat message.
    pub fn say(text: &str) -> bool {
        host::say(text)
    }

    /// Sends a command, with or without its slash.
    pub fn command(command: &str) -> bool {
        host::command(command)
    }
}
