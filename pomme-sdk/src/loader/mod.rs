//! Bridges for the loaders' registry sync: what a server of a loader tells its
//! client about the registry ids of its blocks, items and menus, read into
//! `registry::bind_*`.
//!
//! A bridge mod calls [`fabric::install`] or [`neoforge::install`] in its
//! `register` lifecycle and declares the channels the loader uses under
//! `server` in its manifest (see `examples/fabric-bridge` and
//! `examples/neoforge-bridge`). The wire readers ([`fabric`], [`neoforge`]) and
//! [`plan::plan`] run anywhere; the `install` functions need the host.

pub mod fabric;
pub mod neoforge;
pub mod plan;
mod wire;

pub use wire::{Entries, Reader, Registries, WireError};
