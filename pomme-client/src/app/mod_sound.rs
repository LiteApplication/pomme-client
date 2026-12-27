//! Sounds the mods rule on: the ones the audio engine held back this frame.

use pomme_mods::{Hook, ModHost, SoundEvent};

use crate::app::mod_host::namespaced;
use crate::audio::{AudioEngine, DeferredSound, SoundCategory};
use crate::entity::components::Position;

/// Asks the mods about every sound held since the last frame and plays or
/// drops it. It runs after the frame's ticks and again at its end, so a sound
/// from the screens is ruled before the frame is over.
pub fn rule(mods: &mut ModHost, audio: &mut AudioEngine) {
    audio.set_defer_sounds(mods.wants(Hook::Sound));
    for sound in audio.take_deferred() {
        if !mods.wants(Hook::Sound) {
            audio.play_deferred(sound);
            continue;
        }
        let answer = mods.sound(&event_of(&sound));
        if answer.outcome.consumed() {
            audio.drop_deferred(&sound);
            continue;
        }
        let changed = answer.sound;
        let position = changed.position.map(|(x, y, z)| Position::new(x, y, z));
        audio.play_deferred(sound.changed(
            &changed.id,
            SoundCategory::from_name(&changed.category),
            position,
            changed.volume,
            changed.pitch,
        ));
    }
}

/// The sound as mods see it.
fn event_of(sound: &DeferredSound) -> SoundEvent {
    SoundEvent {
        id: namespaced(sound.event()),
        category: sound.category().name().to_owned(),
        position: sound.position().map(|pos| (pos.x, pos.y, pos.z)),
        volume: sound.volume(),
        pitch: sound.pitch(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_mods_nothing_is_held() {
        let mut mods = ModHost::default();
        let mut audio = AudioEngine::silent();
        rule(&mut mods, &mut audio);
        audio.play_ui_sound("ui.button.click", 1.0, 1.0);
        assert!(audio.take_deferred().is_empty());
    }

    #[test]
    fn a_held_sound_is_seen_by_the_mods_as_vanilla_names_it() {
        let audio = AudioEngine::silent();
        audio.set_defer_sounds(true);
        audio.play_ui_sound("ui.button.click", 0.5, 1.5);
        let held = audio.take_deferred();
        assert_eq!(held.len(), 1);
        let event = event_of(&held[0]);
        assert_eq!(event.id, "minecraft:ui.button.click");
        assert_eq!(event.category, "ui");
        assert_eq!(event.position, None);
        assert_eq!((event.volume, event.pitch), (0.5, 1.5));
        assert!(audio.take_deferred().is_empty());
    }

    #[test]
    fn category_names_round_trip() {
        for index in 0..SoundCategory::COUNT as u8 {
            let category = SoundCategory::from_index(index);
            assert_eq!(SoundCategory::from_name(category.name()), Some(category));
        }
        assert_eq!(SoundCategory::from_name("nope"), None);
    }

    #[test]
    fn a_change_keeps_the_place_of_a_ui_sound() {
        let audio = AudioEngine::silent();
        audio.set_defer_sounds(true);
        audio.play_ui_sound("ui.button.click", 1.0, 1.0);
        let held = audio.take_deferred().remove(0).changed(
            "minecraft:block.stone.break",
            SoundCategory::from_name("block"),
            Some(Position::new(1.0, 2.0, 3.0)),
            0.25,
            0.75,
        );
        let event = event_of(&held);
        assert_eq!(event.id, "minecraft:block.stone.break");
        assert_eq!(event.category, "block");
        assert_eq!(event.position, None);
        assert_eq!((event.volume, event.pitch), (0.25, 0.75));
    }
}
