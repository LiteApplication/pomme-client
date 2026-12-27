use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use pomme_block::BlockState;
use pomme_mods::{
    BlockChange, ChatMessage, EntitySpawn, Hook, KeyState, KeybindDecl, Manifest, ModEvent,
    ModHost, ModSettings, PlaybackEvent, PlayerExperience, PlayerHealth, REGISTER_CHANNEL,
    ReloadReport, SettingDecl, SettingValue, StagedReload, UNREGISTER_CHANNEL, decode_channels,
};
use pomme_protocol::serverbound::GamePacket;

use crate::app::core::AppCore;
use crate::app::input::{
    DisplayText, DynamicActionDef, InputKey, InputState, KeyBindings, KeybindCategory, ModActionId,
};
use crate::app::mod_blocks::sync_mod_blocks;
use crate::app::mod_hud::ModSprites;
use crate::app::mod_sound;
use crate::audio::AudioEngine;
use crate::chat_component::ComponentText;
use crate::net::NetworkEvent;
use crate::net::sender::PacketSender;
use crate::position::BlockPos;
use crate::ui::menu::{HookOrder, ModRequest, ModRow, ModStatus, ModsView};

const KEYBOARD_PREFIX: &str = "key.keyboard.";
const DEFAULT_NAMESPACE: &str = "minecraft:";

/// A manifest `default`: a full input id such as `key.mouse.left`, or a
/// keyboard key by its name, such as `F6` or `Left Shift`.
fn parse_default(name: &str) -> Option<InputKey> {
    let id = if name.starts_with("key.") {
        name.to_owned()
    } else {
        let key = name.trim().to_lowercase().replace(' ', ".");
        format!("{KEYBOARD_PREFIX}{key}")
    };
    InputKey::from_input_id(&id).ok()
}

fn action_def(mod_id: &str, keybind: &KeybindDecl) -> Result<DynamicActionDef, String> {
    let id = ModActionId::new(mod_id, &keybind.id).map_err(|error| error.to_string())?;
    let defaults = match keybind.default.as_deref() {
        None => Vec::new(),
        Some(name) => {
            vec![parse_default(name).ok_or_else(|| format!("unknown default key {name:?}"))?]
        }
    };
    Ok(DynamicActionDef {
        display: DisplayText {
            translation_id: None,
            fallback: Cow::Owned(keybind.name.clone().unwrap_or_else(|| keybind.id.clone())),
        },
        category: KeybindCategory::Mod(keybind.category.clone()),
        listed: true,
        ui_order: 0,
        defaults,
        fixed_inputs: Vec::new(),
        id,
    })
}

/// A key that the default of keybinds of more than one mod falls on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDefault {
    pub key: InputKey,
    /// The mod id and keybind id of each keybind that defaults to `key`.
    pub binds: Vec<(String, String)>,
}

/// The default keys that more than one mod claims, in the order the first
/// claim was made. A key shared inside one mod is not reported.
pub fn shared_defaults<'a>(
    keybinds: impl Iterator<Item = (&'a str, &'a KeybindDecl)>,
) -> Vec<SharedDefault> {
    let mut claims: Vec<SharedDefault> = Vec::new();
    for (mod_id, keybind) in keybinds {
        let Some(key) = keybind.default.as_deref().and_then(parse_default) else {
            continue;
        };
        let bind = (mod_id.to_owned(), keybind.id.clone());
        match claims.iter_mut().find(|claim| claim.key == key) {
            Some(claim) => claim.binds.push(bind),
            None => claims.push(SharedDefault {
                key,
                binds: vec![bind],
            }),
        }
    }
    claims.retain(|claim| {
        claim
            .binds
            .iter()
            .any(|(mod_id, _)| *mod_id != claim.binds[0].0)
    });
    claims
}

/// Registers every keybind the loaded mods declare, under the mod's id as
/// namespace, so they show on the Key Binds screen and save with the rest.
/// Mods that default to the same key are logged: both fire until the player
/// rebinds one.
pub fn register_keybinds(bindings: &mut KeyBindings, mods: &ModHost) {
    register_keybinds_of(bindings, mods, |_| true);
}

/// Starts the installed mods that are neither turned off nor waiting on a
/// mod that is not running, and registers their keybinds. Returns the ids
/// that started.
pub fn load_enabled(input: &mut InputState, mods: &mut ModHost) -> Vec<String> {
    let started = mods.load_enabled();
    register_keybinds_of(&mut input.key_bindings, mods, |id| {
        started.iter().any(|started| started == id)
    });
    started
}

