use std::path::PathBuf;
use std::time::{Duration, Instant};

use pomme_mods::{
    Access, CallStats, Capability, CapabilityStatus, GrantState, Hook, InvalidSignature,
    SettingDecl, SettingKind, SettingValue, Verification,
};

use super::*;
use crate::app::input::ModActionId;
use crate::ui::chat::wrap_spans;
use crate::ui::common::BTN_H;
use crate::ui::text::TextSpan;

const ROW_W: f32 = 310.0;
const ROW_GAP: f32 = 4.0;
const ENTRY_H: f32 = 36.0;
const HEADING_H: f32 = 14.0;
const LINE_H: f32 = 10.0;
const SMALL_TEXT: f32 = 6.0;
const FIELD_H: f32 = 15.0;
const REORDER_BTN_W: f32 = 40.0;
const SCROLLBAR_OFFSET: f32 = 170.0;
const DATA_REFRESH: Duration = Duration::from_secs(1);
const KEY_LABEL: &str = "\u{0}key-label";
const KEY_LABEL_LENGTH: usize = 64;
const PIN_BTN_W: f32 = 50.0;
const SHOWN_TIMINGS: usize = 8;
const CLEAR_DATA: &str = "Clear data";
const CONFIRM_CLEAR_DATA: &str = "Click again to clear data";

const GREEN: [f32; 4] = common::rgb(0x55ff55);
const YELLOW: [f32; 4] = common::rgb(0xffff55);
const RED: [f32; 4] = common::rgb(0xff5555);
const TRUST_TIP: &str =
    "Marks every mod signed with this key as Trusted. Saved in trusted-keys.json.";
pub(super) const SHARED_KEY_STRIPE: [f32; 4] = common::rgb(0xffaa00);

#[derive(Clone, PartialEq)]
pub(crate) enum ModStatus {
    Running,
    Stopped(String),
    TurnedOff,
    Waiting(String),
    Refused(String),
    Failed(String),
}

#[derive(Clone)]
pub(crate) struct ModRow {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub status: ModStatus,
    pub verification: Option<Verification>,
    pub settings: Vec<(SettingDecl, SettingValue)>,
    pub depends: Vec<String>,
    pub capabilities: Vec<CapabilityStatus>,
    pub reload_error: Option<String>,
    pub block_problems: Vec<String>,
    /// Blocks of the mod the connected server's layout does not match.
    pub block_refusals: Vec<String>,
    pub timings: Vec<(String, CallStats)>,
}

#[derive(Clone)]
pub(crate) struct HookOrder {
    pub hook: Option<Hook>,
    pub mods: Vec<(String, String)>,
    pub customised: bool,
}

#[derive(Clone, Default)]
pub(crate) struct ModsView {
    pub rows: Vec<ModRow>,
    pub orders: Vec<HookOrder>,
    pub shared_keys: Vec<(ModActionId, String)>,
    pub pinned: Vec<String>,
    /// The mods that are on and need a companion server, which singleplayer
    /// does not have.
    pub needs_server: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ModRequest {
    TurnOff(String),
    TurnOn(String),
    Trust {
        key_id: String,
        label: Option<String>,
    },
    Untrust(String),
    Set {
        id: String,
        setting: String,
        value: SettingValue,
    },
    ClearData(String),
    Reload(String),
    Capability {
        id: String,
        capability: Capability,
        state: Option<GrantState>,
    },
    Host {
        id: String,
        host: String,
        state: Option<GrantState>,
    },
    Move {
        hook: Option<Hook>,
        id: String,
        earlier: bool,
    },
    ResetOrder(Option<Hook>),
    Pin {
        id: String,
        pinned: bool,
    },
}

#[derive(Clone)]
pub(super) enum ModAction {
    Open(String),
    Settings(String),
    Order,
    Folder,
    Request(ModRequest),
    Slide {
        id: String,
        setting: String,
    },
    EditText {
        id: String,
        setting: String,
    },
    EditKeyLabel(String),
    SaveText {
        id: String,
        setting: String,
        value: SettingValue,
    },
    StopEditing,
    ResetSettings(String),
    ArmClear(String),
}

pub(super) enum FormRow {
    Heading(String),
    Text(String, [f32; 4]),
    Entry(Vec<(String, [f32; 4])>, ModAction),
    Button {
        label: String,
        enabled: bool,
        tip: Option<String>,
        action: ModAction,
    },
    Slider {
        label: String,
        value: f32,
        tip: Option<String>,
        action: ModAction,
    },
    Field,
    Reorder {
        label: String,
        up: Option<ModAction>,
        down: Option<ModAction>,
        pinned: bool,
        pin: ModAction,
    },
}

pub(super) enum FormEvent {
    Click(ModAction),
    Slide(ModAction, f32),
}

pub(super) struct ModsUi {
    view: ModsView,
    requests: Vec<ModRequest>,
    notice: Option<String>,
    slider: Option<usize>,
    editing: Option<(String, String)>,
    armed_clear: Option<String>,
    data: Option<(String, Option<u64>, Instant)>,
    dir: PathBuf,
    pub(super) text: TextFieldState,
}

impl ModsUi {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self {
            view: ModsView::default(),
            requests: Vec::new(),
            notice: None,
            slider: None,
            editing: None,
            armed_clear: None,
            data: None,
            dir,
            text: TextFieldState::new(0),
        }
    }

    pub(super) fn leave_screen(&mut self) {
        self.slider = None;
        self.editing = None;
        self.armed_clear = None;
        self.notice = None;
    }

    fn editing_is(&self, id: &str, setting: &str) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|(editing, what)| editing == id && what == setting)
    }

    fn row(&self, id: &str) -> Option<&ModRow> {
        self.view.rows.iter().find(|row| row.id == id)
    }
}

fn verification_label(verification: Option<&Verification>) -> (String, [f32; 4]) {
    match verification {
        Some(Verification::Trusted { label, .. }) => (
            label.as_ref().map_or_else(
                || "Trusted".to_owned(),
                |label| format!("Trusted ({label})"),
            ),
            GREEN,
        ),
        Some(Verification::Untrusted { .. }) => ("Untrusted".to_owned(), YELLOW),
        Some(Verification::Invalid(error)) => (invalid_label(error), RED),
        Some(Verification::Unsigned) | None => ("Unsigned".to_owned(), COL_DIM),
    }
}

fn invalid_label(error: &InvalidSignature) -> String {
    format!("Invalid: {error}")
}

fn capability_label(capability: Capability) -> &'static str {
    match capability {
        Capability::AudioCapture => "Microphone",
        Capability::VideoCapture => "Camera",
        Capability::AudioPlayback => "Play sounds",
        Capability::NetworkServer => "Joined server",
        Capability::NetworkHost => "Other hosts",
        Capability::FilesPick => "Pick files",
    }
}

fn capability_tip(capability: Capability) -> &'static str {
    match capability {
        Capability::AudioCapture => "Hears the microphone while it is on.",
        Capability::VideoCapture => "Sees the camera while it is on.",
        Capability::AudioPlayback => "Plays sounds in the world, at the Voice volume.",
        Capability::NetworkServer => "Connects to the server you join, on any port.",
        Capability::NetworkHost => "Connects to the hosts you allow below, one by one.",
        Capability::FilesPick => "Reads or writes a file or folder you pick in a dialog.",
    }
}

fn access_label(access: Access) -> (&'static str, [f32; 4]) {
    match access {
        Access::Granted => ("Allowed", GREEN),
        Access::Automatic => ("Allowed", GREEN),
        Access::Denied => ("Denied", RED),
        Access::Unasked => ("Not asked yet", COL_DIM),
        Access::Refused => ("Refused, the signature is invalid", RED),
    }
}

