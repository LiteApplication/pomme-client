mod smoothing;

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use pomme_sdk::{InputFrame, RenderView, hook, lifecycle, mod_main, paths};
use serde::{Deserialize, Serialize};

mod_main!("pomme.mod.json");

const MAX_PITCH: f64 = 90.0;
const TICKS_PER_SECOND: f64 = 20.0;

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Config {
    speed: f64,
    smoothing: f64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            speed: 0.5,
            smoothing: 0.15,
        }
    }
}

#[derive(Clone, Copy)]
struct Camera {
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
    pitch: f64,
}

impl Camera {
    fn of(view: &RenderView) -> Self {
        Self {
            x: view.x,
            y: view.y,
            z: view.z,
            yaw: f64::from(view.yaw),
            pitch: f64::from(view.pitch),
        }
    }

    fn eased_to(self, target: Self, blend: f64) -> Self {
        let ease = |from, to| smoothing::ease(from, to, blend);
        Self {
            x: ease(self.x, target.x),
            y: ease(self.y, target.y),
            z: ease(self.z, target.z),
            yaw: ease(self.yaw, target.yaw),
            pitch: ease(self.pitch, target.pitch),
        }
    }
}

/// The movement keys the player holds, which move the camera each frame.
#[derive(Default, Clone, Copy)]
struct Keys {
    forward: bool,
    backward: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
}

impl Keys {
    fn of(frame: &InputFrame) -> Self {
        Self {
            forward: frame.forward,
            backward: frame.backward,
            left: frame.left,
            right: frame.right,
            up: frame.jump,
            down: frame.sneak,
        }
    }
}

#[derive(Default)]
struct State {
    config: Config,
    last_view: Option<RenderView>,
    keys: Keys,
    /// Where the camera is going: moved by the keys and the look.
    target: Option<Camera>,
    /// Where the camera is drawn: eased towards the target.
    shown: Option<Camera>,
    chord_held: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn config_path() -> PathBuf {
    PathBuf::from(paths::DATA).join("config.json")
}

#[lifecycle(register)]
fn load_config() {
    let config = fs::read_to_string(config_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    let config = config.unwrap_or_else(|| {
        let config = Config::default();
        if let Ok(text) = serde_json::to_string_pretty(&config)
            && let Err(error) = fs::write(config_path(), text)
        {
            eprintln!("freecam: cannot save the config: {error}");
        }
        config
    });
    println!("freecam ready, speed {}", config.speed);
    STATE.with_borrow_mut(|state| state.config = config);
}

fn step(state: &mut State, seconds: f64) {
    let Some(target) = &mut state.target else {
        return;
    };
    let keys = state.keys;
    let yaw = target.yaw.to_radians();
    let forward = f64::from(i8::from(keys.forward) - i8::from(keys.backward));
    let strafe = f64::from(i8::from(keys.left) - i8::from(keys.right));
    let distance = state.config.speed * TICKS_PER_SECOND * seconds;
    target.x += (-yaw.sin() * forward + yaw.cos() * strafe) * distance;
    target.z += (yaw.cos() * forward + yaw.sin() * strafe) * distance;
    target.y += f64::from(i8::from(keys.up) - i8::from(keys.down)) * distance;
}

#[hook(build_view)]
fn freecam(view: &mut RenderView) {
    STATE.with_borrow_mut(|state| {
        let seconds = f64::from(view.delta_seconds);
        step(state, seconds);
        let (Some(target), Some(shown)) = (state.target, state.shown) else {
            state.last_view = Some(*view);
            return;
        };
        let shown = shown.eased_to(target, smoothing::blend(state.config.smoothing, seconds));
        state.shown = Some(shown);
        view.x = shown.x;
        view.y = shown.y;
        view.z = shown.z;
        view.yaw = shown.yaw as f32;
        view.pitch = shown.pitch as f32;
    });
}

// TODO: toggle through the `ids::KEY_TOGGLE` keybind once the host has a
// keybind import.
#[hook(filter_input)]
fn hold_player(frame: &mut InputFrame) {
    STATE.with_borrow_mut(|state| {
        let chord = frame.jump && frame.sneak;
        if chord && !state.chord_held {
            let start = match (&state.target, &state.last_view) {
                (None, Some(view)) => Some(Camera::of(view)),
                _ => None,
            };
            state.target = start;
            state.shown = start;
            state.keys = Keys::default();
        }
        state.chord_held = chord;
        let Some(target) = &mut state.target else {
            return;
        };
        target.yaw += f64::from(frame.look_yaw);
        target.pitch = (target.pitch + f64::from(frame.look_pitch)).clamp(-MAX_PITCH, MAX_PITCH);
        state.keys = Keys::of(frame);
        frame.clear_movement();
        frame.clear_look();
        frame.clear_actions();
        frame.lock_hotbar();
    });
}
