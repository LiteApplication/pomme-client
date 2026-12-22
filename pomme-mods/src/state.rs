//! The layout of a mod's state segments and the bytes a segment holds. A
//! segment is a fixed list of named, typed fields; the host stores it as one
//! block of bytes and needs the layout only to check what a mod writes, to
//! start it zeroed, to save it and to carry it over a layout change.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

pub const MAX_SEGMENTS: usize = 32;
pub const MAX_FIELDS: usize = 64;
pub const MAX_BYTES_FIELD: usize = 64 << 10;
pub const MAX_SEGMENT_BYTES: usize = 256 << 10;
const LENGTH_PREFIX: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    Bool,
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Bytes,
}

impl FieldType {
    const ALL: [Self; 12] = [
        Self::Bool,
        Self::U8,
        Self::U16,
        Self::U32,
        Self::U64,
        Self::I8,
        Self::I16,
        Self::I32,
        Self::I64,
        Self::F32,
        Self::F64,
        Self::Bytes,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::Bytes => "bytes",
        }
    }

    /// The bytes a value takes, or none for a length-prefixed byte string.
    const fn size(self) -> Option<usize> {
        match self {
            Self::Bool | Self::U8 | Self::I8 => Some(1),
            Self::U16 | Self::I16 => Some(2),
            Self::U32 | Self::I32 | Self::F32 => Some(4),
            Self::U64 | Self::I64 | Self::F64 => Some(8),
            Self::Bytes => None,
        }
    }
}

impl fmt::Display for FieldType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for FieldType {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|ty| ty.name() == name)
            .ok_or_else(|| format!("unknown field type {name:?}"))
    }
}

impl<'de> Deserialize<'de> for FieldType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "(String, FieldType)")]
pub struct Field {
    pub name: String,
    pub ty: FieldType,
}

impl From<(String, FieldType)> for Field {
    fn from((name, ty): (String, FieldType)) -> Self {
        Self { name, ty }
    }
}

/// What the mods that may read a segment may do with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sharing {
    #[default]
    ReadWrite,
    ReadOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateDecl {
    pub name: String,
    pub layout: Vec<Field>,
    #[serde(default)]
    pub persist: bool,
    #[serde(default)]
    pub shared: Sharing,
}

/// Why bytes are not a value of a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadData {
    Truncated,
    Trailing,
    BadBool,
    TooLong,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (text.len() % 2 == 0).then_some(())?;
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], BadData> {
        let (head, rest) = self.0.split_at_checked(len).ok_or(BadData::Truncated)?;
        self.0 = rest;
        Ok(head)
    }

    fn field(&mut self, ty: FieldType) -> Result<&'a [u8], BadData> {
        match ty.size() {
            Some(size) => self.take(size),
            None => {
                let whole = self.0;
                let length = self.take(LENGTH_PREFIX)?;
                let len = u32::from_le_bytes(le(length)) as usize;
                if len > MAX_BYTES_FIELD {
                    return Err(BadData::TooLong);
                }
                self.take(len)?;
                Ok(&whole[..LENGTH_PREFIX + len])
            }
        }
    }
}

fn le<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    out.copy_from_slice(bytes);
    out
}

fn read_json(ty: FieldType, raw: &[u8]) -> Value {
    match ty {
        FieldType::Bool => Value::Bool(raw[0] != 0),
        FieldType::U8 => Value::from(raw[0]),
        FieldType::U16 => Value::from(u16::from_le_bytes(le(raw))),
        FieldType::U32 => Value::from(u32::from_le_bytes(le(raw))),
        FieldType::U64 => Value::from(u64::from_le_bytes(le(raw))),
        FieldType::I8 => Value::from(i8::from_le_bytes(le(raw))),
        FieldType::I16 => Value::from(i16::from_le_bytes(le(raw))),
        FieldType::I32 => Value::from(i32::from_le_bytes(le(raw))),
        FieldType::I64 => Value::from(i64::from_le_bytes(le(raw))),
        FieldType::F32 => Value::from(f64::from(f32::from_le_bytes(le(raw)))),
        FieldType::F64 => Value::from(f64::from_le_bytes(le(raw))),
        FieldType::Bytes => Value::String(hex(&raw[LENGTH_PREFIX..])),
    }
}

