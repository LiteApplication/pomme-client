use glam::Vec3;
use pomme_mods::{EntityModelDef, ModelAnimation, ModelAxis, ModelMotion};

use super::entity_model::{
    BakedEntityModel, EntityPart, FACE_ALL, FACE_NEG_X, FACE_POS_X, ModelConvention, ModelCube,
    PartAnim, bake_model, bake_model_y_up, generate_cube_vertices,
};
use crate::physics::movement::DEG_TO_RAD;
use crate::resources::{ResourceId, resource_id};

/// Shulker box, closed state. Matches vanilla `ShulkerModel`: a 16x12x16 lid
/// stacked on a 16x8x16 base, with the lid's bottom flush against the base's
/// top. Texture is 64x64 `entity/shulker/shulker_<color>.png`.
pub fn bake_shulker_box_model() -> BakedEntityModel {
    let base = EntityPart {
        name: "base".into(),
        offset: Vec3::new(0.0, 8.0, 0.0),
        default_rotation: Vec3::ZERO,
        cubes: vec![ModelCube {
            origin: Vec3::new(-8.0, 8.0, -8.0),
            size: Vec3::new(16.0, 8.0, 16.0),
            tex_offset: (0, 28),
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    let lid = EntityPart {
        name: "lid".into(),
        offset: Vec3::new(0.0, 24.0, 0.0),
        default_rotation: Vec3::ZERO,
        cubes: vec![ModelCube {
            origin: Vec3::new(-8.0, -16.0, -8.0),
            size: Vec3::new(16.0, 12.0, 16.0),
            tex_offset: (0, 0),
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    bake_model(vec![lid, base], 64, 64)
}

/// A model in the literal space vanilla's `ModelPart`s are written in: one
/// part per cube, at its `PartPose` offset and Y rotation. The caller's
/// matrix is the renderer's own, flips included.
fn bake_literal(
    parts: &[(&str, Vec3, f32, ModelCube)],
    tex: (u32, u32),
    faces: u8,
) -> BakedEntityModel {
    let mut vertices = Vec::new();
    let mut part_ranges = Vec::new();
    let mut baked = Vec::new();
    for (name, offset, y_rot, cube) in parts {
        let start = vertices.len() as u32;
        generate_cube_vertices(cube, tex.0, tex.1, faces, false, &mut vertices);
        part_ranges.push((start, vertices.len() as u32 - start));
        baked.push(EntityPart {
            name: (*name).into(),
            offset: *offset,
            default_rotation: Vec3::new(0.0, *y_rot, 0.0),
            cubes: Vec::new(),
            parent: None,
        });
    }
    BakedEntityModel::new(baked, vertices, part_ranges).with_convention(ModelConvention::BlockYUp)
}

fn cube(origin: [f32; 3], size: [f32; 3], tex_offset: (i32, i32)) -> ModelCube {
    ModelCube {
        origin: origin.into(),
        size: size.into(),
        tex_offset,
        deformation: 0.0,
        mirror: false,
    }
}

/// The 64x32 `entity/signs` textures.
const SIGN_TEXTURE: (u32, u32) = (64, 32);

/// `StandingSignRenderer.createSignLayer` as it was before 26.2, standing
/// then wall: the board, and a standing sign's stick.
pub fn bake_sign_models() -> Vec<BakedEntityModel> {
    let board = (
        "sign",
        Vec3::ZERO,
        0.0,
        cube([-12.0, -14.0, -1.0], [24.0, 12.0, 2.0], (0, 0)),
    );
    let stick = (
        "stick",
        Vec3::ZERO,
        0.0,
        cube([-1.0, -2.0, -1.0], [2.0, 14.0, 2.0], (0, 14)),
    );
    vec![
        bake_literal(&[board, stick], SIGN_TEXTURE, FACE_ALL),
        bake_literal(&[board], SIGN_TEXTURE, FACE_ALL),
    ]
}

/// `BannerModel.createBodyLayer` with `BannerFlagModel.createFlagLayer`,
/// standing then wall: the pole (standing only), the bar and the flag, on
/// the 64x64 `entity/banner/banner_base` texture.
pub fn bake_banner_models() -> [BakedEntityModel; 2] {
    let model = |standing: bool| {
        let (top, z) = if standing {
            (-44.0, -1.0)
        } else {
            (-20.5, 9.5)
        };
        let bar = (
            "bar",
            Vec3::ZERO,
            0.0,
            cube([-10.0, top, z], [20.0, 2.0, 2.0], (0, 42)),
        );
        let flag = (
            BANNER_FLAG,
            Vec3::new(0.0, top, if standing { 0.0 } else { 10.5 }),
            0.0,
            cube([-10.0, 0.0, -2.0], [20.0, 40.0, 1.0], (0, 0)),
        );
        let pole = (
            "pole",
            Vec3::ZERO,
            0.0,
            cube([-1.0, -42.0, -1.0], [2.0, 42.0, 2.0], (44, 0)),
        );
        let parts: &[_] = if standing {
            &[pole, bar, flag]
        } else {
            &[bar, flag]
        };
        bake_literal(parts, (64, 64), FACE_ALL)
    };
    [model(true), model(false)]
}

/// The conduit's models and their texture sizes, in [`ConduitPart`] order:
/// the shell, the cage, the wind (the whole 22-frame strip) and the eye.
pub fn bake_conduit_models() -> [BakedEntityModel; 4] {
    let part = |name, origin, size, deformation, tex: (u32, u32)| {
        let mut cube = cube(origin, size, (0, 0));
        cube.deformation = deformation;
        let mut model = bake_literal(&[(name, Vec3::ZERO, 0.0, cube)], tex, FACE_ALL);
        model.parts[0].cubes = vec![cube];
        model
    };
    [
        part("shell", [-3.0; 3], [6.0; 3], 0.0, (32, 16)),
        part("shell", [-4.0; 3], [8.0; 3], 0.0, (32, 16)),
        part("wind", [-8.0; 3], [16.0; 3], 0.0, CONDUIT_WIND_TEXTURE),
        part("eye", [-4.0, -4.0, 0.0], [8.0, 8.0, 0.0], 0.01, (16, 16)),
    ]
}

/// `entity/conduit/wind`: `frametime` ticks a 64x32 frame down its strip.
pub const CONDUIT_WIND_TEXTURE: (u32, u32) = (64, 704);
pub const CONDUIT_WIND_FRAMES: u32 = 22;
pub const CONDUIT_WIND_FRAME_HEIGHT: u32 = 32;
pub const CONDUIT_WIND_FRAME_TICKS: i64 = 3;

/// `BookModel.createBodyLayer` on the 64x32 `enchanting_table_book` texture:
/// the lids, seam, two page stacks and two flipping pages, in [`book_y_rots`]'s
/// order.
pub fn bake_book_model() -> BakedEntityModel {
    use std::f32::consts::FRAC_PI_2;

    let page = cube([0.0, -4.0, 0.0], [5.0, 8.0, 0.005], (24, 10));
    let parts = [
        (
            "left_lid",
            Vec3::new(0.0, 0.0, -1.0),
            0.0,
            cube([-6.0, -5.0, -0.005], [6.0, 10.0, 0.005], (0, 0)),
        ),
        (
            "right_lid",
            Vec3::new(0.0, 0.0, 1.0),
            0.0,
            cube([0.0, -5.0, -0.005], [6.0, 10.0, 0.005], (16, 0)),
        ),
        (
            "seam",
            Vec3::ZERO,
            FRAC_PI_2,
            cube([-1.0, -5.0, 0.0], [2.0, 10.0, 0.005], (12, 0)),
        ),
        (
            "left_pages",
            Vec3::ZERO,
            0.0,
            cube([0.0, -4.0, -0.99], [5.0, 8.0, 1.0], (0, 10)),
        ),
        (
            "right_pages",
            Vec3::ZERO,
            0.0,
            cube([0.0, -4.0, -0.01], [5.0, 8.0, 1.0], (12, 10)),
        ),
        ("flip_page1", Vec3::ZERO, 0.0, page),
        ("flip_page2", Vec3::ZERO, 0.0, page),
    ];
    bake_literal(&parts, (64, 32), FACE_ALL)
}

/// `BookModel.setupAnim`'s Y rotation of each part of [`bake_book_model`].
pub fn book_y_rots(openness: f32, page_flip1: f32, page_flip2: f32) -> [f32; 7] {
    use std::f32::consts::{FRAC_PI_2, PI};

    [
        PI + openness,
        -openness,
        FRAC_PI_2,
        openness,
        -openness,
        openness - openness * 2.0 * page_flip1,
        openness - openness * 2.0 * page_flip2,
    ]
}

/// `BookModel.State.forAnimation(0, 0.1, 0.9, 1.2)`, the book a lectern
/// holds, as `BookModel.setupAnim` poses it.
pub fn lectern_book_pose() -> PartAnim {
    const OPENNESS: f32 = 1.25 * 1.2;
    let y_rots = book_y_rots(OPENNESS, 0.1, 0.9);
    let page_x = Vec3::new(OPENNESS.sin(), 0.0, 0.0);
    PartAnim {
        rotation: y_rots
            .iter()
            .enumerate()
            .map(|(part, &y)| (part, Vec3::new(0.0, y, 0.0)))
            .collect(),
        translation: (3..7).map(|part| (part, page_x)).collect(),
        ..Default::default()
    }
}

/// `BannerFlagModel`'s waving part, the one the pattern layers draw over.
pub const BANNER_FLAG: &str = "flag";

/// `DecoratedPotRenderer`'s parts drawn in the base texture: the neck, then
/// the top and bottom planes.
pub const POT_BASE_PARTS: usize = 3;

/// A pot part's name, pivot, rotation, cubes, drawn faces and texture size.
type PotPart<'a> = (&'a str, [f32; 3], [f32; 3], &'a [ModelCube], u8, (u32, u32));

/// `DecoratedPotRenderer.createBaseLayer` (32x32) and `createSidesLayer`
/// (16x16) as one model: [`POT_BASE_PARTS`] parts, then the front, back, left
/// and right sides.
pub fn bake_decorated_pot_model() -> BakedEntityModel {
    use std::f32::consts::{FRAC_PI_2, PI};

    const NORTH: u8 = 1;
    let plane = |size: [f32; 3], tex_offset| cube([0.0; 3], size, tex_offset);
    let neck = [
        ModelCube {
            deformation: -0.1,
            ..cube([4.0, 17.0, 4.0], [8.0, 3.0, 8.0], (0, 0))
        },
        ModelCube {
            deformation: 0.2,
            ..cube([5.0, 20.0, 5.0], [6.0, 1.0, 6.0], (0, 5))
        },
    ];
    let top_bottom = plane([14.0, 0.0, 14.0], (-14, 13));
    let side = plane([14.0, 16.0, 0.0], (1, 0));
    let base = (32, 32);
    let sides = (16, 16);
    let layout: [PotPart; 7] = [
        (
            "neck",
            [0.0, 37.0, 16.0],
            [PI, 0.0, 0.0],
            &neck,
            FACE_ALL,
            base,
        ),
        (
            "top",
            [1.0, 16.0, 1.0],
            [0.0; 3],
            &[top_bottom],
            FACE_ALL,
            base,
        ),
        (
            "bottom",
            [1.0, 0.0, 1.0],
            [0.0; 3],
            &[top_bottom],
            FACE_ALL,
            base,
        ),
        (
            "front",
            [1.0, 16.0, 15.0],
            [PI, 0.0, 0.0],
            &[side],
            NORTH,
            sides,
        ),
        (
            "back",
            [15.0, 16.0, 1.0],
            [0.0, 0.0, PI],
            &[side],
            NORTH,
            sides,
        ),
        (
            "left",
            [1.0, 16.0, 1.0],
            [0.0, -FRAC_PI_2, PI],
            &[side],
            NORTH,
            sides,
        ),
        (
            "right",
            [15.0, 16.0, 15.0],
            [0.0, FRAC_PI_2, PI],
            &[side],
            NORTH,
            sides,
        ),
    ];
    let mut vertices = Vec::new();
    let mut part_ranges = Vec::new();
    let mut parts = Vec::new();
    for (name, offset, rotation, cubes, faces, tex) in layout {
        let start = vertices.len() as u32;
        for cube in cubes {
            generate_cube_vertices(cube, tex.0, tex.1, faces, false, &mut vertices);
        }
        part_ranges.push((start, vertices.len() as u32 - start));
        parts.push(EntityPart {
            name: name.into(),
            offset: Vec3::from(offset),
            default_rotation: Vec3::from(rotation),
            cubes: Vec::new(),
            parent: None,
        });
    }
    BakedEntityModel::new(parts, vertices, part_ranges).with_convention(ModelConvention::BlockYUp)
}

/// `HangingSignRenderer.createHangingSignLayer` as it was before 26.2:
/// ceiling, ceiling middle, then wall.
pub fn bake_hanging_sign_models() -> Vec<BakedEntityModel> {
    use std::f32::consts::FRAC_PI_4;

    let board = (
        "board",
        Vec3::ZERO,
        0.0,
        cube([-7.0, 0.0, -1.0], [14.0, 10.0, 2.0], (0, 12)),
    );
    let plank = (
        "plank",
        Vec3::ZERO,
        0.0,
        cube([-8.0, -6.0, -2.0], [16.0, 2.0, 4.0], (0, 0)),
    );
    let chain = |name, x: f32, y_rot: f32, u| {
        (
            name,
            Vec3::new(x, -6.0, 0.0),
            y_rot,
            cube([-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], (u, 6)),
        )
    };
    let chains = [
        chain("chainL1", -5.0, -FRAC_PI_4, 0),
        chain("chainL2", -5.0, FRAC_PI_4, 6),
        chain("chainR1", 5.0, -FRAC_PI_4, 0),
        chain("chainR2", 5.0, FRAC_PI_4, 6),
    ];
    let v_chains = (
        "vChains",
        Vec3::ZERO,
        0.0,
        cube([-6.0, -6.0, 0.0], [12.0, 6.0, 0.0], (14, 6)),
    );
    let with_chains = |first: &[_]| [first, &chains[..]].concat();
    vec![
        bake_literal(&with_chains(&[board]), SIGN_TEXTURE, FACE_ALL),
        bake_literal(&[board, v_chains], SIGN_TEXTURE, FACE_ALL),
        bake_literal(&with_chains(&[board, plank]), SIGN_TEXTURE, FACE_ALL),
    ]
}

/// One chest layer as parts [bottom, lid, lock], matching vanilla `ChestModel`
/// (single/double-left/double-right differ only in body/lock x extents and the
/// culled seam face). Texture 64x64; lid and lock pivot at offset (0, 9, 1).
/// Baked in literal y-up block space (`y_down: false`).
// TODO: full-bright; vanilla samples the lightmap at the block (pending
// lighting support in the entity pipeline).
fn bake_chest_layer(
    body_x0: f32,
    body_w: f32,
    lock_x0: f32,
    lock_w: f32,
    faces: u8,
) -> BakedEntityModel {
    let pivot = Vec3::new(0.0, 9.0, 1.0);
    bake_literal(
        &[
            (
                "bottom",
                Vec3::ZERO,
                0.0,
                cube([body_x0, 0.0, 1.0], [body_w, 10.0, 14.0], (0, 19)),
            ),
            (
                "lid",
                pivot,
                0.0,
                cube([body_x0, 0.0, 0.0], [body_w, 5.0, 14.0], (0, 0)),
            ),
            (
                "lock",
                pivot,
                0.0,
                cube([lock_x0, -2.0, 14.0], [lock_w, 4.0, 1.0], (0, 0)),
            ),
        ],
        (64, 64),
        faces,
    )
}

/// Chest models in variant order [single, double-left, double-right], from
/// vanilla `ChestModel::createSingleBodyLayer` / `createDoubleBodyLeftLayer` /
/// `createDoubleBodyRightLayer`.
// TODO: copper chest variants (26.2) are not rendered yet.
pub fn bake_chest_models() -> Vec<BakedEntityModel> {
    vec![
        bake_chest_layer(1.0, 14.0, 7.0, 2.0, FACE_ALL),
        bake_chest_layer(0.0, 15.0, 0.0, 1.0, FACE_ALL & !FACE_NEG_X),
        bake_chest_layer(1.0, 15.0, 15.0, 1.0, FACE_ALL & !FACE_POS_X),
    ]
}

/// The skull and head kinds, vanilla `SkullBlock.Types`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkullKind {
    Skeleton,
    WitherSkeleton,
    Player,
    Zombie,
    Creeper,
    Piglin,
    Dragon,
}

impl SkullKind {
    pub const ALL: [Self; 7] = [
        Self::Skeleton,
        Self::WitherSkeleton,
        Self::Player,
        Self::Zombie,
        Self::Creeper,
        Self::Piglin,
        Self::Dragon,
    ];

    /// The item, and the block's name: `<stem>_skull` or `<stem>_head`.
    pub fn item_name(self) -> &'static str {
        match self {
            Self::Skeleton => "skeleton_skull",
            Self::WitherSkeleton => "wither_skeleton_skull",
            Self::Player => "player_head",
            Self::Zombie => "zombie_head",
            Self::Creeper => "creeper_head",
            Self::Piglin => "piglin_head",
            Self::Dragon => "dragon_head",
        }
    }

    /// The kind of a skull block and whether it is the wall one
    /// (`<stem>_wall_skull`).
    pub fn from_block(name: &str) -> Option<(Self, bool)> {
        Self::ALL.into_iter().find_map(|kind| {
            let item = kind.item_name();
            let (stem, suffix) = item.split_at(item.rfind('_')?);
            if name == item {
                return Some((kind, false));
            }
            let wall = name.strip_prefix(stem)?.strip_suffix(suffix)?;
            (wall == "_wall").then_some((kind, true))
        })
    }

    /// The position in [`Self::ALL`].
    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|&kind| kind == self).unwrap_or(0) as u32
    }

    /// The default texture (`SkullBlockRenderer.SKIN_BY_TYPE`; the player's
    /// is `DefaultPlayerSkin`'s wide Steve).
    pub const fn texture(self) -> ResourceId {
        match self {
            Self::Skeleton => resource_id!("minecraft:textures/entity/skeleton/skeleton.png"),
            Self::WitherSkeleton => {
                resource_id!("minecraft:textures/entity/skeleton/wither_skeleton.png")
            }
            Self::Player => resource_id!("minecraft:textures/entity/player/wide/steve.png"),
            Self::Zombie => resource_id!("minecraft:textures/entity/zombie/zombie.png"),
            Self::Creeper => resource_id!("minecraft:textures/entity/creeper/creeper.png"),
            Self::Piglin => resource_id!("minecraft:textures/entity/piglin/piglin.png"),
            Self::Dragon => resource_id!("minecraft:textures/entity/enderdragon/dragon.png"),
        }
    }

    /// The model layer's texture size.
    pub fn texture_size(self) -> (u32, u32) {
        match self {
            // `createMobHeadLayer`.
            Self::Skeleton | Self::WitherSkeleton | Self::Creeper => (64, 32),
            Self::Player | Self::Zombie | Self::Piglin => (64, 64),
            Self::Dragon => (256, 256),
        }
    }
}

/// Vanilla `ShieldModel.createLayer`: the plate and its handle, on a 64x64
/// texture, in the skull's literal y-up model space.
pub fn bake_shield_model() -> BakedEntityModel {
    let part = |name: &str, origin: [f32; 3], size: [f32; 3], tex_offset| EntityPart {
        name: name.into(),
        offset: Vec3::ZERO,
        default_rotation: Vec3::ZERO,
        cubes: vec![ModelCube {
            origin: Vec3::from(origin),
            size: Vec3::from(size),
            tex_offset,
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    bake_model(
        vec![
            part("plate", [-6.0, -11.0, -2.0], [12.0, 22.0, 1.0], (0, 0)),
            part("handle", [-1.0, -3.0, -1.0], [2.0, 6.0, 6.0], (26, 0)),
        ],
        64,
        64,
    )
    .with_convention(ModelConvention::BlockYUp)
}

/// The part `name`'s index in `model`.
fn part_named(model: &BakedEntityModel, name: &str) -> Option<usize> {
    model.parts.iter().position(|part| part.name == name)
}

/// `DragonHeadModel.setupAnim`'s jaw and `PiglinHeadModel.setupAnim`'s
/// ears at `animation_pos`; the other skulls don't move.
pub fn skull_pose(model: &BakedEntityModel, animation_pos: f32) -> PartAnim {
    let wave = animation_pos * std::f32::consts::PI * 0.2;
    let mut rotation = Vec::new();
    if let Some(jaw) = part_named(model, "jaw") {
        rotation.push((
            jaw,
            Vec3::new(((f64::from(wave).sin() + 1.0) as f32) * 0.2, 0.0, 0.0),
        ));
    }
    if let Some(ear) = part_named(model, "left_ear") {
        let z = (-((f64::from(wave * 1.2).cos()) + 2.5)) as f32 * 0.2;
        rotation.push((ear, Vec3::new(0.0, 0.0, z)));
    }
    if let Some(ear) = part_named(model, "right_ear") {
        let z = ((f64::from(wave).cos() + 2.5) as f32) * 0.2;
        rotation.push((ear, Vec3::new(0.0, 0.0, z)));
    }
    PartAnim {
        rotation,
        ..Default::default()
    }
}

/// Vanilla `SkullBlockRenderer.createModel`'s model for `kind`, posed as
/// `setupAnim` leaves it at `animationPos` 0 (the item's), in literal y-up
/// model space.
pub fn bake_skull_model(kind: SkullKind) -> BakedEntityModel {
    let cube = |origin: [f32; 3], size: [f32; 3], tex_offset: (i32, i32)| ModelCube {
        origin: Vec3::from(origin),
        size: Vec3::from(size),
        tex_offset,
        deformation: 0.0,
        mirror: false,
    };
    let part = |name: &str, offset: [f32; 3], rotation: [f32; 3], cubes, parent| EntityPart {
        name: name.into(),
        offset: Vec3::from(offset),
        default_rotation: Vec3::from(rotation),
        cubes,
        parent,
    };
    // `SkullModel.createHeadModel`.
    let skull_head = || cube([-4.0, -8.0, -4.0], [8.0; 3], (0, 0));
    let (parts, head_scale) = match kind {
        SkullKind::Skeleton | SkullKind::WitherSkeleton | SkullKind::Creeper => (
            vec![part("head", [0.0; 3], [0.0; 3], vec![skull_head()], None)],
            1.0,
        ),
        // `createHumanoidHeadLayer`: the head and its 0.25-inflated hat.
        SkullKind::Player | SkullKind::Zombie => {
            let hat = ModelCube {
                tex_offset: (32, 0),
                deformation: 0.25,
                ..skull_head()
            };
            (
                vec![part(
                    "head",
                    [0.0; 3],
                    [0.0; 3],
                    vec![skull_head(), hat],
                    None,
                )],
                1.0,
            )
        }
        // `PiglinHeadModel.createHeadModel` (`AbstractPiglinModel.addHead`);
        // `setupAnim` sets the ears' z rotation to ∓(cos 0 + 2.5) * 0.2.
        SkullKind::Piglin => (
            vec![
                part(
                    "head",
                    [0.0; 3],
                    [0.0; 3],
                    vec![
                        cube([-5.0, -8.0, -4.0], [10.0, 8.0, 8.0], (0, 0)),
                        cube([-2.0, -4.0, -5.0], [4.0, 4.0, 1.0], (31, 1)),
                        cube([2.0, -2.0, -5.0], [1.0, 2.0, 1.0], (2, 4)),
                        cube([-3.0, -2.0, -5.0], [1.0, 2.0, 1.0], (2, 0)),
                    ],
                    None,
                ),
                part(
                    "left_ear",
                    [4.5, -6.0, 0.0],
                    [0.0, 0.0, -0.7],
                    vec![cube([0.0, 0.0, -2.0], [1.0, 5.0, 4.0], (51, 6))],
                    Some(0),
                ),
                part(
                    "right_ear",
                    [-4.5, -6.0, 0.0],
                    [0.0, 0.0, 0.7],
                    vec![cube([-1.0, 0.0, -2.0], [1.0, 5.0, 4.0], (39, 6))],
                    Some(0),
                ),
            ],
            1.0,
        ),
        // `DragonHeadModel.createHeadLayer`; `setupAnim` opens the jaw to
        // (sin 0 + 1) * 0.2.
        SkullKind::Dragon => {
            let mirrored = |c: ModelCube| ModelCube { mirror: true, ..c };
            (
                vec![
                    part(
                        "head",
                        [0.0, -7.986666, 0.0],
                        [0.0; 3],
                        vec![
                            cube([-6.0, -1.0, -24.0], [12.0, 5.0, 16.0], (176, 44)),
                            cube([-8.0, -8.0, -10.0], [16.0; 3], (112, 30)),
                            mirrored(cube([-5.0, -12.0, -4.0], [2.0, 4.0, 6.0], (0, 0))),
                            mirrored(cube([-5.0, -3.0, -22.0], [2.0, 2.0, 4.0], (112, 0))),
                            cube([3.0, -12.0, -4.0], [2.0, 4.0, 6.0], (0, 0)),
                            cube([3.0, -3.0, -22.0], [2.0, 2.0, 4.0], (112, 0)),
                        ],
                        None,
                    ),
                    part(
                        "jaw",
                        [0.0, 4.0, -8.0],
                        [0.2, 0.0, 0.0],
                        vec![cube([-6.0, 0.0, -16.0], [12.0, 4.0, 16.0], (176, 65))],
                        Some(0),
                    ),
                ],
                0.75,
            )
        }
    };

    let (tex_w, tex_h) = kind.texture_size();
    let mut model = bake_model_y_up(parts, tex_w, tex_h);
    // `PartPose.scaled(0.75)` on the dragon's head.
    model.part_scales[0] = head_scale;
    model
}

/// A part of a mod's model posed by its block's cached values.
#[derive(Clone, Debug, PartialEq)]
pub struct ModPartPose {
    pub part: String,
    /// Added to the part's rest rotation, in radians.
    pub rotation: Vec3,
    /// Added to the part's pivot, in pixels.
    pub translation: Vec3,
}

/// The model of a mod's entity model file: a part each, at its pivot and rest
/// rotation, in the block's literal y-up space.
pub fn bake_mod_model(def: &EntityModelDef) -> BakedEntityModel {
    let [width, height] = def.texture_size;
    let mut vertices = Vec::new();
    let mut part_ranges = Vec::new();
    let mut parts = Vec::new();
    for part in &def.parts {
        let start = vertices.len() as u32;
        for cube in &part.cubes {
            let cube = ModelCube {
                origin: cube.origin.into(),
                size: cube.size.into(),
                tex_offset: (cube.uv[0], cube.uv[1]),
                deformation: 0.0,
                mirror: cube.mirror,
            };
            generate_cube_vertices(&cube, width, height, FACE_ALL, false, &mut vertices);
        }
        part_ranges.push((start, vertices.len() as u32 - start));
        parts.push(EntityPart {
            name: part.name.clone(),
            offset: part.pivot.into(),
            default_rotation: Vec3::from(part.rotation) * DEG_TO_RAD,
            cubes: Vec::new(),
            parent: None,
        });
    }
    BakedEntityModel::new(parts, vertices, part_ranges).with_convention(ModelConvention::BlockYUp)
}

/// How the animations of a block's model pose its parts for a position's
/// cached values (`indices`, one per field) `seconds` into the world.
pub fn mod_part_poses(
    animations: &[ModelAnimation],
    indices: &[u32],
    seconds: f64,
) -> Vec<ModPartPose> {
    let mut poses: Vec<ModPartPose> = Vec::new();
    for animation in animations {
        let value = indices.get(animation.field_index).copied().unwrap_or(0) as f32;
        let amount = animation.per_value * value;
        let mut push = |rotation: f32, translation: f32| {
            let along = |amount: f32| match animation.axis {
                ModelAxis::X => Vec3::new(amount, 0.0, 0.0),
                ModelAxis::Y => Vec3::new(0.0, amount, 0.0),
                ModelAxis::Z => Vec3::new(0.0, 0.0, amount),
            };
            let slot = match poses.iter().position(|pose| pose.part == animation.part) {
                Some(slot) => slot,
                None => {
                    poses.push(ModPartPose {
                        part: animation.part.clone(),
                        rotation: Vec3::ZERO,
                        translation: Vec3::ZERO,
                    });
                    poses.len() - 1
                }
            };
            poses[slot].rotation += along(rotation * DEG_TO_RAD);
            poses[slot].translation += along(translation);
        };
        match animation.motion {
            ModelMotion::Angle => push(amount, 0.0),
            ModelMotion::Spin => push((f64::from(amount) * seconds % 360.0) as f32, 0.0),
            ModelMotion::Offset => push(0.0, amount),
        }
    }
    poses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_is_seven_parts_posed_by_its_y_rotations() {
        let model = bake_book_model();
        assert_eq!(model.parts.len(), 7);
        let pose = lectern_book_pose();
        assert_eq!(pose.rotation.len(), 7);
        assert_eq!(pose.translation.len(), 4);
        let left_pages = pose.rotation[3].1.y;
        assert!((left_pages - 1.5).abs() < 1e-6);
        assert!((pose.translation[0].1.x - 1.5f32.sin()).abs() < 1e-6);
    }

    #[test]
    fn a_decorated_pot_is_its_base_then_four_one_face_sides() {
        let model = bake_decorated_pot_model();
        let names: Vec<_> = model.parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(
            names,
            ["neck", "top", "bottom", "front", "back", "left", "right"]
        );
        let counts: Vec<_> = model.part_ranges.iter().map(|&(_, count)| count).collect();
        // Two boxes of six faces; each plane's six faces, one split where the
        // texture wraps; one face for each side.
        assert_eq!(counts, [72, 42, 42, 6, 6, 6, 6]);
    }

    #[test]
    fn the_conduit_has_a_part_for_each_of_its_models() {
        let [shell, cage, wind, eye] = bake_conduit_models();
        assert!(shell.parts[0].cubes.len() == 1);
        for model in [&shell, &cage, &wind, &eye] {
            assert_eq!(model.part_ranges.len(), 1);
            assert!(model.part_ranges[0].1 > 0);
        }
        assert_eq!(shell.part_ranges[0].1, wind.part_ranges[0].1);
    }

    fn gear() -> EntityModelDef {
        EntityModelDef::parse(
            r#"{"texture":"textures/entity/gear.png","texture_size":[64,64],"parts":[
            {"name":"base","cubes":[{"origin":[2,0,2],"size":[12,2,12],"uv":[0,0]}]},
            {"name":"gear","pivot":[8,8,8],"rotation":[0,90,0],
             "cubes":[{"origin":[-4,-4,-1],"size":[8,8,2],"uv":[0,14]}]}]}"#,
        )
        .unwrap()
    }

    fn animation(motion: ModelMotion, axis: ModelAxis, per_value: f32) -> ModelAnimation {
        ModelAnimation {
            part: "gear".into(),
            motion,
            axis,
            field: "speed".into(),
            field_index: 1,
            per_value,
        }
    }

    #[test]
    fn a_mod_model_is_a_part_per_declared_part() {
        let model = bake_mod_model(&gear());
        let names: Vec<_> = model.parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(names, ["base", "gear"]);
        assert_eq!(model.part_ranges, [(0, 36), (36, 36)]);
        assert_eq!(model.parts[1].offset, Vec3::splat(8.0));
        assert!((model.parts[1].default_rotation.y - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!(model.convention == ModelConvention::BlockYUp);
    }

    #[test]
    fn cached_values_pose_the_parts_of_a_mod_model() {
        let animations = [
            animation(ModelMotion::Angle, ModelAxis::X, 10.0),
            animation(ModelMotion::Spin, ModelAxis::Y, 90.0),
            animation(ModelMotion::Offset, ModelAxis::Z, 2.0),
        ];
        let poses = mod_part_poses(&animations, &[1, 3], 2.0);
        assert_eq!(poses.len(), 1);
        let pose = &poses[0];
        assert!((pose.rotation.x - 30.0 * DEG_TO_RAD).abs() < 1e-6);
        // 90 degrees per second per step, three steps, two seconds, wrapped.
        assert!((pose.rotation.y - 180.0 * DEG_TO_RAD).abs() < 1e-5);
        assert_eq!(pose.translation, Vec3::new(0.0, 0.0, 6.0));
        let still = mod_part_poses(&animations, &[0, 0], 5.0);
        assert_eq!(still[0].rotation, Vec3::ZERO);
    }
}
