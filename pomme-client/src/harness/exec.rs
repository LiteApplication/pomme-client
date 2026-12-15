//! Runs one [`Command`] against the app, as its UI path would.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pomme_item::dynamic::ModItems;
use pomme_item::{ItemStack, ItemStackData};
use pomme_mods::RawEvent;
use pomme_registry::builtin::ItemKind;
use serde_json::{Value, json};
use winit::dpi::PhysicalPosition;
use winit::event::{MouseScrollDelta, TouchPhase as WinitTouchPhase};

use super::protocol::{self, Command, CreativeSetSlot};
use crate::app::core::{AppCore, set_block_and_remesh};
use crate::app::input::{Action, InputKey};
use crate::app::mod_block_cache::store;
use crate::app::mod_input::{
    RawInput, cursor_input, key_input, mouse_button_input, scroll_input, touch_input,
};
use crate::app::phases::AppPhase;
use crate::app::phases::in_game::GameState;
use crate::net::connection::ConnectionHandle;
use crate::net::{MenuId, NetworkEvent};
use crate::position::BlockPos;

/// How long a requested screenshot may take to be written.
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(15);

pub enum Outcome {
    Done(Result<Value, String>),
    /// Answered once the screenshot at this path is written.
    Screenshot(PathBuf),
}

pub fn run(command: &Command, core: &mut AppCore, phase: &mut AppPhase) -> Outcome {
    if runs_anywhere(command) {
        return run_anywhere(command, core, phase);
    }
    let name = phase_name(phase);
    let AppPhase::InGame {
        gfx,
        connection,
        game,
        ..
    } = phase
    else {
        return Outcome::Done(Err(format!("not in game ({name})")));
    };
    Outcome::Done(match command {
        Command::Chat { text } => {
            core.send_chat_message(game, connection, text.clone());
            Ok(Value::Null)
        }
        Command::OpenInventory | Command::CloseMenu => {
            if *command == Command::OpenInventory {
                game.open_inventory();
            } else {
                game.close_inventory();
            }
            core.apply_cursor_grab(&gfx.window, Some(game));
            Ok(Value::Null)
        }
        Command::Click(click) => {
            if game.open_menu_id().is_none() {
                Err("no menu open".into())
            } else {
                crate::app::phases::in_game::send_container_clicks(
                    game,
                    connection,
                    &core.audio,
                    vec![click.operation()],
                );
                Ok(Value::Null)
            }
        }
        Command::CreativeSetSlot(CreativeSetSlot { slot, from }) => {
            let stack = game.player.inventory.slot(usize::from(*from)).clone();
            if crate::app::phases::in_game::set_creative_slot(game, connection, *slot, stack) {
                Ok(Value::Null)
            } else {
                Err("not in creative mode".into())
            }
        }
        Command::Inventory => to_value(protocol::inventory(game)),
        Command::Entities => to_value(protocol::entities(game)),
        Command::Player => to_value(protocol::player(game)),
        Command::Hud => to_value(protocol::hud(game)),
        Command::Sounds => to_value(core.audio.recent_sounds()),
        Command::Block { at } => Ok(json!(protocol::block(game, *at))),
        Command::Bind(bind) => bind_keys(core, bind),
        Command::Option(options) => set_options(core, options).inspect(|_| {
            if options.resource_pack.is_some() {
                crate::ui::menu::apply_resource_pack_options(core, &mut gfx.renderer, Some(game));
            }
        }),
        Command::HoldPackets { hold } => {
            game.hold_packets = *hold;
            Ok(Value::Null)
        }
        Command::Deterministic => {
            game.deterministic = true;
            game.block_light_flicker = 0.0;
            Ok(Value::Null)
        }
        Command::ChunkArenas(arenas) => {
            if gfx
                .renderer
                .set_chunk_arena_limits(arenas.vertices, arenas.max)
            {
                game.rebuild_meshes();
            }
            Ok(Value::Null)
        }
        Command::ModBlock(block) => set_mod_block(core, game, block),
        Command::ModMenu(menu) => open_mod_menu(core, game, connection, menu),
        Command::ModItem(item) => give_mod_item(connection, item),
        Command::Hover(target) => hover(core, gfx, game, target),
        Command::Scroll { y } => {
            if game.gui_open() || game.options_from_game {
                let input = scroll_input(MouseScrollDelta::LineDelta(0.0, *y));
                if delivered(core, &input) {
                    core.input.on_menu_scroll_xy(0.0, *y);
                }
                Ok(Value::Null)
            } else {
                Err("scroll needs a screen open".into())
            }
        }
        Command::LookAt { at } => {
            let eye = game.player.eye_pos();
            let (y_rot, x_rot) = protocol::look_angles(eye.into(), glam::DVec3::from_array(*at));
            let look = crate::entity::components::LookDirection::new(y_rot, x_rot);
            game.player.look_dir = look;
            gfx.renderer.reset_camera(eye, look);
            Ok(Value::Null)
        }
        Command::Advancements => Ok(json!(game.toasts.advancement_ids().collect::<Vec<_>>())),
        Command::ChatLog => Ok(json!(game.chat.message_texts().collect::<Vec<_>>())),
        _ => unreachable!("runs_anywhere lists the commands run_anywhere runs"),
    })
}

