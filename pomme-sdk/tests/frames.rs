use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use pomme_mods::{FrameFilter, FrameOutcome, FramePhase, Hook, ModHost};

mod common;

use common::{Installed, build, install};

const TRANSLATOR: &str = "translator";
const SPLIT_ID: u8 = 0x70;
const WAIT: Duration = Duration::from_secs(30);

fn translator_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(TRANSLATOR, ""))
}

/// The filter once the mod's frames instance is up: it starts on its own
/// thread.
fn ready_filter(host: &ModHost) -> FrameFilter {
    let filter = host.frame_filter();
    let started = Instant::now();
    while filter.inbound(FramePhase::Game, &[SPLIT_ID]) == FrameOutcome::Pass {
        assert!(
            started.elapsed() < WAIT,
            "the frames instance never answered"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    filter
}

fn replaced(frames: &[&[u8]]) -> FrameOutcome {
    FrameOutcome::Replace(frames.iter().map(|frame| frame.to_vec()).collect())
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_mod_with_frames_hooks_gets_a_filter_and_others_do_not() {
    let Installed { dir: _dir, host } = install(TRANSLATOR, translator_wasm());
    assert_eq!(host.chain(Hook::FramesIn).collect::<Vec<_>>(), [TRANSLATOR]);
    assert_eq!(
        host.chain(Hook::FramesOut).collect::<Vec<_>>(),
        [TRANSLATOR]
    );
    assert_eq!(
        ModHost::default()
            .frame_filter()
            .inbound(FramePhase::Game, &[1]),
        FrameOutcome::Pass
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn inbound_frames_are_passed_split_or_dropped() {
    let Installed { dir: _dir, host } = install(TRANSLATOR, translator_wasm());
    let filter = ready_filter(&host);
    assert_eq!(
        filter.inbound(FramePhase::Game, &[0x20, 1, 2]),
        FrameOutcome::Pass
    );
    assert_eq!(
        filter.inbound(FramePhase::Game, &[0x70, 9, 8]),
        replaced(&[&[0x71, 9, 8], &[0x72, 9, 8]])
    );
    assert_eq!(filter.inbound(FramePhase::Game, &[0x7e, 1]), replaced(&[]));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn outbound_frames_are_passed_renamed_or_dropped() {
    let Installed { dir: _dir, host } = install(TRANSLATOR, translator_wasm());
    let filter = ready_filter(&host);
    assert_eq!(
        filter.outbound(FramePhase::Game, &[0x20, 1]),
        FrameOutcome::Pass
    );
    assert_eq!(
        filter.outbound(FramePhase::Game, &[0x60, 5]),
        replaced(&[&[0x61, 5]])
    );
    assert_eq!(filter.outbound(FramePhase::Game, &[0x6e]), replaced(&[]));
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn configuration_frames_reach_their_own_handlers() {
    let Installed { dir: _dir, host } = install(TRANSLATOR, translator_wasm());
    let filter = ready_filter(&host);
    let config = FramePhase::Configuration;
    assert_eq!(filter.inbound(config, &[0x20, 1]), FrameOutcome::Pass);
    assert_eq!(filter.inbound(config, &[0x70, 9]), FrameOutcome::Pass);
    assert_eq!(filter.inbound(config, &[0x7d, 1]), replaced(&[]));
    assert_eq!(filter.outbound(config, &[0x6d, 5]), replaced(&[&[0x6c, 5]]));
    assert_eq!(filter.outbound(config, &[0x60, 5]), FrameOutcome::Pass);
    assert_eq!(
        filter.inbound(FramePhase::Game, &[0x7d, 1]),
        FrameOutcome::Pass
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_filter_whose_mod_was_unloaded_lets_every_frame_through() {
    let filter = {
        let Installed { dir: _dir, host } = install(TRANSLATOR, translator_wasm());
        ready_filter(&host)
    };
    assert_eq!(
        filter.inbound(FramePhase::Game, &[0x7e, 1]),
        FrameOutcome::Pass
    );
}

#[test]
#[ignore = "builds the examples for wasm32-wasip2"]
fn a_filter_kept_by_a_connection_follows_a_reload_and_turning_the_mod_off() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(TRANSLATOR, translator_wasm());
    let filter = ready_filter(&host);
    host.reload(TRANSLATOR).expect("reloads");
    let started = Instant::now();
    while filter.inbound(FramePhase::Game, &[SPLIT_ID, 9, 8]) == FrameOutcome::Pass {
        assert!(
            started.elapsed() < WAIT,
            "the reloaded frames instance never answered"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    host.set_turned_off(TRANSLATOR, true).expect("saved");
    host.unload(TRANSLATOR);
    assert_eq!(
        filter.inbound(FramePhase::Game, &[SPLIT_ID, 9, 8]),
        FrameOutcome::Pass
    );
}