fn permission_rows(id: &str, capabilities: &[CapabilityStatus]) -> Vec<FormRow> {
    let mut rows = Vec::new();
    if capabilities.is_empty() {
        return rows;
    }
    rows.push(FormRow::Heading("Permissions".to_owned()));
    for status in capabilities {
        let label = capability_label(status.capability);
        let tip = Some(capability_tip(status.capability).to_owned());
        if status.capability == Capability::NetworkHost {
            rows.push(FormRow::Text(
                format!("{label}: {}", host_summary(&status.hosts)),
                COL_DIM,
            ));
            for (host, state) in &status.hosts {
                rows.push(permission_button(
                    format!("{host}: {}", state_label(*state)),
                    status.access != Access::Refused,
                    tip.clone(),
                    ModRequest::Host {
                        id: id.to_owned(),
                        host: host.clone(),
                        state: Some(flipped(*state)),
                    },
                ));
            }
            continue;
        }
        let (state, color) = access_label(status.access);
        if status.access == Access::Refused {
            rows.push(FormRow::Text(format!("{label}: {state}"), color));
            continue;
        }
        let allowed = matches!(status.access, Access::Granted | Access::Automatic);
        rows.push(permission_button(
            format!("{label}: {state}"),
            true,
            tip,
            ModRequest::Capability {
                id: id.to_owned(),
                capability: status.capability,
                state: Some(if allowed {
                    GrantState::Denied
                } else {
                    GrantState::Granted
                }),
            },
        ));
    }
    rows
}

fn permission_button(
    label: String,
    enabled: bool,
    tip: Option<String>,
    request: ModRequest,
) -> FormRow {
    FormRow::Button {
        label,
        enabled,
        tip,
        action: ModAction::Request(request),
    }
}

fn host_summary(hosts: &[(String, GrantState)]) -> &'static str {
    if hosts.is_empty() {
        "none asked yet"
    } else {
        "click a host to flip it"
    }
}

fn state_label(state: GrantState) -> &'static str {
    match state {
        GrantState::Granted => "Allowed",
        GrantState::Denied => "Denied",
    }
}

fn flipped(state: GrantState) -> GrantState {
    match state {
        GrantState::Granted => GrantState::Denied,
        GrantState::Denied => GrantState::Granted,
    }
}

fn status_label(status: &ModStatus) -> (String, [f32; 4]) {
    match status {
        ModStatus::Running => ("Running".to_owned(), GREEN),
        ModStatus::Stopped(reason) => (format!("Stopped: {reason}"), RED),
        ModStatus::TurnedOff => ("Turned off".to_owned(), COL_DIM),
        ModStatus::Waiting(dependency) => (format!("Waiting for {dependency}"), YELLOW),
        ModStatus::Refused(check) => (format!("Refused for this connection: {check}"), RED),
        ModStatus::Failed(error) => (format!("Failed to load: {error}"), RED),
    }
}

