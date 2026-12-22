use pomme_sdk::hud::{HudElementRegistry, VanillaHudElements};
use pomme_sdk::tooltip::{Component, ItemTooltipCallback};
use pomme_sdk::{Identifier, LocalPlayer, lifecycle, mod_main};

mod_main!("pass_hud.json");

#[lifecycle(register)]
fn register() {
    HudElementRegistry::attach_element_after(
        VanillaHudElements::FOOD_BAR,
        Identifier::new(ids::MOD_ID, "marker"),
        |context| context.fill(0, 0, 1, 1, 0xFFFF_FFFF),
    );
    ItemTooltipCallback::register(|stack, _advanced, lines| {
        lines.add(Component::literal(&stack.id));
    });
}

fn main() {
    let _: fn() -> Option<LocalPlayer> = LocalPlayer::get;
}
