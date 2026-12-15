use std::rc::Rc;

use super::super::resources::sprite_set::SpriteSet;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::util::random_source::RandomSource;

struct FixedSprites;

impl SpriteSet for FixedSprites {
    fn get(&self, _age: u32, _lifetime: u32) -> AtlasRegion {
        AtlasRegion::UNIT
    }

    fn get_random(&self, _random: &RandomSource) -> AtlasRegion {
        AtlasRegion::UNIT
    }

    fn first(&self) -> AtlasRegion {
        AtlasRegion::UNIT
    }
}

pub(super) fn fixed_sprites() -> Rc<dyn SpriteSet> {
    Rc::new(FixedSprites)
}
