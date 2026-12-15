//! Block files: `blocks/<name>.json` in a mod package, one block each.

use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use thiserror::Error;

pub const BLOCKS_DIR: &str = "blocks";
pub const MAX_BLOCK_FILE_BYTES: u64 = 256 << 10;
pub const MAX_BLOCKS: usize = 1024;
const MAX_STATES: u64 = 1 << 16;
const MAX_ANIMATIONS: usize = 32;
const MAX_DROPS: usize = 8;
const MAX_DROP_COUNT: u32 = 64;
const MAX_ANIMATION_STEP: f32 = 1000.0;
const MAX_LIGHT: u8 = 15;
const SHAPE_RANGE: std::ops::RangeInclusive<f64> = -16.0..=32.0;
const PIXELS_PER_BLOCK: f64 = 16.0;

/// A block's states along one property, in the order the server numbers them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockProperty {
    pub name: String,
    pub values: Vec<String>,
}

/// What a piston does to the block.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushReaction {
    #[default]
    Normal,
    Destroy,
    Block,
    Ignore,
    PushOnly,
}

/// The most fields one block's cache may declare.
pub const MAX_CACHE_FIELDS: usize = 8;
/// The most value combinations one block's cache may have: the model variants
/// are built for every combination of every state.
pub const MAX_CACHE_COMBINATIONS: u32 = 4096;

/// Which biome colour a block's model layer 0 takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockTint {
    Grass,
    Foliage,
    DryFoliage,
    Water,
}

impl BlockTint {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Grass => "grass",
            Self::Foliage => "foliage",
            Self::DryFoliage => "dry_foliage",
            Self::Water => "water",
        }
    }
}

/// The type of one cached value; the mesher reads it as a number of
/// `cardinality` possible values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheType {
    Bool,
    U8 { max: u8 },
    U16 { max: u16 },
    Enum(Vec<String>),
}

impl CacheType {
    fn cardinality(&self) -> u32 {
        match self {
            Self::Bool => 2,
            Self::U8 { max } => u32::from(*max) + 1,
            Self::U16 { max } => u32::from(*max) + 1,
            Self::Enum(values) => values.len() as u32,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::U8 { .. } => "u8",
            Self::U16 { .. } => "u16",
            Self::Enum(_) => "enum",
        }
    }

    fn index_of(&self, value: &CacheValue) -> Option<u32> {
        match (self, value) {
            (Self::Bool, CacheValue::Flag(flag)) => Some(u32::from(*flag)),
            (Self::U8 { .. } | Self::U16 { .. }, CacheValue::Number(number)) => {
                (*number < self.cardinality()).then_some(*number)
            }
            (Self::Enum(values), CacheValue::Choice(choice)) => values
                .iter()
                .position(|value| value == choice)
                .map(|i| i as u32),
            _ => None,
        }
    }

    fn index_of_text(&self, text: &str) -> Option<u32> {
        let index = match self {
            Self::Bool => match text {
                "true" => 1,
                "false" => 0,
                _ => return None,
            },
            Self::U8 { .. } | Self::U16 { .. } => text.parse().ok()?,
            Self::Enum(values) => values.iter().position(|value| value == text)? as u32,
        };
        (index < self.cardinality()).then_some(index)
    }

    fn text(&self, index: u32) -> String {
        match self {
            Self::Bool => (index == 1).to_string(),
            Self::U8 { .. } | Self::U16 { .. } => index.to_string(),
            Self::Enum(values) => values[index as usize].clone(),
        }
    }
}

/// A value a mod computes for one cache field.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "host",
    derive(
        wasmtime::component::ComponentType,
        wasmtime::component::Lift,
        wasmtime::component::Lower
    ),
    component(variant)
)]
pub enum CacheValue {
    #[cfg_attr(feature = "host", component(name = "flag"))]
    Flag(bool),
    #[cfg_attr(feature = "host", component(name = "number"))]
    Number(u32),
    #[cfg_attr(feature = "host", component(name = "choice"))]
    Choice(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheField {
    pub name: String,
    pub ty: CacheType,
    /// The index of the value a position has until the mod computes it.
    pub default: u32,
}

/// What makes a position's cache stale besides its own block changing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Invalidation {
    Neighbour,
    BlockEntity,
}

/// The values the mesher reads for a block, declared in its file. A position
/// holds one combination of them, numbered with the first field most
/// significant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockCache {
    pub fields: Vec<CacheField>,
    pub invalidate_on: Vec<Invalidation>,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CacheError {
    #[error("the block declares {expected} cached values, the mod returned {got}")]
    Count { expected: usize, got: usize },
    #[error("{value:?} is not a valid {ty} for the cached value {field:?}")]
    Value {
        field: String,
        ty: &'static str,
        value: CacheValue,
    },
}

impl BlockCache {
    /// How many different value combinations a position can hold.
    #[must_use]
    pub fn combinations(&self) -> u32 {
        self.fields.iter().map(|f| f.ty.cardinality()).product()
    }

    /// The combination a position has before the mod computes it.
    #[must_use]
    pub fn default_combination(&self) -> u32 {
        self.fields
            .iter()
            .fold(0, |combo, f| combo * f.ty.cardinality() + f.default)
    }

    /// The combination of `values`, one per field in declaration order.
    pub fn encode(&self, values: &[CacheValue]) -> Result<u32, CacheError> {
        if values.len() != self.fields.len() {
            return Err(CacheError::Count {
                expected: self.fields.len(),
                got: values.len(),
            });
        }
        self.fields
            .iter()
            .zip(values)
            .try_fold(0u32, |combo, (field, value)| {
                let index = field.ty.index_of(value).ok_or_else(|| CacheError::Value {
                    field: field.name.clone(),
                    ty: field.ty.label(),
                    value: value.clone(),
                })?;
                Ok(combo * field.ty.cardinality() + index)
            })
    }

    /// The combination that has the given fields at the given values, written
    /// the way `properties` writes them, and every other field at its default.
    pub fn combination_of<'a>(
        &self,
        texts: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<u32, String> {
        let mut indices: Vec<u32> = self.fields.iter().map(|field| field.default).collect();
        for (name, text) in texts {
            let (slot, field) = self
                .fields
                .iter()
                .enumerate()
                .find(|(_, field)| field.name == name)
                .ok_or_else(|| format!("no cached value {name:?}"))?;
            indices[slot] = field
                .ty
                .index_of_text(text)
                .ok_or_else(|| format!("{text:?} is not a {} for {name:?}", field.ty.label()))?;
        }
        Ok(self
            .fields
            .iter()
            .zip(indices)
            .fold(0, |combo, (field, index)| {
                combo * field.ty.cardinality() + index
            }))
    }

