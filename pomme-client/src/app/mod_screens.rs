//! What mods add to the screens the game shows: widgets over the pause menu
//! and over a mod's container, the plain screens a mod opens, and the screen
//! open and close events.

use pomme_mods::{
    ContainerLayout, Hook, ModHost, Rect, ScreenBackground, ScreenFrame, ScreenLayout,
    ScreenRequest, SlotPlace,
};

use crate::app::core::AppCore;
use crate::app::mod_hud::convert_op;
use crate::app::phases::in_game::GameState;
use crate::renderer::Renderer;
use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::ui::common::{self, FONT_SIZE};
use crate::ui::container_geometry::ContainerGeometry;
use crate::ui::mod_screen::{ModMenu, PanelBackground};
use crate::ui::pause::PauseScreen;
use crate::ui::text::argb32;

pub const PAUSE_SCREEN: &str = "minecraft:pause";
pub const CONTAINER_SCREEN: &str = "minecraft:container";
const CLICK_SOUND: &str = "ui.button.click";

/// A plain screen a mod opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModScreen {
    pub mod_id: String,
    pub screen: String,
}

/// What the mods are told of a vanilla container's screen.
pub fn container_layout(
    menu: &str,
    title: &str,
    geometry: &ContainerGeometry,
    text_width: &dyn Fn(&str, f32) -> f32,
) -> ContainerLayout {
    let [x, y, w, h] = geometry.inventory;
    let (title_x, title_y) = geometry.title.position(title, text_width);
    ContainerLayout {
        menu: menu.to_owned(),
        title: title.to_owned(),
        title_x: title_x as i32,
        title_y: title_y as i32,
        slots: geometry
            .slots
            .iter()
            .map(|slot| SlotPlace {
                index: u32::from(slot.index),
                x: slot.x,
                y: slot.y,
                inventory: slot.inventory,
            })
            .collect(),
        inventory: Rect { x, y, w, h },
    }
}

/// Where a screen's widgets go and what the pointer does this frame, in
/// screen pixels. `scale` is the gui scale the mods' coordinates are in and
/// `origin` the panel corner they are relative to.
pub struct WidgetSpec<'a> {
    pub screen: &'a str,
    pub screen_size: (f32, f32),
    pub origin: (f32, f32),
    pub size: (f32, f32),
    pub scale: f32,
    pub cursor: (f32, f32),
    pub pressed: bool,
    pub ticks: u64,
    pub container: Option<ContainerLayout>,
}

/// The widgets the mods drew on a screen, and whether one of their buttons
/// took the press.
#[derive(Default)]
pub struct ModWidgets {
    pub elements: Vec<MenuElement>,
    pub consumed: bool,
}

struct Pressable {
    mod_id: String,
    id: String,
    hovered: bool,
}

/// Sends the images the mods drew since the last call to the renderer.
fn upload_sprites(core: &mut AppCore, renderer: &mut Renderer) {
    let (_, sprites, resources) = core.mod_draw();
    let new_sprites = sprites.take_pending();
    if !new_sprites.is_empty() {
        renderer.add_mod_sprites(resources, new_sprites);
    }
}

fn gui_units(px: f32, scale: f32) -> i32 {
    (px / scale).round() as i32
}

fn frame(spec: &WidgetSpec) -> ScreenFrame {
    let scale = spec.scale;
    ScreenFrame {
        screen: spec.screen.to_owned(),
        width: common::gui_size(spec.screen_size.0, scale) as i32,
        height: common::gui_size(spec.screen_size.1, scale) as i32,
        x: gui_units(spec.origin.0, scale),
        y: gui_units(spec.origin.1, scale),
        w: gui_units(spec.size.0, scale),
        h: gui_units(spec.size.1, scale),
        mouse_x: ((spec.cursor.0 - spec.origin.0) / scale).floor() as i32,
        mouse_y: ((spec.cursor.1 - spec.origin.1) / scale).floor() as i32,
        ticks: spec.ticks,
        container: spec.container.clone(),
    }
}