/// Whether `command` works outside a world too, on the menu: status, input
/// and screenshots.
pub fn runs_anywhere(command: &Command) -> bool {
    matches!(
        command,
        Command::Status
            | Command::Press(_)
            | Command::KeyDown(_)
            | Command::KeyUp(_)
            | Command::Focus { .. }
            | Command::Modifiers(_)
            | Command::Cursor { .. }
            | Command::CursorToButton { .. }
            | Command::Text { .. }
            | Command::MouseDown { .. }
            | Command::MouseUp { .. }
            | Command::Touch(_)
            | Command::Screenshot { .. }
    )
}

fn run_anywhere(command: &Command, core: &mut AppCore, phase: &mut AppPhase) -> Outcome {
    Outcome::Done(match command {
        Command::Status => Ok(json!(phase_name(phase))),
        Command::Press(press) => keyboard_key(&press.action, &press.key).map(|code| {
            // On the menu every key goes to the open screen.
            let to_screen = match phase {
                AppPhase::InGame { game, .. } => game.wants_text_input(),
                _ => true,
            };
            let modifiers = core.input.modifiers_state();
            let down = delivered(core, &key_input(code, true, false, modifiers));
            delivered(core, &key_input(code, false, false, modifiers));
            if down {
                core.input.press_key(code, press.ctrl, to_screen);
            }
            Value::Null
        }),
        Command::KeyDown(key) | Command::KeyUp(key) => {
            keyboard_key(&key.action, &key.key).map(|code| {
                let down = matches!(command, Command::KeyDown(_));
                let modifiers = core.input.modifiers_state();
                if delivered(core, &key_input(code, down, key.repeat, modifiers)) {
                    core.input.hold_key(code, down, key.repeat);
                }
                Value::Null
            })
        }
        Command::Focus { focused } => {
            delivered(core, &RawInput::plain(RawEvent::Focus(*focused)));
            crate::app::focus_changed(core, phase, *focused);
            Ok(Value::Null)
        }
        Command::Modifiers(modifiers) => {
            core.input.hold_harness_shift(modifiers.shift);
            Ok(Value::Null)
        }
        Command::Cursor { at } => phase
            .gfx_mut()
            .ok_or_else(|| "no window yet".to_owned())
            .map(|gfx| {
                let gs = gui_scale(core, gfx);
                let (x, y) = (at[0] * gs, at[1] * gs);
                if delivered(core, &cursor_input(f64::from(x), f64::from(y))) {
                    core.input.on_cursor_moved(x, y);
                }
                Value::Null
            }),
        Command::CursorToButton { label } => super::buttons::find(label)
            .ok_or_else(|| format!("no button {label:?} on screen"))
            .map(|[x, y, w, h]| {
                core.input.on_cursor_moved(x + w / 2.0, y + h / 2.0);
                Value::Null
            }),
        Command::Text { text } => {
            if core.input.raw_gate.delivers_text(&mut core.mods, text) {
                core.input.type_text(text.clone());
            }
            Ok(Value::Null)
        }
        Command::Touch(touch) => {
            let phase = match touch.phase {
                protocol::TouchPhase::Started => WinitTouchPhase::Started,
                protocol::TouchPhase::Moved => WinitTouchPhase::Moved,
                protocol::TouchPhase::Ended => WinitTouchPhase::Ended,
                protocol::TouchPhase::Cancelled => WinitTouchPhase::Cancelled,
            };
            let at = PhysicalPosition::new(touch.at[0], touch.at[1]);
            delivered(core, &touch_input(touch.id, phase, at));
            Ok(Value::Null)
        }
        Command::MouseDown { button } | Command::MouseUp { button } => {
            let state = if matches!(command, Command::MouseDown { .. }) {
                winit::event::ElementState::Pressed
            } else {
                winit::event::ElementState::Released
            };
            let button = (*button).into();
            if delivered(core, &mouse_button_input(button, state)) {
                core.input.harness_mouse_button(button, state);
            }
            Ok(Value::Null)
        }
        Command::Screenshot { path, keep_chat } => {
            if !keep_chat && let AppPhase::InGame { game, .. } = phase {
                game.chat.clear_messages();
            }
            let Some(gfx) = phase.gfx_mut() else {
                return Outcome::Done(Err("no window yet".into()));
            };
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // A shot from an earlier run would read as this one written.
            let _ = std::fs::remove_file(path);
            gfx.renderer.request_screenshot_to(path.clone());
            return Outcome::Screenshot(path.clone());
        }
        _ => unreachable!("runs_anywhere lists the commands run here"),
    })
}