fn register_keybinds_of(bindings: &mut KeyBindings, mods: &ModHost, wanted: impl Fn(&str) -> bool) {
    for claim in &shared_defaults(mods.keybinds()) {
        let binds: Vec<String> = claim
            .binds
            .iter()
            .map(|(mod_id, keybind)| format!("{mod_id}:{keybind}"))
            .collect();
        tracing::warn!(
            "Mod keybinds {} share the default key {:?}",
            binds.join(", "),
            claim.key
        );
    }
    for (mod_id, keybind) in mods.keybinds().filter(|(mod_id, _)| wanted(mod_id)) {
        let registered = action_def(mod_id, keybind).and_then(|def| {
            bindings
                .register(def)
                .map(drop)
                .map_err(|error| error.to_string())
        });
        if let Err(error) = registered {
            tracing::warn!(
                "Mod {mod_id} keybind {:?} not registered: {error}",
                keybind.id
            );
        }
    }
}

fn mod_name(manifest: &Manifest) -> String {
    manifest.display_name().to_owned()
}

fn setting_values(settings: &ModSettings) -> Vec<(SettingDecl, SettingValue)> {
    settings
        .decls()
        .iter()
        .map(|decl| {
            let value = settings
                .get(&decl.id)
                .cloned()
                .unwrap_or_else(|| decl.default_value());
            (decl.clone(), value)
        })
        .collect()
}

/// What the Mods screens show: every mod that loaded, every one that is
/// installed but not running, and every one that failed to load, plus the run
/// order of each hook.
pub fn mod_list_view(mods: &ModHost) -> ModsView {
    let depends = |manifest: &Manifest| manifest.depends.keys().cloned().collect();
    let mut rows: Vec<ModRow> = mods
        .entries()
        .map(|entry| ModRow {
            id: entry.manifest.id.clone(),
            name: mod_name(entry.manifest),
            version: Some(entry.manifest.version.to_string()),
            status: entry.disabled.map_or(ModStatus::Running, |reason| {
                ModStatus::Stopped(reason.to_owned())
            }),
            verification: Some(entry.verification.clone()),
            settings: setting_values(entry.settings),
            depends: depends(entry.manifest),
            capabilities: mods.capabilities(&entry.manifest.id),
            reload_error: entry.reload_error.map(str::to_owned),
            block_problems: entry
                .block_problems
                .iter()
                .map(ToString::to_string)
                .collect(),
            timings: mods
                .mod_timings(&entry.manifest.id)
                .into_iter()
                .map(|(kind, stats)| (kind.label(), stats))
                .collect(),
        })
        .collect();
    rows.extend(mods.data_only_entries().map(|entry| {
        ModRow {
            id: entry.manifest.id.clone(),
            name: mod_name(entry.manifest),
            version: Some(entry.manifest.version.to_string()),
            status: if entry.turned_off {
                ModStatus::TurnedOff
            } else {
                ModStatus::Running
            },
            verification: Some(entry.verification.clone()),
            settings: Vec::new(),
            depends: depends(entry.manifest),
            capabilities: Vec::new(),
            reload_error: entry.reload_error.map(str::to_owned),
            block_problems: entry
                .block_problems
                .iter()
                .map(ToString::to_string)
                .collect(),
            timings: Vec::new(),
        }
    }));
    rows.extend(mods.inactive().map(|entry| {
        ModRow {
            id: entry.manifest.id.clone(),
            name: mod_name(entry.manifest),
            version: Some(entry.manifest.version.to_string()),
            status: match (entry.turned_off, entry.refused, entry.blocked_by) {
                (true, _, _) => ModStatus::TurnedOff,
                (false, Some(check), _) => ModStatus::Refused(check.to_owned()),
                (false, None, Some(dependency)) => ModStatus::Waiting(dependency.to_owned()),
                (false, None, None) => ModStatus::TurnedOff,
            },
            verification: Some(entry.verification.clone()),
            settings: entry.settings.map(setting_values).unwrap_or_default(),
            depends: depends(entry.manifest),
            capabilities: mods.capabilities(&entry.manifest.id),
            reload_error: entry.reload_error.map(str::to_owned),
            block_problems: entry
                .block_problems
                .iter()
                .map(ToString::to_string)
                .collect(),
            timings: Vec::new(),
        }
    }));
    rows.extend(mods.load_failures().iter().map(|failure| ModRow {
        id: failure.id.clone(),
        name: failure.name.clone().unwrap_or_else(|| failure.id.clone()),
        version: failure.version.clone(),
        status: ModStatus::Failed(failure.error.clone()),
        verification: failure.verification.clone(),
        settings: Vec::new(),
        depends: Vec::new(),
        capabilities: Vec::new(),
        reload_error: mods.reload_error(&failure.id).map(str::to_owned),
        block_problems: Vec::new(),
        timings: Vec::new(),
    }));
    rows.sort_by_key(|row| row.name.to_lowercase());

    let name_of = |id: &str| {
        rows.iter()
            .find(|row| row.id == id)
            .map_or_else(|| id.to_owned(), |row| row.name.clone())
    };
    let order = |hook: Option<Hook>, ids: Vec<&str>| HookOrder {
        hook,
        mods: ids
            .into_iter()
            .map(|id| (id.to_owned(), name_of(id)))
            .collect(),
        customised: mods.order().overrides(hook),
    };
    let orders = std::iter::once(order(None, mods.lifecycle_order().collect()))
        .chain(
            Hook::ALL
                .into_iter()
                .map(|hook| order(Some(hook), mods.chain(hook).collect())),
        )
        .collect();

    let shared_keys = shared_defaults(mods.keybinds())
        .into_iter()
        .flat_map(|claim| {
            claim
                .binds
                .iter()
                .filter_map(|(mod_id, keybind)| {
                    let id = ModActionId::new(mod_id, keybind).ok()?;
                    let others: Vec<String> = claim
                        .binds
                        .iter()
                        .filter(|(other, _)| other != mod_id)
                        .map(|(other, _)| name_of(other))
                        .collect();
                    Some((id, others.join(", ")))
                })
                .collect::<Vec<_>>()
        })
        .collect();

    ModsView {
        rows,
        orders,
        shared_keys,
        pinned: mods.order().pins().to_vec(),
        needs_server: mods.mods_needing_server(),
    }
}

