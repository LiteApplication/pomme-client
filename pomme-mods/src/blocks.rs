//! Block files: `blocks/<name>.json` in a mod package, one block each.

use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use thiserror::Error;

pub const BLOCKS_DIR: &str = "blocks";
pub const MAX_BLOCK_FILE_BYTES: u64 = 256 << 10;
pub const MAX_BLOCKS: usize = 1024;
const MAX_STATES: u64 = 1 << 16;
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

/// A box of a collision or outline shape in block units: `[min_x, min_y,
/// min_z, max_x, max_y, max_z]`.
pub type ShapeBox = [f64; 6];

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
    /// `None` is a full cube, an empty list is no collision.
    pub collision: Option<Vec<ShapeBox>>,
    /// `None` is the collision shape.
    pub outline: Option<Vec<ShapeBox>>,
    pub push_reaction: PushReaction,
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
    #[error("a {shape} box {the_box:?} is not from {min} to {max} pixels, smallest corner first")]
    InvalidBox {
        shape: &'static str,
        the_box: [f64; 6],
        min: f64,
        max: f64,
    },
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
    collision: Option<Vec<[f64; 6]>>,
    #[serde(default)]
    outline: Option<Vec<[f64; 6]>>,
    #[serde(default)]
    push_reaction: PushReaction,
}

fn default_hardness() -> f32 {
    1.0
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(is_name_byte)
}

fn is_path(text: &str) -> bool {
    let allowed = |b: u8| is_name_byte(b) || matches!(b, b'.' | b'-');
    !text.is_empty()
        && text
            .split('/')
            .all(|part| !part.is_empty() && part != ".." && part.bytes().all(allowed))
}

fn is_resource_id(text: &str) -> bool {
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
        let collision = raw
            .collision
            .map(|boxes| check_shape("collision", &boxes))
            .transpose()?;
        let outline = raw
            .outline
            .map(|boxes| check_shape("outline", &boxes))
            .transpose()?;
        Ok(Self {
            properties: check_properties(raw.properties)?,
            id: raw.id,
            hardness: raw.hardness,
            requires_correct_tool: raw.requires_correct_tool,
            light: raw.light,
            light_dampening: raw.light_dampening,
            occludes: raw.occludes,
            model: raw.model,
            sounds: raw.sounds,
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
}