/// Whether the game handles `input` once the mods that want raw input have
/// seen it, as for a window event.
fn delivered(core: &mut AppCore, input: &RawInput) -> bool {
    core.input.raw_gate.delivers(&mut core.mods, input)
}

fn to_value(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// A requested screenshot's progress: `Some(Ok)` once `path` is written,
/// `Some(Err)` when it took too long since `asked`, `None` while pending.
pub fn screenshot_progress(
    phase: &mut AppPhase,
    path: &Path,
    asked: Instant,
) -> Option<Result<(), String>> {
    let saving = phase
        .gfx_mut()
        .is_none_or(|gfx| gfx.renderer.screenshot_saving());
    if !saving && path.exists() {
        Some(Ok(()))
    } else if asked.elapsed() > SCREENSHOT_TIMEOUT {
        Some(Err("screenshot never written".into()))
    } else {
        None
    }
}

pub fn phase_name(phase: &AppPhase) -> &'static str {
    match phase {
        AppPhase::Setup { .. } => "setup",
        AppPhase::InMenu { .. } => "menu",
        AppPhase::Connecting { .. } => "connecting",
        AppPhase::InGame { .. } => "in_game",
        AppPhase::SavingWorld { .. } => "saving",
    }
}

fn action(id: &str) -> Result<Action, String> {
    Action::from_id(id).ok_or_else(|| format!("no key binding {id}"))
}

fn input_key(id: &str) -> Result<InputKey, String> {
    InputKey::from_input_id(id).map_err(|e| e.to_string())
}

/// The keyboard key a binding `action` defaults to, or the physical `key`.
fn keyboard_key(
    action_id: &Option<String>,
    key: &Option<String>,
) -> Result<winit::keyboard::KeyCode, String> {
    match (action_id, key) {
        (Some(id), None) => action(id)?
            .default_key()
            .ok_or_else(|| format!("{id} has no default key")),
        (None, Some(id)) => match input_key(id)? {
            InputKey::Keyboard(code) => Ok(code),
            _ => Err(format!("{id} isn't a keyboard key")),
        },
        _ => Err("a key takes one of action or key".into()),
    }
}

/// The container id a harness-opened mod menu has.
const HARNESS_CONTAINER_ID: i32 = 100;