fn write_json(ty: FieldType, value: &Value, out: &mut Vec<u8>) -> Option<()> {
    match ty {
        FieldType::Bool => out.push(u8::from(value.as_bool()?)),
        FieldType::U8 => out.push(u8::try_from(value.as_u64()?).ok()?),
        FieldType::U16 => out.extend(u16::try_from(value.as_u64()?).ok()?.to_le_bytes()),
        FieldType::U32 => out.extend(u32::try_from(value.as_u64()?).ok()?.to_le_bytes()),
        FieldType::U64 => out.extend(value.as_u64()?.to_le_bytes()),
        FieldType::I8 => out.extend(i8::try_from(value.as_i64()?).ok()?.to_le_bytes()),
        FieldType::I16 => out.extend(i16::try_from(value.as_i64()?).ok()?.to_le_bytes()),
        FieldType::I32 => out.extend(i32::try_from(value.as_i64()?).ok()?.to_le_bytes()),
        FieldType::I64 => out.extend(value.as_i64()?.to_le_bytes()),
        FieldType::F32 => out.extend((value.as_f64()? as f32).to_le_bytes()),
        FieldType::F64 => out.extend(value.as_f64()?.to_le_bytes()),
        FieldType::Bytes => {
            let bytes = unhex(value.as_str()?)?;
            if bytes.len() > MAX_BYTES_FIELD {
                return None;
            }
            out.extend(u32::try_from(bytes.len()).ok()?.to_le_bytes());
            out.extend(bytes);
        }
    }
    Some(())
}

fn write_zero(ty: FieldType, out: &mut Vec<u8>) {
    out.extend(std::iter::repeat_n(0, ty.size().unwrap_or(LENGTH_PREFIX)));
}

impl StateDecl {
    /// The layout as one line, `x:f64,yaw:f32`: what a mod's code and the
    /// manifest must agree on.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        self.layout
            .iter()
            .map(|field| format!("{}:{}", field.name, field.ty))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// The most bytes a value of this layout can take.
    #[must_use]
    pub fn max_size(&self) -> usize {
        self.layout
            .iter()
            .map(|field| field.ty.size().unwrap_or(LENGTH_PREFIX + MAX_BYTES_FIELD))
            .sum()
    }

    /// A value with every field zero, false or empty.
    #[must_use]
    pub fn zero(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for field in &self.layout {
            write_zero(field.ty, &mut out);
        }
        out
    }

    /// Checks that `data` is exactly one value of this layout.
    pub fn validate(&self, data: &[u8]) -> Result<(), BadData> {
        let mut cursor = Cursor(data);
        for field in &self.layout {
            let raw = cursor.field(field.ty)?;
            if field.ty == FieldType::Bool && raw[0] > 1 {
                return Err(BadData::BadBool);
            }
        }
        if cursor.0.is_empty() {
            Ok(())
        } else {
            Err(BadData::Trailing)
        }
    }

    /// The fields of `data` as JSON values, one per field in layout order.
    #[must_use]
    pub fn to_json(&self, data: &[u8]) -> Option<Vec<Value>> {
        let mut cursor = Cursor(data);
        self.layout
            .iter()
            .map(|field| Some(read_json(field.ty, cursor.field(field.ty).ok()?)))
            .collect()
    }

