//! The primitives of a loader's registry packets: vanilla's `FriendlyByteBuf`
//! varints, length-prefixed strings and identifiers.

use std::collections::BTreeMap;
use std::fmt;

/// The longest string vanilla reads from a packet, in characters, which is up
/// to three bytes each.
const MAX_STRING_BYTES: usize = 32_767 * 3;
const VARINT_BYTES: usize = 5;
const CONTINUE_BIT: u8 = 0x80;
const VALUE_BITS: u8 = 0x7f;
const BITS_PER_VARINT_BYTE: usize = 7;
const DEFAULT_NAMESPACE: &str = "minecraft";

/// A registry of a sync: its entries by raw id.
pub type Entries = BTreeMap<u32, String>;

/// The registries of a sync by name, `minecraft:block` for example.
pub type Registries = BTreeMap<String, Entries>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    Truncated,
    VarIntTooLong,
    NotUtf8,
    StringTooLong,
    Trailing(usize),
    NegativeId(i64),
    DuplicateId { registry: String, id: u32 },
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "the packet ends inside a value"),
            Self::VarIntTooLong => write!(f, "a varint is longer than five bytes"),
            Self::NotUtf8 => write!(f, "a string is not UTF-8"),
            Self::StringTooLong => write!(f, "a string is longer than vanilla allows"),
            Self::Trailing(bytes) => write!(f, "{bytes} bytes follow the last value"),
            Self::NegativeId(id) => write!(f, "the raw id {id} is not a registry id"),
            Self::DuplicateId { registry, id } => {
                write!(f, "{registry} gives the raw id {id} to two entries")
            }
        }
    }
}

impl std::error::Error for WireError {}

pub struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    #[must_use]
    pub fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    #[must_use]
    pub fn remaining(&self) -> usize {
        self.data.len()
    }

    pub fn byte(&mut self) -> Result<u8, WireError> {
        let (first, rest) = self.data.split_first().ok_or(WireError::Truncated)?;
        self.data = rest;
        Ok(*first)
    }

    /// Vanilla `readVarInt`: seven bits per byte, low bits first; a fifth
    /// byte's bits above the 32nd are dropped as in Java's `int`.
    pub fn varint(&mut self) -> Result<i32, WireError> {
        let mut value = 0u32;
        for index in 0..VARINT_BYTES {
            let byte = self.byte()?;
            value |= u32::from(byte & VALUE_BITS) << (index * BITS_PER_VARINT_BYTE);
            if byte & CONTINUE_BIT == 0 {
                return Ok(value as i32);
            }
        }
        Err(WireError::VarIntTooLong)
    }

    /// A varint that counts what follows, so it cannot be negative or
    /// promise more entries than there are bytes left.
    pub fn count(&mut self) -> Result<usize, WireError> {
        let count = self.varint()?;
        let count = usize::try_from(count).map_err(|_| WireError::NegativeId(i64::from(count)))?;
        if count > self.remaining() {
            return Err(WireError::Truncated);
        }
        Ok(count)
    }

    /// Vanilla `readUtf`: a varint byte length, then UTF-8.
    pub fn utf(&mut self) -> Result<&'a str, WireError> {
        let length = self.count()?;
        if length > MAX_STRING_BYTES {
            return Err(WireError::StringTooLong);
        }
        let (text, rest) = self.data.split_at(length);
        self.data = rest;
        std::str::from_utf8(text).map_err(|_| WireError::NotUtf8)
    }

    /// Vanilla `readIdentifier`: a string, `minecraft` without a namespace.
    pub fn identifier(&mut self) -> Result<String, WireError> {
        let text = self.utf()?;
        Ok(if text.contains(':') {
            text.to_owned()
        } else {
            format!("{DEFAULT_NAMESPACE}:{text}")
        })
    }

    pub fn finish(self) -> Result<(), WireError> {
        match self.data.len() {
            0 => Ok(()),
            rest => Err(WireError::Trailing(rest)),
        }
    }
}

