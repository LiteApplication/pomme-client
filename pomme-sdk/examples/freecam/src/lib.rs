mod smoothing;

use std::cell::RefCell;

use pomme_sdk::keys::{KeyMapping, KeyMappingHelper};
use pomme_sdk::{InputFrame, RenderView, hook, info, lifecycle, mod_main};

mod_main!("pomme.mod.json");

const MAX_PITCH: f64 = 90.0;
const TICKS_PER_SECOND: f64 = 20.0;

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
    speed: f64,
    smoothing: f64,
    toggle: Option<KeyMapping>,
    last_view: Option<RenderView>,
    keys: Keys,
    /// Where the camera is going: moved by the keys and the look.
    target: Option<Camera>,
    /// Where the camera is drawn: eased towards the target.
    shown: Option<Camera>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn load_settings() {
    let speed = ids::SETTING_SPEED.get();
    let smoothing = ids::SETTING_SMOOTHING.get();
    info(&format!("freecam speed {speed}, smoothing {smoothing}"));
    STATE.with_borrow_mut(|state| {
        state.speed = speed;
        state.smoothing = smoothing;
    });
}

#[lifecycle(register)]
fn register() {
    STATE.with_borrow_mut(|state| {
        state.toggle = Some(KeyMappingHelper::register_key_mapping(ids::KEY_TOGGLE));
    });
    load_settings();
}

#[lifecycle(config_changed)]
fn config_changed() {
    load_settings();
}

fn step(state: &mut State, seconds: f64) {
    let Some(target) = &mut state.target else {
        return;
    };
    let keys = state.keys;
    let yaw = target.yaw.to_radians();
    let forward = f64::from(i8::from(keys.forward) - i8::from(keys.backward));
    let strafe = f64::from(i8::from(keys.left) - i8::from(keys.right));
    let distance = state.speed * TICKS_PER_SECOND * seconds;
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
        let shown = shown.eased_to(target, smoothing::blend(state.smoothing, seconds));
        state.shown = Some(shown);
        view.x = shown.x;
        view.y = shown.y;
        view.z = shown.z;
        view.yaw = shown.yaw as f32;
        view.pitch = shown.pitch as f32;
    });
}

#[hook(filter_input)]
fn hold_player(frame: &mut InputFrame) {
    STATE.with_borrow_mut(|state| {
        let toggled = state.toggle.map_or(0, KeyMapping::take_clicks) % 2 == 1;
        if toggled {
            let start = match (&state.target, &state.last_view) {
                (None, Some(view)) => Some(Camera::of(view)),
                _ => None,
            };
            state.target = start;
            state.shown = start;
            state.keys = Keys::default();
        }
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
