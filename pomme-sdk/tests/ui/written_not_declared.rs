use pomme_sdk::{InputFrame, RenderView, hook, mod_main};

mod_main!("written_not_declared.json");

#[hook(build_view)]
fn view(_: &mut RenderView) {}

#[hook(filter_input)]
fn input(_: &mut InputFrame) {}

fn main() {}
