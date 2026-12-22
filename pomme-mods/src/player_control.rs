//! What a mod asks the local player to do: select a hotbar slot, or send a
//! chat line or a command. The mod only queues the request; the client runs
//! it as the player's own, between frames.

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use crate::draw::truncate_at_boundary;
use crate::host::{ModState, interface};

const HOTBAR_SLOTS: u8 = 9;
const MAX_ACTIONS_PER_CALL: u32 = 4;
const MAX_QUEUED_ACTIONS: usize = 16;
const MAX_LINE_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerAction {
    SelectSlot(u8),
    Say(String),
    Command(String),
}

#[derive(Default)]
pub(crate) struct PlayerControl {
    declared: bool,
    queue: Vec<PlayerAction>,
    this_call: u32,
}

impl PlayerControl {
    /// `declared` is whether the mod's manifest declares `local_player`.
    pub(crate) fn new(declared: bool) -> Self {
        Self {
            declared,
            ..Self::default()
        }
    }

    fn push(&mut self, action: PlayerAction) -> bool {
        if !self.declared
            || self.this_call >= MAX_ACTIONS_PER_CALL
            || self.queue.len() >= MAX_QUEUED_ACTIONS
        {
            return false;
        }
        self.this_call += 1;
        self.queue.push(action);
        true
    }

    fn line(text: &str) -> Option<String> {
        let mut line = text.to_owned();
        truncate_at_boundary(&mut line, MAX_LINE_BYTES);
        (!line.is_empty()).then_some(line)
    }

    fn select_slot(&mut self, slot: u8) -> bool {
        slot < HOTBAR_SLOTS && self.push(PlayerAction::SelectSlot(slot))
    }

    fn say(&mut self, text: &str) -> bool {
        Self::line(text).is_some_and(|line| self.push(PlayerAction::Say(line)))
    }

    fn command(&mut self, command: &str) -> bool {
        Self::line(command.trim_start_matches('/'))
            .is_some_and(|line| self.push(PlayerAction::Command(line)))
    }

    pub(crate) fn reset_call(&mut self) {
        self.this_call = 0;
    }

    pub(crate) fn take(&mut self) -> Vec<PlayerAction> {
        std::mem::take(&mut self.queue)
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut control = linker.instance(&interface("player-control"))?;
    control.func_wrap(
        "select-slot",
        |mut store: StoreContextMut<'_, ModState>, (slot,): (u8,)| {
            Ok((store.data_mut().actions.select_slot(slot),))
        },
    )?;
    control.func_wrap(
        "say",
        |mut store: StoreContextMut<'_, ModState>, (text,): (String,)| {
            Ok((store.data_mut().actions.say(&text),))
        },
    )?;
    control.func_wrap(
        "command",
        |mut store: StoreContextMut<'_, ModState>, (command,): (String,)| {
            Ok((store.data_mut().actions.command(&command),))
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_without_local_player_is_refused() {
        let mut control = PlayerControl::new(false);
        assert!(!control.select_slot(1));
        assert!(!control.say("hi"));
        assert!(control.take().is_empty());
    }

    #[test]
    fn requests_are_checked_and_limited_per_call() {
        let mut control = PlayerControl::new(true);
        assert!(!control.select_slot(9));
        assert!(!control.say(""));
        assert!(control.select_slot(8));
        assert!(control.say("hi"));
        assert!(control.command("/time set day"));
        assert!(control.command("home"));
        assert!(!control.say("fifth"));
        control.reset_call();
        assert!(control.say("fifth"));
        assert_eq!(
            control.take(),
            [
                PlayerAction::SelectSlot(8),
                PlayerAction::Say("hi".to_owned()),
                PlayerAction::Command("time set day".to_owned()),
                PlayerAction::Command("home".to_owned()),
                PlayerAction::Say("fifth".to_owned()),
            ]
        );
    }

    #[test]
    fn the_queue_is_bounded() {
        let mut control = PlayerControl::new(true);
        for _ in 0..MAX_QUEUED_ACTIONS {
            control.reset_call();
            assert!(control.select_slot(0));
        }
        control.reset_call();
        assert!(!control.select_slot(0));
    }
}
