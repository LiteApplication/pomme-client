//! Vanilla `PositionSource` with its block and entity implementations.

use glam::DVec3;

use crate::position::BlockPos;
use crate::world::level::LevelContext;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PositionSource {
    Block(BlockPos),
    Entity(EntityPositionSource),
}

impl PositionSource {
    pub(crate) fn get_position(&mut self, level: &LevelContext<'_>) -> Option<DVec3> {
        self.resolve(|id| level.get_entity_position(id))
    }

    fn resolve(&mut self, entity_position: impl FnOnce(i32) -> Option<DVec3>) -> Option<DVec3> {
        match self {
            Self::Block(pos) => Some(pos.center()),
            Self::Entity(source) => source.resolve(entity_position(source.id)),
        }
    }
}

/// An entity found once stays the source, as vanilla keeps the resolved
/// `Entity`: its last position outlives its removal from the level.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EntityPositionSource {
    id: i32,
    y_offset: f32,
    last_position: Option<DVec3>,
}

impl EntityPositionSource {
    pub(crate) fn new(id: i32, y_offset: f32) -> Self {
        Self {
            id,
            y_offset,
            last_position: None,
        }
    }

    fn resolve(&mut self, entity_position: Option<DVec3>) -> Option<DVec3> {
        self.last_position = entity_position.or(self.last_position);
        self.last_position
            .map(|position| position + DVec3::new(0.0, f64::from(self.y_offset), 0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_source_is_the_block_center() {
        let mut source = PositionSource::Block(BlockPos::new(-1, 64, 3));
        assert_eq!(source.resolve(|_| None), Some(DVec3::new(-0.5, 64.5, 3.5)));
    }

    #[test]
    fn unresolved_entity_has_no_position() {
        let mut source = PositionSource::Entity(EntityPositionSource::new(7, 0.5));
        assert_eq!(source.resolve(|_| None), None);
    }

    #[test]
    fn entity_position_adds_the_y_offset() {
        let mut source = PositionSource::Entity(EntityPositionSource::new(7, 0.5));
        assert_eq!(
            source.resolve(|id| (id == 7).then_some(DVec3::new(1.0, 2.0, 3.0))),
            Some(DVec3::new(1.0, 2.5, 3.0))
        );
    }

    #[test]
    fn removed_entity_keeps_its_last_position() {
        let mut source = PositionSource::Entity(EntityPositionSource::new(7, 0.0));
        source.resolve(|_| Some(DVec3::new(1.0, 2.0, 3.0)));
        assert_eq!(source.resolve(|_| None), Some(DVec3::new(1.0, 2.0, 3.0)));
        assert_eq!(
            source.resolve(|_| Some(DVec3::new(4.0, 5.0, 6.0))),
            Some(DVec3::new(4.0, 5.0, 6.0))
        );
    }
}
