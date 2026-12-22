//! Mod items: `items/*.json` declares the ruby and the ruby pickaxe, and
//! `blocks/ruby_block.json` has a block item. The mod reacts to using a
//! ruby and adds a line to the tooltip of its items.

use pomme_sdk::interaction::UseItemCallback;
use pomme_sdk::tooltip::{Component, ItemTooltipCallback};
use pomme_sdk::{ActionResult, info, lifecycle, mod_main};

mod_main!("pomme.mod.json");

const RUBY: &str = "gems:ruby";
const NAMESPACE_PREFIX: &str = "gems:";
const GRAY: u32 = 0xAAAAAA;

#[lifecycle(register)]
fn register() {
    UseItemCallback::event().register(|event| {
        if event.item.as_deref() == Some(RUBY) {
            info("used a ruby");
        }
        ActionResult::Pass
    });
    ItemTooltipCallback::register(|stack, _, lines| {
        if stack.id.starts_with(NAMESPACE_PREFIX) {
            lines.add(Component::literal("From the Gems mod").color(GRAY));
        }
    });
}
