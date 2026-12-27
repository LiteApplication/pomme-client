use std::collections::HashMap;

use tracing::Level;
use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, Lower};

use crate::host::{ModState, interface};
use crate::settings::SettingValue;

const MAX_LOG_LINES_PER_CALL: u32 = 64;
const MAX_LOG_BYTES: usize = 4096;

/// One mod keybind as the client last read it. `clicks` counts presses the
/// mod has not taken yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyState {
    pub held: bool,
    pub just_pressed: bool,
    pub clicks: u32,
}

/// The state of a mod's declared keybinds, which its `keybinds` import reads.
#[derive(Default)]
pub(crate) struct ModKeys(HashMap<String, KeyState>);

impl ModKeys {
    pub(crate) fn declare(&mut self, id: &str) {
        self.0.entry(id.to_owned()).or_default();
    }

    /// Replaces the held and just-pressed state and adds the new presses to
    /// the ones the mod has not taken.
    pub(crate) fn update(&mut self, id: &str, state: KeyState) {
        if let Some(key) = self.0.get_mut(id) {
            key.held = state.held;
            key.just_pressed = state.just_pressed;
            key.clicks = key.clicks.saturating_add(state.clicks);
        }
    }

    fn get(&self, id: &str) -> KeyState {
        self.0.get(id).copied().unwrap_or_default()
    }

    fn take_clicks(&mut self, id: &str) -> u32 {
        self.0
            .get_mut(id)
            .map_or(0, |key| std::mem::take(&mut key.clicks))
    }
}

/// Writes a mod's line to the log, tagged with its id.
pub(crate) fn emit(id: &str, level: Level, text: &str) {
    match level {
        Level::TRACE => tracing::trace!("[mod {id}] {text}"),
        Level::DEBUG => tracing::debug!("[mod {id}] {text}"),
        Level::INFO => tracing::info!("[mod {id}] {text}"),
        Level::WARN => tracing::warn!("[mod {id}] {text}"),
        Level::ERROR => tracing::error!("[mod {id}] {text}"),
    }
}

#[derive(ComponentType, Lift, Lower, Clone, Copy)]
#[component(enum)]
#[repr(u8)]
enum WireLevel {
    #[component(name = "trace")]
    Trace,
    #[component(name = "debug")]
    Debug,
    #[component(name = "info")]
    Info,
    #[component(name = "warn")]
    Warn,
    #[component(name = "error")]
    Error,
}

const LEVELS: [(WireLevel, Level); 5] = [
    (WireLevel::Trace, Level::TRACE),
    (WireLevel::Debug, Level::DEBUG),
    (WireLevel::Info, Level::INFO),
    (WireLevel::Warn, Level::WARN),
    (WireLevel::Error, Level::ERROR),
];

impl From<WireLevel> for Level {
    fn from(level: WireLevel) -> Self {
        LEVELS[level as usize].1
    }
}

#[derive(ComponentType, Lift, Lower)]
#[component(variant)]
enum WireSetting {
    #[component(name = "boolean")]
    Boolean(bool),
    #[component(name = "integer")]
    Integer(i64),
    #[component(name = "decimal")]
    Decimal(f64),
    #[component(name = "choice")]
    Choice(String),
    #[component(name = "text")]
    Text(String),
}

impl From<&SettingValue> for WireSetting {
    fn from(value: &SettingValue) -> Self {
        match value {
            SettingValue::Bool(v) => Self::Boolean(*v),
            SettingValue::Int(v) => Self::Integer(*v),
            SettingValue::Float(v) => Self::Decimal(*v),
            SettingValue::Choice(v) => Self::Choice(v.clone()),
            SettingValue::Text(v) => Self::Text(v.clone()),
        }
    }
}

impl ModState {
    fn log(&mut self, level: Level, message: &str) {
        match self.log_lines_left {
            0 => return,
            1 => emit(&self.id, Level::WARN, "log output cut for this call"),
            _ => {
                let end = (0..=MAX_LOG_BYTES.min(message.len()))
                    .rev()
                    .find(|&end| message.is_char_boundary(end))
                    .unwrap_or(0);
                emit(&self.id, level, &message[..end]);
            }
        }
        self.log_lines_left -= 1;
    }

    pub(crate) fn reset_log_budget(&mut self) {
        self.log_lines_left = MAX_LOG_LINES_PER_CALL;
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    linker.instance(&interface("log"))?.func_wrap(
        "log",
        |mut store: StoreContextMut<'_, ModState>, (level, message): (WireLevel, String)| {
            store.data_mut().log(level.into(), &message);
            Ok(())
        },
    )?;
    let mut keybinds = linker.instance(&interface("keybinds"))?;
    keybinds.func_wrap(
        "held",
        |store: StoreContextMut<'_, ModState>, (id,): (String,)| {
            Ok((store.data().keys.get(&id).held,))
        },
    )?;
    keybinds.func_wrap(
        "just-pressed",
        |store: StoreContextMut<'_, ModState>, (id,): (String,)| {
            Ok((store.data().keys.get(&id).just_pressed,))
        },
    )?;
    keybinds.func_wrap(
        "take-clicks",
        |mut store: StoreContextMut<'_, ModState>, (id,): (String,)| {
            Ok((store.data_mut().keys.take_clicks(&id),))
        },
    )?;
    linker.instance(&interface("settings"))?.func_wrap(
        "get",
        |store: StoreContextMut<'_, ModState>, (id,): (String,)| {
            Ok((store.data().settings.get(&id).map(WireSetting::from),))
        },
    )?;
    linker
        .instance(&interface("player"))?
        .func_wrap("get", |store: StoreContextMut<'_, ModState>, (): ()| {
            Ok((store.data().player.clone(),))
        })?;
    Ok(())
}
