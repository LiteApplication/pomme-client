//! The registry of a bridge mod, one with `"bridge": true` in its manifest.
//! A bridge speaks its loader's own protocol through custom payloads, learns
//! which state ids the server gave the blocks of a content mod, and binds
//! them. Until a block is bound it is unavailable.

use crate::bindings::pomme::mods::registry;
pub use crate::bindings::pomme::mods::registry::BindError;

/// One property of a server's block: its name and its values in the order
/// the server numbers its states.
pub type PropertyLayout<'a> = (&'a str, &'a [&'a str]);

/// Binds `block` (`<mod id>:<block id>`) so its first state is `first_state` on
/// this server. `properties` is the layout the server has for the block; when
/// it is not the one the mod's block file declares, the client refuses the
/// mod's block for this connection and the mods screen says why. A block no
/// installed mod declares is ignored. Bindings last until the connection ends.
pub fn bind_block(
    block: &str,
    first_state: u32,
    properties: &[PropertyLayout<'_>],
) -> Result<(), BindError> {
    let properties: Vec<(String, Vec<String>)> = properties
        .iter()
        .map(|(name, values)| {
            (
                (*name).to_owned(),
                values.iter().map(|value| (*value).to_owned()).collect(),
            )
        })
        .collect();
    registry::bind_block(block, first_state, &properties)
}

/// Binds the menu type of a content mod, `menu` (`<mod id>:<name>` of one of
/// the mod's screen layouts), to the registry id `id` the server gives it, as
/// its open-screen packet carries it. A menu no installed mod has a layout for
/// is ignored. Bindings last until the connection ends.
pub fn bind_menu(menu: &str, id: u32) -> Result<(), BindError> {
    registry::bind_menu(menu, id)
}

/// Declares how many block states the server numbers (its highest state id
/// plus one). The client keeps the states of its cache variants above it, so
/// a server state is never mistaken for one; a bridge declares it with the
/// registry sync, before or after the bindings. Without it the client assumes
/// the server has the states of the vanilla blocks and those it bound.
pub fn declare_state_count(count: u32) -> Result<(), BindError> {
    registry::declare_state_count(count)
}

/// The state count this mod declared on this connection.
#[must_use]
pub fn bound_state_count() -> Option<u32> {
    registry::bound_state_count()
}

/// The blocks this mod bound that the client took up on this connection, as
/// block name and first state. A bridge that was reloaded mid-connection reads
/// them in its `register` handler instead of waiting for the server to
/// announce them again.
#[must_use]
pub fn bound_blocks() -> Vec<(String, u32)> {
    registry::bound_blocks()
}

/// The menus this mod bound that the client took up on this connection, as
/// menu name and registry id.
#[must_use]
pub fn bound_menus() -> Vec<(String, u32)> {
    registry::bound_menus()
}