/// Hands the open Mods screens a fresh view of the mods.
pub fn sync_mod_list(core: &mut AppCore) {
    if !core.menu.wants_mod_view() {
        return;
    }
    core.menu.set_mod_view(mod_list_view(&core.mods));
    if let Some(id) = core.menu.mod_data_wanted() {
        let size = core.mods.data_size(&id);
        core.menu.set_mod_data(id, size);
    }
}

/// Carries out what the Mods screens asked for.
pub fn apply_mod_requests(core: &mut AppCore) {
    let requests = core.menu.take_mod_requests();
    if requests.is_empty() {
        return;
    }
    let mut notice = None;
    for request in requests {
        let outcome = match request {
            ModRequest::TurnOff(id) => core
                .mods
                .set_turned_off(&id, true)
                .map(|()| {
                    unload_mod(&mut core.input, &mut core.mods, &id);
                })
                .map_err(|error| error.to_string()),
            ModRequest::TurnOn(id) => core
                .mods
                .set_turned_off(&id, false)
                .map(|()| {
                    load_enabled(&mut core.input, &mut core.mods);
                })
                .map_err(|error| error.to_string()),
            ModRequest::Trust { key_id, label } => core
                .mods
                .trust_key(&key_id, label)
                .map_err(|error| error.to_string()),
            ModRequest::Untrust(key_id) => core
                .mods
                .untrust_key(&key_id)
                .map(drop)
                .map_err(|error| error.to_string()),
            ModRequest::Set { id, setting, value } => core
                .mods
                .set_setting(&id, &setting, value)
                .map_err(|error| error.to_string()),
            ModRequest::ClearData(id) => core
                .mods
                .clear_data(&id)
                .map_err(|error| format!("The data of {id} could not be cleared: {error}")),
            ModRequest::Capability {
                id,
                capability,
                state,
            } => core
                .mods
                .set_capability(&id, capability, state)
                .map(|restart| restart_mod(core, &id, restart))
                .map_err(|error| error.to_string()),
            ModRequest::Host { id, host, state } => core
                .mods
                .set_host_grant(&id, &host, state)
                .map(|restart| restart_mod(core, &id, restart))
                .map_err(|error| error.to_string()),
            ModRequest::Reload(id) => {
                core.mod_reloads.request(id);
                Ok(())
            }
            ModRequest::Move { hook, id, earlier } => core
                .mods
                .move_in_order(hook, &id, earlier)
                .map(drop)
                .map_err(|error| error.to_string()),
            ModRequest::Pin { id, pinned } => core
                .mods
                .set_pinned(&id, pinned)
                .map_err(|error| error.to_string()),
            ModRequest::ResetOrder(hook) => core
                .mods
                .reset_order(hook)
                .map_err(|error| error.to_string()),
        };
        if let Err(error) = outcome {
            tracing::warn!(%error, "Mods screen request failed");
            notice = Some(error);
        }
    }
    core.menu.set_mod_notice(notice);
    apply_playback(&core.audio, &mut core.mods);
    sync_mod_list(core);
}