    /// Each field's name and value as text, the way a blockstate file matches
    /// them: `true`, `12`, an enum value.
    #[must_use]
    pub fn properties(&self, combination: u32) -> Vec<(&str, String)> {
        let mut rest = combination;
        let mut texts: Vec<(&str, String)> = self
            .fields
            .iter()
            .rev()
            .map(|field| {
                let cardinality = field.ty.cardinality();
                let index = rest % cardinality;
                rest /= cardinality;
                (field.name.as_str(), field.ty.text(index))
            })
            .collect();
        texts.reverse();
        texts
    }

    /// Each field's value as a number: a flag is 0 or 1, an enum its position
    /// in the declared values.
    #[must_use]
    pub fn indices(&self, combination: u32) -> Vec<u32> {
        let mut rest = combination;
        let mut indices: Vec<u32> = self
            .fields
            .iter()
            .rev()
            .map(|field| {
                let cardinality = field.ty.cardinality();
                let index = rest % cardinality;
                rest /= cardinality;
                index
            })
            .collect();
        indices.reverse();
        indices
    }

    #[must_use]
    pub fn invalidates_on(&self, cause: Invalidation) -> bool {
        self.invalidate_on.contains(&cause)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelAxis {
    X,
    Y,
    Z,
}

/// How a cached value moves a part of a block's model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelMotion {
    /// The part turns by `per_value` degrees for each step of the value.
    Angle,
    /// The part turns by `per_value` degrees per second for each step of the
    /// value.
    Spin,
    /// The part moves by `per_value` pixels along the axis for each step of
    /// the value.
    Offset,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelAnimation {
    pub part: String,
    pub motion: ModelMotion,
    pub axis: ModelAxis,
    /// The cached value that drives the part, and its place among the cache's
    /// fields.
    pub field: String,
    pub field_index: usize,
    pub per_value: f32,
}

/// A block drawn by an animated model from an entity model file instead of
/// a block model.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockEntityModel {
    /// The model file's name under `assets/<mod id>/entity_models/`, without
    /// `.json`.
    pub model: String,
    pub animations: Vec<ModelAnimation>,
}

/// An item a block drops when it is broken: `count` of it, or a number from
/// `min` to `max` of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDrop {
    /// A `namespace:path` item, or a bare name for an item of the same mod.
    pub item: String,
    pub min: u32,
    pub max: u32,
}

/// A collision, outline and light for the states whose properties, or cached
/// values, match `when`.
#[derive(Debug, Clone, PartialEq)]
pub struct StateShape {
    /// Property and value pairs, all of which a state must have.
    pub when: Vec<(String, String)>,
    pub collision: Option<Vec<ShapeBox>>,
    pub outline: Option<Vec<ShapeBox>>,
    /// The light the matching states give off, over the block's.
    pub light: Option<u8>,
    /// How much light the matching states take, over the block's.
    pub light_dampening: Option<u8>,
}

/// A box of a collision or outline shape in block units: `[min_x, min_y,
/// min_z, max_x, max_y, max_z]`.
pub type ShapeBox = [f64; 6];

/// Sound events a block makes in place of the ones of its `sounds` block;
/// an empty event is silent.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundEvents {
    pub volume: Option<f32>,
    pub pitch: Option<f32>,
    #[serde(rename = "break")]
    pub break_event: Option<String>,
    #[serde(rename = "step")]
    pub step_event: Option<String>,
    #[serde(rename = "place")]
    pub place_event: Option<String>,
    #[serde(rename = "hit")]
    pub hit_event: Option<String>,
    #[serde(rename = "fall")]
    pub fall_event: Option<String>,
}