/// What the mods draw on the screen, with their buttons in the game's button
/// style. A left press over an enabled button is the button's: the mod is told
/// and the press is reported `consumed`, as vanilla's widgets take theirs.
pub fn widgets(core: &mut AppCore, renderer: &mut Renderer, spec: &WidgetSpec) -> ModWidgets {
    if !core.mods.wants(Hook::Screens) {
        return ModWidgets::default();
    }
    let drawn = {
        let (mods, sprites, resources) = core.mod_draw();
        let contributions = mods.draw_screen(&frame(spec));
        let mut elements = Vec::new();
        let mut buttons = Vec::new();
        for contribution in contributions {
            for op in &contribution.ops {
                convert_op(
                    op,
                    spec.origin,
                    spec.scale,
                    sprites,
                    mods,
                    resources,
                    &mut elements,
                );
            }
            for button in contribution.buttons {
                let hovered = common::push_button(
                    &mut elements,
                    spec.cursor,
                    spec.origin.0 + button.x as f32 * spec.scale,
                    spec.origin.1 + button.y as f32 * spec.scale,
                    button.w as f32 * spec.scale,
                    button.h as f32 * spec.scale,
                    spec.scale,
                    FONT_SIZE * spec.scale,
                    &button.label,
                    button.enabled,
                );
                buttons.push(Pressable {
                    mod_id: contribution.mod_id.clone(),
                    id: button.id,
                    hovered: hovered && button.enabled,
                });
            }
        }
        (elements, buttons)
    };
    upload_sprites(core, renderer);
    let (elements, buttons) = drawn;
    let pressed = spec
        .pressed
        .then(|| buttons.iter().rfind(|button| button.hovered))
        .flatten();
    if let Some(button) = pressed {
        core.mods
            .screen_clicked(&button.mod_id, spec.screen, &button.id);
        core.audio.play_ui_sound(CLICK_SOUND, 1.0, 1.0);
    }
    ModWidgets {
        elements,
        consumed: pressed.is_some(),
    }
}

/// How a layout's background draws, loading its texture when it has one.
pub fn background(
    core: &mut AppCore,
    renderer: &mut Renderer,
    layout: &ScreenLayout,
) -> PanelBackground {
    let background = match &layout.background {
        ScreenBackground::Vanilla => PanelBackground::Vanilla,
        ScreenBackground::Color(color) => PanelBackground::Color(argb32(*color)),
        ScreenBackground::Texture(texture) => {
            let (mods, sprites, resources) = core.mod_draw();
            let [u, v, w, h] = texture.uv.map(|side| side as f32);
            let [width, height] = texture.texture_size.map(|side| side as f32);
            sprites.resolve(&texture.texture, mods, resources).map_or(
                PanelBackground::Vanilla,
                |sprite| PanelBackground::Texture {
                    sprite,
                    src_rect: [u / width, v / height, (u + w) / width, (v + h) / height],
                },
            )
        }
    };
    upload_sprites(core, renderer);
    background
}

/// Binds the menus a bridge mod learned the server's ids of.
pub fn apply_menu_bindings(mods: &mut ModHost, game: &mut GameState) {
    for binding in mods.take_menu_bindings() {
        game.mod_menus.insert(binding.id, binding.menu);
    }
}

/// The mod menu the server's id `id` names, when a mod bound it and its layout
/// is there.
pub fn menu_for(mods: &mut ModHost, game: &mut GameState, id: u32) -> Option<ModMenu> {
    apply_menu_bindings(mods, game);
    let name = game.mod_menus.get(&id)?;
    let layout = mods.screen_layout(name)?;
    Some(ModMenu::new(name.clone(), layout))
}

/// What is on screen where a mod asks to open its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Beneath<'a> {
    Nothing,
    Pause,
    Container,
    /// A plain screen of the mod with this id.
    ModScreen(&'a str),
    /// Any other screen, which a mod cannot cover.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Open,
    Close,
    Ignore,
}

/// What a mod's request does: it opens over nothing, the pause menu, a
/// container or its own earlier screen, and closes only its own screen.
pub fn effect(beneath: &Beneath, request: &ScreenRequest) -> Effect {
    match (request, beneath) {
        (ScreenRequest::Open { .. }, Beneath::Nothing | Beneath::Pause | Beneath::Container) => {
            Effect::Open
        }
        (ScreenRequest::Open { mod_id, .. }, Beneath::ModScreen(open)) if mod_id == open => {
            Effect::Open
        }
        (ScreenRequest::Close { mod_id }, Beneath::ModScreen(open)) if mod_id == open => {
            Effect::Close
        }
        _ => Effect::Ignore,
    }
}