/// The reloads of mods that were asked for or are being compiled, each on its
/// own thread so a large module does not stall the frame.
#[derive(Default)]
pub struct ModReloads {
    waiting: Vec<String>,
    running: HashMap<String, Receiver<StagedReload>>,
}

impl ModReloads {
    /// Asks for a mod to be reloaded; asking again while it compiles reloads
    /// it once more afterwards.
    pub fn request(&mut self, id: String) {
        if !self.waiting.contains(&id) {
            self.waiting.push(id);
        }
    }

    fn start(&mut self, mods: &ModHost) {
        for id in std::mem::take(&mut self.waiting) {
            if self.running.contains_key(&id) {
                self.waiting.push(id);
                continue;
            }
            match mods.reload_job(&id) {
                Ok(job) => {
                    let (sender, receiver) = mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = sender.send(job.run());
                    });
                    self.running.insert(id, receiver);
                }
                Err(error) => tracing::warn!("Mod {id} cannot be reloaded: {error}"),
            }
        }
    }

    fn finished(&mut self) -> Vec<StagedReload> {
        let mut done = Vec::new();
        self.running
            .retain(|id, receiver| match receiver.try_recv() {
                Ok(staged) => {
                    done.push(staged);
                    false
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => {
                    tracing::warn!("The reload of mod {id} stopped without an answer");
                    false
                }
            });
        done
    }
}

/// Puts a compiled reload in place. The mod that runs after it gets its
/// keybinds registered again, so what it had pressed is gone and the player's
/// own bindings stay, and its drawn images are loaded again. A reload that
/// failed leaves the running mod as it was.
pub fn finish_reload(
    input: &mut InputState,
    sprites: &mut ModSprites,
    mods: &mut ModHost,
    staged: StagedReload,
) -> Option<ReloadReport> {
    let id = staged.id().to_owned();
    let report = mods.finish_reload(staged).ok()?;
    if report.running {
        input.unregister_dynamic_namespace(&id);
        register_keybinds_of(&mut input.key_bindings, mods, |mod_id| mod_id == id);
        sprites.forget_mod(&id);
    }
    tracing::info!("Reloaded mod {id} {}", report.version);
    Some(report)
}

/// Reloads the mods whose package changed on disk or that the player asked
/// to reload, once their new code has compiled.
pub fn update_mods(core: &mut AppCore) {
    #[cfg(not(mobile))]
    if let Some(watcher) = &mut core.mod_watch {
        for id in core.mods.mods_at(&watcher.poll()) {
            core.mod_reloads.request(id);
        }
    }
    core.mods.refresh_settings();
    core.mod_reloads.start(&core.mods);
    for staged in core.mod_reloads.finished() {
        finish_reload(
            &mut core.input,
            &mut core.mod_sprites,
            &mut core.mods,
            staged,
        );
    }
    sync_mod_blocks(core);
    mod_sound::rule(&mut core.mods, &mut core.audio);
}

/// Starts a mod over when taking back a permission left it holding sockets.
pub fn restart_mod(core: &mut AppCore, mod_id: &str, restart: bool) {
    if restart {
        unload_mod(&mut core.input, &mut core.mods, mod_id);
        load_enabled(&mut core.input, &mut core.mods);
    }
}

/// Hands a custom payload to the mods, or applies a channel list the server
/// sent, then writes what the mods answered.
pub fn apply_payload(mods: &mut ModHost, sender: &PacketSender, id: &str, data: &[u8]) {
    match id {
        REGISTER_CHANNEL => mods.server_registered(decode_channels(data)),
        UNREGISTER_CHANNEL => mods.server_unregistered(&decode_channels(data)),
        _ => mods.receive_payload(id, data),
    }
    send_payloads(mods, sender);
}

/// Writes the payloads the mods sent since the last call.
pub fn send_payloads(mods: &mut ModHost, sender: &PacketSender) {
    for payload in mods.take_payloads() {
        sender.send(GamePacket::CustomPayload {
            id: payload.channel,
            data: payload.data,
        });
    }
}

