//! Interactions: a mod may cancel the player's attacks, uses and placements
//! before the client acts on them, with the callbacks Fabric names. A result
//! other than `Pass` cancels the game's own handling; `Success` also swings
//! the arm. Needs the `interaction` hook.

use crate::ActionResult;
use crate::bindings::exports::pomme::mods::interaction as wire;
use crate::bindings::exports::pomme::mods::interaction::{InteractCall, Interaction};
use crate::convert::Cross;
use crate::events::{HOOK_INTERACTION, cancellable};

mirror! {
    wire::Hand =>
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Hand {
        MainHand,
        OffHand,
    }
}

mirror! {
    wire::BlockTarget =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct BlockTarget {
        pub x: i32,
        pub y: i32,
        pub z: i32,
        /// `down`, `up`, `north`, `south`, `west` or `east`.
        pub face: String,
        pub block: String,
        pub inside: bool,
    }
}

mirror! {
    wire::EntityTarget =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct EntityTarget {
        pub id: i32,
        pub kind: String,
    }
}

mirror! {
    wire::UseBlockEvent =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct UseBlockEvent {
        pub target: BlockTarget,
        pub hand: Hand,
        pub item: Option<String>,
    }
}

mirror! {
    wire::PlaceBlockEvent =>
    /// `x, y, z` is where the block would go.
    #[derive(Debug, Clone, PartialEq)]
    pub struct PlaceBlockEvent {
        pub x: i32,
        pub y: i32,
        pub z: i32,
        pub face: String,
        pub hand: Hand,
        pub item: String,
    }
}

mirror! {
    wire::UseItemEvent =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct UseItemEvent {
        pub hand: Hand,
        pub item: Option<String>,
    }
}

mirror! {
    wire::UseEntityEvent =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct UseEntityEvent {
        pub target: EntityTarget,
        pub hand: Hand,
    }
}

pub struct AttackBlockCallback;
pub struct UseBlockCallback;
pub struct PlaceBlockCallback;
pub struct UseItemCallback;
pub struct AttackEntityCallback;
pub struct UseEntityCallback;

cancellable!(
    /// The player started breaking a block. Needs the `interaction` hook.
    AttackBlockCallback::event -> AttackBlock, Some(HOOK_INTERACTION),
    (target: &BlockTarget) -> ActionResult, observed (target: &BlockTarget)
);
cancellable!(
    /// The player used a block, with an item or an empty hand. Needs the
    /// `interaction` hook.
    UseBlockCallback::event -> UseBlock, Some(HOOK_INTERACTION),
    (event: &UseBlockEvent) -> ActionResult, observed (event: &UseBlockEvent)
);
cancellable!(
    /// The player is about to place a block. Needs the `interaction` hook.
    PlaceBlockCallback::event -> PlaceBlock, Some(HOOK_INTERACTION),
    (event: &PlaceBlockEvent) -> ActionResult, observed (event: &PlaceBlockEvent)
);
cancellable!(
    /// The player used the item in a hand. Needs the `interaction` hook.
    UseItemCallback::event -> UseItem, Some(HOOK_INTERACTION),
    (event: &UseItemEvent) -> ActionResult, observed (event: &UseItemEvent)
);
cancellable!(
    /// The player attacked an entity. Needs the `interaction` hook.
    AttackEntityCallback::event -> AttackEntity, Some(HOOK_INTERACTION),
    (target: &EntityTarget) -> ActionResult, observed (target: &EntityTarget)
);
cancellable!(
    /// The player used an entity. Needs the `interaction` hook.
    UseEntityCallback::event -> UseEntity, Some(HOOK_INTERACTION),
    (event: &UseEntityEvent) -> ActionResult, observed (event: &UseEntityEvent)
);

