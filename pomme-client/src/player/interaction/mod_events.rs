//! What the mods with the `interaction` hook are told before a click acts, and
//! how their verdict ends it.

use pomme_item::ItemStackData;
use pomme_mods::{
    ActionResult, BlockTarget, EntityTarget, Hand, Hook, Interaction, ModHost, PlaceBlockEvent,
    UseBlockEvent, UseEntityEvent, UseItemEvent,
};
use pomme_registry::builtin::EntityKind;

use super::{BlockHitResult, EntityUse, InteractionHand, UseResult};
use crate::app::mod_host::namespaced;
use crate::position::BlockPos;
use crate::world::block::block_registry::BlockRegistry;
use crate::world::block::model::Direction;
use crate::world::chunk::ChunkStore;

/// The verdict of the mods on the interaction `build` makes, when they
/// cancel it. Nothing is built unless a mod wants interactions.
pub(super) fn cancelled(
    mods: &mut ModHost,
    build: impl FnOnce() -> Interaction,
) -> Option<ActionResult> {
    if !mods.wants(Hook::Interaction) {
        return None;
    }
    let outcome = mods.interact(&build());
    outcome.consumed().then_some(outcome.result)
}

/// How a cancelled click ends, as Fabric's callbacks end one: `Success`
/// swings the arm and `Consume` does not, and both count as handled.
pub(super) fn use_result(result: ActionResult) -> UseResult {
    match result {
        ActionResult::Pass => UseResult::Pass,
        ActionResult::Success => UseResult::Success { swing: true },
        ActionResult::Consume => UseResult::Success { swing: false },
        ActionResult::Fail => UseResult::Fail,
    }
}

pub(super) fn face_name(face: Direction) -> &'static str {
    match face {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

pub(super) fn hand(hand: InteractionHand) -> Hand {
    match hand {
        InteractionHand::MainHand => Hand::MainHand,
        InteractionHand::OffHand => Hand::OffHand,
    }
}

pub(super) fn item_id(stack: Option<&ItemStackData>) -> Option<String> {
    stack.map(|stack| stack.kind.to_str().to_owned())
}

pub(super) fn block_target(
    registry: &BlockRegistry,
    chunks: &ChunkStore,
    hit: BlockHitResult,
) -> BlockTarget {
    let BlockPos { x, y, z } = hit.block_pos;
    let state = chunks.get_block_state(x, y, z);
    BlockTarget {
        x,
        y,
        z,
        face: face_name(hit.face).to_owned(),
        block: namespaced(registry.block_state_data(state).id()),
        inside: hit.inside,
    }
}

pub(super) fn attack_block(
    registry: &BlockRegistry,
    chunks: &ChunkStore,
    hit: BlockHitResult,
) -> Interaction {
    Interaction::AttackBlock(block_target(registry, chunks, hit))
}

pub(super) fn use_block(
    registry: &BlockRegistry,
    chunks: &ChunkStore,
    hit: BlockHitResult,
    interaction_hand: InteractionHand,
    held: Option<&ItemStackData>,
) -> Interaction {
    Interaction::UseBlock(UseBlockEvent {
        target: block_target(registry, chunks, hit),
        hand: hand(interaction_hand),
        item: item_id(held),
    })
}

pub(super) fn place_block(
    pos: BlockPos,
    hit: BlockHitResult,
    interaction_hand: InteractionHand,
    held: &ItemStackData,
) -> Interaction {
    Interaction::PlaceBlock(PlaceBlockEvent {
        x: pos.x,
        y: pos.y,
        z: pos.z,
        face: face_name(hit.face).to_owned(),
        hand: hand(interaction_hand),
        item: held.kind.to_str().to_owned(),
    })
}

pub(super) fn use_item(interaction_hand: InteractionHand, held: &ItemStackData) -> Interaction {
    Interaction::UseItem(UseItemEvent {
        hand: hand(interaction_hand),
        item: item_id(Some(held)),
    })
}

/// The kind of the entity with `id`; a dragon's part has none of its own.
fn entity_kind(entity_use: EntityUse, id: i32) -> EntityKind {
    entity_use
        .entities
        .living
        .get(&id)
        .map(|entity| entity.entity_type)
        .or_else(|| entity_use.non_living.get(id).map(|entity| entity.kind))
        .unwrap_or(EntityKind::EnderDragon)
}

fn entity_target(entity_use: EntityUse, id: i32) -> EntityTarget {
    EntityTarget {
        id,
        kind: entity_kind(entity_use, id).to_str().to_owned(),
    }
}

pub(super) fn attack_entity(entity_use: EntityUse, id: i32) -> Interaction {
    Interaction::AttackEntity(entity_target(entity_use, id))
}

pub(super) fn use_entity(
    entity_use: EntityUse,
    id: i32,
    interaction_hand: InteractionHand,
) -> Interaction {
    Interaction::UseEntity(UseEntityEvent {
        target: entity_target(entity_use, id),
        hand: hand(interaction_hand),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_are_named_as_vanilla_names_directions() {
        let names: Vec<_> = Direction::VALUES.into_iter().map(face_name).collect();
        assert_eq!(names, ["down", "up", "north", "south", "west", "east"]);
    }

    #[test]
    fn a_cancelled_click_ends_as_fabric_ends_it() {
        assert_eq!(
            use_result(ActionResult::Success),
            UseResult::Success { swing: true }
        );
        assert_eq!(
            use_result(ActionResult::Consume),
            UseResult::Success { swing: false }
        );
        assert_eq!(use_result(ActionResult::Fail), UseResult::Fail);
    }

    #[test]
    fn a_block_target_names_the_block_with_its_namespace() {
        let registry = BlockRegistry::native();
        let chunks = ChunkStore::with_origin_chunk();
        let table = registry.block_state_table();
        let stone = table.state_with("bedrock", &[]).expect("bedrock");
        chunks.set_block_state(1, 64, 1, stone, table);
        let hit = BlockHitResult {
            block_pos: BlockPos::new(1, 64, 1),
            face: Direction::North,
            hit_point: glam::DVec3::new(1.5, 64.5, 1.0),
            inside: false,
        };
        assert_eq!(
            block_target(&registry, &chunks, hit),
            BlockTarget {
                x: 1,
                y: 64,
                z: 1,
                face: "north".to_owned(),
                block: "minecraft:bedrock".to_owned(),
                inside: false,
            }
        );
    }

    #[test]
    fn a_block_target_says_whether_the_ray_started_inside_the_shape() {
        let registry = BlockRegistry::native();
        let chunks = ChunkStore::with_origin_chunk();
        let hit = BlockHitResult {
            block_pos: BlockPos::new(1, 64, 1),
            face: Direction::Up,
            hit_point: glam::DVec3::new(1.5, 64.5, 1.5),
            inside: true,
        };
        assert!(block_target(&registry, &chunks, hit).inside);
    }

    #[test]
    fn a_held_item_is_named_by_its_registry_id_and_nothing_is_none() {
        let stack = ItemStackData::new(pomme_registry::builtin::ItemKind::Stick, 1);
        assert_eq!(item_id(Some(&stack)).as_deref(), Some("minecraft:stick"));
        assert_eq!(item_id(None), None);
    }

    #[test]
    fn nothing_is_built_or_asked_with_no_mods() {
        let mut mods = ModHost::default();
        let verdict = cancelled(&mut mods, || unreachable!("no mod wants interactions"));
        assert_eq!(verdict, None);
    }
}