/// Turns away the mods that need a companion server this connection lacks, and
/// removes their keybinds.
pub fn refuse_for_server(input: &mut InputState, mods: &mut ModHost, integrated: bool) {
    for id in mods.refuse_for_server(integrated) {
        input.unregister_dynamic_namespace(&id);
    }
}

/// Ends the connection's hold on the mods: the refused ones start again.
pub fn end_connection(input: &mut InputState, mods: &mut ModHost) {
    if mods.end_connection() {
        load_enabled(input, mods);
    }
}

/// Plays what the mods did to their sound sources.
pub fn apply_playback(audio: &AudioEngine, mods: &mut ModHost) {
    for event in mods.take_playback_events() {
        match event {
            PlaybackEvent::Open {
                source,
                sample_rate,
                ..
            } => audio.open_pcm_source(source, sample_rate),
            PlaybackEvent::Move { source, position } => {
                audio.move_pcm_source(source, position.map(|axis| axis as f32));
            }
            PlaybackEvent::Push { source, samples } => audio.push_pcm(source, samples),
            PlaybackEvent::Close { source } => audio.close_pcm_source(source),
        }
    }
}

/// Unloads a mod and the mods that require it, and removes their keybinds and
/// everything they had pressed or queued. Returns the unloaded ids in order.
pub fn unload_mod(input: &mut InputState, mods: &mut ModHost, mod_id: &str) -> Vec<String> {
    let unloaded = mods.unload(mod_id);
    for id in &unloaded {
        input.unregister_dynamic_namespace(id);
    }
    unloaded
}

/// Hands the mods this frame's keybind state and takes the presses queued for
/// them.
pub fn sync_keys(input: &mut InputState, mods: &mut ModHost) {
    mods.sync_keys(|mod_id, key| {
        let Ok(id) = ModActionId::new(mod_id, key) else {
            return KeyState::default();
        };
        KeyState {
            held: input.dynamic_action_held(&id),
            just_pressed: input.dynamic_action_just_pressed(&id),
            clicks: input.dynamic_take_clicks(&id),
        }
    });
}

fn block_change(
    pos: BlockPos,
    state: BlockState,
    block_name: &impl Fn(BlockState) -> String,
) -> BlockChange {
    BlockChange {
        x: pos.x,
        y: pos.y,
        z: pos.z,
        block: block_name(state),
    }
}

/// The registry id of a block with its namespace, as a mod reads it.
pub fn namespaced(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("{DEFAULT_NAMESPACE}{id}")
    }
}

