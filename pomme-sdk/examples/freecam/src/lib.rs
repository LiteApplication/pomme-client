use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use pomme_sdk::{InputFrame, RenderView, hook, lifecycle, mod_main, paths};
use serde::{Deserialize, Serialize};

mod_main!("pomme.mod.json");

const MAX_PITCH: f32 = 90.0;

#[derive(Serialize, Deserialize)]
struct Config {
    speed: f64,
}

impl Default for Config {
    fn default() -> Self {
        Self { speed: 0.5 }
    }
}

struct Camera {
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
}

#[derive(Default)]
struct State {
    config: Config,
    last_view: Option<RenderView>,
    camera: Option<Camera>,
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

// TODO: toggle through the `ids::KEY_TOGGLE` keybind once the host has a
// keybind import.
#[hook(filter_input)]
fn hold_player(frame: &mut InputFrame) {
    STATE.with_borrow_mut(|state| {
        let chord = frame.jump && frame.sneak;
        if chord && !state.chord_held {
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
        state.chord_held = chord;
        let speed = state.config.speed;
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
