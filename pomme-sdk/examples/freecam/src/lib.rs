use std::cell::RefCell;

use pomme_sdk::keys::{KeyMapping, KeyMappingHelper};
use pomme_sdk::{InputFrame, RenderView, hook, info, lifecycle, mod_main};

mod_main!("pomme.mod.json");

const MAX_PITCH: f32 = 90.0;

struct Camera {
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
}

#[derive(Default)]
struct State {
    speed: f64,
    toggle: Option<KeyMapping>,
    last_view: Option<RenderView>,
    camera: Option<Camera>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn load_speed() {
    let speed = ids::SETTING_SPEED.get();
    info(&format!("freecam speed {speed}"));
    STATE.with_borrow_mut(|state| state.speed = speed);
}

#[lifecycle(register)]
fn register() {
    STATE.with_borrow_mut(|state| {
        state.toggle = Some(KeyMappingHelper::register_key_mapping(ids::KEY_TOGGLE));
    });
    load_speed();
}

#[lifecycle(config_changed)]
fn config_changed() {
    load_speed();
}

#[hook(build_view)]
fn freecam(view: &mut RenderView) {
    STATE.with_borrow_mut(|state| match &state.camera {
        Some(camera) => {
            view.x = camera.x;
            view.y = camera.y;
            view.z = camera.z;
            view.yaw = camera.yaw;
            view.pitch = camera.pitch;
        }
        None => state.last_view = Some(*view),
    });
}

#[hook(filter_input)]
fn hold_player(frame: &mut InputFrame) {
    STATE.with_borrow_mut(|state| {
        let toggled = state.toggle.map_or(0, KeyMapping::take_clicks) % 2 == 1;
        if toggled {
            state.camera = match (&state.camera, &state.last_view) {
                (None, Some(view)) => Some(Camera {
                    x: view.x,
                    y: view.y,
                    z: view.z,
                    yaw: view.yaw,
                    pitch: view.pitch,
                }),
                _ => None,
            };
        }
        let speed = state.speed;
        let Some(camera) = &mut state.camera else {
            return;
        };
        camera.yaw += frame.look_yaw;
        camera.pitch = (camera.pitch + frame.look_pitch).clamp(-MAX_PITCH, MAX_PITCH);
        let yaw = f64::from(camera.yaw).to_radians();
        let forward = f64::from(i8::from(frame.forward) - i8::from(frame.backward));
        let strafe = f64::from(i8::from(frame.left) - i8::from(frame.right));
        camera.x += (-yaw.sin() * forward + yaw.cos() * strafe) * speed;
        camera.z += (yaw.cos() * forward + yaw.sin() * strafe) * speed;
        if frame.jump != frame.sneak {
            camera.y += if frame.jump { speed } else { -speed };
        }
        frame.clear_movement();
        frame.clear_look();
    });
}