/// The part of a network event `Hook::Events` mods are told about: chat,
/// block changes, entity spawns and removals, and player status. `block_name`
/// names a block state.
pub fn mod_event(
    event: &NetworkEvent,
    block_name: impl Fn(BlockState) -> String,
) -> Option<ModEvent> {
    Some(match event {
        NetworkEvent::ChatMessage {
            component,
            sender_uuid,
            ..
        } => ModEvent::ChatMessage(ChatMessage {
            text: component.plain_text(),
            sender: sender_uuid.map(|uuid| uuid.to_string()),
        }),
        NetworkEvent::BlockUpdate { pos, state } => {
            ModEvent::BlockChanges(vec![block_change(*pos, *state, &block_name)])
        }
        NetworkEvent::SectionBlocksUpdate { updates } => ModEvent::BlockChanges(
            updates
                .iter()
                .map(|(pos, state)| block_change(*pos, *state, &block_name))
                .collect(),
        ),
        NetworkEvent::EntitySpawned {
            id,
            entity_type,
            position,
            ..
        } => ModEvent::EntitySpawned(EntitySpawn {
            id: *id,
            kind: entity_type.to_str().to_owned(),
            x: position.x,
            y: position.y,
            z: position.z,
        }),
        NetworkEvent::EntitiesRemoved { ids } => ModEvent::EntitiesRemoved(ids.clone()),
        NetworkEvent::PlayerHealth {
            health,
            food,
            saturation,
        } => ModEvent::PlayerHealth(PlayerHealth {
            health: *health,
            food: *food,
            saturation: *saturation,
        }),
        NetworkEvent::PlayerExperience { progress, level } => {
            ModEvent::PlayerExperience(PlayerExperience {
                progress: *progress,
                level: *level,
            })
        }
        NetworkEvent::GameModeChanged { game_mode, .. } => ModEvent::GameModeChanged(*game_mode),
        NetworkEvent::DimensionName { name, .. } => ModEvent::DimensionChanged(name.clone()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use pomme_mods::ModStorage;
    use pomme_registry::builtin::EntityKind;
    use winit::keyboard::KeyCode;

    use super::*;
    use crate::chat_component::Component;
    use crate::entity::components::Position;
    use crate::ui::chat::ChatMessageSource;

    fn stone(_: BlockState) -> String {
        "minecraft:stone".to_owned()
    }

    fn chat(text: &str, sender: Option<uuid::Uuid>) -> NetworkEvent {
        NetworkEvent::ChatMessage {
            component: Box::new(
                Component::from_value(&serde_json::json!({ "text": text })).unwrap(),
            ),
            secure_component: None,
            missing_profile_component: None,
            signature: None,
            sender_uuid: sender,
            signed_body: None,
            source: ChatMessageSource::Player,
            tag: None,
        }
    }

    fn decl(json: &str) -> KeybindDecl {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn asking_for_a_reload_twice_queues_it_once_and_an_unknown_mod_starts_nothing() {
        let mut reloads = ModReloads::default();
        reloads.request("cam".to_owned());
        reloads.request("cam".to_owned());
        assert_eq!(reloads.waiting, ["cam"]);
        reloads.start(&ModHost::default());
        assert!(reloads.waiting.is_empty());
        assert!(reloads.running.is_empty());
        assert!(reloads.finished().is_empty());
    }

    #[test]
    fn a_reload_asked_for_while_one_compiles_waits_for_it() {
        let mut reloads = ModReloads::default();
        let (_sender, receiver) = mpsc::channel();
        reloads.running.insert("cam".to_owned(), receiver);
        reloads.request("cam".to_owned());
        reloads.start(&ModHost::default());
        assert_eq!(reloads.waiting, ["cam"]);
        assert!(reloads.finished().is_empty());
        assert_eq!(reloads.running.len(), 1);
    }

    #[test]
    fn a_reload_whose_thread_died_is_dropped() {
        let mut reloads = ModReloads::default();
        let (sender, receiver) = mpsc::channel::<StagedReload>();
        reloads.running.insert("cam".to_owned(), receiver);
        drop(sender);
        assert!(reloads.finished().is_empty());
        assert!(reloads.running.is_empty());
    }

    #[test]
    fn chat_reaches_mods_as_plain_text_with_its_sender() {
        let sender = uuid::Uuid::from_u128(7);
        assert_eq!(
            mod_event(&chat("hello", Some(sender)), stone),
            Some(ModEvent::ChatMessage(ChatMessage {
                text: "hello".into(),
                sender: Some(sender.to_string()),
            }))
        );
        assert_eq!(
            mod_event(&chat("server notice", None), stone),
            Some(ModEvent::ChatMessage(ChatMessage {
                text: "server notice".into(),
                sender: None,
            }))
        );
    }

    #[test]
    fn block_changes_carry_the_position_and_block_name() {
        let pos = BlockPos { x: 1, y: -64, z: 3 };
        let one = NetworkEvent::BlockUpdate {
            pos,
            state: BlockState::AIR,
        };
        let change = BlockChange {
            x: 1,
            y: -64,
            z: 3,
            block: "minecraft:stone".into(),
        };
        assert_eq!(
            mod_event(&one, stone),
            Some(ModEvent::BlockChanges(vec![change.clone()]))
        );
        let section = NetworkEvent::SectionBlocksUpdate {
            updates: vec![(pos, BlockState::AIR), (pos, BlockState::AIR)],
        };
        assert_eq!(
            mod_event(&section, stone),
            Some(ModEvent::BlockChanges(vec![change.clone(), change]))
        );
    }

    #[test]
    fn entities_and_player_status_are_passed_on() {
        let spawned = NetworkEvent::EntitySpawned {
            id: 9,
            uuid: uuid::Uuid::nil(),
            entity_type: EntityKind::Pig,
            position: Position::new(1.0, 2.0, 3.0),
            velocity: glam::DVec3::ZERO,
            x_rot_deg: 0.0,
            y_rot_deg: 0.0,
            head_y_rot_deg: 0.0,
            data: 0,
        };
        assert_eq!(
            mod_event(&spawned, stone),
            Some(ModEvent::EntitySpawned(EntitySpawn {
                id: 9,
                kind: "minecraft:pig".into(),
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }))
        );
        assert_eq!(
            mod_event(&NetworkEvent::EntitiesRemoved { ids: vec![1, 2] }, stone),
            Some(ModEvent::EntitiesRemoved(vec![1, 2]))
        );
        let health = NetworkEvent::PlayerHealth {
            health: 12.5,
            food: 18,
            saturation: 2.0,
        };
        assert_eq!(
            mod_event(&health, stone),
            Some(ModEvent::PlayerHealth(PlayerHealth {
                health: 12.5,
                food: 18,
                saturation: 2.0,
            }))
        );
        let experience = NetworkEvent::PlayerExperience {
            progress: 0.5,
            level: 7,
        };
        assert_eq!(
            mod_event(&experience, stone),
            Some(ModEvent::PlayerExperience(PlayerExperience {
                progress: 0.5,
                level: 7,
            }))
        );
        let mode = NetworkEvent::GameModeChanged {
            game_mode: 1,
            previous: None,
        };
        assert_eq!(mod_event(&mode, stone), Some(ModEvent::GameModeChanged(1)));
        let dimension = NetworkEvent::DimensionName {
            name: "minecraft:the_nether".into(),
            login: false,
        };
        assert_eq!(
            mod_event(&dimension, stone),
            Some(ModEvent::DimensionChanged("minecraft:the_nether".into()))
        );
    }

    #[test]
    fn other_network_events_are_not_passed_on() {
        assert_eq!(mod_event(&NetworkEvent::LoggedIn, stone), None);
    }

    #[test]
    fn block_ids_get_the_default_namespace() {
        assert_eq!(namespaced("stone"), "minecraft:stone");
        assert_eq!(namespaced("create:cogwheel"), "create:cogwheel");
    }

    #[test]
    fn defaults_parse_as_names_or_input_ids() {
        assert_eq!(parse_default("F6"), Some(InputKey::Keyboard(KeyCode::F6)));
        assert_eq!(parse_default("g"), Some(InputKey::Keyboard(KeyCode::KeyG)));
        assert_eq!(
            parse_default("Left Shift"),
            Some(InputKey::Keyboard(KeyCode::ShiftLeft))
        );
        assert!(matches!(
            parse_default("key.mouse.left"),
            Some(InputKey::Mouse(_))
        ));
        assert_eq!(parse_default("Banana"), None);
    }

    #[test]
    fn a_keybind_becomes_a_mod_action_under_its_category() {
        let def = action_def(
            "freecam",
            &decl(r#"{"id":"toggle","name":"Toggle freecam","default":"F6","category":"Freecam"}"#),
        )
        .unwrap();
        assert_eq!(def.id.as_str(), "freecam:toggle");
        assert_eq!(def.display.fallback, "Toggle freecam");
        assert_eq!(def.category, KeybindCategory::Mod("Freecam".into()));
        assert_eq!(def.defaults, [InputKey::Keyboard(KeyCode::F6)]);
        let unnamed = action_def("m", &decl(r#"{"id":"go","category":"c"}"#)).unwrap();
        assert_eq!(unnamed.display.fallback, "go");
        assert!(unnamed.defaults.is_empty());
        assert!(
            action_def(
                "m",
                &decl(r#"{"id":"go","default":"Banana","category":"c"}"#)
            )
            .is_err()
        );
    }

    #[test]
    fn registered_keybinds_list_press_and_unregister_with_the_namespace() {
        let mut input = InputState::released();
        let def = action_def(
            "freecam",
            &decl(r#"{"id":"toggle","default":"F6","category":"Freecam"}"#),
        )
        .unwrap();
        input.key_bindings.register(def).unwrap();
        let rows = input.key_bindings.rows();
        assert!(
            rows.iter()
                .any(|row| row.category.display_name() == "Freecam")
        );

        let id = ModActionId::new("freecam", "toggle").unwrap();
        input.tap_dynamic_action(&id);
        assert!(input.dynamic_action_held(&id));
        assert_eq!(input.unregister_dynamic_namespace("freecam"), 1);
        assert!(!input.dynamic_action_held(&id));
    }

    fn shared(entries: &[(&str, &str)]) -> Vec<SharedDefault> {
        let decls: Vec<(String, KeybindDecl)> = entries
            .iter()
            .map(|(mod_id, key)| {
                let json = format!(r#"{{"id":"go","default":"{key}","category":"c"}}"#);
                ((*mod_id).to_owned(), decl(&json))
            })
            .collect();
        shared_defaults(decls.iter().map(|(mod_id, decl)| (mod_id.as_str(), decl)))
    }

    #[test]
    fn defaults_on_the_same_key_are_reported_per_key_across_mods() {
        assert!(shared(&[("a_mod", "F6"), ("b_mod", "F7")]).is_empty());
        let report = shared(&[
            ("a_mod", "F6"),
            ("b_mod", "key.keyboard.f6"),
            ("c_mod", "F7"),
            ("d_mod", "F6"),
        ]);
        assert_eq!(
            report,
            [SharedDefault {
                key: InputKey::Keyboard(KeyCode::F6),
                binds: ["a_mod", "b_mod", "d_mod"]
                    .map(|mod_id| (mod_id.to_owned(), "go".to_owned()))
                    .to_vec(),
            }]
        );
        assert!(shared(&[("a_mod", "F6"), ("a_mod", "F6")]).is_empty());
    }

    const EMPTY_COMPONENT: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];

    fn mod_with_key(mods_dir: &std::path::Path, id: &str, key: &str, requires: &str) {
        let dir = mods_dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mod.wasm"), EMPTY_COMPONENT).unwrap();
        let manifest = format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","wasm":"mod.wasm","depends":{{{requires}"pomme-api":"1.*"}},
                "keybinds":[{{"id":"go","default":"{key}","category":"c"}}]}}"#
        );
        std::fs::write(dir.join("pomme.mod.json"), manifest).unwrap();
    }

    #[test]
    fn a_mod_that_needs_a_companion_server_is_refused_in_singleplayer_and_returns_after() {
        let dir = tempfile::tempdir().unwrap();
        let mods_dir = dir.path().join("mods");
        mod_with_key(&mods_dir, "copperworks", "F6", "");
        std::fs::write(
            mods_dir.join("copperworks/pomme.mod.json"),
            r#"{"schemaVersion":1,"id":"copperworks","version":"1.0.0","wasm":"mod.wasm",
                "depends":{"pomme-api":"1.*"},
                "server":{"requires":true,"namespace":"copperworks"},
                "keybinds":[{"id":"go","default":"F6","category":"c"}]}"#,
        )
        .unwrap();
        let storage = ModStorage::new(dir.path().join("data"), dir.path().join("config"));
        let mut mods = ModHost::new(pomme_mods::discover(&mods_dir).mods, &storage);
        let mut input = InputState::released();
        register_keybinds(&mut input.key_bindings, &mods);
        let id = ModActionId::new("copperworks", "go").unwrap();
        let held = |input: &mut InputState| {
            input.tap_dynamic_action(&id);
            input.dynamic_action_held(&id)
        };
        assert!(held(&mut input));
        refuse_for_server(&mut input, &mut mods, true);
        assert!(!held(&mut input));
        let status = |mods: &ModHost| mod_list_view(mods).rows[0].status.clone();
        assert!(matches!(status(&mods), ModStatus::Refused(_)));
        end_connection(&mut input, &mut mods);
        assert!(held(&mut input));
        assert!(matches!(status(&mods), ModStatus::Running));
    }

    #[test]
    fn unloading_a_mod_removes_the_keybinds_of_it_and_its_dependents_only() {
        let dir = tempfile::tempdir().unwrap();
        let mods_dir = dir.path().join("mods");
        mod_with_key(&mods_dir, "base_mod", "F6", "");
        mod_with_key(&mods_dir, "addon", "F7", r#""base_mod":"*","#);
        mod_with_key(&mods_dir, "alone", "F8", "");
        let storage = ModStorage::new(dir.path().join("data"), dir.path().join("config"));
        let mut mods = ModHost::new(pomme_mods::discover(&mods_dir).mods, &storage);
        let mut input = InputState::released();
        register_keybinds(&mut input.key_bindings, &mods);
        let held = |input: &mut InputState, id: &str| {
            let id = ModActionId::new(id, "go").unwrap();
            input.tap_dynamic_action(&id);
            input.dynamic_action_held(&id)
        };
        assert!(
            held(&mut input, "base_mod") && held(&mut input, "addon") && held(&mut input, "alone")
        );
        assert_eq!(
            unload_mod(&mut input, &mut mods, "base_mod"),
            ["addon", "base_mod"]
        );
        assert!(!held(&mut input, "base_mod") && !held(&mut input, "addon"));
        assert!(held(&mut input, "alone"));
        assert!(unload_mod(&mut input, &mut mods, "base_mod").is_empty());
    }
}
