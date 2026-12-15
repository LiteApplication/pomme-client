//! The sounds a `sound` mod may change or cancel before they play.

use wasmtime::component::{ComponentType, Lift, Lower};

use crate::cancel::{ActionResult, Outcome};
use crate::draw::{MAX_TEXT_BYTES, truncate_at_boundary};

pub const MAX_VOLUME: f32 = 10.0;
pub const MIN_PITCH: f32 = 0.5;
pub const MAX_PITCH: f32 = 2.0;

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct SoundEvent {
    pub id: String,
    pub category: String,
    pub position: Option<(f64, f64, f64)>,
    pub volume: f32,
    pub pitch: f32,
}

impl SoundEvent {
    /// The event as the mod returned it, kept to what the client can play:
    /// an empty id or category leaves the current one, and a volume or pitch
    /// that is not a number or is out of range is brought into it.
    #[must_use]
    pub(crate) fn changed_to(&self, mut returned: Self) -> Self {
        truncate_at_boundary(&mut returned.id, MAX_TEXT_BYTES);
        truncate_at_boundary(&mut returned.category, MAX_TEXT_BYTES);
        if returned.id.is_empty() {
            returned.id.clone_from(&self.id);
        }
        if returned.category.is_empty() {
            returned.category.clone_from(&self.category);
        }
        returned.volume = if returned.volume.is_nan() {
            self.volume
        } else {
            returned.volume.clamp(0.0, MAX_VOLUME)
        };
        returned.pitch = if returned.pitch.is_nan() {
            self.pitch
        } else {
            returned.pitch.clamp(MIN_PITCH, MAX_PITCH)
        };
        returned
    }
}

/// How the mods decided on a sound, and the sound as the mods that changed it
/// left it.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundOutcome {
    pub outcome: Outcome,
    pub sound: SoundEvent,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct SoundCall {
    pub sound: SoundEvent,
    #[component(name = "cancelled-by")]
    pub cancelled_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct SoundVerdict {
    #[component(name = "result")]
    pub result: ActionResult,
    pub sound: SoundEvent,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explosion() -> SoundEvent {
        SoundEvent {
            id: "minecraft:entity.generic.explode".into(),
            category: "block".into(),
            position: Some((1.0, 2.0, 3.0)),
            volume: 4.0,
            pitch: 1.0,
        }
    }

    #[test]
    fn a_returned_sound_is_clamped_and_an_empty_id_leaves_the_current_one() {
        let current = explosion();
        let returned = SoundEvent {
            id: String::new(),
            category: String::new(),
            position: None,
            volume: 99.0,
            pitch: 0.1,
        };
        let merged = current.changed_to(returned);
        assert_eq!(merged.id, current.id);
        assert_eq!(merged.category, current.category);
        assert_eq!(merged.position, None);
        assert_eq!((merged.volume, merged.pitch), (MAX_VOLUME, MIN_PITCH));
    }

    #[test]
    fn a_volume_or_pitch_that_is_not_a_number_is_kept() {
        let current = explosion();
        let returned = SoundEvent {
            volume: f32::NAN,
            pitch: f32::NAN,
            ..explosion()
        };
        let merged = current.changed_to(returned);
        assert_eq!((merged.volume, merged.pitch), (4.0, 1.0));
    }

    #[test]
    fn a_new_id_replaces_the_current_one_and_is_cut_to_the_cap() {
        let returned = SoundEvent {
            id: "é".repeat(MAX_TEXT_BYTES),
            ..explosion()
        };
        assert_eq!(explosion().changed_to(returned).id.len(), MAX_TEXT_BYTES);
    }
}
