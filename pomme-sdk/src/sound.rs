//! Sounds: a mod may change or cancel a sound before it plays with
//! `SoundEvents::play`. The host keeps volume within 0 to 10 and pitch within
//! 0.5 to 2, and an empty `id` leaves the sound's. Needs the `sound` hook.

use crate::ActionResult;
pub use crate::bindings::exports::pomme::mods::sound::{SoundCall, SoundEvent, SoundVerdict};
use crate::events::{HOOK_SOUND, cancellable};

pub struct SoundEvents;

cancellable!(
    /// A sound is about to play. A listener may change it, or cancel it by
    /// returning something other than `Pass`. Needs the `sound` hook.
    SoundEvents::play -> PlaySound, Some(HOOK_SOUND),
    (sound: &mut SoundEvent) -> ActionResult, observed (sound: &SoundEvent)
);

#[doc(hidden)]
#[must_use]
pub fn dispatch(call: SoundCall) -> SoundVerdict {
    let SoundCall {
        mut sound,
        cancelled_by,
    } = call;
    let result = match cancelled_by {
        Some(by) => {
            SoundEvents::play().notify(&sound, &by);
            ActionResult::Pass
        }
        None => SoundEvents::play().invoke(&mut sound),
    };
    SoundVerdict { result, sound }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::begin;

    fn call(cancelled_by: Option<&str>) -> SoundCall {
        SoundCall {
            sound: SoundEvent {
                id: "minecraft:entity.generic.explode".to_owned(),
                category: "block".to_owned(),
                position: None,
                volume: 1.0,
                pitch: 1.0,
            },
            cancelled_by: cancelled_by.map(str::to_owned),
        }
    }

    #[test]
    fn a_listener_changes_the_sound_in_place_and_may_cancel_it() {
        begin("demo", &["sound"], &[]);
        let event = SoundEvents::play();
        event.register(|sound| {
            sound.volume *= 0.5;
            ActionResult::Pass
        });
        event.register(|sound| {
            if sound.volume < 1.0 {
                sound.pitch = 2.0;
            }
            ActionResult::Pass
        });
        let verdict = dispatch(call(None));
        assert_eq!(verdict.result, ActionResult::Pass);
        assert_eq!((verdict.sound.volume, verdict.sound.pitch), (0.5, 2.0));
        event.register(|_| ActionResult::Fail);
        assert_eq!(dispatch(call(None)).result, ActionResult::Fail);
    }

    #[test]
    fn a_cancelled_sound_is_returned_unchanged() {
        begin("demo", &["sound"], &[]);
        SoundEvents::play().register(|sound| {
            sound.volume = 9.0;
            ActionResult::Pass
        });
        let verdict = dispatch(call(Some("guard")));
        assert_eq!(
            (verdict.result, verdict.sound.volume),
            (ActionResult::Pass, 1.0)
        );
    }
}