impl SoundEvents {
    fn check(&self) -> Result<(), BlockError> {
        let events = [
            ("break sound", &self.break_event),
            ("step sound", &self.step_event),
            ("place sound", &self.place_event),
            ("hit sound", &self.hit_event),
            ("fall sound", &self.fall_event),
        ];
        for (what, event) in events {
            match event {
                Some(id) if !id.is_empty() && !is_resource_id(id) => {
                    return Err(BlockError::InvalidResource {
                        what,
                        id: id.clone(),
                    });
                }
                _ => {}
            }
        }
        for (what, value) in [("volume", self.volume), ("pitch", self.pitch)] {
            if let Some(value) = value.filter(|value| !value.is_finite() || *value <= 0.0) {
                return Err(BlockError::InvalidSoundLevel { what, value });
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockDef {
    /// The block's name inside the mod, `copper_pipe`.
    pub id: String,
    pub hardness: f32,
    pub requires_correct_tool: bool,
    pub light: u8,
    pub light_dampening: Option<u8>,
    pub occludes: Option<bool>,
    /// The model of the block's only variant, when it has no blockstate file.
    pub model: Option<String>,
    pub properties: Vec<BlockProperty>,
    /// The vanilla block whose sounds the block makes.
    pub sounds: Option<String>,
    /// Sound events of the mod's own, over the ones of `sounds`.
    pub sound_events: Option<SoundEvents>,
    /// Block tags the block is in on this client, `minecraft:climbable`.
    pub tags: Vec<String>,
    /// `None` is a full cube, an empty list is no collision.
    pub collision: Option<Vec<ShapeBox>>,
    /// `None` is the collision shape.
    pub outline: Option<Vec<ShapeBox>>,
    pub push_reaction: PushReaction,
    /// Shapes of the states that differ from the block's own; the first rule
    /// a state matches gives its collision and outline.
    pub shapes: Vec<StateShape>,
    pub tint: Option<BlockTint>,
    pub cache: Option<BlockCache>,
    /// The animated model that draws the block, driven by its cached values.
    pub entity_model: Option<BlockEntityModel>,
    /// What the block drops when broken, for the loot table a server needs.
    pub drops: Vec<BlockDrop>,
    /// Whether the block has a block item (`item`, true by default).
    pub item: bool,
}

#[derive(Clone, Debug, Error, PartialEq)]
pub enum BlockError {
    #[error("not valid JSON: {0}")]
    Json(String),
    #[error("invalid id {0:?}")]
    InvalidId(String),
    #[error("{0} is not a number of at least 0, or -1 for a block that cannot be broken")]
    InvalidHardness(f32),
    #[error("light {0} is not from 0 to {MAX_LIGHT}")]
    InvalidLight(u8),
    #[error("invalid property name {0:?}")]
    InvalidProperty(String),
    #[error("duplicate property {0:?}")]
    DuplicateProperty(String),
    #[error("property {0:?} has no values")]
    NoValues(String),
    #[error("property {property:?} has the invalid value {value:?}")]
    InvalidValue { property: String, value: String },
    #[error("property {property:?} repeats the value {value:?}")]
    DuplicateValue { property: String, value: String },
    #[error("the properties make more than {MAX_STATES} states")]
    TooManyStates,
    #[error("invalid {what} {id:?}")]
    InvalidResource { what: &'static str, id: String },
    #[error("the {what} {value} is not above 0")]
    InvalidSoundLevel { what: &'static str, value: f32 },
    #[error("the tag {0:?} is not a resource id or is listed twice")]
    InvalidTag(String),
    #[error("a {shape} box {the_box:?} is not from {min} to {max} pixels, smallest corner first")]
    InvalidBox {
        shape: &'static str,
        the_box: [f64; 6],
        min: f64,
        max: f64,
    },
    #[error("invalid cached value {0:?}")]
    InvalidCacheField(String),
    #[error("the cached value {0:?} is declared twice or is a property of the block")]
    DuplicateCacheField(String),
    #[error("a cache has more than {MAX_CACHE_FIELDS} values")]
    TooManyCacheFields,
    #[error(
        "the cache has more than {MAX_CACHE_COMBINATIONS} combinations of values, or more than {MAX_STATES} with the states"
    )]
    TooManyCombinations,
    #[error("the cached value {field:?} has the invalid {what} {value}")]
    InvalidCacheValue {
        field: String,
        what: &'static str,
        value: String,
    },
    #[error("the cache invalidation {0:?} is listed twice")]
    DuplicateInvalidation(String),
    #[error("a shape names {property:?} = {value:?}, which the block does not have")]
    UnknownShapeState { property: String, value: String },
    #[error("a shape needs a collision or an outline")]
    EmptyShape,
    #[error("an entity model needs the block to have a cache, whose values animate it")]
    EntityModelWithoutCache,
    #[error("invalid entity model {0:?}")]
    InvalidEntityModel(String),
    #[error(
        "an animation of {part:?} names the cached value {field:?}, which the block does not have"
    )]
    UnknownAnimationField { part: String, field: String },
    #[error(
        "an animation of {part:?} moves by {value} per value, which is not a number within {MAX_ANIMATION_STEP}"
    )]
    InvalidAnimationStep { part: String, value: f32 },
    #[error("an entity model has more than {MAX_ANIMATIONS} animations")]
    TooManyAnimations,
    #[error("the drops are \"self\" or a list of at most {MAX_DROPS} items")]
    InvalidDrops,
    #[error("a block without an item cannot drop itself")]
    SelfDropWithoutItem,
    #[error(
        "the drop {item:?} is not an item name or its count is not from 1 to {MAX_DROP_COUNT}, smallest first"
    )]
    InvalidDrop { item: String },
    #[error("{0} is larger than {MAX_BLOCK_FILE_BYTES} bytes")]
    TooLarge(String),
    #[error("more than {MAX_BLOCKS} blocks")]
    TooManyBlocks,
    #[error("the block {0:?} is declared twice")]
    DuplicateBlock(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProperty {
    name: String,
    values: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBlock {
    id: String,
    #[serde(default = "default_hardness")]
    hardness: f32,
    #[serde(default)]
    requires_correct_tool: bool,
    #[serde(default)]
    light: u8,
    #[serde(default)]
    light_dampening: Option<u8>,
    #[serde(default)]
    occludes: Option<bool>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    properties: Vec<RawProperty>,
    #[serde(default)]
    sounds: Option<String>,
    #[serde(default)]
    sound_events: Option<SoundEvents>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    collision: Option<Vec<[f64; 6]>>,
    #[serde(default)]
    outline: Option<Vec<[f64; 6]>>,
    #[serde(default)]
    push_reaction: PushReaction,
    #[serde(default)]
    shapes: Vec<RawStateShape>,
    #[serde(default)]
    tint: Option<BlockTint>,
    #[serde(default)]
    cache: Option<RawCache>,
    #[serde(default)]
    entity_model: Option<RawEntityModel>,
    #[serde(default)]
    drops: Option<RawDrops>,
    #[serde(default = "default_item")]
    item: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStateShape {
    when: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    collision: Option<Vec<[f64; 6]>>,
    #[serde(default)]
    outline: Option<Vec<[f64; 6]>>,
    #[serde(default)]
    light: Option<u8>,
    #[serde(default)]
    light_dampening: Option<u8>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawDrops {
    Own(String),
    List(Vec<RawDrop>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDrop {
    item: String,
    #[serde(default)]
    count: RawCount,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawCount {
    Fixed(u32),
    Range([u32; 2]),
}

impl Default for RawCount {
    fn default() -> Self {
        Self::Fixed(1)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntityModel {
    model: String,
    #[serde(default)]
    animations: Vec<RawAnimation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAnimation {
    part: String,
    motion: ModelMotion,
    axis: ModelAxis,
    field: String,
    per_value: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCache {
    fields: Vec<RawCacheField>,
    #[serde(default)]
    invalidate_on: Vec<Invalidation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCacheField {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    #[serde(default)]
    max: Option<u32>,
    #[serde(default)]
    values: Option<Vec<String>>,
    #[serde(default)]
    default: Option<serde_json::Value>,
}

fn default_item() -> bool {
    true
}

fn default_hardness() -> f32 {
    1.0
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
}

pub(crate) fn is_name(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(is_name_byte)
}

pub(crate) fn is_path(text: &str) -> bool {
    let allowed = |b: u8| is_name_byte(b) || matches!(b, b'.' | b'-');
    !text.is_empty()
        && text
            .split('/')
            .all(|part| !part.is_empty() && part != ".." && part.bytes().all(allowed))
}

pub(crate) fn is_resource_id(text: &str) -> bool {
    match text.split_once(':') {
        Some((namespace, path)) => is_name(namespace) && is_path(path),
        None => is_path(text),
    }
}

fn check_shape(shape: &'static str, boxes: &[[f64; 6]]) -> Result<Vec<ShapeBox>, BlockError> {
    boxes
        .iter()
        .map(|&the_box| {
            let ordered = (0..3).all(|axis| the_box[axis] < the_box[axis + 3]);
            if ordered && the_box.iter().all(|value| SHAPE_RANGE.contains(value)) {
                Ok(the_box.map(|value| value / PIXELS_PER_BLOCK))
            } else {
                Err(BlockError::InvalidBox {
                    shape,
                    the_box,
                    min: *SHAPE_RANGE.start(),
                    max: *SHAPE_RANGE.end(),
                })
            }
        })
        .collect()
}

fn check_properties(raw: Vec<RawProperty>) -> Result<Vec<BlockProperty>, BlockError> {
    let mut names = HashSet::new();
    let mut states = 1u64;
    let mut properties = Vec::with_capacity(raw.len());
    for property in raw {
        if !is_name(&property.name) {
            return Err(BlockError::InvalidProperty(property.name));
        }
        if !names.insert(property.name.clone()) {
            return Err(BlockError::DuplicateProperty(property.name));
        }
        if property.values.is_empty() {
            return Err(BlockError::NoValues(property.name));
        }
        let mut values = HashSet::new();
        for value in &property.values {
            if !is_name(value) {
                return Err(BlockError::InvalidValue {
                    property: property.name,
                    value: value.clone(),
                });
            }
            if !values.insert(value) {
                return Err(BlockError::DuplicateValue {
                    property: property.name,
                    value: value.clone(),
                });
            }
        }
        states *= property.values.len() as u64;
        if states > MAX_STATES {
            return Err(BlockError::TooManyStates);
        }
        properties.push(BlockProperty {
            name: property.name,
            values: property.values,
        });
    }
    Ok(properties)
}

fn cache_field_error(field: &str, what: &'static str, value: impl fmt::Display) -> BlockError {
    BlockError::InvalidCacheValue {
        field: field.to_owned(),
        what,
        value: value.to_string(),
    }
}

fn check_cache_field(raw: RawCacheField) -> Result<CacheField, BlockError> {
    let name = &raw.name;
    let reject = |what: &'static str, present: bool| {
        if present {
            Err(cache_field_error(name, what, "not allowed for this type"))
        } else {
            Ok(())
        }
    };
    let number_default = |max: u32| match &raw.default {
        None => Ok(0),
        Some(value) => value
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n <= max)
            .ok_or_else(|| cache_field_error(name, "default", value)),
    };
    let (ty, default) = match raw.ty.as_str() {
        "bool" => {
            reject("max", raw.max.is_some())?;
            reject("values", raw.values.is_some())?;
            let default = match &raw.default {
                None => 0,
                Some(serde_json::Value::Bool(flag)) => u32::from(*flag),
                Some(value) => return Err(cache_field_error(name, "default", value)),
            };
            (CacheType::Bool, default)
        }
        "u8" | "u16" => {
            reject("values", raw.values.is_some())?;
            let limit = if raw.ty == "u8" {
                u32::from(u8::MAX)
            } else {
                u32::from(u16::MAX)
            };
            let max = raw.max.unwrap_or(limit);
            if max > limit {
                return Err(cache_field_error(name, "max", max));
            }
            let default = number_default(max)?;
            let ty = if raw.ty == "u8" {
                CacheType::U8 { max: max as u8 }
            } else {
                CacheType::U16 { max: max as u16 }
            };
            (ty, default)
        }
        "enum" => {
            reject("max", raw.max.is_some())?;
            let values = raw.values.clone().unwrap_or_default();
            let unique: HashSet<&String> = values.iter().collect();
            if values.is_empty() || unique.len() != values.len() {
                return Err(cache_field_error(name, "values", format!("{values:?}")));
            }
            if let Some(bad) = values.iter().find(|value| !is_name(value)) {
                return Err(cache_field_error(name, "value", bad));
            }
            let default = match &raw.default {
                None => 0,
                Some(serde_json::Value::String(choice)) => values
                    .iter()
                    .position(|value| value == choice)
                    .ok_or_else(|| cache_field_error(name, "default", choice))?
                    as u32,
                Some(value) => return Err(cache_field_error(name, "default", value)),
            };
            (CacheType::Enum(values), default)
        }
        other => return Err(cache_field_error(name, "type", other)),
    };
    Ok(CacheField {
        name: raw.name,
        ty,
        default,
    })
}

fn check_cache(raw: RawCache, properties: &[BlockProperty]) -> Result<BlockCache, BlockError> {
    if raw.fields.len() > MAX_CACHE_FIELDS {
        return Err(BlockError::TooManyCacheFields);
    }
    let mut names: HashSet<String> = properties.iter().map(|p| p.name.clone()).collect();
    let mut fields = Vec::with_capacity(raw.fields.len());
    for field in raw.fields {
        if !is_name(&field.name) {
            return Err(BlockError::InvalidCacheField(field.name));
        }
        if !names.insert(field.name.clone()) {
            return Err(BlockError::DuplicateCacheField(field.name));
        }
        fields.push(check_cache_field(field)?);
    }
    let mut seen = Vec::new();
    for cause in &raw.invalidate_on {
        if seen.contains(cause) {
            return Err(BlockError::DuplicateInvalidation(format!("{cause:?}")));
        }
        seen.push(*cause);
    }
    let cache = BlockCache {
        fields,
        invalidate_on: raw.invalidate_on,
    };
    let states: u64 = properties.iter().map(|p| p.values.len() as u64).product();
    cache
        .fields
        .iter()
        .try_fold(1u32, |all, f| all.checked_mul(f.ty.cardinality()))
        .filter(|all| *all <= MAX_CACHE_COMBINATIONS && states * u64::from(*all) <= MAX_STATES)
        .ok_or(BlockError::TooManyCombinations)?;
    Ok(cache)
}

fn check_drops(
    raw: Option<RawDrops>,
    block: &str,
    item: bool,
) -> Result<Vec<BlockDrop>, BlockError> {
    let drops = match raw {
        None => return Ok(Vec::new()),
        Some(RawDrops::Own(name)) if name == "self" => {
            if !item {
                return Err(BlockError::SelfDropWithoutItem);
            }
            return Ok(vec![BlockDrop {
                item: block.to_owned(),
                min: 1,
                max: 1,
            }]);
        }
        Some(RawDrops::Own(_)) => return Err(BlockError::InvalidDrops),
        Some(RawDrops::List(drops)) => drops,
    };
    if drops.len() > MAX_DROPS {
        return Err(BlockError::InvalidDrops);
    }
    drops
        .into_iter()
        .map(|drop| {
            let (min, max) = match drop.count {
                RawCount::Fixed(count) => (count, count),
                RawCount::Range([min, max]) => (min, max),
            };
            if !is_resource_id(&drop.item) || min < 1 || min > max || max > MAX_DROP_COUNT {
                return Err(BlockError::InvalidDrop { item: drop.item });
            }
            Ok(BlockDrop {
                item: drop.item,
                min,
                max,
            })
        })
        .collect()
}

fn check_entity_model(
    raw: RawEntityModel,
    cache: Option<&BlockCache>,
) -> Result<BlockEntityModel, BlockError> {
    let cache = cache.ok_or(BlockError::EntityModelWithoutCache)?;
    if !is_name(&raw.model) {
        return Err(BlockError::InvalidEntityModel(raw.model));
    }
    if raw.animations.len() > MAX_ANIMATIONS {
        return Err(BlockError::TooManyAnimations);
    }
    let animations = raw
        .animations
        .into_iter()
        .map(|animation| {
            let field_index = cache
                .fields
                .iter()
                .position(|field| field.name == animation.field)
                .ok_or_else(|| BlockError::UnknownAnimationField {
                    part: animation.part.clone(),
                    field: animation.field.clone(),
                })?;
            if !is_name(&animation.part) {
                return Err(BlockError::InvalidEntityModel(animation.part));
            }
            if !animation.per_value.is_finite() || animation.per_value.abs() > MAX_ANIMATION_STEP {
                return Err(BlockError::InvalidAnimationStep {
                    part: animation.part,
                    value: animation.per_value,
                });
            }
            Ok(ModelAnimation {
                part: animation.part,
                motion: animation.motion,
                axis: animation.axis,
                field: animation.field,
                field_index,
                per_value: animation.per_value,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(BlockEntityModel {
        model: raw.model,
        animations,
    })
}

fn check_shapes(
    raw: Vec<RawStateShape>,
    properties: &[BlockProperty],
    cache: Option<&BlockCache>,
) -> Result<Vec<StateShape>, BlockError> {
    raw.into_iter()
        .map(|shape| {
            if shape.collision.is_none()
                && shape.outline.is_none()
                && shape.light.is_none()
                && shape.light_dampening.is_none()
            {
                return Err(BlockError::EmptyShape);
            }
            if let Some(level) = shape
                .light
                .into_iter()
                .chain(shape.light_dampening)
                .find(|&level| level > MAX_LIGHT)
            {
                return Err(BlockError::InvalidLight(level));
            }
            for (property, value) in &shape.when {
                let known = properties
                    .iter()
                    .any(|p| p.name == *property && p.values.contains(value))
                    || cache.is_some_and(|cache| {
                        cache.fields.iter().any(|field| {
                            field.name == *property
                                && (0..field.ty.cardinality()).any(|i| field.ty.text(i) == *value)
                        })
                    });
                if !known {
                    return Err(BlockError::UnknownShapeState {
                        property: property.clone(),
                        value: value.clone(),
                    });
                }
            }
            Ok(StateShape {
                when: shape.when.into_iter().collect(),
                collision: shape
                    .collision
                    .map(|boxes| check_shape("collision", &boxes))
                    .transpose()?,
                outline: shape
                    .outline
                    .map(|boxes| check_shape("outline", &boxes))
                    .transpose()?,
                light: shape.light,
                light_dampening: shape.light_dampening,
            })
        })
        .collect()
}

impl BlockDef {
    /// Reads and checks one block file.
    pub fn parse(json: &str) -> Result<Self, BlockError> {
        let raw: RawBlock =
            serde_json::from_str(json).map_err(|error| BlockError::Json(error.to_string()))?;
        if !is_name(&raw.id) {
            return Err(BlockError::InvalidId(raw.id));
        }
        if !raw.hardness.is_finite() || (raw.hardness < 0.0 && raw.hardness != -1.0) {
            return Err(BlockError::InvalidHardness(raw.hardness));
        }
        if raw.light > MAX_LIGHT {
            return Err(BlockError::InvalidLight(raw.light));
        }
        if let Some(dampening) = raw.light_dampening.filter(|&d| d > MAX_LIGHT) {
            return Err(BlockError::InvalidLight(dampening));
        }
        let resource = |what: &'static str, id: &Option<String>| match id {
            Some(id) if !is_resource_id(id) => Err(BlockError::InvalidResource {
                what,
                id: id.clone(),
            }),
            _ => Ok(()),
        };
        resource("model", &raw.model)?;
        resource("sounds", &raw.sounds)?;
        raw.sound_events
            .as_ref()
            .map(SoundEvents::check)
            .transpose()?;
        for (index, tag) in raw.tags.iter().enumerate() {
            if !is_resource_id(tag) || raw.tags[..index].contains(tag) {
                return Err(BlockError::InvalidTag(tag.clone()));
            }
        }
        let collision = raw
            .collision
            .map(|boxes| check_shape("collision", &boxes))
            .transpose()?;
        let outline = raw
            .outline
            .map(|boxes| check_shape("outline", &boxes))
            .transpose()?;
        let properties = check_properties(raw.properties)?;
        let cache = raw
            .cache
            .map(|cache| check_cache(cache, &properties))
            .transpose()?;
        let shapes = check_shapes(raw.shapes, &properties, cache.as_ref())?;
        let entity_model = raw
            .entity_model
            .map(|model| check_entity_model(model, cache.as_ref()))
            .transpose()?;
        let drops = check_drops(raw.drops, &raw.id, raw.item)?;
        Ok(Self {
            drops,
            entity_model,
            properties,
            shapes,
            cache,
            tint: raw.tint,
            item: raw.item,
            id: raw.id,
            hardness: raw.hardness,
            requires_correct_tool: raw.requires_correct_tool,
            light: raw.light,
            light_dampening: raw.light_dampening,
            occludes: raw.occludes,
            model: raw.model,
            sounds: raw.sounds,
            sound_events: raw.sound_events,
            tags: raw.tags,
            collision,
            outline,
            push_reaction: raw.push_reaction,
        })
    }
}

/// The blocks of a package and what was wrong with the files that gave none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockSet {
    pub blocks: Vec<BlockDef>,
    pub problems: Vec<BlockProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockProblem {
    pub file: String,
    pub error: String,
}

impl fmt::Display for BlockProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.error)
    }
}

impl BlockSet {
    /// Checks the files in name order. A file that fails is a problem and
    /// gives no block; a second block with an id is a problem too.
    #[must_use]
    pub fn from_files<'a>(
        files: impl IntoIterator<Item = (&'a str, Result<String, BlockError>)>,
    ) -> Self {
        let mut set = Self::default();
        let mut ids = HashSet::new();
        for (file, text) in files {
            if set.blocks.len() >= MAX_BLOCKS {
                set.problem(file, BlockError::TooManyBlocks);
                break;
            }
            match text.and_then(|text| BlockDef::parse(&text)) {
                Ok(block) if ids.insert(block.id.clone()) => set.blocks.push(block),
                Ok(block) => set.problem(file, BlockError::DuplicateBlock(block.id)),
                Err(error) => set.problem(file, error),
            }
        }
        set
    }

    fn problem(&mut self, file: &str, error: BlockError) {
        self.problems.push(BlockProblem {
            file: file.to_owned(),
            error: error.to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<BlockDef, BlockError> {
        BlockDef::parse(json)
    }

    #[test]
    fn sound_events_and_tags_are_checked() {
        let block = parse(
            r#"{"id":"pipe","sound_events":{"break":"pipes:block.pipe.break","hit":"","pitch":1.2},"tags":["minecraft:climbable","pipes:pipes"]}"#,
        )
        .unwrap();
        let events = block.sound_events.unwrap();
        assert_eq!(
            events.break_event.as_deref(),
            Some("pipes:block.pipe.break")
        );
        assert_eq!(events.hit_event.as_deref(), Some(""));
        assert_eq!(events.pitch, Some(1.2));
        assert_eq!(block.tags, ["minecraft:climbable", "pipes:pipes"]);
        assert!(matches!(
            parse(r#"{"id":"pipe","sound_events":{"step":"Bad Id"}}"#),
            Err(BlockError::InvalidResource {
                what: "step sound",
                ..
            })
        ));
        assert!(matches!(
            parse(r#"{"id":"pipe","sound_events":{"volume":0}}"#),
            Err(BlockError::InvalidSoundLevel { what: "volume", .. })
        ));
        assert!(matches!(
            parse(r#"{"id":"pipe","tags":["a","a"]}"#),
            Err(BlockError::InvalidTag(_))
        ));
    }

    #[test]
    fn a_block_keeps_its_properties_in_order_and_converts_shapes_to_block_units() {
        let block = parse(
            r#"{"id":"copper_pipe","hardness":1.5,"requires_correct_tool":true,"light":3,
            "model":"copperworks:block/copper_pipe","sounds":"copper_block",
            "properties":[{"name":"facing","values":["north","east"]},{"name":"powered","values":["true","false"]}],
            "collision":[[4,4,0,12,12,16]],"outline":[],"push_reaction":"destroy"}"#,
        )
        .unwrap();
        assert_eq!(block.id, "copper_pipe");
        assert_eq!(block.hardness, 1.5);
        assert!(block.requires_correct_tool);
        assert_eq!(block.light, 3);
        assert_eq!(block.properties[0].name, "facing");
        assert_eq!(block.properties[1].values, ["true", "false"]);
        assert_eq!(
            block.collision,
            Some(vec![[0.25, 0.25, 0.0, 0.75, 0.75, 1.0]])
        );
        assert_eq!(block.outline, Some(Vec::new()));
        assert_eq!(block.push_reaction, PushReaction::Destroy);
    }

    #[test]
    fn a_bare_block_is_a_full_cube_with_vanilla_defaults() {
        let block = parse(r#"{"id":"slab"}"#).unwrap();
        assert_eq!(block.hardness, 1.0);
        assert_eq!(block.collision, None);
        assert_eq!(block.outline, None);
        assert_eq!(block.push_reaction, PushReaction::Normal);
        assert!(block.properties.is_empty());
    }

    #[test]
    fn bad_files_say_what_is_wrong() {
        let bad = |json: &str| parse(json).unwrap_err();
        assert!(matches!(bad("{"), BlockError::Json(_)));
        assert!(matches!(bad(r#"{"id":"Bad"}"#), BlockError::InvalidId(_)));
        assert!(matches!(
            bad(r#"{"id":"a","colour":1}"#),
            BlockError::Json(_)
        ));
        assert!(matches!(
            bad(r#"{"id":"a","hardness":-2}"#),
            BlockError::InvalidHardness(_)
        ));
        assert_eq!(parse(r#"{"id":"a","hardness":-1}"#).unwrap().hardness, -1.0);
        assert_eq!(
            bad(r#"{"id":"a","light":16}"#),
            BlockError::InvalidLight(16)
        );
        assert!(matches!(
            bad(r#"{"id":"a","model":"Not A Model"}"#),
            BlockError::InvalidResource { .. }
        ));
        assert!(matches!(
            bad(r#"{"id":"a","collision":[[8,0,0,4,16,16]]}"#),
            BlockError::InvalidBox { .. }
        ));
        assert!(matches!(
            bad(r#"{"id":"a","outline":[[0,0,0,16,16,40]]}"#),
            BlockError::InvalidBox { .. }
        ));
        let properties = |json: &str| bad(&format!(r#"{{"id":"a","properties":{json}}}"#));
        assert!(matches!(
            properties(r#"[{"name":"x","values":["a"]},{"name":"x","values":["b"]}]"#),
            BlockError::DuplicateProperty(_)
        ));
        assert!(matches!(
            properties(r#"[{"name":"x","values":[]}]"#),
            BlockError::NoValues(_)
        ));
        assert!(matches!(
            properties(r#"[{"name":"x","values":["a","a"]}]"#),
            BlockError::DuplicateValue { .. }
        ));
        assert!(matches!(
            properties(r#"[{"name":"x","values":["A"]}]"#),
            BlockError::InvalidValue { .. }
        ));
        let many: Vec<String> = (0..300).map(|n| format!("\"v{n}\"")).collect();
        let wide = format!(
            r#"[{{"name":"x","values":[{many}]}},{{"name":"y","values":[{many}]}}]"#,
            many = many.join(",")
        );
        assert_eq!(properties(&wide), BlockError::TooManyStates);
    }

    const PIPE: &str = r#"{"id":"pipe","properties":[{"name":"axis","values":["x","y","z"]}],
        "tint":"foliage",
        "shapes":[{"when":{"axis":"x"},"collision":[[0,4,4,16,12,12]]},{"when":{"axis":"y"},"outline":[[4,0,4,12,16,12]]}],
        "cache":{"fields":[{"name":"connected","type":"u8","max":63,"default":5},{"name":"powered","type":"bool"},
        {"name":"mode","type":"enum","values":["plain","glow"],"default":"glow"}],
        "invalidate_on":["neighbour","block_entity"]}}"#;

    #[test]
    fn a_block_declares_state_shapes_a_tint_and_a_cache() {
        let block = parse(PIPE).unwrap();
        assert_eq!(block.tint, Some(BlockTint::Foliage));
        assert_eq!(block.shapes.len(), 2);
        assert_eq!(block.shapes[0].when, [("axis".to_owned(), "x".to_owned())]);
        assert_eq!(
            block.shapes[0].collision,
            Some(vec![[0.0, 0.25, 0.25, 1.0, 0.75, 0.75]])
        );
        assert_eq!(block.shapes[1].collision, None);
        let cache = block.cache.unwrap();
        assert_eq!(cache.fields.len(), 3);
        assert_eq!(cache.combinations(), 64 * 2 * 2);
        assert!(cache.invalidates_on(Invalidation::Neighbour));
        assert!(cache.invalidates_on(Invalidation::BlockEntity));
    }

    #[test]
    fn cache_values_encode_with_the_first_field_most_significant() {
        let cache = parse(PIPE).unwrap().cache.unwrap();
        let values = |connected, powered, mode: &str| {
            [
                CacheValue::Number(connected),
                CacheValue::Flag(powered),
                CacheValue::Choice(mode.to_owned()),
            ]
        };
        assert_eq!(cache.default_combination(), 5 * 4 + 1);
        assert_eq!(
            cache.encode(&values(5, false, "glow")),
            Ok(cache.default_combination())
        );
        assert_eq!(cache.encode(&values(0, false, "plain")), Ok(0));
        assert_eq!(cache.encode(&values(63, true, "glow")), Ok(63 * 4 + 3));
        let combo = cache.encode(&values(12, true, "plain")).unwrap();
        assert_eq!(
            cache.properties(combo),
            [
                ("connected", "12".to_owned()),
                ("powered", "true".to_owned()),
                ("mode", "plain".to_owned()),
            ]
        );
    }

    #[test]
    fn a_combination_is_found_from_the_text_of_its_values() {
        let cache = parse(PIPE).unwrap().cache.unwrap();
        let combination = cache
            .combination_of([("connected", "12"), ("powered", "true")])
            .unwrap();
        assert_eq!(
            cache.encode(&[
                CacheValue::Number(12),
                CacheValue::Flag(true),
                CacheValue::Choice("glow".to_owned()),
            ]),
            Ok(combination)
        );
        assert_eq!(cache.combination_of([]), Ok(cache.default_combination()));
        assert!(cache.combination_of([("connected", "64")]).is_err());
        assert!(
            cache
                .combination_of([("mode", "plain"), ("nope", "1")])
                .is_err()
        );
    }

    #[test]
    fn cache_values_that_do_not_fit_the_declaration_are_refused() {
        let cache = parse(PIPE).unwrap().cache.unwrap();
        let wrong = cache.encode(&[CacheValue::Number(1)]);
        assert_eq!(
            wrong,
            Err(CacheError::Count {
                expected: 3,
                got: 1
            })
        );
        let too_big = cache.encode(&[
            CacheValue::Number(64),
            CacheValue::Flag(false),
            CacheValue::Choice("plain".to_owned()),
        ]);
        assert!(
            matches!(too_big, Err(CacheError::Value { ref field, .. }) if field == "connected")
        );
        let wrong_type = cache.encode(&[
            CacheValue::Number(1),
            CacheValue::Number(1),
            CacheValue::Choice("plain".to_owned()),
        ]);
        assert!(
            matches!(wrong_type, Err(CacheError::Value { ref field, .. }) if field == "powered")
        );
        let unknown = cache.encode(&[
            CacheValue::Number(1),
            CacheValue::Flag(true),
            CacheValue::Choice("dark".to_owned()),
        ]);
        assert!(matches!(unknown, Err(CacheError::Value { ref field, .. }) if field == "mode"));
    }

    #[test]
    fn bad_caches_shapes_and_tints_say_what_is_wrong() {
        let bad = |extra: &str| parse(&format!(r#"{{"id":"a",{extra}}}"#)).unwrap_err();
        let cache = |fields: &str| bad(&format!(r#""cache":{{"fields":[{fields}]}}"#));
        assert!(matches!(
            cache(r#"{"name":"X","type":"bool"}"#),
            BlockError::InvalidCacheField(_)
        ));
        assert!(matches!(
            cache(r#"{"name":"a","type":"bool"},{"name":"a","type":"bool"}"#),
            BlockError::DuplicateCacheField(_)
        ));
        assert!(matches!(
            bad(
                r#""properties":[{"name":"a","values":["x"]}],"cache":{"fields":[{"name":"a","type":"bool"}]}"#
            ),
            BlockError::DuplicateCacheField(_)
        ));
        assert!(matches!(
            cache(r#"{"name":"a","type":"float"}"#),
            BlockError::InvalidCacheValue { what: "type", .. }
        ));
        assert!(matches!(
            cache(r#"{"name":"a","type":"u8","max":300}"#),
            BlockError::InvalidCacheValue { what: "max", .. }
        ));
        assert!(matches!(
            cache(r#"{"name":"a","type":"u8","max":3,"default":4}"#),
            BlockError::InvalidCacheValue {
                what: "default",
                ..
            }
        ));
        assert!(matches!(
            cache(r#"{"name":"a","type":"bool","default":1}"#),
            BlockError::InvalidCacheValue {
                what: "default",
                ..
            }
        ));
        assert!(matches!(
            cache(r#"{"name":"a","type":"enum","values":["x","x"]}"#),
            BlockError::InvalidCacheValue { what: "values", .. }
        ));
        assert!(matches!(
            cache(r#"{"name":"a","type":"bool","max":2}"#),
            BlockError::InvalidCacheValue { what: "max", .. }
        ));
        assert_eq!(
            cache(r#"{"name":"a","type":"u16"}"#),
            BlockError::TooManyCombinations
        );
        let many: Vec<String> = (0..9)
            .map(|n| format!(r#"{{"name":"f{n}","type":"bool"}}"#))
            .collect();
        assert_eq!(cache(&many.join(",")), BlockError::TooManyCacheFields);
        assert!(matches!(
            bad(r#""cache":{"fields":[],"invalidate_on":["neighbour","neighbour"]}"#),
            BlockError::DuplicateInvalidation(_)
        ));
        assert!(matches!(
            bad(r#""cache":{"fields":[],"invalidate_on":["sometimes"]}"#),
            BlockError::Json(_)
        ));
        assert!(matches!(
            bad(r#""shapes":[{"when":{"axis":"x"},"collision":[]}]"#),
            BlockError::UnknownShapeState { .. }
        ));
        assert_eq!(bad(r#""shapes":[{"when":{}}]"#), BlockError::EmptyShape);
        assert!(matches!(bad(r#""tint":"purple""#), BlockError::Json(_)));
    }

    #[test]
    fn a_set_reports_the_files_that_fail_and_keeps_the_rest() {
        let set = BlockSet::from_files([
            ("a.json", Ok(r#"{"id":"one"}"#.to_owned())),
            ("b.json", Ok("nope".to_owned())),
            ("c.json", Ok(r#"{"id":"one"}"#.to_owned())),
            ("d.json", Err(BlockError::TooLarge("d.json".to_owned()))),
            ("e.json", Ok(r#"{"id":"two"}"#.to_owned())),
        ]);
        let ids: Vec<_> = set.blocks.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["one", "two"]);
        let files: Vec<_> = set.problems.iter().map(|p| p.file.as_str()).collect();
        assert_eq!(files, ["b.json", "c.json", "d.json"]);
    }

    #[test]
    fn a_state_rule_gives_light_to_states_and_cached_values() {
        let block = BlockDef::parse(
            r#"{"id":"lamp","properties":[{"name":"lit","values":["true","false"]}],
            "cache":{"fields":[{"name":"glow","type":"u8","max":3}]},
            "shapes":[{"when":{"lit":"true"},"light":12},
                      {"when":{"glow":"3"},"light":15,"light_dampening":0}]}"#,
        )
        .unwrap();
        assert_eq!(block.shapes[0].light, Some(12));
        assert_eq!(block.shapes[1].light_dampening, Some(0));
        let bad = |shapes: &str| {
            BlockDef::parse(&format!(
                r#"{{"id":"lamp","cache":{{"fields":[{{"name":"glow","type":"u8","max":3}}]}},"shapes":{shapes}}}"#
            ))
            .unwrap_err()
        };
        assert_eq!(
            bad(r#"[{"when":{"glow":"3"},"light":16}]"#),
            BlockError::InvalidLight(16)
        );
        assert!(matches!(
            bad(r#"[{"when":{"glow":"4"},"light":3}]"#),
            BlockError::UnknownShapeState { .. }
        ));
    }

    #[test]
    fn drops_are_self_or_a_list_of_counted_items() {
        let drops = |json: &str| parse(&format!(r#"{{"id":"ore",{json}}}"#));
        assert_eq!(
            drops(r#""drops":"self""#).unwrap().drops,
            [BlockDrop {
                item: "ore".into(),
                min: 1,
                max: 1
            }]
        );
        let list = drops(r#""drops":[{"item":"ruby","count":[1,3]},{"item":"minecraft:stick"}]"#)
            .unwrap()
            .drops;
        assert_eq!((list[0].min, list[0].max), (1, 3));
        assert_eq!((list[1].item.as_str(), list[1].max), ("minecraft:stick", 1));
        assert_eq!(drops(r#""drops":"ore""#), Err(BlockError::InvalidDrops));
        assert_eq!(
            drops(r#""drops":"self","item":false"#),
            Err(BlockError::SelfDropWithoutItem)
        );
        for count in ["0", "[3,1]", "[1,65]"] {
            assert!(matches!(
                drops(&format!(r#""drops":[{{"item":"ruby","count":{count}}}]"#)),
                Err(BlockError::InvalidDrop { .. })
            ));
        }
    }

    #[test]
    fn an_entity_model_animates_with_cached_values() {
        let block = |model: &str| {
            BlockDef::parse(&format!(
                r#"{{"id":"rotor","cache":{{"fields":[
                {{"name":"lit","type":"bool"}},{{"name":"speed","type":"u8","max":7}}]}},
                "entity_model":{model}}}"#
            ))
        };
        let rotor = block(
            r#"{"model":"rotor","animations":[
            {"part":"blades","motion":"spin","axis":"y","field":"speed","per_value":90}]}"#,
        )
        .unwrap();
        let model = rotor.entity_model.unwrap();
        assert_eq!(model.model, "rotor");
        assert_eq!(model.animations[0].field_index, 1);
        assert_eq!(rotor.cache.unwrap().indices(0b1_011), [1, 3]);
        assert_eq!(
            block(
                r#"{"model":"rotor","animations":[{"part":"blades","motion":"spin","axis":"y","field":"rpm","per_value":1}]}"#
            ),
            Err(BlockError::UnknownAnimationField {
                part: "blades".into(),
                field: "rpm".into()
            })
        );
        assert!(matches!(
            block(
                r#"{"model":"rotor","animations":[{"part":"blades","motion":"angle","axis":"x","field":"lit","per_value":5000}]}"#
            ),
            Err(BlockError::InvalidAnimationStep { .. })
        ));
        assert_eq!(
            BlockDef::parse(r#"{"id":"rotor","entity_model":{"model":"rotor"}}"#),
            Err(BlockError::EntityModelWithoutCache)
        );
    }
}
