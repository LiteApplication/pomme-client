//! What a mod says of an action it may cancel, and how the host reads the
//! answers of the mods of a hook's chain.

use wasmtime::component::{ComponentType, Lift, Lower};

/// Fabric's `InteractionResult`: anything but `Pass` cancels the game's own
/// handling. `Success` and `Consume` also count as handled, and `Success`
/// makes the client swing the arm; `Fail` cancels without a swing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum ActionResult {
    #[default]
    #[component(name = "pass")]
    Pass,
    #[component(name = "success")]
    Success,
    #[component(name = "consume")]
    Consume,
    #[component(name = "fail")]
    Fail,
}

impl ActionResult {
    #[must_use]
    pub const fn cancels(self) -> bool {
        !matches!(self, Self::Pass)
    }
}

/// How the mods of a hook decided on an event: the first one that did not
/// pass cancelled it, and the ones after it were only told.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub cancelled_by: Option<String>,
    pub result: ActionResult,
}

impl Outcome {
    /// Whether the game must not handle the event itself.
    #[must_use]
    pub const fn consumed(&self) -> bool {
        self.result.cancels()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_pass_leaves_the_event_to_the_game() {
        assert!(!Outcome::default().consumed());
        for result in [
            ActionResult::Success,
            ActionResult::Consume,
            ActionResult::Fail,
        ] {
            let outcome = Outcome {
                cancelled_by: Some("guard".into()),
                result,
            };
            assert!(outcome.consumed());
        }
    }
}