/// Opens and closes the plain screens the mods asked for; whether the open
/// screen changed.
pub fn apply_requests(game: &mut GameState, requests: Vec<ScreenRequest>) -> bool {
    let mut changed = false;
    for request in requests {
        match (effect(&game.screen_beneath(), &request), request) {
            (Effect::Open, ScreenRequest::Open { mod_id, screen }) => {
                game.close_menu();
                game.paused = false;
                game.mod_screen = Some(ModScreen { mod_id, screen });
            }
            (Effect::Close, _) => game.mod_screen = None,
            _ => continue,
        }
        changed = true;
    }
    changed
}

/// The name mods know the open screen by.
pub fn open_screen_name(game: &GameState) -> Option<String> {
    if let Some(screen) = &game.mod_screen {
        Some(screen.screen.clone())
    } else if let Some(container) = &game.open_container {
        Some(
            container
                .mod_menu
                .as_ref()
                .map_or(CONTAINER_SCREEN, |menu| menu.name.as_str())
                .to_owned(),
        )
    } else if game.paused && !matches!(game.pause_screen, PauseScreen::Hidden) {
        Some(PAUSE_SCREEN.to_owned())
    } else {
        None
    }
}

/// Tells the mods which screen opened and which closed since the last frame.
pub fn report_screen_changes(mods: &mut ModHost, game: &mut GameState) {
    let now = open_screen_name(game);
    if now != game.reported_screen {
        mods.screen_changed(now.as_deref(), game.reported_screen.as_deref());
        game.reported_screen = now;
    }
}

/// Tells the mods the screen that was open closed, as the world is left.
pub fn close_screens(mods: &mut ModHost, game: &mut GameState) {
    if let Some(closed) = game.reported_screen.take() {
        mods.screen_changed(None, Some(&closed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(mod_id: &str, screen: &str) -> ScreenRequest {
        ScreenRequest::Open {
            mod_id: mod_id.to_owned(),
            screen: screen.to_owned(),
        }
    }

    fn close(mod_id: &str) -> ScreenRequest {
        ScreenRequest::Close {
            mod_id: mod_id.to_owned(),
        }
    }

    #[test]
    fn a_mod_opens_over_nothing_the_pause_menu_and_a_container() {
        for beneath in [Beneath::Nothing, Beneath::Pause, Beneath::Container] {
            assert_eq!(effect(&beneath, &open("vault", "vault:help")), Effect::Open);
        }
    }

    #[test]
    fn a_mod_does_not_open_over_another_screen() {
        assert_eq!(
            effect(&Beneath::Other, &open("vault", "vault:help")),
            Effect::Ignore
        );
        let theirs = Beneath::ModScreen("pipes");
        assert_eq!(
            effect(&theirs, &open("vault", "vault:help")),
            Effect::Ignore
        );
    }

    #[test]
    fn a_mod_replaces_and_closes_only_its_own_screen() {
        let ours = Beneath::ModScreen("vault");
        assert_eq!(effect(&ours, &open("vault", "vault:other")), Effect::Open);
        assert_eq!(effect(&ours, &close("vault")), Effect::Close);
        assert_eq!(effect(&ours, &close("pipes")), Effect::Ignore);
        for beneath in [
            Beneath::Nothing,
            Beneath::Pause,
            Beneath::Container,
            Beneath::Other,
        ] {
            assert_eq!(effect(&beneath, &close("vault")), Effect::Ignore);
        }
    }

    #[test]
    fn the_frame_is_relative_to_the_panel_in_the_panels_gui_units() {
        let spec = WidgetSpec {
            screen: "vault:vault",
            screen_size: (640.0, 480.0),
            origin: (144.0, 74.0),
            size: (352.0, 332.0),
            scale: 2.0,
            cursor: (150.0, 80.0),
            pressed: false,
            ticks: 9,
            container: None,
        };
        let seen = frame(&spec);
        assert_eq!((seen.width, seen.height), (320, 240));
        assert_eq!((seen.x, seen.y, seen.w, seen.h), (72, 37, 176, 166));
        assert_eq!((seen.mouse_x, seen.mouse_y, seen.ticks), (3, 3, 9));
        let above = frame(&WidgetSpec {
            cursor: (100.0, 60.0),
            ..spec
        });
        assert_eq!((above.mouse_x, above.mouse_y), (-22, -7));
    }
}