fn open_mod_menu(
    core: &mut AppCore,
    game: &mut GameState,
    connection: &ConnectionHandle,
    menu: &protocol::ModMenu,
) -> Result<Value, String> {
    let layout = core
        .mods
        .screen_layout(&menu.menu)
        .ok_or_else(|| format!("{} has no layout", menu.menu))?;
    let contents = layout.slot_count();
    let mut items = vec![ItemStack::Empty; contents];
    for slot in &menu.slots {
        let kind = slot
            .item
            .parse::<ItemKind>()
            .map_err(|()| format!("{} is not an item", slot.item))?;
        let stack = items
            .get_mut(slot.slot)
            .ok_or_else(|| format!("{} has no slot {}", menu.menu, slot.slot))?;
        *stack = ItemStack::new(kind, slot.count);
    }
    items.extend((9..45).map(|slot| game.player.inventory.slot(slot).clone()));
    game.mod_menus.insert(menu.id, menu.menu.clone());
    let events = [
        NetworkEvent::OpenScreen {
            container_id: HARNESS_CONTAINER_ID,
            menu: MenuId::Wire(menu.id),
            title: menu.title.clone(),
        },
        NetworkEvent::ContainerContent {
            container_id: HARNESS_CONTAINER_ID,
            items,
            carried: ItemStack::Empty,
            state_id: 0,
        },
    ];
    for event in events {
        connection
            .event_tx
            .try_send(event)
            .map_err(|error| error.to_string())?;
    }
    Ok(Value::Null)
}

/// Server ids a mod item gets in the harness, past the vanilla ones.
const HARNESS_ITEM_ID_BASE: u32 = 1 << 20;

