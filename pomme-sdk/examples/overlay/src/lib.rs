use pomme_sdk::control::PlayerControl;
use pomme_sdk::hud::{self, DrawContext, HudElementRegistry, VanillaHudElements};
use pomme_sdk::tooltip::{self, ItemTooltipCallback};
use pomme_sdk::{Identifier, lifecycle, mod_main, text};

mod_main!("pomme.mod.json");

const LABEL: &str = "Overlay";
const LABEL_HEIGHT: i32 = 9;
const BACKGROUND: u32 = 0xFF00_0000;
const TEXT: u32 = 0xFFFF_FFFF;
const ACT_TICK: u64 = 1;
const SLOT: u8 = 4;
const NOTE: &str = "seen by overlay";
const NOTE_COLOR: u32 = 0xFFFF_AA00;

fn replace_crosshair(context: &mut DrawContext<'_>) {
    context.hide_vanilla(VanillaHudElements::CROSSHAIR);
    context.show_when_hidden();
    let width = text::width(LABEL);
    context.fill(0, 0, width, LABEL_HEIGHT, BACKGROUND);
    context.draw_text(LABEL, 0, 0, TEXT, false);
    if context.ticks() == ACT_TICK {
        PlayerControl::select_slot(SLOT);
        PlayerControl::say("hello");
        PlayerControl::command("/time set day");
    }
}

#[lifecycle(register)]
fn register() {
    hud::set_layer_hidden(VanillaHudElements::EFFECTS, true);
    ItemTooltipCallback::register(|_stack, _advanced, _lines| {
        tooltip::add_text(NOTE, Some(NOTE_COLOR));
    });
    HudElementRegistry::attach_element_after(
        VanillaHudElements::CROSSHAIR,
        Identifier::new(ids::MOD_ID, "label"),
        replace_crosshair,
    );
}
