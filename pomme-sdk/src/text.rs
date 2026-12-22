//! Measuring text the way the game's font draws it.

use crate::bindings::pomme::mods::text as host;

/// The width of `text` in gui units. A string the game has not measured yet
/// is estimated for the call that first asks, and exact from the same frame
/// on, because the game measures it and draws the frame again.
#[must_use]
pub fn width(text: &str) -> i32 {
    host::width(text)
}