fn give_mod_item(connection: &ConnectionHandle, item: &protocol::ModItem) -> Result<Value, String> {
    let id = ModItems::id_of(&item.name)
        .ok_or_else(|| format!("{} is not a registered mod item", item.name))?;
    if id.server_id().is_none() {
        let server_id = HARNESS_ITEM_ID_BASE + ModItems::available().len() as u32;
        ModItems::bind(&item.name, server_id)
            .map_err(|error| format!("{}: {error:?}", item.name))?;
    }
    let stack = ItemStack::from(ItemStackData::of_mod(id, item.count));
    connection
        .event_tx
        .try_send(NetworkEvent::PlayerInventorySlot {
            index: item.slot,
            item: stack,
        })
        .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

/// State ids a mod block gets in the harness, past the vanilla ones.
const HARNESS_STATE_STRIDE: u32 = 256;

fn set_mod_block(
    core: &mut AppCore,
    game: &mut GameState,
    block: &protocol::ModBlock,
) -> Result<Value, String> {
    let id = core
        .block_definitions
        .block_id(&block.name)
        .ok_or_else(|| format!("{} is not a registered mod block", block.name))?;
    if !core.block_definitions.is_block_available(&block.name) {
        let first = game.block_registry.block_state_table().state_count() as u32
            + id.index() as u32 * HARNESS_STATE_STRIDE;
        core.block_definitions
            .bind_block(&block.name, first)
            .map_err(|error| format!("{}: {error:?}", block.name))?;
    }
    game.sync_dynamic_blocks();
    let table = game.block_registry.block_state_table();
    let mut state = table
        .first_state_of(&block.name)
        .ok_or_else(|| format!("{} has no states", block.name))?;
    for (key, value) in &block.properties {
        state = table
            .with_property(state, key, value)
            .ok_or_else(|| format!("{} has no {key}={value}", block.name))?;
    }
    let [x, y, z] = block.at;
    let pos = BlockPos::new(x, y, z);
    set_block_and_remesh(game, pos, state);
    if !block.cache.is_empty() {
        set_block_cache(game, pos, &block.cache)?;
    }
    Ok(Value::Null)
}

fn set_block_cache(
    game: &mut GameState,
    pos: BlockPos,
    values: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
    let (cache, name) = game
        .block_registry
        .cached_block(state)
        .ok_or("the block declares no cache")?;
    let default = cache.default_combination();
    let combination = cache
        .combination_of(
            values
                .iter()
                .map(|(name, text)| (name.as_str(), text.as_str())),
        )
        .map_err(|error| format!("{name}: {error}"))?;
    let mut remesh = Vec::new();
    store(game, &mut remesh, pos, combination, default);
    for (column, section) in remesh {
        game.enqueue_section_edit(column, section);
    }
    Ok(())
}

fn bind_keys(core: &mut AppCore, bind: &protocol::Bind) -> Result<Value, String> {
    let action = action(&bind.action)?;
    match &bind.keys {
        Some(keys) => {
            let inputs = keys
                .iter()
                .map(|id| input_key(id))
                .collect::<Result<_, _>>()?;
            core.input.key_bindings.set(action, inputs);
        }
        None => core.input.key_bindings.reset(action),
    }
    Ok(Value::Null)
}

/// Sets options as their screen would, then saves them as it does closing.
fn set_options(core: &mut AppCore, options: &protocol::OptionSet) -> Result<Value, String> {
    if let Some(hand) = options.main_hand {
        core.menu
            .set_main_hand_right(hand == protocol::Hand::Right, &core.input.key_bindings);
    }
    if let Some(radius) = options.menu_background_blur {
        core.menu.set_menu_background_blurriness(radius);
    }
    if let Some(brightness) = options.brightness {
        core.menu.brightness = brightness.clamp(0.0, 1.0);
    }
    if let Some(pack) = &options.shader_pack {
        core.menu.shader_pack = (!pack.is_empty()).then(|| pack.clone());
    }
    if let Some(chunks) = options.render_distance {
        core.menu.render_distance = chunks.clamp(2, core.menu.render_distance_max());
    }
    if let Some(chunks) = options.distant_terrain {
        core.menu.set_distant_terrain(chunks);
    }
    if let Some(pack) = &options.resource_pack {
        let (name, enable) = match pack.strip_prefix('-') {
            Some(name) => (name, false),
            None => (pack.as_str(), true),
        };
        let location = format!("file/{name}");
        let id = core
            .resource_catalog()
            .available_packs()
            .find(|pack| pack.location().id == location)
            .map(|pack| pack.id().clone())
            .ok_or_else(|| format!("no resource pack {name} in resourcepacks/"))?;
        core.menu.toggle_resource_pack(id, enable);
    }
    if let Some(secs) = options.chunk_fade {
        core.menu.set_chunk_fade_secs(secs);
    }
    if let Some(show) = options.show_subtitles {
        core.menu.show_subtitles = show;
    }
    if let Some(limit) = options.inactivity_fps_limit {
        core.menu.inactivity_fps_limit = limit;
    }
    for (&part, &shown) in options.skin_parts.iter().flatten() {
        core.menu.set_model_part(part, shown);
    }
    if let Some(scale) = options.gui_scale {
        core.menu.gui_scale_setting = scale;
    }
    core.menu.save_options(&core.input.key_bindings);
    Ok(Value::Null)
}

/// The cursor over a creative item-tab cell, where the screen hit-tests it.
fn hover(
    core: &mut AppCore,
    gfx: &crate::app::phases::Gfx,
    game: &crate::app::phases::in_game::GameState,
    target: &protocol::Hover,
) -> Result<Value, String> {
    use crate::ui::creative_inventory::{CreativeTab, HoverTarget, slot_center};

    if !game.creative_inventory_open {
        return Err("hover needs the creative inventory open".into());
    }
    let cell = match (target.slot, target.catalog, &target.tab, target.trash) {
        (Some(slot), None, None, false) => HoverTarget::Hotbar(slot),
        (None, Some(cell), None, false) => HoverTarget::Catalog(cell),
        (None, None, Some(id), false) => HoverTarget::Tab(
            CreativeTab::from_id(id).ok_or_else(|| format!("no creative tab {id}"))?,
        ),
        (None, None, None, true) => HoverTarget::Trash,
        _ => return Err("hover takes one of slot, catalog, tab or trash".into()),
    };
    let w = gfx.renderer.screen_width() as f32;
    let h = gfx.renderer.screen_height() as f32;
    let (x, y) = slot_center(
        &game.creative_state,
        cell,
        target.offset,
        w,
        h,
        gui_scale(core, gfx),
    )?;
    core.input.on_cursor_moved(x, y);
    Ok(Value::Null)
}

fn gui_scale(core: &AppCore, gfx: &crate::app::phases::Gfx) -> f32 {
    let w = gfx.renderer.screen_width() as f32;
    let h = gfx.renderer.screen_height() as f32;
    core.menu.gui_scale(w, h)
}
