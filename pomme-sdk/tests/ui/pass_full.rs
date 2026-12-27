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

#[lifecycle(register)]
fn register() -> Result<(), String> {
    Ok(())
}

#[lifecycle(tick_end)]
fn tick() {}

fn main() {
    assert_eq!(ids::MOD_ID, "demo");
    assert_eq!(ids::KEY_TOGGLE.to_string(), "demo:toggle");
    let _: pomme_sdk::Setting<f64> = ids::SETTING_SPEED;
    let _: pomme_sdk::Setting<String> = ids::SETTING_MODE;
}
