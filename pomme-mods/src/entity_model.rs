//! Entity model files: `assets/<mod id>/entity_models/<name>.json`, the parts
//! a block's animated model is drawn from.

use std::collections::HashSet;

use serde::Deserialize;
use thiserror::Error;

pub const ENTITY_MODELS_DIR: &str = "entity_models";
pub const MAX_MODEL_PARTS: usize = 32;
pub const MAX_PART_CUBES: usize = 64;
pub const MAX_TEXTURE_SIZE: u32 = 256;
const COORDINATE_RANGE: std::ops::RangeInclusive<f32> = -64.0..=64.0;
const MAX_CUBE_SIZE: f32 = 64.0;

#[derive(Debug, Clone, PartialEq)]
pub struct ModelCubeDef {
    /// The smallest corner in pixels from the part's pivot, y up.
    pub origin: [f32; 3],
    pub size: [f32; 3],
    /// The corner of the cube's texture layout in the texture, in pixels.
    pub uv: [i32; 2],
    pub mirror: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelPartDef {
    pub name: String,
    /// Where the part turns, in pixels from the block's smallest corner, y up.
    pub pivot: [f32; 3],
    /// The part's rest rotation in degrees.
    pub rotation: [f32; 3],
    pub cubes: Vec<ModelCubeDef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityModelDef {
    /// The texture's path under `assets/<mod id>/`, `textures/entity/gear.png`.
    pub texture: String,
    pub texture_size: [u32; 2],
    pub parts: Vec<ModelPartDef>,
}

#[derive(Clone, Debug, Error, PartialEq)]
pub enum EntityModelError {
    #[error("not valid JSON: {0}")]
    Json(String),
    #[error("invalid texture path {0:?}")]
    InvalidTexture(String),
    #[error("the texture size {0}x{1} is not from 1 to {MAX_TEXTURE_SIZE}")]
    InvalidTextureSize(u32, u32),
    #[error("the model has no parts or more than {MAX_MODEL_PARTS}")]
    PartCount,
    #[error("invalid part name {0:?}, or it is declared twice")]
    InvalidPart(String),
    #[error("the part {0:?} has no cubes or more than {MAX_PART_CUBES}")]
    CubeCount(String),
    #[error("the part {part:?} has a number outside its range: {value}")]
    InvalidNumber { part: String, value: f32 },
    #[error("a cube of {part:?} has a texture corner outside the texture")]
    InvalidUv { part: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCube {
    origin: [f32; 3],
    size: [f32; 3],
    uv: [i32; 2],
    #[serde(default)]
    mirror: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    name: String,
    #[serde(default)]
    pivot: [f32; 3],
    #[serde(default)]
    rotation: [f32; 3],
    cubes: Vec<RawCube>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModel {
    texture: String,
    texture_size: [u32; 2],
    parts: Vec<RawPart>,
}

fn check_number(
    part: &str,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
) -> Result<(), EntityModelError> {
    if range.contains(&value) {
        Ok(())
    } else {
        Err(EntityModelError::InvalidNumber {
            part: part.to_owned(),
            value,
        })
    }
}

impl EntityModelDef {
    /// Reads and checks one entity model file.
    pub fn parse(json: &str) -> Result<Self, EntityModelError> {
        let raw: RawModel = serde_json::from_str(json)
            .map_err(|error| EntityModelError::Json(error.to_string()))?;
        if !raw.texture.ends_with(".png") || !crate::blocks::is_path(&raw.texture) {
            return Err(EntityModelError::InvalidTexture(raw.texture));
        }
        let [width, height] = raw.texture_size;
        if !(1..=MAX_TEXTURE_SIZE).contains(&width) || !(1..=MAX_TEXTURE_SIZE).contains(&height) {
            return Err(EntityModelError::InvalidTextureSize(width, height));
        }
        if raw.parts.is_empty() || raw.parts.len() > MAX_MODEL_PARTS {
            return Err(EntityModelError::PartCount);
        }
        let mut names = HashSet::new();
        let mut parts = Vec::with_capacity(raw.parts.len());
        for part in raw.parts {
            if !crate::blocks::is_name(&part.name) || !names.insert(part.name.clone()) {
                return Err(EntityModelError::InvalidPart(part.name));
            }
            if part.cubes.is_empty() || part.cubes.len() > MAX_PART_CUBES {
                return Err(EntityModelError::CubeCount(part.name));
            }
            for value in part.pivot {
                check_number(&part.name, value, COORDINATE_RANGE)?;
            }
            for value in part.rotation {
                check_number(&part.name, value, -360.0..=360.0)?;
            }
            let mut cubes = Vec::with_capacity(part.cubes.len());
            for cube in part.cubes {
                for value in cube.origin {
                    check_number(&part.name, value, COORDINATE_RANGE)?;
                }
                for value in cube.size {
                    check_number(&part.name, value, 0.0..=MAX_CUBE_SIZE)?;
                }
                let [u, v] = cube.uv;
                if u < 0 || v < 0 || u > width as i32 || v > height as i32 {
                    return Err(EntityModelError::InvalidUv { part: part.name });
                }
                cubes.push(ModelCubeDef {
                    origin: cube.origin,
                    size: cube.size,
                    uv: cube.uv,
                    mirror: cube.mirror,
                });
            }
            parts.push(ModelPartDef {
                name: part.name,
                pivot: part.pivot,
                rotation: part.rotation,
                cubes,
            });
        }
        Ok(Self {
            texture: raw.texture,
            texture_size: raw.texture_size,
            parts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEAR: &str = r#"{
        "texture": "textures/entity/gear.png",
        "texture_size": [32, 32],
        "parts": [
            { "name": "base", "cubes": [{ "origin": [2, 0, 2], "size": [12, 2, 12], "uv": [0, 0] }] },
            { "name": "gear", "pivot": [8, 8, 8], "rotation": [0, 45, 0],
              "cubes": [{ "origin": [-4, -4, -1], "size": [8, 8, 2], "uv": [0, 14], "mirror": true }] }
        ]
    }"#;

    #[test]
    fn a_model_file_gives_its_parts() {
        let model = EntityModelDef::parse(GEAR).unwrap();
        assert_eq!(model.texture_size, [32, 32]);
        assert_eq!(model.parts[1].name, "gear");
        assert_eq!(model.parts[1].pivot, [8.0, 8.0, 8.0]);
        assert!(model.parts[1].cubes[0].mirror);
    }

    #[test]
    fn a_bad_model_file_is_refused() {
        let with = |from: &str, to: &str| EntityModelDef::parse(&GEAR.replace(from, to));
        assert!(matches!(
            with("gear.png", "gear.jpg"),
            Err(EntityModelError::InvalidTexture(_))
        ));
        assert!(matches!(
            with("[32, 32]", "[0, 32]"),
            Err(EntityModelError::InvalidTextureSize(0, 32))
        ));
        assert!(matches!(
            with("\"name\": \"gear\"", "\"name\": \"base\""),
            Err(EntityModelError::InvalidPart(_))
        ));
        assert!(matches!(
            with("[8, 8, 8]", "[8, 800, 8]"),
            Err(EntityModelError::InvalidNumber { .. })
        ));
        assert!(matches!(
            with("[0, 14]", "[0, 40]"),
            Err(EntityModelError::InvalidUv { .. })
        ));
        assert!(matches!(
            EntityModelDef::parse(
                r#"{"texture":"textures/a.png","texture_size":[8,8],"parts":[]}"#
            ),
            Err(EntityModelError::PartCount)
        ));
    }
}