fn timing_label(label: &str, stats: &CallStats) -> String {
    let millis = |duration: Duration| format!("{:.2} ms", duration.as_secs_f64() * 1000.0);
    format!(
        "{label}: {} calls, mean {}, max {}",
        stats.calls,
        millis(stats.mean()),
        millis(stats.max)
    )
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn format_float(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn hook_title(hook: Option<Hook>) -> String {
    hook.map_or_else(
        || "Lifecycle and other calls".to_owned(),
        |hook| hook.name().to_owned(),
    )
}

fn setting_fraction(kind: &SettingKind, value: &SettingValue) -> f32 {
    let (low, high, now) = match (kind, value) {
        (SettingKind::Int { min, max, .. }, SettingValue::Int(v)) => {
            (*min as f64, *max as f64, *v as f64)
        }
        (SettingKind::Float { min, max, .. }, SettingValue::Float(v)) => (*min, *max, *v),
        _ => return 0.0,
    };
    if high > low {
        ((now - low) / (high - low)).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

fn slid_value(kind: &SettingKind, fraction: f32) -> Option<SettingValue> {
    let fraction = f64::from(fraction.clamp(0.0, 1.0));
    match kind {
        SettingKind::Int { min, max, step, .. } => {
            let raw = *min as f64 + fraction * (*max - *min) as f64;
            let steps = ((raw - *min as f64) / *step as f64).round() as i64;
            Some(SettingValue::Int(
                min.saturating_add(steps.saturating_mul(*step))
                    .clamp(*min, *max),
            ))
        }
        SettingKind::Float { min, max, step, .. } => {
            let raw = min + fraction * (max - min);
            let snapped = match step {
                Some(step) => (min + ((raw - min) / step).round() * step).clamp(*min, *max),
                None => raw,
            };
            Some(SettingValue::Float(snapped))
        }
        _ => None,
    }
}

fn next_choice(values: &[String], current: &str) -> Option<String> {
    let at = values.iter().position(|value| value == current)?;
    values.get((at + 1) % values.len()).cloned()
}

fn setting_label(decl: &SettingDecl, value: &SettingValue) -> String {
    let shown = match value {
        SettingValue::Bool(true) => "ON".to_owned(),
        SettingValue::Bool(false) => "OFF".to_owned(),
        SettingValue::Int(v) => v.to_string(),
        SettingValue::Float(v) => format_float(*v),
        SettingValue::Choice(v) | SettingValue::Text(v) => v.clone(),
    };
    format!("{}: {shown}", decl.label())
}

pub(super) fn is_mods_screen(screen: &Screen) -> bool {
    matches!(
        screen,
        Screen::OptionsMods
            | Screen::OptionsModDetail(_)
            | Screen::OptionsModSettings(_)
            | Screen::OptionsModOrder
    )
}

impl MainMenu {
    pub(crate) fn wants_mod_view(&self) -> bool {
        is_mods_screen(&self.screen)
            || matches!(self.screen, Screen::OptionsKeybinds | Screen::WorldList)
    }

    pub(crate) fn mods_needing_server(&self) -> &[String] {
        &self.mods.view.needs_server
    }

    pub(crate) fn set_mod_view(&mut self, view: ModsView) {
        self.mods.view = view;
    }

    pub(crate) fn take_mod_requests(&mut self) -> Vec<ModRequest> {
        std::mem::take(&mut self.mods.requests)
    }

    pub(crate) fn set_mod_notice(&mut self, notice: Option<String>) {
        self.mods.notice = notice;
    }

    /// The mod whose data folder size the open screen shows, once it is due
    /// for a fresh count.
    pub(crate) fn mod_data_wanted(&self) -> Option<String> {
        let Screen::OptionsModDetail(id) = &self.screen else {
            return None;
        };
        match &self.mods.data {
            Some((known, _, at)) if known == id && at.elapsed() < DATA_REFRESH => None,
            _ => Some(id.clone()),
        }
    }

    pub(crate) fn set_mod_data(&mut self, id: String, bytes: Option<u64>) {
        self.mods.data = Some((id, bytes, Instant::now()));
    }

    fn mod_data_bytes(&self, id: &str) -> Option<u64> {
        match &self.mods.data {
            Some((known, bytes, _)) if known == id => *bytes,
            _ => None,
        }
    }

    pub(super) fn shared_key_note(&self, id: &ModActionId) -> Option<&str> {
        self.mods
            .view
            .shared_keys
            .iter()
            .find(|(shared, _)| shared == id)
            .map(|(_, note)| note.as_str())
    }

    fn handle_mod_action(
        &mut self,
        action: ModAction,
        key_bindings: &KeyBindings,
        text_width_fn: common::TextWidthFn,
        gs: f32,
    ) {
        match action {
            ModAction::Open(id) => self.set_screen(Screen::OptionsModDetail(id), key_bindings),
            ModAction::Settings(id) => {
                self.set_screen(Screen::OptionsModSettings(id), key_bindings)
            }
            ModAction::Order => self.set_screen(Screen::OptionsModOrder, key_bindings),
            ModAction::Folder => {
                let _ = open::that_detached(&self.mods.dir);
            }
            ModAction::Request(request) => {
                self.mods.armed_clear = None;
                if matches!(request, ModRequest::Trust { .. }) {
                    self.stop_editing();
                }
                self.mods.requests.push(request);
            }
            ModAction::SaveText { id, setting, value } => {
                self.stop_editing();
                self.mods
                    .requests
                    .push(ModRequest::Set { id, setting, value });
            }
            ModAction::StopEditing => self.stop_editing(),
            ModAction::EditKeyLabel(id) => {
                self.start_editing(id, KEY_LABEL, KEY_LABEL_LENGTH, "", text_width_fn, gs);
            }
            ModAction::Slide { .. } => {}
            ModAction::EditText { id, setting } => {
                let current = self
                    .mods
                    .row(&id)
                    .and_then(|row| row.settings.iter().find(|(decl, _)| decl.id == setting))
                    .and_then(|(decl, value)| match (&decl.kind, value) {
                        (SettingKind::String { max_length, .. }, SettingValue::Text(text)) => {
                            Some((*max_length, text.clone()))
                        }
                        _ => None,
                    });
                if let Some((max_length, text)) = current {
                    self.start_editing(id, &setting, max_length, &text, text_width_fn, gs);
                }
            }
            ModAction::ResetSettings(id) => {
                let resets: Vec<ModRequest> = self
                    .mods
                    .row(&id)
                    .into_iter()
                    .flat_map(|row| row.settings.iter())
                    .filter(|(decl, value)| decl.default_value() != *value)
                    .map(|(decl, _)| ModRequest::Set {
                        id: id.clone(),
                        setting: decl.id.clone(),
                        value: decl.default_value(),
                    })
                    .collect();
                self.mods.editing = None;
                self.mods.requests.extend(resets);
            }
            ModAction::ArmClear(id) => {
                if self.mods.armed_clear.as_deref() == Some(&id) {
                    self.mods.armed_clear = None;
                    self.mods.requests.push(ModRequest::ClearData(id));
                } else {
                    self.mods.armed_clear = Some(id);
                }
            }
        }
    }

    fn start_editing(
        &mut self,
        id: String,
        setting: &str,
        max_length: usize,
        text: &str,
        text_width_fn: common::TextWidthFn,
        gs: f32,
    ) {
        self.unfocus_current_field();
        self.mods.text = TextFieldState::new(max_length);
        let inner_w = (ROW_W - 8.0) * gs;
        self.mods
            .text
            .set_value(text, inner_w, &|s| text_width_fn(s, common::FONT_SIZE * gs));
        self.mods.text.set_focused(true);
        self.focused_field = Some(0);
        self.mods.editing = Some((id, setting.to_owned()));
    }

    fn stop_editing(&mut self) {
        self.unfocus_current_field();
        self.focused_field = None;
        self.mods.editing = None;
    }

    fn slide_mod_setting(&mut self, id: &str, setting: &str, fraction: f32) {
        let value = self
            .mods
            .row(id)
            .and_then(|row| row.settings.iter().find(|(decl, _)| decl.id == setting))
            .and_then(|(decl, current)| {
                slid_value(&decl.kind, fraction).filter(|value| value != current)
            });
        if let Some(value) = value {
            self.mods.requests.retain(|request| {
                !matches!(request, ModRequest::Set { id: queued, setting: s, .. } if queued == id && s == setting)
            });
            self.mods.requests.push(ModRequest::Set {
                id: id.to_owned(),
                setting: setting.to_owned(),
                value,
            });
        }
    }

    pub(super) fn build_mods_list(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let mut rows = Vec::new();
        if self.mods.view.rows.is_empty() {
            rows.push(FormRow::Text("No mods are installed.".to_owned(), WHITE));
            rows.push(FormRow::Text(
                "Put a mod folder or .zip in the mods folder, then restart the game.".to_owned(),
                COL_DIM,
            ));
        } else {
            let orderable = self
                .mods
                .view
                .orders
                .iter()
                .any(|order| order.mods.len() > 1);
            rows.push(FormRow::Button {
                label: "Run order...".to_owned(),
                enabled: orderable,
                tip: Some(
                    "Choose which mod runs first on each hook. Needs two mods that share a hook."
                        .to_owned(),
                ),
                action: ModAction::Order,
            });
            for row in &self.mods.view.rows {
                let title = match &row.version {
                    Some(version) => format!("{} {version}", row.name),
                    None => row.name.clone(),
                };
                let (status, status_color) = status_label(&row.status);
                let (signature, signature_color) = verification_label(row.verification.as_ref());
                rows.push(FormRow::Entry(
                    vec![
                        (title, WHITE),
                        (row.id.clone(), COL_DIM),
                        (
                            format!("{status}  |  {signature}"),
                            if row.status == ModStatus::Running {
                                signature_color
                            } else {
                                status_color
                            },
                        ),
                    ],
                    ModAction::Open(row.id.clone()),
                ));
            }
        }
        if let Some(notice) = &self.mods.notice {
            rows.push(FormRow::Text(notice.clone(), RED));
        }
        let extra = Some(("Open Mods Folder", ModAction::Folder));
        self.mod_form(
            sw,
            sh,
            input,
            text_width_fn,
            key_bindings,
            "Mods",
            rows,
            Screen::OptionsPomme,
            extra,
        )
    }

    pub(super) fn build_mod_detail(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let Screen::OptionsModDetail(id) = &self.screen else {
            return empty_result();
        };
        let id = id.clone();
        let Some(row) = self.mods.row(&id).cloned() else {
            self.set_screen(Screen::OptionsMods, key_bindings);
            return empty_result();
        };
        let title = match &row.version {
            Some(version) => format!("{} {version}", row.name),
            None => row.name.clone(),
        };
        let (status, status_color) = status_label(&row.status);
        let (signature, signature_color) = verification_label(row.verification.as_ref());
        let mut rows = vec![
            FormRow::Text(format!("Id: {}", row.id), COL_DIM),
            FormRow::Text(status, status_color),
            FormRow::Text(format!("Signature: {signature}"), signature_color),
        ];
        if !row.depends.is_empty() {
            rows.push(FormRow::Text(
                format!("Requires: {}", row.depends.join(", ")),
                COL_DIM,
            ));
        }

        let can_toggle = !matches!(row.status, ModStatus::Failed(_));
        let running = matches!(row.status, ModStatus::Running | ModStatus::Stopped(_));
        let (label, request) = if running {
            ("Turn off", ModRequest::TurnOff(id.clone()))
        } else {
            ("Turn on", ModRequest::TurnOn(id.clone()))
        };
        rows.push(FormRow::Button {
            label: label.to_owned(),
            enabled: can_toggle,
            tip: Some(
                "Turning a mod off also stops the mods that require it. The choice is kept for the next start."
                    .to_owned(),
            ),
            action: ModAction::Request(request),
        });

        rows.push(FormRow::Button {
            label: "Reload".to_owned(),
            enabled: true,
            tip: Some(
                "Reads the package again and swaps in the new version without leaving the game. If that fails, the version that runs is kept."
                    .to_owned(),
            ),
            action: ModAction::Request(ModRequest::Reload(id.clone())),
        });
        if let Some(error) = &row.reload_error {
            let kept = if row.status == ModStatus::Running {
                " The version that ran before it still runs."
            } else {
                ""
            };
            rows.push(FormRow::Text(format!("Reload failed: {error}.{kept}"), RED));
        }
        for problem in &row.block_problems {
            rows.push(FormRow::Text(
                format!("Block file not loaded, {problem}"),
                RED,
            ));
        }
        for refusal in &row.block_refusals {
            rows.push(FormRow::Text(format!("Block refused here, {refusal}"), RED));
        }

        if let Some(key_id) = row.verification.as_ref().and_then(Verification::key_id) {
            let trusted = matches!(row.verification, Some(Verification::Trusted { .. }));
            let (label, request) = if trusted {
                (
                    "Stop trusting signing key",
                    ModRequest::Untrust(key_id.to_owned()),
                )
            } else {
                (
                    "Trust signing key",
                    ModRequest::Trust {
                        key_id: key_id.to_owned(),
                        label: None,
                    },
                )
            };
            rows.push(FormRow::Text(format!("Signing key: {key_id}"), COL_DIM));
            let naming = !trusted && self.mods.editing_is(&id, KEY_LABEL);
            if naming {
                let typed = self.mods.text.value().trim().to_owned();
                rows.push(FormRow::Text(
                    "Name for this key (optional)".to_owned(),
                    WHITE,
                ));
                rows.push(FormRow::Field);
                rows.push(FormRow::Button {
                    label: label.to_owned(),
                    enabled: true,
                    tip: Some(TRUST_TIP.to_owned()),
                    action: ModAction::Request(ModRequest::Trust {
                        key_id: key_id.to_owned(),
                        label: Some(typed).filter(|typed| !typed.is_empty()),
                    }),
                });
                rows.push(FormRow::Button {
                    label: "Cancel".to_owned(),
                    enabled: true,
                    tip: None,
                    action: ModAction::StopEditing,
                });
            } else {
                rows.push(FormRow::Button {
                    label: if trusted {
                        label.to_owned()
                    } else {
                        format!("{label}...")
                    },
                    enabled: true,
                    tip: Some(TRUST_TIP.to_owned()),
                    action: if trusted {
                        ModAction::Request(request)
                    } else {
                        ModAction::EditKeyLabel(id.clone())
                    },
                });
            }
        }

        rows.extend(permission_rows(&id, &row.capabilities));

        if !row.timings.is_empty() {
            rows.push(FormRow::Heading("Calls since the game started".to_owned()));
            for (label, stats) in row.timings.iter().take(SHOWN_TIMINGS) {
                rows.push(FormRow::Text(timing_label(label, stats), COL_DIM));
            }
        }

        let has_settings = !row.settings.is_empty();
        rows.push(FormRow::Button {
            label: "Settings...".to_owned(),
            enabled: has_settings,
            tip: Some(if has_settings {
                "Settings can be changed whether the mod runs or not.".to_owned()
            } else {
                "This mod has no settings.".to_owned()
            }),
            action: ModAction::Settings(id.clone()),
        });

        if !matches!(row.status, ModStatus::Failed(_)) {
            let size = self.mod_data_bytes(&id);
            rows.push(FormRow::Text(
                format!(
                    "Data folder: {}",
                    size.map_or_else(|| "...".to_owned(), format_bytes)
                ),
                COL_DIM,
            ));
            let armed = self.mods.armed_clear.as_deref() == Some(&id);
            rows.push(FormRow::Button {
                label: if armed {
                    CONFIRM_CLEAR_DATA
                } else {
                    CLEAR_DATA
                }
                .to_owned(),
                enabled: size.is_some_and(|bytes| bytes > 0),
                tip: Some("Deletes everything the mod saved. Its settings are kept.".to_owned()),
                action: ModAction::ArmClear(id.clone()),
            });
        }
        if let Some(notice) = &self.mods.notice {
            rows.push(FormRow::Text(notice.clone(), RED));
        }
        self.mod_form(
            sw,
            sh,
            input,
            text_width_fn,
            key_bindings,
            &title,
            rows,
            Screen::OptionsMods,
            None,
        )
    }

    pub(super) fn build_mod_settings(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let Screen::OptionsModSettings(id) = &self.screen else {
            return empty_result();
        };
        let id = id.clone();
        let Some(row) = self.mods.row(&id).cloned() else {
            self.set_screen(Screen::OptionsMods, key_bindings);
            return empty_result();
        };
        if row.settings.is_empty() {
            self.set_screen(Screen::OptionsModDetail(id), key_bindings);
            return empty_result();
        }
        let editing = self
            .mods
            .editing
            .as_ref()
            .filter(|(editing, _)| *editing == id)
            .map(|(_, setting)| setting.clone());

        let mut rows = Vec::new();
        let mut category: Option<&str> = None;
        for (decl, value) in &row.settings {
            if decl.category.as_deref() != category {
                category = decl.category.as_deref();
                if let Some(category) = category {
                    rows.push(FormRow::Heading(category.to_owned()));
                }
            }
            let label = setting_label(decl, value);
            let tip = decl.description.clone();
            let set = |value: SettingValue| {
                ModAction::Request(ModRequest::Set {
                    id: id.clone(),
                    setting: decl.id.clone(),
                    value,
                })
            };
            match (&decl.kind, value) {
                (SettingKind::Bool { .. }, SettingValue::Bool(on)) => rows.push(FormRow::Button {
                    label,
                    enabled: true,
                    tip,
                    action: set(SettingValue::Bool(!on)),
                }),
                (SettingKind::Int { .. } | SettingKind::Float { .. }, _) => {
                    rows.push(FormRow::Slider {
                        label,
                        value: setting_fraction(&decl.kind, value),
                        tip,
                        action: ModAction::Slide {
                            id: id.clone(),
                            setting: decl.id.clone(),
                        },
                    })
                }
                (SettingKind::Enum { values, .. }, SettingValue::Choice(current)) => {
                    if let Some(next) = next_choice(values, current) {
                        rows.push(FormRow::Button {
                            label,
                            enabled: values.len() > 1,
                            tip,
                            action: set(SettingValue::Choice(next)),
                        });
                    }
                }
                (SettingKind::String { .. }, SettingValue::Text(_)) => {
                    if editing.as_deref() == Some(decl.id.as_str()) {
                        rows.push(FormRow::Text(decl.label().to_owned(), WHITE));
                        rows.push(FormRow::Field);
                        rows.push(FormRow::Button {
                            label: "Save".to_owned(),
                            enabled: true,
                            tip: None,
                            action: ModAction::SaveText {
                                id: id.clone(),
                                setting: decl.id.clone(),
                                value: SettingValue::Text(self.mods.text.value().to_owned()),
                            },
                        });
                        rows.push(FormRow::Button {
                            label: "Cancel".to_owned(),
                            enabled: true,
                            tip: Some("Keeps the value the mod has now.".to_owned()),
                            action: ModAction::StopEditing,
                        });
                    } else {
                        rows.push(FormRow::Button {
                            label,
                            enabled: true,
                            tip,
                            action: ModAction::EditText {
                                id: id.clone(),
                                setting: decl.id.clone(),
                            },
                        });
                    }
                }
                _ => {}
            }
        }
        rows.push(FormRow::Button {
            label: "Reset to defaults".to_owned(),
            enabled: row
                .settings
                .iter()
                .any(|(decl, value)| decl.default_value() != *value),
            tip: None,
            action: ModAction::ResetSettings(id.clone()),
        });
        if let Some(notice) = &self.mods.notice {
            rows.push(FormRow::Text(notice.clone(), RED));
        }

        let title = format!("{} settings", row.name);
        self.mod_form(
            sw,
            sh,
            input,
            text_width_fn,
            key_bindings,
            &title,
            rows,
            Screen::OptionsModDetail(id),
            None,
        )
    }

    pub(super) fn build_mod_order(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let mut rows = Vec::new();
        for order in self
            .mods
            .view
            .orders
            .iter()
            .filter(|order| order.mods.len() > 1)
        {
            rows.push(FormRow::Heading(hook_title(order.hook)));
            let last = order.mods.len() - 1;
            for (at, (id, name)) in order.mods.iter().enumerate() {
                let request = |earlier| {
                    Some(ModAction::Request(ModRequest::Move {
                        hook: order.hook,
                        id: id.clone(),
                        earlier,
                    }))
                };
                let pinned = self.mods.view.pinned.contains(id);
                rows.push(FormRow::Reorder {
                    pinned,
                    pin: ModAction::Request(ModRequest::Pin {
                        id: id.clone(),
                        pinned: !pinned,
                    }),
                    label: format!("{}. {name}", at + 1),
                    up: request(true).filter(|_| at > 0),
                    down: request(false).filter(|_| at < last),
                });
            }
            rows.push(FormRow::Button {
                label: "Reset this order".to_owned(),
                enabled: order.customised,
                tip: Some(
                    "Goes back to the order the mods ask for. Saved in mod-order.json.".to_owned(),
                ),
                action: ModAction::Request(ModRequest::ResetOrder(order.hook)),
            });
        }
        if rows.is_empty() {
            rows.push(FormRow::Text(
                "No hook is shared by two mods, so there is nothing to order.".to_owned(),
                WHITE,
            ));
        }
        if let Some(notice) = &self.mods.notice {
            rows.push(FormRow::Text(notice.clone(), RED));
        }
        self.mod_form(
            sw,
            sh,
            input,
            text_width_fn,
            key_bindings,
            "Run Order",
            rows,
            Screen::OptionsMods,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn mod_form(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
        title: &str,
        rows: Vec<FormRow>,
        back: Screen,
        extra: Option<(&str, ModAction)>,
    ) -> MainMenuResult {
        if input.escape {
            if self.focused_field.is_some() {
                self.unfocus_current_field();
                self.focused_field = None;
                self.mods.editing = None;
            } else {
                self.set_screen(back, key_bindings);
                return empty_result();
            }
        }
        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let btn_h = BTN_H * gs;
        let cx = sw / 2.0;
        let mut any_hovered = false;
        let mut any_clicked = false;
        let mut event = None;
        let mut tooltip: Option<(String, f32)> = None;

        self.focus_advance(input);
        let ctx = &mut self.make_focus_ctx(input);

        let mut elements = vec![MenuElement::BlurBackground];
        let chrome = push_screen_chrome(&mut elements, sw, sh, gs, title);

        let width_units = |text: &str| text_width_fn(text, common::FONT_SIZE);
        let wrapped: Vec<Vec<String>> = rows
            .iter()
            .map(|row| match row {
                FormRow::Text(text, color) => {
                    let width = |spans: &[TextSpan]| -> f32 {
                        spans.iter().map(|span| width_units(&span.text)).sum()
                    };
                    wrap_spans(&[TextSpan::new(text.clone(), *color)], ROW_W, &width)
                        .into_iter()
                        .map(|line| line.iter().map(|span| span.text.as_str()).collect())
                        .collect()
                }
                _ => Vec::new(),
            })
            .collect();
        let heights: Vec<f32> = rows
            .iter()
            .zip(&wrapped)
            .map(|(row, lines)| match row {
                FormRow::Heading(_) => HEADING_H,
                FormRow::Text(..) => lines.len().max(1) as f32 * LINE_H,
                FormRow::Entry(..) => ENTRY_H,
                FormRow::Field => FIELD_H,
                FormRow::Button { .. } | FormRow::Slider { .. } | FormRow::Reorder { .. } => BTN_H,
            })
            .collect();

        let list_y = chrome.content_top;
        let list_h = chrome.content_bottom - list_y;
        let total_h = (heights.iter().map(|h| h + ROW_GAP).sum::<f32>() + ROW_GAP) * gs;
        let (row_cursor, row_clicked) = self.scroll_list(input, sw, list_y, list_h, total_h, btn_h);
        let scrollbar_x = cx + SCROLLBAR_OFFSET * gs;
        any_hovered |=
            self.drag_scrollbar(input, scrollbar_x, list_y, list_h, total_h, gs, 32.0 * gs);
        push_scrollbar(
            &mut elements,
            scrollbar_x,
            list_y,
            list_h,
            total_h,
            self.scroll_offset,
            gs,
            32.0 * gs,
        );
        let label_scroll = common::LabelScroll {
            text_width_fn,
            time_secs: self.created.elapsed().as_secs_f64(),
        };

        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: list_y,
            w: sw,
            h: list_h,
        });
        let x = cx - ROW_W / 2.0 * gs;
        let w = ROW_W * gs;
        let mut y = list_y + ROW_GAP * gs - self.scroll_offset;
        for (index, ((row, height), lines)) in
            rows.into_iter().zip(heights).zip(wrapped).enumerate()
        {
            let h = height * gs;
            match row {
                FormRow::Heading(text) => elements.push(MenuElement::Text {
                    x: cx,
                    y: y + (h - fs) / 2.0,
                    text,
                    scale: fs,
                    color: WHITE,
                    centered: true,
                }),
                FormRow::Text(_, color) => {
                    for (line, text) in lines.into_iter().enumerate() {
                        elements.push(MenuElement::Text {
                            x,
                            y: y + line as f32 * LINE_H * gs,
                            text,
                            scale: fs,
                            color,
                            centered: false,
                        });
                    }
                }
                FormRow::Entry(lines, action) => {
                    let hovered = common::hit_test(row_cursor, [x, y, w, h]);
                    if hovered {
                        elements.push(MenuElement::Rect {
                            x,
                            y,
                            w,
                            h,
                            corner_radius: 0.0,
                            color: [1.0, 1.0, 1.0, 0.1],
                        });
                        any_hovered = true;
                        if row_clicked {
                            event = Some(FormEvent::Click(action));
                        }
                    }
                    let mut line_y = y + 4.0 * gs;
                    for (at, (text, color)) in lines.into_iter().enumerate() {
                        let scale = if at == 0 { fs } else { SMALL_TEXT * gs };
                        elements.push(MenuElement::Text {
                            x: x + 4.0 * gs,
                            y: line_y,
                            text,
                            scale,
                            color,
                            centered: false,
                        });
                        line_y += scale + gs;
                    }
                }
                FormRow::Button {
                    label,
                    enabled,
                    tip,
                    action,
                } => {
                    if push_button_f(
                        &mut elements,
                        ctx,
                        &mut any_hovered,
                        row_cursor,
                        row_clicked,
                        x,
                        y,
                        w,
                        h,
                        gs,
                        &label,
                        enabled,
                    ) {
                        event = Some(FormEvent::Click(action));
                    }
                    if let Some(tip) = tip
                        && common::hit_test(row_cursor, [x, y, w, h])
                    {
                        tooltip = Some((tip, y));
                    }
                }
                FormRow::Slider {
                    label,
                    value,
                    tip,
                    action,
                } => {
                    let hovered = common::hit_test(row_cursor, [x, y, w, h]);
                    let prev_focus = ctx.focus;
                    let focused = ctx.focused(true, hovered);
                    if focused && ctx.focus != prev_focus {
                        self.slider_can_change_value = true;
                    }
                    if focused && ctx.activate {
                        self.slider_can_change_value = !self.slider_can_change_value;
                    }
                    let was_active = self.mods.slider == Some(index);
                    let result = common::push_slider(
                        &mut elements,
                        row_cursor,
                        row_clicked,
                        input.mouse_held,
                        x,
                        y,
                        w,
                        h,
                        gs,
                        fs,
                        &label,
                        value,
                        true,
                        focused,
                        self.slider_can_change_value,
                        was_active,
                        &label_scroll,
                    );
                    any_hovered |= result.hovered;
                    if result.dragging {
                        self.mods.slider = Some(index);
                    }
                    if let Some(new_value) = result.new_value {
                        event = Some(FormEvent::Slide(action.clone(), new_value));
                    }
                    let steps = input.arrow_steps();
                    if focused && self.slider_can_change_value && steps != 0 {
                        let step = gs / (w - 8.0 * gs);
                        event = Some(FormEvent::Slide(
                            action,
                            (value + steps as f32 * step).clamp(0.0, 1.0),
                        ));
                    }
                    if !input.mouse_held && (was_active || result.dragging) {
                        self.mods.slider = None;
                        any_clicked = true;
                    }
                    if let Some(tip) = tip
                        && hovered
                    {
                        tooltip = Some((tip, y));
                    }
                }
                FormRow::Field => {
                    self.text_field(
                        &mut elements,
                        TextTarget::ModText,
                        0,
                        input,
                        x,
                        y,
                        w,
                        h,
                        fs,
                        gs,
                        text_width_fn,
                    );
                }
                FormRow::Reorder {
                    label,
                    up,
                    down,
                    pinned,
                    pin,
                } => {
                    elements.push(MenuElement::Text {
                        x,
                        y: y + (h - fs) / 2.0,
                        text: label,
                        scale: fs,
                        color: WHITE,
                        centered: false,
                    });
                    let button_w = REORDER_BTN_W * gs;
                    let down_x = x + w - button_w;
                    let up_x = down_x - ROW_GAP * gs - button_w;
                    let pin_w = PIN_BTN_W * gs;
                    let pin_x = up_x - ROW_GAP * gs - pin_w;
                    let pin_label = if pinned { "Pinned" } else { "Pin" };
                    for (bx, bw, text, action) in [
                        (pin_x, pin_w, pin_label, Some(pin)),
                        (up_x, button_w, "Up", up),
                        (down_x, button_w, "Down", down),
                    ] {
                        if push_button_f(
                            &mut elements,
                            ctx,
                            &mut any_hovered,
                            row_cursor,
                            row_clicked,
                            bx,
                            y,
                            bw,
                            h,
                            gs,
                            text,
                            action.is_some(),
                        ) && let Some(action) = action
                        {
                            event = Some(FormEvent::Click(action));
                        }
                    }
                }
            }
            y += h + ROW_GAP * gs;
        }
        elements.push(MenuElement::ScissorPop);

        if let Some((tip, widget_y)) = tooltip {
            common::push_widget_tooltip(
                &mut elements,
                input.cursor,
                sw,
                sh,
                gs,
                &tip,
                (widget_y, btn_h),
            );
        }

        let footer_w = FOOTER_PAIR_W * gs;
        let gap = FOOTER_PAIR_GAP * gs;
        let done_x = match &extra {
            Some(_) => cx + gap / 2.0,
            None => cx - footer_w / 2.0,
        };
        if let Some((label, action)) = extra
            && push_footer_button(
                &mut elements,
                ctx,
                &mut any_hovered,
                input,
                &chrome,
                cx - footer_w - gap / 2.0,
                footer_w,
                gs,
                label,
                true,
            )
        {
            event = Some(FormEvent::Click(action));
        }
        let done = push_footer_button(
            &mut elements,
            ctx,
            &mut any_hovered,
            input,
            &chrome,
            done_x,
            footer_w,
            gs,
            "Done",
            true,
        );
        self.finish_focus(ctx);

        if done {
            self.set_screen(back, key_bindings);
            return MainMenuResult {
                elements,
                action: MenuAction::None,
                cursor_pointer: any_hovered,
                clicked_button: true,
            };
        }
        match event {
            Some(FormEvent::Click(action)) => {
                any_clicked = true;
                self.handle_mod_action(action, key_bindings, text_width_fn, gs);
            }
            Some(FormEvent::Slide(ModAction::Slide { id, setting }, fraction)) => {
                self.slide_mod_setting(&id, &setting, fraction);
            }
            Some(FormEvent::Slide(..)) | None => {}
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: any_clicked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE_ROW_Y: f32 = 85.0;

    fn menu_on(screen: Screen, view: ModsView) -> (MainMenu, KeyBindings) {
        let mut key_bindings = KeyBindings::default();
        let mut menu = super::super::test_menu("pomme-mods-screen-test", &mut key_bindings);
        menu.screen = screen;
        menu.set_mod_view(view);
        (menu, key_bindings)
    }

    fn frame(
        menu: &mut MainMenu,
        key_bindings: &mut KeyBindings,
        input: &MenuInput,
    ) -> MainMenuResult {
        menu.build(800.0, 600.0, input, key_bindings, |_: &str, _: f32| 0.0)
    }

    fn click_at(x: f32, y: f32) -> MenuInput {
        MenuInput {
            cursor: (x, y),
            clicked: true,
            mouse_held: true,
            ..Default::default()
        }
    }

    fn texts(result: &MainMenuResult) -> Vec<&str> {
        result
            .elements
            .iter()
            .filter_map(|element| match element {
                MenuElement::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn mod_row(id: &str, status: ModStatus, verification: Verification) -> ModRow {
        ModRow {
            id: id.to_owned(),
            name: id.to_uppercase(),
            version: Some("1.2.0".to_owned()),
            status,
            verification: Some(verification),
            settings: Vec::new(),
            depends: Vec::new(),
            capabilities: Vec::new(),
            reload_error: None,
            block_problems: Vec::new(),
            block_refusals: Vec::new(),
            timings: Vec::new(),
        }
    }

    fn int_setting(value: i64) -> (SettingDecl, SettingValue) {
        let decl = SettingDecl {
            id: "range".to_owned(),
            label: Some("Range".to_owned()),
            category: None,
            description: None,
            kind: SettingKind::Int {
                default: 0,
                min: 0,
                max: 10,
                step: 1,
            },
        };
        (decl, SettingValue::Int(value))
    }

    fn click_on(result: &MainMenuResult, label: &str) -> MenuInput {
        let (x, y, scale) = result
            .elements
            .iter()
            .find_map(|element| match element {
                MenuElement::Text {
                    x, y, text, scale, ..
                } if text.starts_with(label) => Some((*x, *y, *scale)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no text starting with {label:?}"));
        click_at(x, y + scale / 2.0)
    }

    fn requests(menu: &mut MainMenu) -> Vec<ModRequest> {
        menu.take_mod_requests()
    }

    #[test]
    fn nothing_loaded_shows_the_empty_state() {
        let (mut menu, mut key_bindings) = menu_on(Screen::OptionsMods, ModsView::default());
        let result = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(texts(&result).contains(&"No mods are installed."));
    }

    #[test]
    fn the_list_shows_name_version_id_signature_and_a_failure_error() {
        let failed = ModRow {
            status: ModStatus::Failed("bad wasm".to_owned()),
            ..mod_row("broken", ModStatus::Running, Verification::Unsigned)
        };
        let view = ModsView {
            rows: vec![
                mod_row(
                    "alpha",
                    ModStatus::Running,
                    Verification::Trusted {
                        key_id: "k".to_owned(),
                        label: None,
                    },
                ),
                failed,
            ],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) = menu_on(Screen::OptionsMods, view);
        let result = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        let shown = texts(&result);
        assert!(shown.contains(&"ALPHA 1.2.0"));
        assert!(shown.contains(&"alpha"));
        assert!(shown.contains(&"Running  |  Trusted"));
        assert!(shown.contains(&"Failed to load: bad wasm  |  Unsigned"));
    }

    #[test]
    fn a_click_on_an_entry_opens_its_detail_and_escape_goes_back() {
        let view = ModsView {
            rows: vec![mod_row("alpha", ModStatus::Running, Verification::Unsigned)],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) = menu_on(Screen::OptionsMods, view);
        frame(&mut menu, &mut key_bindings, &click_at(400.0, 70.0));
        assert!(matches!(&menu.screen, Screen::OptionsModDetail(id) if id == "alpha"));

        let escape = MenuInput {
            escape: true,
            ..Default::default()
        };
        frame(&mut menu, &mut key_bindings, &escape);
        assert!(matches!(menu.screen, Screen::OptionsMods));
    }

    #[test]
    fn the_detail_screen_queues_turning_a_mod_off_and_trusting_its_key() {
        let view = ModsView {
            rows: vec![mod_row(
                "alpha",
                ModStatus::Running,
                Verification::Untrusted {
                    key_id: "key1".to_owned(),
                },
            )],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModDetail("alpha".to_owned()), view);
        frame(&mut menu, &mut key_bindings, &click_at(400.0, WIDE_ROW_Y));
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::TurnOff("alpha".to_owned())]
        );

        frame(
            &mut menu,
            &mut key_bindings,
            &click_at(400.0, WIDE_ROW_Y + 24.0 + 10.0),
        );
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::Reload("alpha".to_owned())]
        );

        let page = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        frame(
            &mut menu,
            &mut key_bindings,
            &click_on(&page, "Trust signing key"),
        );
        assert!(requests(&mut menu).is_empty());
        let shown = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(texts(&shown).contains(&"Name for this key (optional)"));
        assert!(menu.mods.editing_is("alpha", KEY_LABEL));
        frame(
            &mut menu,
            &mut key_bindings,
            &click_on(&shown, "Trust signing key"),
        );
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::Trust {
                key_id: "key1".to_owned(),
                label: None,
            }]
        );
    }

    #[test]
    fn a_failed_reload_is_shown_with_the_note_that_the_running_version_stays() {
        let row = |status, error: &str| ModRow {
            reload_error: Some(error.to_owned()),
            ..mod_row("alpha", status, Verification::Unsigned)
        };
        let shown = |row: ModRow| {
            let view = ModsView {
                rows: vec![row],
                ..Default::default()
            };
            let (mut menu, mut key_bindings) =
                menu_on(Screen::OptionsModDetail("alpha".to_owned()), view);
            let result = frame(&mut menu, &mut key_bindings, &MenuInput::default());
            texts(&result)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        let running = shown(row(ModStatus::Running, "does not compile"));
        assert!(
            running.contains(
                &"Reload failed: does not compile. The version that ran before it still runs."
                    .to_owned()
            ),
            "{running:?}"
        );
        let off = shown(row(ModStatus::TurnedOff, "does not compile"));
        assert!(
            off.contains(&"Reload failed: does not compile.".to_owned()),
            "{off:?}"
        );
        let fine = shown(mod_row("alpha", ModStatus::Running, Verification::Unsigned));
        assert!(!fine.iter().any(|text| text.starts_with("Reload failed")));
    }

    #[test]
    fn a_block_the_server_refused_is_listed_on_its_mod() {
        let row = ModRow {
            block_refusals: vec!["Mod alpha cannot use its block alpha:pipe".to_owned()],
            ..mod_row("alpha", ModStatus::Running, Verification::Unsigned)
        };
        let view = ModsView {
            rows: vec![row],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModDetail("alpha".to_owned()), view);
        let result = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(texts(&result).iter().any(|text| {
            text.to_string()
                .starts_with("Block refused here, Mod alpha cannot use its block")
        }));
    }

    fn status(capability: Capability, access: Access) -> CapabilityStatus {
        CapabilityStatus {
            capability,
            access,
            hosts: Vec::new(),
        }
    }

    fn button_requests(rows: Vec<FormRow>) -> Vec<(String, bool, ModRequest)> {
        rows.into_iter()
            .filter_map(|row| match row {
                FormRow::Button {
                    label,
                    enabled,
                    action: ModAction::Request(request),
                    ..
                } => Some((label, enabled, request)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_granted_permission_is_revoked_and_a_denied_one_allowed_from_the_detail_screen() {
        let rows = permission_rows(
            "alpha",
            &[
                status(Capability::AudioCapture, Access::Granted),
                status(Capability::VideoCapture, Access::Denied),
                status(Capability::FilesPick, Access::Unasked),
            ],
        );
        let buttons = button_requests(rows);
        let request = |capability, state| ModRequest::Capability {
            id: "alpha".to_owned(),
            capability,
            state: Some(state),
        };
        assert_eq!(
            buttons,
            vec![
                (
                    "Microphone: Allowed".to_owned(),
                    true,
                    request(Capability::AudioCapture, GrantState::Denied)
                ),
                (
                    "Camera: Denied".to_owned(),
                    true,
                    request(Capability::VideoCapture, GrantState::Granted)
                ),
                (
                    "Pick files: Not asked yet".to_owned(),
                    true,
                    request(Capability::FilesPick, GrantState::Granted)
                ),
            ]
        );
    }

    #[test]
    fn each_remembered_host_is_flipped_on_its_own_and_a_refused_mod_cannot_be_allowed() {
        let mut hosts = status(Capability::NetworkHost, Access::Unasked);
        hosts.hosts = vec![
            ("203.0.113.5".to_owned(), GrantState::Granted),
            ("203.0.113.6".to_owned(), GrantState::Denied),
        ];
        let rows = permission_rows(
            "alpha",
            &[hosts, status(Capability::AudioCapture, Access::Refused)],
        );
        let buttons = button_requests(rows);
        assert_eq!(buttons.len(), 2);
        assert_eq!(
            buttons[0],
            (
                "203.0.113.5: Allowed".to_owned(),
                true,
                ModRequest::Host {
                    id: "alpha".to_owned(),
                    host: "203.0.113.5".to_owned(),
                    state: Some(GrantState::Denied),
                }
            )
        );
        assert_eq!(
            buttons[1].2,
            ModRequest::Host {
                id: "alpha".to_owned(),
                host: "203.0.113.6".to_owned(),
                state: Some(GrantState::Granted),
            }
        );
    }

    #[test]
    fn the_detail_screen_lists_the_permissions() {
        let mut row = mod_row("alpha", ModStatus::Running, Verification::Unsigned);
        row.capabilities = vec![status(Capability::AudioCapture, Access::Denied)];
        let view = ModsView {
            rows: vec![row],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModDetail("alpha".to_owned()), view);
        let result = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(texts(&result).contains(&"Permissions"));
        assert!(texts(&result).contains(&"Microphone: Denied"));
    }

    #[test]
    fn clearing_data_needs_a_second_click() {
        let view = ModsView {
            rows: vec![mod_row("alpha", ModStatus::Running, Verification::Unsigned)],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModDetail("alpha".to_owned()), view);
        menu.set_mod_data("alpha".to_owned(), Some(2048));
        let clear = click_at(400.0, 37.0 + 3.0 * 14.0 + 24.0 * 3.0 + 14.0 + 4.0);
        frame(&mut menu, &mut key_bindings, &clear);
        assert!(requests(&mut menu).is_empty());
        frame(&mut menu, &mut key_bindings, &clear);
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::ClearData("alpha".to_owned())]
        );
    }

    #[test]
    fn a_slider_click_asks_for_the_value_under_the_cursor() {
        let mut row = mod_row("alpha", ModStatus::Running, Verification::Unsigned);
        row.settings = vec![int_setting(0)];
        let view = ModsView {
            rows: vec![row],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModSettings("alpha".to_owned()), view);
        frame(&mut menu, &mut key_bindings, &click_at(400.0, 45.0));
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::Set {
                id: "alpha".to_owned(),
                setting: "range".to_owned(),
                value: SettingValue::Int(5),
            }]
        );
    }

    #[test]
    fn settings_of_a_mod_that_is_turned_off_are_shown_and_a_mod_without_any_goes_back() {
        let mut row = mod_row("alpha", ModStatus::TurnedOff, Verification::Unsigned);
        row.settings = vec![int_setting(3)];
        let view = ModsView {
            rows: vec![
                row,
                mod_row("beta", ModStatus::Running, Verification::Unsigned),
            ],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModSettings("alpha".to_owned()), view);
        let result = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(matches!(&menu.screen, Screen::OptionsModSettings(id) if id == "alpha"));
        assert!(texts(&result).iter().any(|text| text.starts_with("Range")));
        menu.screen = Screen::OptionsModSettings("beta".to_owned());
        frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(matches!(&menu.screen, Screen::OptionsModDetail(id) if id == "beta"));
    }

    #[test]
    fn the_detail_screen_lists_the_calls_of_a_running_mod() {
        let mut row = mod_row("alpha", ModStatus::Running, Verification::Unsigned);
        row.timings = vec![(
            "hud".to_owned(),
            CallStats {
                calls: 4,
                total: Duration::from_millis(8),
                max: Duration::from_millis(3),
            },
        )];
        let view = ModsView {
            rows: vec![row],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModDetail("alpha".to_owned()), view);
        let result = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(texts(&result).contains(&"hud: 4 calls, mean 2.00 ms, max 3.00 ms"));
    }

    fn string_setting(value: &str) -> (SettingDecl, SettingValue) {
        let decl = SettingDecl {
            id: "name".to_owned(),
            label: Some("Name".to_owned()),
            category: None,
            description: None,
            kind: SettingKind::String {
                default: String::new(),
                max_length: 16,
            },
        };
        (decl, SettingValue::Text(value.to_owned()))
    }

    #[test]
    fn a_string_setting_is_saved_only_by_save_and_cancel_keeps_the_old_value() {
        let mut row = mod_row("alpha", ModStatus::Running, Verification::Unsigned);
        row.settings = vec![string_setting("old")];
        let view = ModsView {
            rows: vec![row],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) =
            menu_on(Screen::OptionsModSettings("alpha".to_owned()), view);
        let page = frame(&mut menu, &mut key_bindings, &MenuInput::default());
        frame(&mut menu, &mut key_bindings, &click_on(&page, "Name"));
        assert!(menu.mods.editing_is("alpha", "name"));
        frame(&mut menu, &mut key_bindings, &MenuInput::default());
        assert!(requests(&mut menu).is_empty());
        menu.handle_mod_action(
            ModAction::StopEditing,
            &key_bindings,
            &|_: &str, _: f32| 0.0,
            1.0,
        );
        assert!(menu.mods.editing.is_none());
        assert!(requests(&mut menu).is_empty());
        menu.handle_mod_action(
            ModAction::SaveText {
                id: "alpha".to_owned(),
                setting: "name".to_owned(),
                value: SettingValue::Text("new".to_owned()),
            },
            &key_bindings,
            &|_: &str, _: f32| 0.0,
            1.0,
        );
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::Set {
                id: "alpha".to_owned(),
                setting: "name".to_owned(),
                value: SettingValue::Text("new".to_owned()),
            }]
        );
    }

    #[test]
    fn the_order_screen_moves_a_mod_up_and_offers_a_reset_once_customised() {
        let order = HookOrder {
            hook: Some(Hook::Hud),
            mods: vec![
                ("alpha".to_owned(), "ALPHA".to_owned()),
                ("beta".to_owned(), "BETA".to_owned()),
            ],
            customised: true,
        };
        let view = ModsView {
            orders: vec![order],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) = menu_on(Screen::OptionsModOrder, view);
        frame(&mut menu, &mut key_bindings, &click_at(490.0, 90.0));
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::Move {
                hook: Some(Hook::Hud),
                id: "beta".to_owned(),
                earlier: true,
            }]
        );
        frame(&mut menu, &mut key_bindings, &click_at(400.0, 110.0));
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::ResetOrder(Some(Hook::Hud))]
        );
    }

    #[test]
    fn the_order_screen_pins_and_unpins_a_mod() {
        let order = HookOrder {
            hook: Some(Hook::Hud),
            mods: vec![
                ("alpha".to_owned(), "ALPHA".to_owned()),
                ("beta".to_owned(), "BETA".to_owned()),
            ],
            customised: false,
        };
        let view = ModsView {
            orders: vec![order],
            pinned: vec!["alpha".to_owned()],
            ..Default::default()
        };
        let (mut menu, mut key_bindings) = menu_on(Screen::OptionsModOrder, view);
        let result = frame(&mut menu, &mut key_bindings, &click_at(430.0, 70.0));
        assert!(texts(&result).contains(&"Pinned"));
        assert_eq!(
            requests(&mut menu),
            vec![ModRequest::Pin {
                id: "alpha".to_owned(),
                pinned: false,
            }]
        );
    }

    #[test]
    fn pomme_settings_opens_the_mods_screen() {
        let (mut menu, mut key_bindings) = menu_on(Screen::OptionsPomme, ModsView::default());
        frame(&mut menu, &mut key_bindings, &click_at(320.0, 70.0));
        assert!(matches!(menu.screen, Screen::OptionsMods));
    }

    #[test]
    fn a_shared_default_key_is_noted_for_its_action() {
        let id = ModActionId::new("alpha", "open").expect("valid id");
        let view = ModsView {
            shared_keys: vec![(id.clone(), "BETA".to_owned())],
            ..Default::default()
        };
        let (menu, _) = menu_on(Screen::OptionsKeybinds, view);
        assert_eq!(menu.shared_key_note(&id), Some("BETA"));
    }

    #[test]
    fn values_snap_to_their_step_and_range() {
        let int = SettingKind::Int {
            default: 0,
            min: 0,
            max: 10,
            step: 5,
        };
        assert_eq!(slid_value(&int, 0.6), Some(SettingValue::Int(5)));
        assert_eq!(slid_value(&int, 1.0), Some(SettingValue::Int(10)));
        let float = SettingKind::Float {
            default: 0.0,
            min: 1.0,
            max: 2.0,
            step: Some(0.25),
        };
        assert_eq!(slid_value(&float, 0.6), Some(SettingValue::Float(1.5)));
        assert_eq!(format_float(1.5), "1.5");
        assert_eq!(format_float(2.0), "2");
        assert_eq!(format_bytes(1536), "1.5 KB");
    }
}
