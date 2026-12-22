use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pomme_mods::{
    DrawOp, DrawRect, DrawText, Hook, MenuBinding, ModHost, OutgoingPayload, ScreenBackground,
    ScreenButton, ScreenContribution, ScreenFrame, ScreenRequest, SlotRule,
};
use tempfile::TempDir;

mod common;

use common::{Installed, build, install, load};

const EXAMPLE: &str = "vault";
const VAULT: &str = "vault:vault";
const HELP: &str = "vault:help";
const PAUSE: &str = "minecraft:pause";
const GUI_WIDTH: i32 = 320;
const GUI_HEIGHT: i32 = 180;

fn built_wasm(features: &'static str) -> &'static Path {
    static PLAIN: OnceLock<PathBuf> = OnceLock::new();
    static FOREIGN: OnceLock<PathBuf> = OnceLock::new();
    let cell = if features.is_empty() {
        &PLAIN
    } else {
        &FOREIGN
    };
    cell.get_or_init(|| build(EXAMPLE, features))
}

fn frame(screen: &str, panel: [i32; 4]) -> ScreenFrame {
    let [x, y, w, h] = panel;
    ScreenFrame {
        screen: screen.to_owned(),
        width: GUI_WIDTH,
        height: GUI_HEIGHT,
        x,
        y,
        w,
        h,
        mouse_x: 0,
        mouse_y: 0,
        ticks: 0,
        container: None,
    }
}

fn container() -> ScreenFrame {
    frame(VAULT, [72, 7, 176, 166])
}

fn whole(screen: &str) -> ScreenFrame {
    frame(screen, [0, 0, GUI_WIDTH, GUI_HEIGHT])
}

fn sent(channel: &str, data: &[u8]) -> OutgoingPayload {
    OutgoingPayload {
        channel: channel.to_owned(),
        data: data.to_vec(),
    }
}

fn button(id: &str, rect: [i32; 4], label: &str) -> ScreenButton {
    let [x, y, w, h] = rect;
    ScreenButton {
        id: id.to_owned(),
        x,
        y,
        w,
        h,
        label: label.to_owned(),
        enabled: true,
    }
}

fn connected(host: &mut ModHost) {
    host.connection_started();
    host.server_registered(["vault:sort".to_owned(), "vault:sync".to_owned()]);
}

fn seen(dir: &TempDir, mod_id: &str) -> Vec<String> {
    fs::read_to_string(dir.path().join("mod-data").join(mod_id).join("seen.txt"))
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn rewrite_manifest(dir: &TempDir, edit: impl Fn(&str) -> String) -> ModHost {
    let path = dir.path().join("mods/vault/pomme.mod.json");
    let text = fs::read_to_string(&path).expect("manifest");
    fs::write(&path, edit(&text)).expect("manifest written");
    load(dir)
}

fn copy_as(dir: &TempDir, id: &str, edit: impl Fn(&str) -> String) {
    let from = dir.path().join("mods/vault");
    let to = dir.path().join("mods").join(id);
    fs::create_dir_all(&to).expect("package dir");
    fs::copy(from.join("mod.wasm"), to.join("mod.wasm")).expect("wasm");
    let manifest = fs::read_to_string(from.join("pomme.mod.json")).expect("manifest");
    fs::write(to.join("pomme.mod.json"), edit(&manifest)).expect("manifest written");
}

fn rename(manifest: &str, extra: &str) -> String {
    let id = if extra.is_empty() {
        r#""id": "vault2""#.to_owned()
    } else {
        format!(r#""id": "vault2", {extra}"#)
    };
    manifest
        .replace(r#""id": "vault""#, &id)
        .replace(r#""namespace": "vault""#, r#""namespace": "vault2""#)
}

fn contribution_of<'a>(
    contributions: &'a [ScreenContribution],
    mod_id: &str,
) -> &'a ScreenContribution {
    contributions
        .iter()
        .find(|contribution| contribution.mod_id == mod_id)
        .expect("the mod contributed")
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_layout_of_the_mods_container_is_read_from_its_package() {
    let Installed { dir: _dir, host } = install(EXAMPLE, built_wasm(""));
    let layout = host.screen_layout(VAULT).expect("a layout");
    assert_eq!(layout.menu, VAULT);
    assert_eq!(layout.slot_count(), 19);
    assert_eq!(layout.contents()[18], [80, 54]);
    let rules = layout.slot_rules();
    assert_eq!(rules.len(), 19);
    assert!(rules[..18].iter().all(|rule| *rule
        == SlotRule {
            take_only: false,
            max_stack: None,
            group: 0,
            quick_move: None,
            from_inventory: true,
        }));
    assert_eq!(
        rules[18],
        SlotRule {
            take_only: true,
            max_stack: Some(16),
            group: 1,
            quick_move: None,
            from_inventory: true,
        }
    );
    assert_eq!(layout.background, ScreenBackground::Color(0xFFC6_C6C6));
    assert!(host.screen_layout("vault:other").is_none());
    assert!(host.screen_layout("pipes:vault").is_none());
    assert!(host.entries().all(|entry| entry.screen_problems.is_empty()));
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_mod_draws_a_label_and_a_button_on_its_container_and_a_button_on_the_pause_menu() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm(""));
    assert!(host.wants(Hook::Screens));
    let drawn = host.draw_screen(&container());
    let own = contribution_of(&drawn, "vault");
    assert_eq!(own.buttons, [button("sort", [122, 3, 46, 12], "Sort")]);
    assert_eq!(
        own.ops,
        [DrawOp::Text(DrawText {
            x: 48,
            y: 6,
            text: "Sort and take".to_owned(),
            color: 0xFF40_4040,
            shadow: false,
        })]
    );
    let paused = host.draw_screen(&whole(PAUSE));
    assert_eq!(
        contribution_of(&paused, "vault").buttons,
        [button("help", [4, 4, 80, 20], "Vault help")]
    );
    assert!(host.draw_screen(&whole("minecraft:container")).is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_plain_screen_of_the_mod_is_a_rectangle_a_text_and_a_close_button() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm(""));
    let drawn = host.draw_screen(&whole(HELP));
    let own = contribution_of(&drawn, "vault");
    let (x, y) = (GUI_WIDTH / 2 - 80, GUI_HEIGHT / 2 - 30);
    assert_eq!(
        own.ops[0],
        DrawOp::Rect(DrawRect {
            x,
            y,
            w: 160,
            h: 60,
            color: 0xC000_0000,
        })
    );
    assert!(matches!(&own.ops[1], DrawOp::Text(text) if text.text == "The vault sorts its items."));
    assert_eq!(
        own.buttons,
        [button("close", [x + 50, y + 34, 60, 20], "Close")]
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_press_sends_the_sort_payload_opens_the_help_screen_and_closes_it() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm(""));
    connected(&mut host);
    host.screen_clicked("vault", VAULT, "sort");
    assert_eq!(host.take_payloads(), [sent("vault:sort", b"sort")]);
    host.screen_clicked("vault", PAUSE, "help");
    host.screen_clicked("vault", HELP, "close");
    host.screen_clicked("vault", HELP, "unknown");
    assert_eq!(
        host.take_screen_requests(),
        [
            ScreenRequest::Open {
                mod_id: "vault".to_owned(),
                screen: HELP.to_owned()
            },
            ScreenRequest::Close {
                mod_id: "vault".to_owned()
            },
        ]
    );
    assert!(host.take_screen_requests().is_empty());
    host.screen_clicked("nobody", VAULT, "sort");
    assert!(host.take_payloads().is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_mod_cannot_open_the_screen_of_another_mod() {
    let Installed { dir, mut host } = install(EXAMPLE, built_wasm("foreign"));
    host.screen_clicked("vault", PAUSE, "help");
    assert!(host.take_screen_requests().is_empty());
    let refusals = seen(&dir, "vault");
    assert!(
        matches!(refusals.as_slice(), [line] if line.contains("not-yours")),
        "{refusals:?}"
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn menu_bindings_are_kept_only_for_menus_with_a_layout() {
    let Installed {
        dir: _dir,
        mut host,
    } = install(EXAMPLE, built_wasm(""));
    connected(&mut host);
    host.receive_payload(
        "vault:sync",
        b"vault:vault;7\nvault:ghost;8\nother:vault;9\nvault:vault;nope\nbroken",
    );
    assert_eq!(
        host.take_menu_bindings(),
        [MenuBinding {
            menu: VAULT.to_owned(),
            id: 7
        }]
    );
    assert!(host.take_menu_bindings().is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_events_mods_hear_which_screen_opened_and_which_closed() {
    let Installed { dir, mut host } = install(EXAMPLE, built_wasm(""));
    host.screen_changed(Some(VAULT), None);
    host.screen_changed(Some(HELP), Some(VAULT));
    host.screen_changed(None, Some(HELP));
    assert_eq!(
        seen(&dir, "vault"),
        [
            "opened vault:vault",
            "closed vault:vault",
            "opened vault:help",
            "closed vault:help"
        ]
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_mods_draw_in_the_order_of_the_screens_chain() {
    let Installed { dir, host } = install(EXAMPLE, built_wasm(""));
    drop(host);
    copy_as(&dir, "vault2", |manifest| rename(manifest, ""));
    let mut host = load(&dir);
    let order = |drawn: Vec<ScreenContribution>| -> Vec<String> {
        drawn.into_iter().map(|c| c.mod_id).collect()
    };
    assert_eq!(order(host.draw_screen(&whole(PAUSE))), ["vault", "vault2"]);
    drop(host);
    copy_as(&dir, "vault2", |manifest| {
        rename(manifest, r#""priority": { "screens": 10 }"#)
    });
    let mut host = load(&dir);
    assert_eq!(order(host.draw_screen(&whole(PAUSE))), ["vault2", "vault"]);
    assert_eq!(
        host.chain(Hook::Screens).collect::<Vec<_>>(),
        ["vault2", "vault"]
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_mod_that_does_not_declare_screens_is_never_called() {
    let Installed { dir, host } = install(EXAMPLE, built_wasm(""));
    drop(host);
    let mut host = rewrite_manifest(&dir, |manifest| {
        manifest.replace(
            r#""hooks": ["events", "screens"]"#,
            r#""hooks": ["events"]"#,
        )
    });
    connected(&mut host);
    assert!(!host.wants(Hook::Screens));
    assert!(host.draw_screen(&whole(PAUSE)).is_empty());
    host.screen_clicked("vault", VAULT, "sort");
    host.screen_clicked("vault", PAUSE, "help");
    assert!(host.take_payloads().is_empty());
    assert!(host.take_screen_requests().is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_bad_layout_is_a_problem_of_the_mod_and_its_other_screens_still_work() {
    let Installed { dir, host } = install(EXAMPLE, built_wasm(""));
    drop(host);
    let screens = dir.path().join("mods/vault/screens");
    fs::write(
        screens.join("bad.json"),
        r#"{"menu":"other:crate","inventory":{"x":0,"y":0}}"#,
    )
    .expect("bad layout written");
    let host = load(&dir);
    assert!(host.screen_layout(VAULT).is_some());
    let entry = host.entries().next().expect("the mod runs");
    let [problem] = entry.screen_problems else {
        panic!("one problem, got {:?}", entry.screen_problems);
    };
    assert_eq!(problem.file, "bad.json");
    assert!(problem.error.contains("other:crate"), "{}", problem.error);
}
