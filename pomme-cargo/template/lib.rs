use pomme_sdk::{RenderView, hook, info, keys, lifecycle, mod_main};

mod_main!("pomme.mod.json");

#[lifecycle(register)]
fn register() {
    info(&format!("height is {}", ids::SETTING_HEIGHT.get()));
}

#[hook(build_view)]
fn raise_camera(view: &mut RenderView) {
    if keys::held(ids::KEY_RAISE) {
        view.y += ids::SETTING_HEIGHT.get();
    }
}
