//! State segments: fixed blocks of typed fields the host owns, declared under
//! `state` in the manifest and written as a `#[state]` struct. The host
//! keeps one lock per segment, saves `persist` ones under `config/`, and lets
//! the mods that require or suggest the owner read the segment through the same
//! struct declared in their own crate with `owner`.

pub use pomme_sdk_macros::state;

use crate::bindings::pomme::mods::state;
use crate::convert::Cross;

mirror_error! {
    state::StateError =>
    pub enum StateError {
        Absent = "absent",
        NoAccess = "no-access",
        NotDeclared = "not-declared",
        LayoutMismatch = "layout-mismatch",
        Conflict = "conflict",
        BadData = "bad-data",
    }
}

const CONFLICT_RETRIES: usize = 16;

/// A field type a segment can hold.
pub trait StateField: Sized {
    const TYPE: &'static str;

    fn encode(&self, out: &mut Vec<u8>);

    fn decode(input: &mut &[u8]) -> Option<Self>;
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (head, rest) = input.split_at_checked(len)?;
    *input = rest;
    Some(head)
}

macro_rules! numeric {
    ($($ty:ident),*) => {$(
        impl StateField for $ty {
            const TYPE: &'static str = stringify!($ty);

            fn encode(&self, out: &mut Vec<u8>) {
                out.extend(self.to_le_bytes());
            }

            fn decode(input: &mut &[u8]) -> Option<Self> {
                Some(Self::from_le_bytes(take(input, size_of::<Self>())?.try_into().ok()?))
            }
        }
    )*};
}

numeric!(u8, u16, u32, u64, i8, i16, i32, i64, f32, f64);

impl StateField for bool {
    const TYPE: &'static str = "bool";

    fn encode(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }

    fn decode(input: &mut &[u8]) -> Option<Self> {
        match take(input, 1)? {
            [0] => Some(false),
            [1] => Some(true),
            _ => None,
        }
    }
}

impl StateField for Vec<u8> {
    const TYPE: &'static str = "bytes";

    fn encode(&self, out: &mut Vec<u8>) {
        out.extend(u32::try_from(self.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend(self);
    }

    fn decode(input: &mut &[u8]) -> Option<Self> {
        let len = u32::decode(input)? as usize;
        take(input, len).map(<[u8]>::to_vec)
    }
}

/// A `#[state]` struct. The macro implements it.
pub trait Segment: Sized {
    const OWNER: &'static str;
    const NAME: &'static str;
    const LAYOUT: &'static str;

    fn encode(&self) -> Vec<u8>;

    fn decode(data: &[u8]) -> Option<Self>;
}

fn read_with_revision<S: Segment>() -> Result<(u64, S), StateError> {
    let snapshot = state::read(S::OWNER, S::NAME, S::LAYOUT).map_err(Cross::cross)?;
    let value = S::decode(&snapshot.data).ok_or(StateError::BadData)?;
    Ok((snapshot.revision, value))
}

/// The segment as it is now.
pub fn read<S: Segment>() -> Result<S, StateError> {
    read_with_revision().map(|(_, value)| value)
}

/// Changes the segment with `change`, which runs again on a fresh copy when
/// another instance wrote in between. Only the owner or a mod it grants access
/// to may write.
pub fn update<S: Segment, R>(mut change: impl FnMut(&mut S) -> R) -> Result<R, StateError> {
    for _ in 0..CONFLICT_RETRIES {
        let (revision, mut value) = read_with_revision::<S>()?;
        let result = change(&mut value);
        let written = state::write(S::OWNER, S::NAME, S::LAYOUT, revision, &value.encode());
        match written.cross() {
            Ok(()) => return Ok(result),
            Err(StateError::Conflict) => {}
            Err(error) => return Err(error),
        }
    }
    Err(StateError::Conflict)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: StateField + PartialEq + std::fmt::Debug>(value: T) {
        let mut out = Vec::new();
        value.encode(&mut out);
        let mut input = out.as_slice();
        assert_eq!(T::decode(&mut input), Some(value));
        assert!(input.is_empty());
    }

    #[test]
    fn every_field_type_round_trips_in_the_hosts_encoding() {
        round_trip(true);
        round_trip(200_u8);
        round_trip(-5_i16);
        round_trip(u64::MAX);
        round_trip(1.5_f32);
        round_trip(-0.25_f64);
        round_trip(vec![1_u8, 2, 3]);
        let mut out = Vec::new();
        vec![9_u8].encode(&mut out);
        assert_eq!(out, [1, 0, 0, 0, 9]);
    }

    #[test]
    fn short_or_invalid_input_does_not_decode() {
        assert_eq!(u32::decode(&mut [1, 2].as_slice()), None);
        assert_eq!(bool::decode(&mut [2].as_slice()), None);
        assert_eq!(Vec::<u8>::decode(&mut [5, 0, 0, 0, 1].as_slice()), None);
    }
}