pub(crate) fn dispatch(call: InteractCall) -> ActionResult {
    let InteractCall {
        interaction,
        cancelled_by,
    } = call;
    let by = cancelled_by.as_deref();
    match interaction {
        Interaction::AttackBlock(target) => {
            let (event, target) = (AttackBlockCallback::event(), target.cross());
            by.map_or_else(
                || event.invoke(&target),
                |by| {
                    event.notify(&target, by);
                    ActionResult::Pass
                },
            )
        }
        Interaction::UseBlock(used) => {
            let (event, used) = (UseBlockCallback::event(), used.cross());
            by.map_or_else(
                || event.invoke(&used),
                |by| {
                    event.notify(&used, by);
                    ActionResult::Pass
                },
            )
        }
        Interaction::PlaceBlock(placed) => {
            let (event, placed) = (PlaceBlockCallback::event(), placed.cross());
            by.map_or_else(
                || event.invoke(&placed),
                |by| {
                    event.notify(&placed, by);
                    ActionResult::Pass
                },
            )
        }
        Interaction::UseItem(used) => {
            let (event, used) = (UseItemCallback::event(), used.cross());
            by.map_or_else(
                || event.invoke(&used),
                |by| {
                    event.notify(&used, by);
                    ActionResult::Pass
                },
            )
        }
        Interaction::AttackEntity(target) => {
            let (event, target) = (AttackEntityCallback::event(), target.cross());
            by.map_or_else(
                || event.invoke(&target),
                |by| {
                    event.notify(&target, by);
                    ActionResult::Pass
                },
            )
        }
        Interaction::UseEntity(used) => {
            let (event, used) = (UseEntityCallback::event(), used.cross());
            by.map_or_else(
                || event.invoke(&used),
                |by| {
                    event.notify(&used, by);
                    ActionResult::Pass
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::Identifier;
    use crate::events::{DEFAULT_PHASE, begin};

    const EARLY: Identifier = Identifier::new("demo", "early");

    fn stone() -> BlockTarget {
        BlockTarget {
            x: 1,
            y: 2,
            z: 3,
            face: "up".to_owned(),
            block: "minecraft:stone".to_owned(),
            inside: false,
        }
    }

    fn attack(cancelled_by: Option<&str>) -> InteractCall {
        InteractCall {
            interaction: Interaction::AttackBlock(stone().cross()),
            cancelled_by: cancelled_by.map(str::to_owned),
        }
    }

    #[test]
    fn listeners_run_in_phase_order_and_the_first_cancel_stops_the_rest() {
        begin("demo", &["interaction"], &[]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let event = AttackBlockCallback::event();
        for (phase, name, answer) in [
            (DEFAULT_PHASE, "late", ActionResult::Pass),
            (EARLY, "early", ActionResult::Pass),
            (DEFAULT_PHASE, "cancel", ActionResult::Consume),
            (DEFAULT_PHASE, "after", ActionResult::Fail),
        ] {
            let seen = Rc::clone(&seen);
            event.register_phase(phase, move |_| {
                seen.borrow_mut().push(name);
                answer
            });
        }
        event.add_phase_ordering(EARLY, DEFAULT_PHASE);
        assert_eq!(dispatch(attack(None)), ActionResult::Consume);
        assert_eq!(*seen.borrow(), ["early", "late", "cancel"]);
    }

    #[test]
    fn a_cancelled_event_reaches_only_the_cancelled_listeners_with_the_mods_id() {
        begin("demo", &["interaction"], &[]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let event = AttackBlockCallback::event();
        let decided = Rc::clone(&seen);
        event.register(move |_| {
            decided.borrow_mut().push("decided".to_owned());
            ActionResult::Pass
        });
        let told = Rc::clone(&seen);
        event.register_cancelled(move |target, by| {
            told.borrow_mut()
                .push(format!("told {by} {}", target.block));
        });
        assert_eq!(dispatch(attack(Some("guard"))), ActionResult::Pass);
        assert_eq!(*seen.borrow(), ["told guard minecraft:stone"]);
    }

    #[test]
    fn every_interaction_goes_to_its_own_event() {
        begin("demo", &["interaction"], &[]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = |name: &'static str| {
            let seen = Rc::clone(&seen);
            move || seen.borrow_mut().push(name)
        };
        let (a, b, c) = (log("use-block"), log("use-item"), log("use-entity"));
        UseBlockCallback::event().register(move |_| {
            a();
            ActionResult::Pass
        });
        UseItemCallback::event().register(move |_| {
            b();
            ActionResult::Success
        });
        UseEntityCallback::event().register(move |_| {
            c();
            ActionResult::Pass
        });
        let call = |interaction| InteractCall {
            interaction,
            cancelled_by: None,
        };
        let hand = Hand::MainHand;
        let target = EntityTarget {
            id: 7,
            kind: "minecraft:pig".to_owned(),
        };
        assert_eq!(
            dispatch(call(Interaction::UseBlock(
                UseBlockEvent {
                    target: stone(),
                    hand,
                    item: None
                }
                .cross()
            ))),
            ActionResult::Pass
        );
        assert_eq!(
            dispatch(call(Interaction::UseItem(
                UseItemEvent { hand, item: None }.cross()
            ))),
            ActionResult::Success
        );
        assert_eq!(
            dispatch(call(Interaction::UseEntity(
                UseEntityEvent { target, hand }.cross()
            ))),
            ActionResult::Pass
        );
        assert_eq!(*seen.borrow(), ["use-block", "use-item", "use-entity"]);
        assert_eq!(dispatch(attack(None)), ActionResult::Pass);
    }
}
