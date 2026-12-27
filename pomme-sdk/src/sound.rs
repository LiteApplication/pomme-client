//! Sounds: a mod may change or cancel a sound before it plays with
//! `SoundEvents::play`. The host keeps volume within 0 to 10 and pitch within
//! 0.5 to 2, and an empty `id` leaves the sound's. Needs the `sound` hook.

use crate::ActionResult;
use crate::events::{HOOK_SOUND, cancellable};

mirror! {
    crate::bindings::exports::pomme::mods::sound::SoundEvent =>
    /// A sound about to play.
    #[derive(Debug, Clone, PartialEq)]
    pub struct SoundEvent {
        pub id: String,
        pub category: String,
        pub position: Option<(f64, f64, f64)>,
        pub volume: f32,
        pub pitch: f32,
    }
}

pub struct SoundEvents;

cancellable!(
    /// A sound is about to play. A listener may change it, or cancel it by
    /// returning something other than `Pass`. Needs the `sound` hook.
    SoundEvents::play -> PlaySound, Some(HOOK_SOUND),
    (sound: &mut SoundEvent) -> ActionResult, observed (sound: &SoundEvent)
);

pub(crate) fn dispatch(
    mut sound: SoundEvent,
    cancelled_by: Option<String>,
) -> (ActionResult, SoundEvent) {
    let result = match cancelled_by {
        Some(by) => {
            SoundEvents::play().notify(&sound, &by);
            ActionResult::Pass
        }
        None => SoundEvents::play().invoke(&mut sound),
    };
    (result, sound)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::begin;

    fn play(cancelled_by: Option<&str>) -> (ActionResult, SoundEvent) {
        let sound = SoundEvent {
            id: "minecraft:entity.generic.explode".to_owned(),
            category: "block".to_owned(),
            position: None,
            volume: 1.0,
            pitch: 1.0,
        };
        dispatch(sound, cancelled_by.map(str::to_owned))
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
        let (result, sound) = play(None);
        assert_eq!(result, ActionResult::Pass);
        assert_eq!((sound.volume, sound.pitch), (0.5, 2.0));
        event.register(|_| ActionResult::Fail);
        assert_eq!(play(None).0, ActionResult::Fail);
    }

    #[test]
    fn a_cancelled_sound_is_returned_unchanged() {
        begin("demo", &["sound"], &[]);
        SoundEvents::play().register(|sound| {
            sound.volume = 9.0;
            ActionResult::Pass
        });
        let (result, sound) = play(Some("guard"));
        assert_eq!((result, sound.volume), (ActionResult::Pass, 1.0));
    }
}
