//! Rewrites frames with made-up packet ids: what an inbound id 0x70 carries
//! arrives as two packets 0x71 and 0x72, an inbound 0x7e is dropped, an
//! outbound 0x60 leaves as 0x61 and an outbound 0x6e is dropped.

use pomme_sdk::frames::{FrameVerdict, split_id};
use pomme_sdk::{frames, mod_main};

mod_main!("pomme.mod.json");

const SPLIT: u32 = 0x70;
const FIRST_HALF: u8 = 0x71;
const SECOND_HALF: u8 = 0x72;
const SWALLOWED_IN: u32 = 0x7e;
const RENAMED: u32 = 0x60;
const RENAMED_TO: u8 = 0x61;
const SWALLOWED_OUT: u32 = 0x6e;

fn with_id(id: u8, fields: &[u8]) -> Vec<u8> {
    [&[id][..], fields].concat()
}

#[frames(inbound)]
fn inbound(frame: &[u8]) -> FrameVerdict {
    match split_id(frame) {
        Some((SPLIT, fields)) => FrameVerdict::Replace(vec![
            with_id(FIRST_HALF, fields),
            with_id(SECOND_HALF, fields),
        ]),
        Some((SWALLOWED_IN, _)) => FrameVerdict::Drop,
        _ => FrameVerdict::Pass,
    }
}

#[frames(outbound)]
fn outbound(frame: &[u8]) -> FrameVerdict {
    match split_id(frame) {
        Some((RENAMED, fields)) => FrameVerdict::Replace(vec![with_id(RENAMED_TO, fields)]),
        Some((SWALLOWED_OUT, _)) => FrameVerdict::Drop,
        _ => FrameVerdict::Pass,
    }
}
