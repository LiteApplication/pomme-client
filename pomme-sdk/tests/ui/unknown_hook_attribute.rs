use pomme_sdk::{RenderView, hook, mod_main};

mod_main!("unknown_hook_attribute.json");

#[hook(build_viw)]
fn view(_: &mut RenderView) {}

fn main() {}
