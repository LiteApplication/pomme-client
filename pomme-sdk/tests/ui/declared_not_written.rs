use pomme_sdk::{RenderView, hook, mod_main};

mod_main!("declared_not_written.json");

#[hook(build_view)]
fn view(_: &mut RenderView) {}

fn main() {}
