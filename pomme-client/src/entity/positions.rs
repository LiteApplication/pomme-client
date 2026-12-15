//! `EntityPositions` over the client's entity stores.

use std::collections::HashMap;

use glam::DVec3;
use pomme_registry::builtin::EntityKind;

use super::components::Position;
use super::non_living::NonLivingStore;
use super::{EntityStore, ItemEntityStore, LivingEntity};
use crate::player::tab_list::TabList;
use crate::player::{LocalPlayer, is_spectator};
use crate::world::level::{EntityPositions, NearbyPlayer};

/// The local player as the level's entity queries read it.
pub(crate) struct LocalPlayerState {
    pub id: i32,
    pub position: DVec3,
    pub delta_movement: DVec3,
    pub spectator: bool,
    pub scoping_eye: Option<DVec3>,
}

impl LocalPlayerState {
    /// `scoping` is `isScoping` with a first-person camera.
    pub fn new(player: &LocalPlayer, scoping: bool) -> Self {
        Self {
            id: player.entity_id,
            position: *player.position,
            delta_movement: *player.velocity,
            spectator: is_spectator(player.game_mode),
            scoping_eye: scoping.then(|| *player.eye_pos()),
        }
    }
}

pub(crate) struct ClientEntities<'a> {
    pub local: LocalPlayerState,
    pub living: &'a EntityStore,
    pub non_living: &'a NonLivingStore,
    pub items: &'a ItemEntityStore,
    pub tracked: &'a HashMap<i32, Position>,
    pub tab_list: &'a TabList,
}

impl ClientEntities<'_> {
    fn players(&self) -> impl Iterator<Item = NearbyPlayerAt> + '_ {
        let local = (!self.local.spectator).then_some(NearbyPlayerAt {
            position: self.local.position,
            delta_movement: self.local.delta_movement,
        });
        let remote = self
            .living
            .living
            .values()
            .filter(|entity| is_listed_player(entity, self.tab_list))
            .map(|entity| NearbyPlayerAt {
                position: *entity.position,
                delta_movement: entity.velocity,
            });
        local.into_iter().chain(remote)
    }
}

fn is_listed_player(entity: &LivingEntity, tab_list: &TabList) -> bool {
    entity.entity_type == EntityKind::Player && !tab_list.is_spectator(entity)
}

struct NearbyPlayerAt {
    position: DVec3,
    delta_movement: DVec3,
}

