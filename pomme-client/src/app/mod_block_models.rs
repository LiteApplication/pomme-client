//! The mods' blocks drawn by an animated model: each position holding a
//! cached value of such a block is posed from them.

use crate::position::BlockPos;
use crate::renderer::ModModelRender;
use crate::renderer::block_entity_model::mod_part_poses;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::world::block::BlockStateTable;
use crate::world::chunk::ChunkStore;

const VIEW_DISTANCE: f64 = 64.0;

/// The animated models within view, the ones the camera sees first, and how
/// many of those there are. `shown` says whether a position within a distance
/// is drawn at all, and then whether the camera sees it.
pub(crate) fn renders(
    chunks: &ChunkStore,
    table: BlockStateTable,
    eye: glam::DVec3,
    seconds: f64,
    shown: impl Fn(&BlockPos, f64) -> Option<bool>,
    light_at: impl Fn(&BlockPos) -> LightLevels,
) -> (Vec<ModModelRender>, usize) {
    if !table.has_cache() {
        return (Vec::new(), 0);
    }
    let mut renders: Vec<(bool, ModModelRender)> = chunks
        .cached_blocks_near(eye, VIEW_DISTANCE)
        .into_iter()
        .filter_map(|(pos, combination)| {
            let camera = shown(&pos, VIEW_DISTANCE)?;
            let state = chunks.get_block_state(pos.x, pos.y, pos.z);
            let block = table.entity_model(state)?;
            let (namespace, _) = block.name.split_once(':')?;
            Some((
                camera,
                ModModelRender {
                    pos,
                    model: format!("{namespace}:{}", block.model.model),
                    light: light_at(&pos),
                    poses: mod_part_poses(
                        &block.model.animations,
                        &block.cache.indices(combination),
                        seconds,
                    ),
                },
            ))
        })
        .collect();
    renders.sort_by_key(|&(camera, _)| !camera);
    let camera_len = renders.iter().filter(|&&(camera, _)| camera).count();
    (
        renders.into_iter().map(|(_, render)| render).collect(),
        camera_len,
    )
}