/// The name of an identifier from its namespace and path, with the empty
/// namespace Fabric writes for `minecraft` filled in.
#[must_use]
pub fn named(namespace: &str, path: &str) -> String {
    let namespace = if namespace.is_empty() {
        DEFAULT_NAMESPACE
    } else {
        namespace
    };
    format!("{namespace}:{path}")
}

/// A raw id from a varint: registry ids are never negative.
pub fn raw_id(value: i64) -> Result<u32, WireError> {
    u32::try_from(value).map_err(|_| WireError::NegativeId(value))
}

/// Adds an entry, refusing a second one with the same raw id.
pub fn insert(
    entries: &mut Entries,
    registry: &str,
    id: u32,
    name: String,
) -> Result<(), WireError> {
    match entries.insert(id, name) {
        None => Ok(()),
        Some(_) => Err(WireError::DuplicateId {
            registry: registry.to_owned(),
            id,
        }),
    }
}

/// Bytes from the fixtures' hex text.
#[cfg(test)]
pub(crate) fn hex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_varint_reads_seven_bits_a_byte_low_first() {
        let read = |bytes: &[u8]| Reader::new(bytes).varint();
        assert_eq!(read(&[0x00]), Ok(0));
        assert_eq!(read(&[0x7f]), Ok(127));
        assert_eq!(read(&[0x80, 0x01]), Ok(128));
        assert_eq!(read(&[0xff, 0xff, 0x7f]), Ok(2_097_151));
        assert_eq!(read(&[0xfd, 0xff, 0xff, 0xff, 0x0f]), Ok(-3));
        assert_eq!(
            read(&[0x80, 0x80, 0x80, 0x80, 0x80]),
            Err(WireError::VarIntTooLong)
        );
        assert_eq!(read(&[0x80]), Err(WireError::Truncated));
    }

    #[test]
    fn a_string_is_a_byte_length_and_utf8() {
        let mut reader = Reader::new(b"\x05stone\x00\x09minecraft");
        assert_eq!(reader.utf(), Ok("stone"));
        assert_eq!(reader.utf(), Ok(""));
        assert_eq!(reader.remaining(), 10);
        assert_eq!(Reader::new(b"\x03ab").utf(), Err(WireError::Truncated));
        assert_eq!(Reader::new(b"\x02\xff\xfe").utf(), Err(WireError::NotUtf8));
    }

    #[test]
    fn an_identifier_without_a_namespace_is_vanillas() {
        assert_eq!(
            Reader::new(b"\x05stone").identifier().as_deref(),
            Ok("minecraft:stone")
        );
        assert_eq!(
            Reader::new(b"\x09gems:ruby").identifier().as_deref(),
            Ok("gems:ruby")
        );
        assert_eq!(named("", "stone"), "minecraft:stone");
        assert_eq!(named("gems", "ruby"), "gems:ruby");
    }

    #[test]
    fn a_count_cannot_promise_more_than_the_packet_holds() {
        assert_eq!(
            Reader::new(&[0x05, 0x01]).count(),
            Err(WireError::Truncated)
        );
        assert!(
            Reader::new(&[0xff, 0xff, 0xff, 0xff, 0x0f])
                .count()
                .is_err()
        );
        assert_eq!(Reader::new(&[0x01, 0x01]).count(), Ok(1));
    }

    #[test]
    fn a_raw_id_is_not_negative_and_not_taken_twice() {
        assert_eq!(raw_id(-1), Err(WireError::NegativeId(-1)));
        let mut entries = Entries::new();
        insert(&mut entries, "minecraft:block", 1, "minecraft:stone".into()).unwrap();
        assert!(matches!(
            insert(&mut entries, "minecraft:block", 1, "minecraft:dirt".into()),
            Err(WireError::DuplicateId { id: 1, .. })
        ));
    }
}
