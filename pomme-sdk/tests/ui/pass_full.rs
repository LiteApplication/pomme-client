use pomme_sdk::{InputFrame, RenderView, hook, lifecycle, mod_main};

mod_main!("pass_full.json");

#[hook(build_view)]
fn view(view: &mut RenderView) {
    view.fov = 90.0;
}

#[hook(filter_input)]
fn input(frame: &mut InputFrame) {
    frame.clear_movement();
}

#[lifecycle(tick_end)]
fn tick() {}

fn main() {
    assert_eq!(ids::MOD_ID, "demo");
    assert_eq!(ids::KEY_TOGGLE.to_string(), "demo:toggle");
}
