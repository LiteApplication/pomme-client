//! A content mod with a container menu, and widgets on three screens: a label
//! and a Sort button on its own container, a button on the pause menu that
//! opens a plain screen of the mod, and that screen's Close button. A bridge
//! binds the menu's registry id from `vault:sync` lines of
//! `<menu>;<id>`.

use std::fs::OpenOptions;
use std::io::Write;

use pomme_sdk::events::{ClientScreenEvents, ScreenEvents};
use pomme_sdk::network::ClientPlayNetworking;
use pomme_sdk::registry::bind_menu;
use pomme_sdk::screens::{self, PAUSE_SCREEN};
use pomme_sdk::{Identifier, lifecycle, mod_main, paths, warn};

mod_main!("pomme.mod.json");

const VAULT: Identifier = Identifier::new("vault", "vault");
const HELP: Identifier = Identifier::new("vault", "help");
const FOREIGN: Identifier = Identifier::new("pipes", "help");
const SORT: &str = "sort";
const OPEN_HELP: &str = "help";
const CLOSE: &str = "close";
const LABEL_COLOR: u32 = 0xFF40_4040;
const WHITE: u32 = 0xFFFF_FFFF;
const VANILLA: &str = "vanilla";
const CHEST: &str = "minecraft:chest";
const FURNACE: &str = "minecraft:furnace";
const FURNACE_FUEL_SLOT: u32 = 1;
const LOG: &str = "seen.txt";

fn note(line: &str) {
    let path = format!("{}/{LOG}", paths::DATA);
    let written = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| writeln!(file, "{line}"));
    if let Err(error) = written {
        pomme_sdk::error(&format!("cannot write {LOG}: {error}"));
    }
}

fn bind_lines(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    for line in text.lines() {
        let Some((menu, id)) = line.split_once(';') else {
            warn(&format!("bad sync line {line:?}"));
            continue;
        };
        let Ok(id) = id.parse() else {
            warn(&format!("bad menu id in {line:?}"));
            continue;
        };
        if let Err(error) = bind_menu(menu, id) {
            warn(&format!("{menu} not bound: {error:?}"));
        }
    }
}

#[lifecycle(register)]
fn register() {
    ClientPlayNetworking::register_global_receiver(ids::CHANNEL_SYNC, bind_lines);
    ScreenEvents::draw().register(|frame, ui| {
        if let Some(container) = &frame.container {
            match container.menu.as_str() {
                CHEST => ui.button(VANILLA, frame.w - 54, 3, 46, 12, "Note"),
                FURNACE => {
                    if let Some(fuel) = container.slots.iter().find(|slot| slot.index == FURNACE_FUEL_SLOT) {
                        ui.draw_text("fuel", fuel.x + 20, fuel.y + 4, LABEL_COLOR, false);
                    }
                    ui.button(VANILLA, frame.w - 54, 3, 46, 12, "Note");
                }
                _ => {}
            }
        } else if frame.is(VAULT) {
            ui.draw_text("Sort and take", 48, 6, LABEL_COLOR, false);
            ui.button(SORT, frame.w - 54, 3, 46, 12, "Sort");
        } else if frame.is(PAUSE_SCREEN) {
            ui.button(OPEN_HELP, 4, 4, 80, 20, "Vault help");
        } else if frame.is(HELP) {
            let (x, y) = (frame.w / 2 - 80, frame.h / 2 - 30);
            ui.fill(x, y, 160, 60, 0xC000_0000);
            ui.draw_text("The vault sorts its items.", x + 12, y + 12, WHITE, true);
            ui.button(CLOSE, x + 50, y + 34, 60, 20, "Close");
        }
    });
    ScreenEvents::button_clicked().register(|_, button| match button {
        SORT => {
            if let Err(error) = ClientPlayNetworking::send(ids::CHANNEL_SORT, b"sort") {
                warn(&format!("sort not sent: {error:?}"));
            }
        }
        OPEN_HELP => {
            let help = if cfg!(feature = "foreign") {
                FOREIGN
            } else {
                HELP
            };
            if let Err(error) = screens::open(help) {
                note(&format!("open refused {error:?}"));
            }
        }
        CLOSE => screens::close(),
        VANILLA => note("vanilla clicked"),
        _ => {}
    });
    ClientScreenEvents::opened().register(|screen| note(&format!("opened {screen}")));
    ClientScreenEvents::closed().register(|screen| note(&format!("closed {screen}")));
}
