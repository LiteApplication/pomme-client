use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{FrameOutcome, Hook};

mod common;

use common::{Installed, build, install};

const TRANSLATOR: &str = "translator";

fn translator_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(TRANSLATOR, ""))
}

fn replaced(frames: &[&[u8]]) -> FrameOutcome {
    FrameOutcome::Replace(frames.iter().map(|frame| frame.to_vec()).collect())
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_mod_with_frames_hooks_gets_a_filter_and_others_do_not() {
    let Installed { host, .. } = install(TRANSLATOR, translator_wasm());
    assert_eq!(host.chain(Hook::FramesIn).collect::<Vec<_>>(), [TRANSLATOR]);
    assert_eq!(
        host.chain(Hook::FramesOut).collect::<Vec<_>>(),
        [TRANSLATOR]
    );
    assert!(host.frame_filter().is_some());
    assert!(pomme_mods::ModHost::default().frame_filter().is_none());
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn inbound_frames_are_passed_split_or_dropped() {
    let Installed { host, .. } = install(TRANSLATOR, translator_wasm());
    let filter = host.frame_filter().expect("a filter");
    assert_eq!(filter.inbound(&[0x20, 1, 2]), FrameOutcome::Pass);
    assert_eq!(
        filter.inbound(&[0x70, 9, 8]),
        replaced(&[&[0x71, 9, 8], &[0x72, 9, 8]])
    );
    assert_eq!(filter.inbound(&[0x7e, 1]), replaced(&[]));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn outbound_frames_are_passed_renamed_or_dropped() {
    let Installed { host, .. } = install(TRANSLATOR, translator_wasm());
    let filter = host.frame_filter().expect("a filter");
    assert_eq!(filter.outbound(&[0x20, 1]), FrameOutcome::Pass);
    assert_eq!(filter.outbound(&[0x60, 5]), replaced(&[&[0x61, 5]]));
    assert_eq!(filter.outbound(&[0x6e]), replaced(&[]));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_filter_whose_mod_was_unloaded_lets_every_frame_through() {
    let filter = {
        let Installed { host, .. } = install(TRANSLATOR, translator_wasm());
        host.frame_filter().expect("a filter")
    };
    assert_eq!(filter.inbound(&[0x7e, 1]), FrameOutcome::Pass);
}