    /// A value from JSON values by field name: a field the values lack, or
    /// hold with the wrong type, starts zero.
    #[must_use]
    pub fn from_json<'a>(&self, mut value_of: impl FnMut(&Field) -> Option<&'a Value>) -> Vec<u8> {
        let mut out = Vec::new();
        for field in &self.layout {
            let start = out.len();
            let written = value_of(field).and_then(|value| write_json(field.ty, value, &mut out));
            if written.is_none() {
                out.truncate(start);
                write_zero(field.ty, &mut out);
            }
        }
        out
    }

    /// `old_data` of `old`'s layout as a value of this one: a field with the
    /// same name and type keeps its value, the rest start zero.
    #[must_use]
    pub fn migrate(&self, old: &Self, old_data: &[u8]) -> Vec<u8> {
        let Some(values) = old.to_json(old_data) else {
            return self.zero();
        };
        self.from_json(|field| {
            old.layout
                .iter()
                .position(|known| known == field)
                .map(|at| &values[at])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(layout: &str) -> StateDecl {
        serde_json::from_str(&format!(r#"{{"name":"s","layout":{layout}}}"#)).unwrap()
    }

    fn camera() -> StateDecl {
        decl(r#"[["x","f64"],["yaw","f32"],["active","bool"],["session","bytes"],["n","i16"]]"#)
    }

    fn encoded(x: f64, yaw: f32, active: bool, session: &[u8], n: i16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(x.to_le_bytes());
        out.extend(yaw.to_le_bytes());
        out.push(u8::from(active));
        out.extend((session.len() as u32).to_le_bytes());
        out.extend(session);
        out.extend(n.to_le_bytes());
        out
    }

    #[test]
    fn a_layout_reads_from_the_manifest_spelling() {
        let decl = camera();
        assert_eq!(
            decl.fingerprint(),
            "x:f64,yaw:f32,active:bool,session:bytes,n:i16"
        );
        assert!(!decl.persist);
        assert!(
            serde_json::from_str::<StateDecl>(r#"{"name":"s","layout":[["x","float"]]}"#).is_err()
        );
        assert!(serde_json::from_str::<StateDecl>(r#"{"name":"s","layout":[["x"]]}"#).is_err());
        assert!(serde_json::from_str::<StateDecl>(r#"{"name":"s","layout":[],"x":1}"#).is_err());
    }

    #[test]
    fn zero_is_a_valid_value_and_data_is_checked_exactly() {
        let decl = camera();
        assert_eq!(decl.validate(&decl.zero()), Ok(()));
        let good = encoded(1.5, 2.0, true, b"ab", -3);
        assert_eq!(decl.validate(&good), Ok(()));
        assert_eq!(
            decl.validate(&good[..good.len() - 1]),
            Err(BadData::Truncated)
        );
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(decl.validate(&trailing), Err(BadData::Trailing));
        let mut flag = good.clone();
        flag[12] = 2;
        assert_eq!(decl.validate(&flag), Err(BadData::BadBool));
        let mut huge = good;
        huge[13..17].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decl.validate(&huge), Err(BadData::TooLong));
    }

    #[test]
    fn values_round_trip_through_json() {
        let decl = camera();
        let data = encoded(1.5, 2.0, true, b"\x01\xff", -3);
        let values = decl.to_json(&data).unwrap();
        assert_eq!(values[3], Value::String("01ff".into()));
        assert_eq!(
            decl.from_json(|field| {
                decl.layout
                    .iter()
                    .position(|f| f == field)
                    .map(|at| &values[at])
            }),
            data
        );
    }

    #[test]
    fn a_layout_change_keeps_the_fields_that_match_and_zeroes_the_rest() {
        let old = camera();
        let new = decl(r#"[["x","f64"],["yaw","f64"],["n","i16"],["extra","u32"]]"#);
        let data = encoded(1.5, 2.0, true, b"ab", -3);
        let migrated = new.migrate(&old, &data);
        assert_eq!(new.validate(&migrated), Ok(()));
        let values = new.to_json(&migrated).unwrap();
        assert_eq!(
            values,
            [
                Value::from(1.5),
                Value::from(0.0),
                Value::from(-3),
                Value::from(0)
            ]
        );
        assert_eq!(new.migrate(&old, b"short"), new.zero());
    }

    #[test]
    fn wrong_json_values_start_zero() {
        let decl = decl(r#"[["a","u8"],["b","u8"]]"#);
        let values = [Value::from(300), Value::from(7)];
        let data = decl.from_json(|field| Some(&values[usize::from(field.name == "b")]));
        assert_eq!(data, [0, 7]);
    }
}