impl EntityPositions for ClientEntities<'_> {
    fn entity_position(&self, id: i32) -> Option<DVec3> {
        if id == self.local.id {
            return Some(self.local.position);
        }
        self.living
            .living
            .get(&id)
            .map(|entity| *entity.position)
            .or_else(|| self.non_living.get(id).map(|entity| *entity.position))
            .or_else(|| self.items.position(id))
            .or_else(|| self.tracked.get(&id).map(|position| **position))
    }

    fn nearest_player(&self, position: DVec3, range: f64) -> Option<NearbyPlayer> {
        let mut best: Option<(f64, NearbyPlayerAt)> = None;
        for player in self.players() {
            let distance = player.position.distance_squared(position);
            if distance < range * range
                && best.as_ref().is_none_or(|(nearest, _)| distance < *nearest)
            {
                best = Some((distance, player));
            }
        }
        best.map(|(_, player)| NearbyPlayer {
            y: player.position.y,
            delta_movement_y: player.delta_movement.y,
        })
    }

    fn scoping_eye_position(&self) -> Option<DVec3> {
        self.local.scoping_eye
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::entity::components::LookDirection;

    const LOCAL_ID: i32 = 1;

    struct Stores {
        living: EntityStore,
        non_living: NonLivingStore,
        items: ItemEntityStore,
        tracked: HashMap<i32, Position>,
        tab_list: TabList,
    }

    impl Stores {
        fn new() -> Self {
            Self {
                living: EntityStore::new(),
                non_living: NonLivingStore::new(),
                items: ItemEntityStore::new(),
                tracked: HashMap::new(),
                tab_list: TabList::new(),
            }
        }

        fn entities(&self, local: LocalPlayerState) -> ClientEntities<'_> {
            ClientEntities {
                local,
                living: &self.living,
                non_living: &self.non_living,
                items: &self.items,
                tracked: &self.tracked,
                tab_list: &self.tab_list,
            }
        }

        fn spawn_player(&mut self, id: i32, position: DVec3) {
            self.living.spawn_living(
                id,
                EntityKind::Player,
                Position::new(position.x, position.y, position.z),
                LookDirection::new(0.0, 0.0),
                Uuid::from_u128(id as u128),
            );
        }
    }

    fn local(position: DVec3) -> LocalPlayerState {
        LocalPlayerState {
            id: LOCAL_ID,
            position,
            delta_movement: DVec3::new(0.0, -0.5, 0.0),
            spectator: false,
            scoping_eye: None,
        }
    }

    #[test]
    fn each_store_resolves_its_entities() {
        let mut stores = Stores::new();
        stores.living.spawn_living(
            2,
            EntityKind::Pig,
            Position::new(1.0, 2.0, 3.0),
            LookDirection::new(0.0, 0.0),
            Uuid::nil(),
        );
        stores
            .items
            .spawn_item(3, Uuid::nil(), Position::new(4.0, 5.0, 6.0), DVec3::ZERO);
        stores.tracked.insert(4, Position::new(7.0, 8.0, 9.0));
        let entities = stores.entities(local(DVec3::new(-1.0, -2.0, -3.0)));
        assert_eq!(
            entities.entity_position(LOCAL_ID),
            Some(DVec3::new(-1.0, -2.0, -3.0))
        );
        assert_eq!(entities.entity_position(2), Some(DVec3::new(1.0, 2.0, 3.0)));
        assert_eq!(entities.entity_position(3), Some(DVec3::new(4.0, 5.0, 6.0)));
        assert_eq!(entities.entity_position(4), Some(DVec3::new(7.0, 8.0, 9.0)));
        assert_eq!(entities.entity_position(5), None);
    }

    #[test]
    fn nearest_player_is_strictly_within_range() {
        let mut stores = Stores::new();
        stores.spawn_player(2, DVec3::new(0.0, 1.0, 0.0));
        let entities = stores.entities(local(DVec3::new(10.0, 0.0, 0.0)));
        let found = entities.nearest_player(DVec3::ZERO, 2.0);
        assert_eq!(found.map(|player| player.y), Some(1.0));
        assert_eq!(entities.nearest_player(DVec3::ZERO, 1.0), None);
    }

    #[test]
    fn nearest_player_prefers_the_closer_and_reads_the_local_motion() {
        let mut stores = Stores::new();
        stores.spawn_player(2, DVec3::new(1.5, 4.0, 0.0));
        let entities = stores.entities(local(DVec3::new(0.5, 3.0, 0.0)));
        assert_eq!(
            entities.nearest_player(DVec3::new(0.0, 3.0, 0.0), 2.0),
            Some(NearbyPlayer {
                y: 3.0,
                delta_movement_y: -0.5
            })
        );
    }

    #[test]
    fn a_spectating_local_player_is_not_found() {
        let stores = Stores::new();
        let mut spectator = local(DVec3::ZERO);
        spectator.spectator = true;
        assert_eq!(
            stores.entities(spectator).nearest_player(DVec3::ZERO, 2.0),
            None
        );
    }

    #[test]
    fn scoping_eye_is_the_one_the_caller_resolved() {
        let stores = Stores::new();
        let mut scoping = local(DVec3::ZERO);
        scoping.scoping_eye = Some(DVec3::Y);
        assert_eq!(
            stores.entities(scoping).scoping_eye_position(),
            Some(DVec3::Y)
        );
    }
}
