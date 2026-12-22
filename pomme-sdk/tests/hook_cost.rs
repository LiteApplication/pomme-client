use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use pomme_mods::{
    FrameFilter, FrameOutcome, FramePhase, Hook, HudFrame, HudLayer, ItemView, KeyEvent,
    LayerBounds, ModHost, RawEvent,
};
use tempfile::TempDir;

mod common;

use common::{build, load, put};

const OVERLAY: &str = "overlay";
const GUARD: &str = "guard";
const TRANSLATOR: &str = "translator";
const MODS: [usize; 3] = [1, 3, 10];
const CALLS: u32 = 2_000;

fn wasm(example: &'static str) -> &'static Path {
    static WASMS: OnceLock<Vec<(&str, PathBuf)>> = OnceLock::new();
    let all = WASMS.get_or_init(|| {
        [OVERLAY, GUARD, TRANSLATOR]
            .map(|example| (example, build(example, "")))
            .into()
    });
    all.iter()
        .find(|(name, _)| *name == example)
        .map(|(_, path)| path.as_path())
        .expect("a built example")
}

/// `count` copies of an example, each under its own id.
fn host_of(example: &'static str, count: usize) -> (TempDir, ModHost) {
    let dir = TempDir::new().expect("temp dir");
    for copy in 0..count {
        put(&dir, example, wasm(example));
        let id = format!("{example}{copy}");
        let mods = dir.path().join("mods");
        fs::rename(mods.join(example), mods.join(&id)).expect("rename");
        let manifest = mods.join(&id).join("pomme.mod.json");
        let text = fs::read_to_string(&manifest).expect("manifest");
        let text = text.replace(
            &format!("\"id\": \"{example}\""),
            &format!("\"id\": \"{id}\""),
        );
        fs::write(manifest, text).expect("manifest");
    }
    let host = load(&dir);
    (dir, host)
}

fn per_call(mut call: impl FnMut()) -> Duration {
    call();
    let started = Instant::now();
    for _ in 0..CALLS {
        call();
    }
    started.elapsed() / CALLS
}

/// The example commands collide when copied, so one guard is measured and the
/// chain, which asks each mod in turn, is that many times the cost.
fn raw_input_cost(key: &RawEvent, count: usize) -> Duration {
    let (_dir, mut host) = host_of(GUARD, 1);
    assert_eq!(host.chain(Hook::RawInput).count(), 1);
    per_call(|| {
        let _ = host.raw_input(key);
    }) * u32::try_from(count).expect("a small count")
}

fn hud() -> HudFrame {
    HudFrame {
        width: 320,
        height: 240,
        ticks: 0,
        gui_hidden: false,
        layers: vec![LayerBounds {
            layer: HudLayer::Crosshair,
            x: 152,
            y: 112,
            w: 15,
            h: 15,
            icon_offsets: Vec::new(),
        }],
    }
}

fn ready(filter: &FrameFilter) {
    let started = Instant::now();
    while filter.inbound(FramePhase::Game, &[0x70]) == FrameOutcome::Pass {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "frames instance"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Prints what each per-frame hook costs with 1, 3 and 10 mods on it: the
/// table in docs/mods/hook-cost.md comes from this. Run it with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a measurement: run with --nocapture"]
fn per_frame_hook_cost_with_one_three_and_ten_mods() {
    let stack = ItemView {
        id: "minecraft:stick".to_owned(),
        count: 1,
        food: None,
    };
    let key = RawEvent::Key(KeyEvent {
        code: "KeyH".to_owned(),
        pressed: true,
        repeat: false,
        modifiers: 0,
    });
    let frame = hud();
    for count in MODS {
        let (_dir, mut host) = host_of(OVERLAY, count);
        assert_eq!(host.chain(Hook::Hud).count(), count);
        let draw_hud = per_call(|| {
            host.draw_hud(&frame);
        });
        let tooltip = per_call(|| {
            host.item_tooltip(&stack, false);
        });
        let raw_input = raw_input_cost(&key, count);
        let (_dir, host) = host_of(TRANSLATOR, count);
        assert_eq!(host.chain(Hook::FramesIn).count(), count);
        let filter = host.frame_filter();
        ready(&filter);
        let inbound = per_call(|| {
            let _ = filter.inbound(FramePhase::Game, &[0x20, 1, 2]);
        });
        let outbound = per_call(|| {
            let _ = filter.outbound(FramePhase::Game, &[0x20, 1]);
        });
        println!(
            "mods {count:>2}  draw_hud {draw_hud:?}  item_tooltip {tooltip:?}  raw_input {raw_input:?} (one mod, times the count)  frames_in {inbound:?}  frames_out {outbound:?}"
        );
    }
}
