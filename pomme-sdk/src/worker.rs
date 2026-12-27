//! Worker instances: the mod's component run again on its own thread, with its
//! own memory and budget, for work that must not take up the game's tick.
//! Workers are declared under `workers` in the manifest and handled with
//! `#[worker(name)]`; `#[worker(main)]` handles the messages sent to the
//! instance the game ticks. Instances share nothing but state segments and
//! messages.

pub use pomme_sdk_macros::worker;

use crate::bindings::pomme::mods::worker;
use crate::convert::Cross;

mirror_error! {
    worker::WorkerError =>
    pub enum WorkerError {
        UnknownTarget = "unknown-target",
        TooLarge = "too-large",
        Full = "full",
        Stopped = "stopped",
    }
}

/// The name of this instance: `main` or a declared worker.
#[must_use]
pub fn name() -> String {
    worker::name()
}

/// Queues `data` for the instance `target`. The main instance receives its
/// messages at the start of a tick.
pub fn post(target: &str, data: &[u8]) -> Result<(), WorkerError> {
    worker::post(target, data).cross()
}
