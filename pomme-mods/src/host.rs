use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use std::{fs, io};

use thiserror::Error;
use wasmtime::component::{
    Component, ComponentExportIndex, ComponentType, Instance, Lift, Linker, Lower, TypedFunc,
};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};

use crate::block_cache::CacheQuery;
use crate::blocks::{BlockProblem, CacheValue};
use crate::cancel::ActionResult;
use crate::capabilities::{self, ModCaps, PickPoll};
use crate::chat::{self, ChatControl, CommandClaims};
use crate::consent::{ConsentPrompt, ConsentRequest, prompt};
use crate::devices::{Devices, Playback, PlaybackEvent, SharedDevices};
use crate::disabled::{DISABLED_FILE, DisabledMods};
use crate::discovery::{DiscoveryFailure, ModPackage, ModSource};
use crate::draw::{
    HudDrawn, HudFrame, ItemView, PlayerView, TooltipLine, limit_hud, limit_tooltip,
};
use crate::events::{EventCall, ModEvent};
use crate::frames::{FrameFilter, FrameTargets};
use crate::gate::{Grants, ServerEndpoint};
use crate::grants::{GRANTS_FILE, GrantState, GrantStore};
use crate::imports::{self, KeyState, ModKeys};
use crate::manifest::{Capability, Hook, KeybindDecl, Manifest};
use crate::order::{
    API_VERSION, HOST_API_ID, LoadFailure, ModOrder, ORDER_FILE, OrderError, Resolution, resolve,
};
use crate::overlay_control::{self, OverlayControl};
use crate::payload::{self, ModPayloads, OutgoingPayload};
use crate::player_control::{self, PlayerAction, PlayerControl};
use crate::registry::{self, BlockBinding, BlockLayouts, ItemBinding, MenuBinding, ModBindings};
use crate::screen_ui::{
    self, ScreenContribution, ScreenControl, ScreenFrame, ScreenRequest, ScreenUi, limit_screen,
};
use crate::screens::{ScreenLayout, ScreenProblem};
use crate::segments::{self, Readable, Replaced, Segments};
use crate::settings::{ModSettings, SettingError, SettingValue};
use crate::signature::{Verification, signer, verify};
use crate::state::StateDecl;
use crate::storage::{ModStorage, Quota, WorldKey};
use crate::text::{self, TextMetrics};
use crate::timing::{CallKind, CallStats, ModTiming, Timings};
use crate::trusted::{TRUSTED_KEYS_FILE, TrustedKeys};
use crate::wasi::{self, ModWasi, Mounts};
use crate::workers::{self, Peers, WorkerEnv, WorkerLink, WorkerSeed, WorkerSet};

mod decisions;
mod grants;
mod reload;

use decisions::Decisions;
pub use grants::{Access, CapabilityStatus, GrantError};
pub use reload::{ReloadError, ReloadJob, ReloadReport, StagedReload};

use crate::manifest::MAIN_INSTANCE;

const PACKAGE: &str = "pomme:mods";
/// iOS forbids the executable memory a JIT needs, so mods run on Pulley, the
/// interpreter that wasmtime compiles for a portable target. The `interpreter`
/// feature does the same anywhere, for measuring it.
pub const RUNS_INTERPRETED: bool = cfg!(any(feature = "interpreter", target_os = "ios"));
const PULLEY_TARGET: &str = if cfg!(target_pointer_width = "64") {
    "pulley64"
} else {
    "pulley32"
};
const FUEL_PER_CALL: u64 = 5_000_000;
const WALL_CLOCK_BUDGET: Duration = Duration::from_millis(500);
const EPOCH_TICK: Duration = Duration::from_millis(10);
pub(crate) const MEMORY_LIMIT_BYTES: usize = 64 << 20;
const WORKER_MESSAGES_PER_TICK: usize = 64;
const STATE_FLUSH_TICKS: u32 = 20;

/// What one call into a mod may spend: instructions (fuel) and wall-clock
/// time (epochs). Overrunning either traps the call and disables the mod. Each
/// instance of a mod, workers included, gets a fresh budget per call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budgets {
    pub fuel: u64,
    pub wall_clock: Duration,
}

impl Default for Budgets {
    fn default() -> Self {
        Self {
            fuel: FUEL_PER_CALL,
            wall_clock: WALL_CLOCK_BUDGET,
        }
    }
}

/// The budgets of every kind of call: one fallback and the kinds that have
/// their own.
#[derive(Debug, Default)]
pub(crate) struct BudgetTable {
    fallback: Budgets,
    kinds: HashMap<CallKind, Budgets>,
}

pub(crate) type SharedBudgets = Arc<RwLock<BudgetTable>>;

impl Budgets {
    pub(crate) fn current(shared: &SharedBudgets, kind: CallKind) -> Self {
        let table = shared
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        table.kinds.get(&kind).copied().unwrap_or(table.fallback)
    }

    /// Gives `store` a fresh budget for the next call into it.
    pub(crate) fn arm(self, store: &mut Store<ModState>) -> wasmtime::Result<()> {
        let ticks = self.wall_clock.as_nanos().div_ceil(EPOCH_TICK.as_nanos());
        store.set_epoch_deadline(u64::try_from(ticks).unwrap_or(u64::MAX));
        store.set_fuel(self.fuel)
    }
}
const MAX_FOV_DEGREES: f32 = 180.0;

/// What a `build_view` mod sees and may override of the frame's view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModView {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
    /// Real seconds since the previous frame; the game ignores a mod's answer.
    pub delta_seconds: f32,
}

impl ModView {
    fn is_valid(&self) -> bool {
        [self.x, self.y, self.z].iter().all(|v| v.is_finite())
            && self.yaw.is_finite()
            && self.pitch.is_finite()
            && self.fov.is_finite()
            && self.fov > 0.0
            && self.fov < MAX_FOV_DEGREES
    }
}

#[derive(ComponentType, Lift, Lower, Clone, Copy)]
#[component(record)]
struct WireView {
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    fov: f32,
    #[component(name = "delta-seconds")]
    delta_seconds: f32,
}

impl From<ModView> for WireView {
    fn from(v: ModView) -> Self {
        Self {
            x: v.x,
            y: v.y,
            z: v.z,
            yaw: v.yaw,
            pitch: v.pitch,
            fov: v.fov,
            delta_seconds: v.delta_seconds,
        }
    }
}

impl From<WireView> for ModView {
    fn from(v: WireView) -> Self {
        Self {
            x: v.x,
            y: v.y,
            z: v.z,
            yaw: v.yaw,
            pitch: v.pitch,
            fov: v.fov,
            delta_seconds: v.delta_seconds,
        }
    }
}

/// What a `filter_input` mod sees and may replace of an input frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ModInput {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sneak: bool,
    pub sprint: bool,
    pub look_yaw: f32,
    pub look_pitch: f32,
    pub attack: bool,
    pub use_item: bool,
    pub drop: bool,
    pub swap_hands: bool,
    pub lock_hotbar: bool,
}

impl ModInput {
    fn is_valid(&self) -> bool {
        self.look_yaw.is_finite() && self.look_pitch.is_finite()
    }
}

#[derive(ComponentType, Lift, Lower, Clone, Copy)]
#[component(record)]
struct WireInput {
    forward: bool,
    backward: bool,
    left: bool,
    right: bool,
    jump: bool,
    sneak: bool,
    sprint: bool,
    #[component(name = "look-yaw")]
    look_yaw: f32,
    #[component(name = "look-pitch")]
    look_pitch: f32,
    attack: bool,
    #[component(name = "use-item")]
    use_item: bool,
    drop: bool,
    #[component(name = "swap-hands")]
    swap_hands: bool,
    #[component(name = "lock-hotbar")]
    lock_hotbar: bool,
}

impl From<ModInput> for WireInput {
    fn from(i: ModInput) -> Self {
        Self {
            forward: i.forward,
            backward: i.backward,
            left: i.left,
            right: i.right,
            jump: i.jump,
            sneak: i.sneak,
            sprint: i.sprint,
            look_yaw: i.look_yaw,
            look_pitch: i.look_pitch,
            attack: i.attack,
            use_item: i.use_item,
            drop: i.drop,
            swap_hands: i.swap_hands,
            lock_hotbar: i.lock_hotbar,
        }
    }
}

impl From<WireInput> for ModInput {
    fn from(i: WireInput) -> Self {
        Self {
            forward: i.forward,
            backward: i.backward,
            left: i.left,
            right: i.right,
            jump: i.jump,
            sneak: i.sneak,
            sprint: i.sprint,
            look_yaw: i.look_yaw,
            look_pitch: i.look_pitch,
            attack: i.attack,
            use_item: i.use_item,
            drop: i.drop,
            swap_hands: i.swap_hands,
            lock_hotbar: i.lock_hotbar,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lifecycle {
    Register,
    Unload,
    TickStart,
    TickEnd,
    Join,
    Disconnect,
    ResourcesReloaded,
    ConfigChanged,
}

impl Lifecycle {
    const ALL: [Self; 8] = [
        Self::Register,
        Self::Unload,
        Self::TickStart,
        Self::TickEnd,
        Self::Join,
        Self::Disconnect,
        Self::ResourcesReloaded,
        Self::ConfigChanged,
    ];

    /// Whether mods are told in the reverse of the order they set up in.
    const fn is_teardown(self) -> bool {
        matches!(self, Self::Unload | Self::Disconnect)
    }

    const fn export(self) -> &'static str {
        match self {
            Self::Register => "register",
            Self::Unload => "unload",
            Self::TickStart => "tick-start",
            Self::TickEnd => "tick-end",
            Self::Join => "join",
            Self::Disconnect => "disconnect",
            Self::ResourcesReloaded => "resources-reloaded",
            Self::ConfigChanged => "config-changed",
        }
    }
}

pub(crate) fn interface(name: &str) -> String {
    format!("{PACKAGE}/{name}@{API_VERSION}")
}

pub(crate) fn typed_export<P, R>(
    instance: &Instance,
    store: &mut Store<ModState>,
    interface: &ComponentExportIndex,
    name: &str,
) -> wasmtime::Result<TypedFunc<P, R>>
where
    P: wasmtime::component::ComponentNamedList + Lower,
    R: wasmtime::component::ComponentNamedList + Lift,
{
    let index = instance
        .get_export_index(&mut *store, Some(interface), name)
        .ok_or_else(|| wasmtime::format_err!("missing export {name}"))?;
    instance.get_typed_func(&mut *store, index)
}

fn hook_export<T: ComponentType + Lift + Lower>(
    instance: &Instance,
    store: &mut Store<ModState>,
    interface: &str,
    name: &str,
) -> wasmtime::Result<TypedFunc<(T,), (T,)>> {
    let iface = interface_export(instance, store, interface)
        .ok_or_else(|| wasmtime::format_err!("missing export {interface}"))?;
    typed_export(instance, store, &iface, name)
}

pub(crate) fn interface_export(
    instance: &Instance,
    store: &mut Store<ModState>,
    name: &str,
) -> Option<ComponentExportIndex> {
    instance.get_export_index(&mut *store, None, &interface(name))
}

pub(crate) struct ModState {
    pub(crate) limits: StoreLimits,
    pub(crate) wasi: ModWasi,
    pub(crate) id: String,
    pub(crate) keys: ModKeys,
    pub(crate) settings: ModSettings,
    pub(crate) log_lines_left: u32,
    pub(crate) player: Option<PlayerView>,
    pub(crate) caps: ModCaps,
    pub(crate) mounts: Mounts,
    pub(crate) payloads: ModPayloads,
    pub(crate) bindings: ModBindings,
    pub(crate) screens: ScreenControl,
    pub(crate) chat: ChatControl,
    pub(crate) segments: Arc<Segments>,
    pub(crate) readable: Readable,
    pub(crate) worker: WorkerLink,
    pub(crate) text: Arc<TextMetrics>,
    pub(crate) actions: PlayerControl,
    pub(crate) overlay: OverlayControl,
}

impl ModState {
    /// Builds the WASI context again from `mounts`, after one changed.
    pub(crate) fn remount(&mut self) -> wasmtime::Result<()> {
        self.wasi.set_ctx(self.mounts.build()?);
        Ok(())
    }

    /// Copies what the player picked into `/picked`, once the dialog answered.
    pub(crate) fn poll_pick(&mut self) -> PickPoll {
        let path = match self.caps.poll_pick() {
            PickPoll::Picked(path) => path,
            other => return other,
        };
        match self.mounts.pick(&path) {
            Ok(opened) => PickPoll::Picked(opened.into()),
            Err(error) => {
                tracing::warn!(
                    "Mod {} could not mount {}: {error}",
                    self.id,
                    path.display()
                );
                PickPoll::Cancelled
            }
        }
    }

    /// Takes back what a capability gave the mod: its streams and sources, and
    /// what it picked.
    pub(crate) fn release(&mut self, capability: Capability) {
        self.caps.release(capability);
        match capability {
            Capability::FilesPick => self.mounts.unpick_all(),
            Capability::NetworkServer | Capability::NetworkHost => self.close_revoked_sockets(),
            _ => {}
        }
    }
}

type RegisterFunc = TypedFunc<(), (Result<(), String>,)>;
type TooltipFunc = TypedFunc<(ItemView, bool), (Vec<TooltipLine>,)>;
type DrawScreenFunc = TypedFunc<(ScreenFrame,), (ScreenUi,)>;
type ClickedFunc = TypedFunc<(String, String), ()>;
type BlockCacheFunc = TypedFunc<(CacheQuery,), (Result<Vec<CacheValue>, String>,)>;
type PayloadFunc = TypedFunc<(String, Vec<u8>), ()>;
type MessageFunc = TypedFunc<(String, Vec<u8>), ()>;

/// A mod's segments in the host's registry, saved and removed when the mod
/// goes, unless it was released to a newer version of itself.
struct Registered {
    segments: Arc<Segments>,
    id: String,
    armed: bool,
}

impl Registered {
    fn start(segments: &Arc<Segments>, id: &str, decls: &[StateDecl], file: PathBuf) -> Self {
        segments.register(id, decls, file);
        Self {
            segments: Arc::clone(segments),
            id: id.to_owned(),
            armed: true,
        }
    }

    /// Registers the segments of a new version of a running mod. The guard
    /// does nothing until `arm`, so a version that fails to start leaves
    /// what `restore` puts back.
    fn replace(
        segments: &Arc<Segments>,
        id: &str,
        decls: &[StateDecl],
        file: PathBuf,
    ) -> (Self, Replaced) {
        let replaced = segments.replace(id, decls, file);
        let guard = Self {
            segments: Arc::clone(segments),
            id: id.to_owned(),
            armed: false,
        };
        (guard, replaced)
    }

    fn arm(&mut self) {
        self.armed = true;
    }

    fn release(&mut self) {
        self.armed = false;
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        if self.armed {
            self.segments.unregister(&self.id);
        }
    }
}

struct LifecycleFuncs {
    register: RegisterFunc,
    others: Vec<TypedFunc<(), ()>>,
}

struct LoadedMod {
    package: ModPackage,
    storage: ModStorage,
    store: Store<ModState>,
    lifecycle: Option<LifecycleFuncs>,
    view: Option<TypedFunc<(WireView,), (WireView,)>>,
    input: Option<TypedFunc<(WireInput,), (WireInput,)>>,
    events: Option<TypedFunc<(EventCall,), (ActionResult,)>>,
    hud: Option<TypedFunc<(HudFrame,), (HudDrawn,)>>,
    tooltip: Option<TooltipFunc>,
    screens: Option<(DrawScreenFunc, ClickedFunc)>,
    decisions: Decisions,
    block_cache: Option<BlockCacheFunc>,
    payload: Option<PayloadFunc>,
    on_message: Option<MessageFunc>,
    peers: Arc<Peers>,
    workers: Option<WorkerSet>,
    budgets: SharedBudgets,
    disabled: Option<String>,
    timings: Timings,
    verification: Verification,
    registered: Registered,
}

/// One loaded mod as the future mod list shows it.
pub struct ModEntry<'a> {
    pub manifest: &'a Manifest,
    pub source: &'a ModSource,
    /// Why the mod stopped running this session; `None` while it runs.
    pub disabled: Option<&'a str>,
    pub settings: &'a ModSettings,
    /// What the package's `signature.json` showed at load. It grants nothing.
    pub verification: &'a Verification,
    /// Why the last reload was refused; the version that runs is the one
    /// before it. Cleared by the next reload that works.
    pub reload_error: Option<&'a str>,
    pub block_problems: &'a [BlockProblem],
    pub screen_problems: &'a [ScreenProblem],
}

impl LoadedMod {
    fn load(
        env: &LoadEnv<'_>,
        package: ModPackage,
        component: Component,
        readable: Readable,
        registered: Registered,
    ) -> wasmtime::Result<Self> {
        let LoadEnv {
            runtime,
            storage,
            trusted,
            grants,
            devices,
            playback,
            budgets,
            segments,
            claims,
            text,
            layouts,
        } = *env;
        let verification = verify(&package.source, trusted);
        match &verification {
            Verification::Unsigned => {
                tracing::warn!("Mod {} is unsigned", package.manifest.id);
            }
            Verification::Invalid(reason) => {
                tracing::warn!(
                    "Mod {} has an invalid signature: {reason}",
                    package.manifest.id
                );
            }
            Verification::Untrusted { .. } | Verification::Trusted { .. } => {}
        }
        let id = package.manifest.id.as_str();
        let declared = &package.manifest.capabilities;
        grants.retain_declared(id, declared)?;
        let gate = grants.gate(
            id,
            verification.key_id(),
            declared,
            matches!(verification, Verification::Invalid(_)),
        );
        let pre = runtime.linker(declared)?.instantiate_pre(&component)?;
        let data = storage.data_dir(id);
        fs::create_dir_all(&data)?;
        let package_dir = storage.package_dir(&package)?;
        let mounts = Mounts {
            id: id.to_owned(),
            data: data.clone(),
            package: package_dir.clone(),
            world: None,
            picks: 0,
            staging: storage.picked_dir(id),
            gate: gate.clone(),
        };
        let _ = fs::remove_dir_all(&mounts.staging);
        let wasi = ModWasi::new(mounts.build()?, Quota::new(data, storage.quota_bytes));
        let settings = ModSettings::load(&package.manifest.settings, storage.config_file(id));
        for problem in settings.problems() {
            tracing::warn!("Mod {id}: {problem}");
        }
        let mut keys = ModKeys::default();
        for keybind in &package.manifest.keybinds {
            keys.declare(&keybind.id);
        }
        let (peers, queues) = WorkerSet::channels(&package.manifest.worker_instances());
        let bindings = ModBindings::new(package.manifest.bridge, layouts);
        let seed = WorkerSeed {
            id: id.to_owned(),
            display_name: package.manifest.display_name().to_owned(),
            gate: gate.clone(),
            devices: devices.clone(),
            playback: playback.clone(),
            quota: wasi.quota(),
            data: storage.data_dir(id),
            package: package_dir.clone(),
            staging: storage.picked_dir(id),
            world: None,
            settings: (package.manifest.settings.clone(), storage.config_file(id)),
            segments: Arc::clone(segments),
            text: Arc::clone(text),
            readable: readable.clone(),
            keybinds: package
                .manifest
                .keybinds
                .iter()
                .map(|keybind| keybind.id.clone())
                .collect(),
            bindings: bindings.clone(),
        };
        let mut store = Store::new(
            &runtime.engine,
            ModState {
                wasi,
                segments: Arc::clone(segments),
                readable,
                worker: WorkerLink::of(MAIN_INSTANCE, &peers),
                id: id.to_owned(),
                keys,
                settings,
                log_lines_left: 0,
                player: None,
                caps: ModCaps::new(
                    gate,
                    devices.clone(),
                    playback.clone(),
                    id,
                    package.manifest.display_name(),
                ),
                mounts,
                payloads: ModPayloads::new(package.manifest.server.clone()),
                bindings,
                chat: ChatControl::new(id, package.manifest.declares(Hook::Chat), claims),
                text: Arc::clone(text),
                actions: PlayerControl::new(package.manifest.declares(Hook::LocalPlayer)),
                overlay: OverlayControl::new(
                    package.manifest.declares(Hook::Hud),
                    package.manifest.declares(Hook::ItemTooltip),
                ),
                screens: ScreenControl::new(
                    id,
                    package
                        .screens
                        .layouts
                        .iter()
                        .map(|layout| layout.menu.clone())
                        .collect(),
                ),
                limits: StoreLimitsBuilder::new()
                    .memory_size(MEMORY_LIMIT_BYTES)
                    .trap_on_grow_failure(true)
                    .build(),
            },
        );
        store.limiter(|state| &mut state.limits);
        Budgets::current(budgets, CallKind::Lifecycle(Lifecycle::Register)).arm(&mut store)?;
        let instance = pre.instantiate(&mut store)?;
        let lifecycle = match interface_export(&instance, &mut store, "lifecycle") {
            Some(iface) => Some(LifecycleFuncs {
                register: typed_export(
                    &instance,
                    &mut store,
                    &iface,
                    Lifecycle::Register.export(),
                )?,
                others: Lifecycle::ALL
                    .iter()
                    .filter(|event| **event != Lifecycle::Register)
                    .map(|event| typed_export(&instance, &mut store, &iface, event.export()))
                    .collect::<wasmtime::Result<Vec<_>>>()?,
            }),
            None => None,
        };
        let declared = |hook| package.manifest.declares(hook);
        let view = declared(Hook::BuildView)
            .then(|| hook_export(&instance, &mut store, "view", "build-view"))
            .transpose()?;
        let input = declared(Hook::FilterInput)
            .then(|| hook_export(&instance, &mut store, "input", "filter-input"))
            .transpose()?;
        let events = declared(Hook::Events)
            .then(|| {
                let iface = interface_export(&instance, &mut store, "events")
                    .ok_or_else(|| wasmtime::format_err!("missing export events"))?;
                typed_export(&instance, &mut store, &iface, "on-event")
            })
            .transpose()?;
        let hud = declared(Hook::Hud)
            .then(|| {
                let iface = interface_export(&instance, &mut store, "hud")
                    .ok_or_else(|| wasmtime::format_err!("missing export hud"))?;
                typed_export(&instance, &mut store, &iface, "draw-hud")
            })
            .transpose()?;
        let tooltip = declared(Hook::ItemTooltip)
            .then(|| {
                let iface = interface_export(&instance, &mut store, "tooltip")
                    .ok_or_else(|| wasmtime::format_err!("missing export tooltip"))?;
                typed_export(&instance, &mut store, &iface, "item-tooltip")
            })
            .transpose()?;
        let screens = declared(Hook::Screens)
            .then(|| {
                let iface = interface_export(&instance, &mut store, "screens")
                    .ok_or_else(|| wasmtime::format_err!("missing export screens"))?;
                Ok::<_, wasmtime::Error>((
                    typed_export(&instance, &mut store, &iface, "draw-screen")?,
                    typed_export(&instance, &mut store, &iface, "clicked")?,
                ))
            })
            .transpose()?;
        let decisions = Decisions::resolve(&package.manifest, &instance, &mut store)?;
        let block_cache = declared(Hook::BlockCache)
            .then(|| {
                let iface = interface_export(&instance, &mut store, "block-handler")
                    .ok_or_else(|| wasmtime::format_err!("missing export block-handler"))?;
                typed_export(&instance, &mut store, &iface, "compute-cache")
            })
            .transpose()?;
        let payload = package
            .manifest
            .server
            .as_ref()
            .is_some_and(|server| !server.channels.is_empty())
            .then(|| {
                let iface = interface_export(&instance, &mut store, "payload-handler")
                    .ok_or_else(|| wasmtime::format_err!("missing export payload-handler"))?;
                typed_export(&instance, &mut store, &iface, "on-payload")
            })
            .transpose()?;
        let on_message = (!package.manifest.workers.is_empty())
            .then(|| {
                let iface = interface_export(&instance, &mut store, "worker-handler")
                    .ok_or_else(|| wasmtime::format_err!("missing export worker-handler"))?;
                typed_export(&instance, &mut store, &iface, "on-message")
            })
            .transpose()?;
        let workers = (!queues.is_empty()).then(|| {
            let env = WorkerEnv {
                engine: &runtime.engine,
                pre: &pre,
                budgets,
                seed: &seed,
            };
            WorkerSet::start(&env, &peers, queues)
        });
        Ok(Self {
            package,
            storage: storage.clone(),
            store,
            on_message,
            peers,
            workers,
            budgets: Arc::clone(budgets),
            registered,
            lifecycle,
            view,
            input,
            events,
            hud,
            tooltip,
            screens,
            decisions,
            block_cache,
            payload,
            disabled: None,
            timings: Timings::default(),
            verification,
        })
    }

    fn id(&self) -> &str {
        &self.package.manifest.id
    }

    fn wants(&self, hook: Hook) -> bool {
        !self.is_disabled() && self.package.manifest.declares(hook)
    }

    fn is_disabled(&self) -> bool {
        self.disabled.is_some()
    }

    /// Tells the mod's channels which ones the server announced and whether
    /// the connection is up.
    fn sync_connection(&mut self, announced: &HashSet<String>, connected: bool) {
        let payloads = &mut self.store.data_mut().payloads;
        payloads.set_registered(announced);
        payloads.set_connected(connected);
    }

    /// Mounts `/world` at the folder for `world`, or unmounts it.
    fn mount_world(&mut self, world: Option<&WorldKey>) {
        let dir = world.map(|key| self.storage.world_dir(self.id(), key));
        if let Some(workers) = &self.workers {
            workers.world_changed(dir.as_ref());
        }
        let state = self.store.data_mut();
        state.mounts.world = dir;
        let mounted = state
            .mounts
            .world
            .as_ref()
            .map_or(Ok(()), fs::create_dir_all)
            .map_err(wasmtime::Error::from)
            .and_then(|()| state.remount());
        if let Err(error) = mounted {
            tracing::warn!("Mod {} could not mount its world folder: {error}", state.id);
        }
    }

    /// Runs one guest call on a fresh fuel budget and records its time under
    /// `kind`. A trap, an overrun or an error disables the mod for the session.
    fn call<R>(
        &mut self,
        kind: CallKind,
        call: impl FnOnce(&mut Store<ModState>) -> wasmtime::Result<R>,
    ) -> Option<R> {
        self.store.data_mut().reset_log_budget();
        self.store.data_mut().payloads.reset_call();
        self.store.data_mut().chat.reset_call();
        self.store.data_mut().actions.reset_call();
        self.store.data_mut().overlay.reset_call();
        let started = Instant::now();
        let result = Budgets::current(&self.budgets, kind)
            .arm(&mut self.store)
            .and_then(|()| call(&mut self.store));
        self.timings.record(kind, started.elapsed());
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.disable(&error);
                None
            }
        }
    }

    fn disable(&mut self, reason: &dyn std::fmt::Display) {
        tracing::warn!("Disabling mod {}: {reason}", self.id());
        self.store.data_mut().chat.release();
        self.disabled = Some(reason.to_string());
    }

    fn build_view(&mut self, current: &mut ModView) {
        let Some(func) = self.view else {
            return;
        };
        let Some((returned,)) = self.call(CallKind::Hook(Hook::BuildView), |store| {
            func.call(store, ((*current).into(),))
        }) else {
            return;
        };
        let returned = ModView {
            delta_seconds: current.delta_seconds,
            ..ModView::from(returned)
        };
        if returned.is_valid() {
            *current = returned;
        } else {
            self.disable(&"returned an invalid view");
        }
    }

    fn filter_input(&mut self, current: &mut ModInput) {
        let Some(func) = self.input else {
            return;
        };
        let Some((returned,)) = self.call(CallKind::Hook(Hook::FilterInput), |store| {
            func.call(store, ((*current).into(),))
        }) else {
            return;
        };
        let returned = ModInput::from(returned);
        if returned.is_valid() {
            *current = returned;
        } else {
            self.disable(&"returned an invalid input frame");
        }
    }

    fn draw_hud(&mut self, frame: &HudFrame, out: &mut HudDrawn) {
        let Some(func) = self.hud else {
            return;
        };
        let Some((mut drawn,)) = self.call(CallKind::Hook(Hook::Hud), |store| {
            func.call(store, (frame.clone(),))
        }) else {
            return;
        };
        limit_hud(&mut drawn.elements);
        drawn
            .hide_layers
            .extend_from_slice(self.store.data().overlay.hidden());
        if frame.gui_hidden {
            drawn.elements.retain(|element| element.when_hidden);
            drawn.hide_layers.clear();
        }
        out.elements.append(&mut drawn.elements);
        for layer in drawn.hide_layers {
            if !out.hide_layers.contains(&layer) {
                out.hide_layers.push(layer);
            }
        }
    }

    fn item_tooltip(&mut self, stack: &ItemView, advanced: bool, out: &mut Vec<TooltipLine>) {
        let Some(func) = self.tooltip else {
            return;
        };
        let Some((mut lines,)) = self.call(CallKind::Hook(Hook::ItemTooltip), |store| {
            func.call(store, (stack.clone(), advanced))
        }) else {
            return;
        };
        lines.append(&mut self.store.data_mut().overlay.take_lines());
        limit_tooltip(&mut lines);
        out.append(&mut lines);
    }

    fn draw_screen(&mut self, frame: &ScreenFrame, out: &mut Vec<ScreenContribution>) {
        let Some((draw, _)) = self.screens else {
            return;
        };
        let Some((mut ui,)) = self.call(CallKind::Hook(Hook::Screens), |store| {
            draw.call(store, (frame.clone(),))
        }) else {
            return;
        };
        limit_screen(&mut ui);
        if ui.ops.is_empty() && ui.buttons.is_empty() {
            return;
        }
        out.push(ScreenContribution {
            mod_id: self.id().to_owned(),
            ops: ui.ops,
            buttons: ui.buttons,
        });
    }

    fn screen_clicked(&mut self, screen: &str, button: &str) {
        let Some((_, clicked)) = self.screens else {
            return;
        };
        self.call(CallKind::Hook(Hook::Screens), |store| {
            clicked.call(store, (screen.to_owned(), button.to_owned()))
        });
    }

    fn compute_block_cache(
        &mut self,
        query: &CacheQuery,
    ) -> Option<Result<Vec<CacheValue>, String>> {
        let func = self.block_cache?;
        self.call(CallKind::Hook(Hook::BlockCache), |store| {
            func.call(store, (query.clone(),))
        })
        .map(|(result,)| result)
    }

    fn receive(&mut self, path: &str, data: &[u8]) {
        let Some(func) = self.payload else {
            return;
        };
        self.call(CallKind::Payload, |store| {
            func.call(store, (path.to_owned(), data.to_vec()))
        });
    }

    fn poll_workers(&mut self, event: Lifecycle) {
        if let Some(failure) = self.workers.as_ref().and_then(WorkerSet::failure) {
            self.disable(&failure);
            return;
        }
        let Some(func) = self.on_message.filter(|_| event == Lifecycle::TickStart) else {
            return;
        };
        for message in self.peers.take_inbox(WORKER_MESSAGES_PER_TICK) {
            let delivered = self.call(CallKind::Worker, |store| {
                func.call(store, (message.from, message.data))
            });
            if delivered.is_none() {
                return;
            }
        }
    }

    fn timings(&self) -> Vec<(CallKind, CallStats)> {
        let mut all: Vec<(CallKind, CallStats)> = self.timings.iter().copied().collect();
        for (kind, stats) in self.workers.iter().flat_map(WorkerSet::timings) {
            match all.iter_mut().find(|(known, _)| *known == kind) {
                Some((_, sum)) => sum.merge(&stats),
                None => all.push((kind, stats)),
            }
        }
        all
    }

    fn notify(&mut self, event: Lifecycle) {
        self.poll_workers(event);
        if self.is_disabled() {
            return;
        }
        let Some(funcs) = &self.lifecycle else {
            return;
        };
        if event == Lifecycle::Register {
            let register = funcs.register;
            let kind = CallKind::Lifecycle(event);
            if let Some((Err(message),)) = self.call(kind, |store| register.call(store, ())) {
                self.disable(&format!("failed to register: {message}"));
            }
        } else {
            let func = funcs.others[event as usize - 1];
            self.call(CallKind::Lifecycle(event), |store| func.call(store, ()));
        }
    }
}

fn each_in_chain(
    mods: &mut [LoadedMod],
    chain: &[usize],
    reverse: bool,
    mut visit: impl FnMut(&mut LoadedMod),
) {
    if reverse {
        chain
            .iter()
            .rev()
            .for_each(|&index| visit(&mut mods[index]));
    } else {
        chain.iter().for_each(|&index| visit(&mut mods[index]));
    }
}

struct Runtime {
    engine: Engine,
}

fn compile(engine: &Engine, package: &ModPackage) -> wasmtime::Result<Component> {
    Component::new(engine, package.read_wasm()?)
}

/// Compiles the packages side by side, a batch per available core.
fn compile_all(engine: &Engine, packages: &[&ModPackage]) -> Vec<wasmtime::Result<Component>> {
    let width = std::thread::available_parallelism().map_or(1, usize::from);
    packages
        .chunks(width)
        .flat_map(|batch| {
            std::thread::scope(|scope| {
                let jobs: Vec<_> = batch
                    .iter()
                    .map(|package| scope.spawn(|| compile(engine, package)))
                    .collect();
                jobs.into_iter()
                    .map(|job| {
                        job.join()
                            .unwrap_or_else(|_| Err(wasmtime::format_err!("the compiler panicked")))
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect()
}

impl Runtime {
    /// The imports a mod may use: the base ones, and the interfaces of the
    /// capabilities its manifest declares.
    fn linker(&self, declared: &[Capability]) -> wasmtime::Result<Linker<ModState>> {
        let mut linker = Linker::<ModState>::new(&self.engine);
        wasi::add_to_linker(&mut linker)?;
        imports::add_to_linker(&mut linker)?;
        payload::add_to_linker(&mut linker)?;
        registry::add_to_linker(&mut linker)?;
        screen_ui::add_to_linker(&mut linker)?;
        chat::add_to_linker(&mut linker)?;
        segments::add_to_linker(&mut linker)?;
        text::add_to_linker(&mut linker)?;
        player_control::add_to_linker(&mut linker)?;
        overlay_control::add_to_linker(&mut linker)?;
        workers::add_to_linker(&mut linker)?;
        capabilities::add_to_linker(&mut linker, declared)?;
        Ok(linker)
    }
}

/// What every mod load shares.
struct LoadEnv<'a> {
    runtime: &'a Runtime,
    storage: &'a ModStorage,
    trusted: &'a TrustedKeys,
    grants: &'a Grants,
    devices: &'a SharedDevices,
    playback: &'a Playback,
    budgets: &'a SharedBudgets,
    segments: &'a Arc<Segments>,
    claims: &'a Arc<CommandClaims>,
    text: &'a Arc<TextMetrics>,
    layouts: &'a Arc<BlockLayouts>,
}

/// A mod that is installed but not running: turned off by the player,
/// unloaded, or waiting for a mod it requires.
struct InactiveMod {
    package: ModPackage,
    verification: Verification,
}

/// One installed mod that brings data and no code, as the mod list shows it.
pub struct DataEntry<'a> {
    pub manifest: &'a Manifest,
    pub source: &'a ModSource,
    pub verification: &'a Verification,
    pub reload_error: Option<&'a str>,
    pub turned_off: bool,
    pub block_problems: &'a [BlockProblem],
    pub screen_problems: &'a [ScreenProblem],
}

/// One installed mod that is not running, as the mod list shows it.
pub struct InactiveEntry<'a> {
    pub manifest: &'a Manifest,
    pub source: &'a ModSource,
    pub verification: &'a Verification,
    /// Why the last reload was refused.
    pub reload_error: Option<&'a str>,
    /// Whether the player turned the mod off.
    pub turned_off: bool,
    /// Why the connection's server turned the mod away, until it ends.
    pub refused: Option<&'a str>,
    /// A required mod that is not running, when that keeps this one off.
    pub blocked_by: Option<&'a str>,
    pub block_problems: &'a [BlockProblem],
    pub screen_problems: &'a [ScreenProblem],
    /// The saved settings, once `refresh_settings` has read them.
    pub settings: Option<&'a ModSettings>,
}

#[derive(Debug, Error)]
pub enum TrustError {
    #[error("no mod is signed by key {0:?}")]
    Unknown(String),
    #[error("the trusted keys could not be saved: {0}")]
    Save(#[from] io::Error),
}

fn read_config<T: Default, E: Display>(
    storage: &ModStorage,
    file: &str,
    read: impl FnOnce(&Path) -> Result<T, E>,
) -> T {
    read(&storage.config_dir).unwrap_or_else(|error| {
        tracing::warn!(
            "Ignoring {}: {error}",
            storage.config_dir.join(file).display()
        );
        T::default()
    })
}

/// The loaded mods, kept in load order (dependencies first) with, per hook,
/// the order its subscribers run in: priority from high to low, then the
/// player's pins, then load order. A mod's priority beats dependency order.
#[derive(Default)]
pub struct ModHost {
    mods: Vec<LoadedMod>,
    inactive: Vec<InactiveMod>,
    inactive_settings: HashMap<String, ModSettings>,
    frames: FrameFilter,
    failures: Vec<LoadFailure>,
    start_order: Vec<String>,
    order: ModOrder,
    trusted: TrustedKeys,
    disabled: DisabledMods,
    storage: Option<ModStorage>,
    runtime: Option<Runtime>,
    chains: HashMap<Hook, Vec<usize>>,
    lifecycle_chain: Vec<usize>,
    world: Option<WorldKey>,
    grants: Grants,
    devices: SharedDevices,
    playback: Playback,
    server_channels: HashSet<String>,
    refused: HashMap<String, String>,
    block_refusals: Vec<(String, String)>,
    budgets: SharedBudgets,
    segments: Arc<Segments>,
    command_claims: Arc<CommandClaims>,
    text: Arc<TextMetrics>,
    layouts: Arc<BlockLayouts>,
    ticks_since_flush: u32,
    connected: bool,
    reload_errors: HashMap<String, String>,
    data_only: Vec<InactiveMod>,
    packages_revision: u64,
}

impl ModHost {
    /// Resolves the packages' dependencies, then compiles and instantiates
    /// every one that has a wasm entry, each with its folders under `storage`.
    /// A mod that fails to resolve or to load is skipped and reported by
    /// `load_failures`; the rest still run. The player's `mod-order.json`,
    /// `trusted-keys.json` and `disabled-mods.json` in the config folder are
    /// read here; a mod listed in the last is kept off.
    #[must_use]
    pub fn new(packages: Vec<ModPackage>, storage: &ModStorage) -> Self {
        let Resolution { packages, failures } = resolve(packages);
        for failure in &failures {
            tracing::warn!("Mod {} not loaded: {}", failure.id, failure.error);
        }
        let (packages, data_only): (Vec<ModPackage>, Vec<ModPackage>) = packages
            .into_iter()
            .partition(|package| package.manifest.wasm.is_some());
        let trusted = read_config(storage, TRUSTED_KEYS_FILE, TrustedKeys::load);
        let data_only: Vec<InactiveMod> = data_only
            .into_iter()
            .filter(|package| {
                !package.blocks.blocks.is_empty()
                    || !package.blocks.problems.is_empty()
                    || !package.items.items.is_empty()
                    || !package.items.problems.is_empty()
                    || !package.screens.layouts.is_empty()
                    || !package.screens.problems.is_empty()
            })
            .map(|package| InactiveMod {
                verification: verify(&package.source, &trusted),
                package,
            })
            .collect();
        let mut host = Self {
            mods: Vec::new(),
            inactive: Vec::new(),
            inactive_settings: HashMap::new(),
            frames: FrameFilter::default(),
            failures,
            start_order: packages
                .iter()
                .map(|package| package.manifest.id.clone())
                .collect(),
            order: read_config(storage, ORDER_FILE, ModOrder::load),
            trusted,
            disabled: read_config(storage, DISABLED_FILE, DisabledMods::load),
            storage: Some(storage.clone()),
            runtime: None,
            chains: HashMap::new(),
            lifecycle_chain: Vec::new(),
            world: None,
            grants: Grants::new(
                read_config(storage, GRANTS_FILE, GrantStore::load),
                Some(storage.config_dir.clone()),
            ),
            devices: SharedDevices::default(),
            playback: Playback::default(),
            server_channels: HashSet::new(),
            refused: HashMap::new(),
            block_refusals: Vec::new(),
            budgets: SharedBudgets::default(),
            segments: Arc::default(),
            command_claims: Arc::default(),
            text: Arc::default(),
            layouts: Arc::default(),
            ticks_since_flush: 0,
            connected: false,
            reload_errors: HashMap::new(),
            data_only,
            packages_revision: 0,
        };
        for failure in &mut host.failures {
            Self::verify_failure(&host.trusted, failure);
        }
        host.publish_layouts();
        if packages.is_empty() {
            return host;
        }
        host.runtime = Self::runtime();
        let started = host.load_packages(packages, HashMap::new());
        host.start(&started);
        host
    }

    /// Adds mods that discovery found but could not read, so the mod list
    /// shows them; each is named by its file or folder.
    pub fn add_discovery_failures(&mut self, failures: impl IntoIterator<Item = DiscoveryFailure>) {
        self.failures.extend(failures.into_iter().map(|failure| {
            LoadFailure {
                source: Some(failure.source),
                ..LoadFailure::new(
                    failure
                        .path
                        .file_name()
                        .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                    failure.error.to_string(),
                )
            }
        }));
    }

    fn runtime() -> Option<Runtime> {
        let engine = Self::engine()
            .inspect_err(|error| {
                tracing::warn!("Mods are disabled, the wasm runtime failed to start: {error}");
            })
            .ok()?;
        let runtime = Runtime { engine };
        runtime
            .linker(&Capability::ALL)
            .inspect_err(|error| {
                tracing::warn!("Mods are disabled, the host imports failed to link: {error}");
            })
            .ok()?;
        Some(runtime)
    }

    fn verify_failure(trusted: &TrustedKeys, failure: &mut LoadFailure) {
        failure.verification = failure
            .source
            .as_ref()
            .map(|source| verify(source, trusted));
    }

    /// The mods `package` may reach the state of: the ones it requires and the
    /// ones it suggests that are loaded inside the range.
    fn readable_by(&self, package: &ModPackage) -> Readable {
        let manifest = &package.manifest;
        let required = manifest
            .depends
            .keys()
            .filter(|id| id.as_str() != HOST_API_ID);
        let suggested = manifest.suggests.iter().filter(|(id, range)| {
            self.mods.iter().any(|loaded| {
                loaded.id() == id.as_str() && range.matches(&loaded.package.manifest.version)
            })
        });
        required
            .chain(suggested.map(|(id, _)| id))
            .cloned()
            .collect()
    }

    /// The first required mod that has a wasm entry and is not loaded.
    fn blocking_dependency(&self, package: &ModPackage) -> Option<String> {
        package
            .manifest
            .depends
            .keys()
            .find(|dependency| {
                self.start_order.contains(dependency)
                    && !self
                        .mods
                        .iter()
                        .any(|loaded| loaded.id() == dependency.as_str())
            })
            .cloned()
    }

    /// Loads each package in turn, so that a mod comes after the mods it
    /// requires. One the player turned off, or whose requirement is off, stays
    /// inactive; one that fails is reported. Returns the ids that loaded.
    fn load_packages(
        &mut self,
        packages: Vec<ModPackage>,
        mut compiled: HashMap<String, wasmtime::Result<Component>>,
    ) -> HashSet<String> {
        if let Some(runtime) = &self.runtime {
            let wanted: Vec<&ModPackage> = packages
                .iter()
                .filter(|package| {
                    let id = &package.manifest.id;
                    !compiled.contains_key(id)
                        && !self.disabled.contains(id)
                        && !self.refused.contains_key(id)
                })
                .collect();
            let results = compile_all(&runtime.engine, &wanted);
            let ids: Vec<String> = wanted
                .iter()
                .map(|package| package.manifest.id.clone())
                .collect();
            compiled.extend(ids.into_iter().zip(results));
        }
        let mut started = HashSet::new();
        for package in packages {
            let id = package.manifest.id.clone();
            let blocking = self.blocking_dependency(&package);
            if let Some(dependency) = blocking
                .as_ref()
                .filter(|dependency| self.failures.iter().any(|f| &f.id == *dependency))
            {
                let error = format!("requires {dependency:?}, which failed to load");
                self.fail(&package, error);
                continue;
            }
            let runtime = match &self.runtime {
                Some(runtime)
                    if !self.disabled.contains(&id)
                        && !self.refused.contains_key(&id)
                        && blocking.is_none() =>
                {
                    runtime
                }
                Some(_) => {
                    let verification = verify(&package.source, &self.trusted);
                    self.inactive.push(InactiveMod {
                        package,
                        verification,
                    });
                    continue;
                }
                None => {
                    self.fail(&package, "the wasm runtime is not available".to_owned());
                    continue;
                }
            };
            let Some(storage) = &self.storage else {
                continue;
            };
            let spare = package.clone();
            let readable = self.readable_by(&package);
            let env = LoadEnv {
                runtime,
                storage,
                trusted: &self.trusted,
                grants: &self.grants,
                devices: &self.devices,
                playback: &self.playback,
                budgets: &self.budgets,
                segments: &self.segments,
                claims: &self.command_claims,
                text: &self.text,
                layouts: &self.layouts,
            };
            let component = compiled
                .remove(&id)
                .unwrap_or_else(|| compile(&runtime.engine, &package));
            let loaded = component.and_then(|component| {
                let registered = Registered::start(
                    &self.segments,
                    &id,
                    &package.manifest.state,
                    storage.state_file(&id),
                );
                LoadedMod::load(&env, package, component, readable, registered)
            });
            match loaded {
                Ok(loaded) => {
                    self.mods.push(loaded);
                    started.insert(id);
                }
                Err(error) => {
                    tracing::warn!("Mod {id} failed to load: {error}");
                    self.fail(&spare, error.to_string());
                }
            }
        }
        started
    }

    fn fail(&mut self, package: &ModPackage, error: String) {
        let mut failure = LoadFailure::of(package, error);
        Self::verify_failure(&self.trusted, &mut failure);
        self.failures.push(failure);
    }

    /// Rebuilds the chains for the mods in `started`, tells them `register`
    /// and, while a world is joined, mounts it for them and tells them `join`.
    fn start(&mut self, started: &HashSet<String>) {
        self.rebuild_chains();
        for loaded in self.mods.iter_mut().filter(|m| started.contains(m.id())) {
            loaded.sync_connection(&self.server_channels, self.connected);
        }
        self.notify_where(Lifecycle::Register, |id| started.contains(id));
        if let Some(world) = self.world.clone() {
            for loaded in self.mods.iter_mut().filter(|m| started.contains(m.id())) {
                loaded.mount_world(Some(&world));
            }
            self.notify_where(Lifecycle::Join, |id| started.contains(id));
        }
    }

    fn rebuild_chains(&mut self) {
        self.packages_revision += 1;
        self.publish_layouts();
        self.chains = Hook::ALL
            .into_iter()
            .filter(|hook| self.mods.iter().any(|m| m.package.manifest.declares(*hook)))
            .map(|hook| (hook, self.sorted(Some(hook))))
            .collect();
        self.lifecycle_chain = self.sorted(None);
        self.refresh_frames();
    }

    /// Indices of the mods that subscribe to `hook` (all mods for `None`),
    /// first to run first.
    fn sorted(&self, hook: Option<Hook>) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..self.mods.len())
            .filter(|&index| {
                hook.is_none_or(|hook| self.mods[index].package.manifest.declares(hook))
            })
            .collect();
        indices.sort_by_key(|&index| {
            let loaded = &self.mods[index];
            let priority =
                self.order
                    .priority(loaded.id(), &loaded.package.manifest.priority, hook);
            (Reverse(priority), self.order.pin_rank(loaded.id()), index)
        });
        self.after_dependencies(indices)
    }

    /// Puts each mod behind the mods it requires or suggests, keeping the
    /// priority order otherwise: the mod first in line goes next unless one
    /// of its dependencies still waits, which then goes first.
    fn after_dependencies(&self, mut waiting: Vec<usize>) -> Vec<usize> {
        let mut ordered = Vec::with_capacity(waiting.len());
        while !waiting.is_empty() {
            let mut next = 0;
            for _ in 0..waiting.len() {
                let manifest = &self.mods[waiting[next]].package.manifest;
                let Some(dependency) = waiting.iter().position(|&other| {
                    let id = self.mods[other].id();
                    other != waiting[next]
                        && (manifest.depends.contains_key(id) || manifest.suggests.contains_key(id))
                }) else {
                    break;
                };
                next = dependency;
            }
            ordered.push(waiting.remove(next));
        }
        ordered
    }

    fn run_hook(&mut self, hook: Hook, mut call: impl FnMut(&mut LoadedMod)) {
        if let Some(chain) = self.chains.get(&hook) {
            each_in_chain(&mut self.mods, chain, false, |loaded| {
                if loaded.wants(hook) {
                    call(loaded);
                }
            });
        }
    }

    /// The enabled mods that subscribe to `hook`, in the order they run. A
    /// mod that trapped is no longer listed; the others keep their places.
    pub fn chain(&self, hook: Hook) -> impl Iterator<Item = &str> {
        self.chained(hook).map(LoadedMod::id)
    }

    fn chained(&self, hook: Hook) -> impl Iterator<Item = &LoadedMod> {
        self.chains
            .get(&hook)
            .into_iter()
            .flatten()
            .map(|&index| &self.mods[index])
            .filter(move |loaded| loaded.wants(hook))
    }

    /// What the connection needs to show the frames hooks' mods its frames.
    /// The filter follows the mods from then on: it is updated whenever they
    /// load, reload, turn off or on.
    #[must_use]
    pub fn frame_filter(&self) -> FrameFilter {
        self.refresh_frames();
        self.frames.clone()
    }

    fn refresh_frames(&self) {
        let targets = |hook| {
            self.chained(hook)
                .filter_map(|loaded| {
                    loaded
                        .workers
                        .as_ref()?
                        .frame_target(loaded.id(), loaded.package.manifest.frame_timeout())
                })
                .collect::<Vec<_>>()
        };
        self.frames.set(FrameTargets::new(
            targets(Hook::FramesIn),
            targets(Hook::FramesOut),
        ));
    }

    /// The enabled mods in the order lifecycle calls reach them (the order of
    /// their default priority); `unload` and `disconnect` use it reversed.
    pub fn lifecycle_order(&self) -> impl Iterator<Item = &str> {
        self.lifecycle_chain
            .iter()
            .map(|&index| &self.mods[index])
            .filter(|loaded| !loaded.is_disabled())
            .map(LoadedMod::id)
    }

    /// Every mod's calls by kind, since the host started or `reset_timings`.
    pub fn timings(&self) -> impl Iterator<Item = ModTiming<'_>> {
        self.mods.iter().flat_map(|loaded| {
            loaded.timings().into_iter().map(|(kind, stats)| ModTiming {
                mod_id: loaded.id(),
                kind,
                stats,
            })
        })
    }

    /// The calls of one kind summed over every mod.
    #[must_use]
    pub fn kind_total(&self, kind: CallKind) -> CallStats {
        self.timings().filter(|timing| timing.kind == kind).fold(
            CallStats::default(),
            |mut sum, timing| {
                sum.merge(&timing.stats);
                sum
            },
        )
    }

    /// One mod's calls by kind, the most costly first.
    #[must_use]
    pub fn mod_timings(&self, mod_id: &str) -> Vec<(CallKind, CallStats)> {
        let mut timings: Vec<_> = self
            .timings()
            .filter(|timing| timing.mod_id == mod_id)
            .map(|timing| (timing.kind, timing.stats))
            .collect();
        timings.sort_by_key(|(_, stats)| std::cmp::Reverse(stats.total));
        timings
    }

    /// Pins a mod ahead of the others wherever priorities tie, or takes its
    /// pin away, and saves `mod-order.json`.
    pub fn set_pinned(&mut self, mod_id: &str, pinned: bool) -> Result<(), OrderError> {
        let mut order = self.order.clone();
        order.set_pinned(mod_id, pinned);
        self.replace_order(order)
    }

    pub fn reset_timings(&mut self) {
        for loaded in &mut self.mods {
            loaded.timings.clear();
            if let Some(workers) = &loaded.workers {
                workers.clear_timings();
            }
        }
    }

    fn engine() -> wasmtime::Result<Engine> {
        let mut config = Config::new();
        config
            .consume_fuel(true)
            .epoch_interruption(true)
            .wasm_component_model(true);
        if RUNS_INTERPRETED {
            config.target(PULLEY_TARGET)?;
        }
        let engine = Engine::new(&config)?;
        let weak = engine.weak();
        std::thread::Builder::new()
            .name("mod-epochs".to_owned())
            .spawn(move || {
                while let Some(engine) = weak.upgrade() {
                    engine.increment_epoch();
                    drop(engine);
                    std::thread::sleep(EPOCH_TICK);
                }
            })?;
        Ok(engine)
    }

    /// What each call into a mod may spend, from now on, except the kinds
    /// that were given their own budget.
    pub fn set_budgets(&self, budgets: Budgets) {
        self.budgets
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .fallback = budgets;
    }

    /// What a call of one kind may spend, from now on.
    pub fn set_kind_budgets(&self, kind: CallKind, budgets: Budgets) {
        self.budgets
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .kinds
            .insert(kind, budgets);
    }

    /// The bytes of a mod's state segment as the mods share it, or none when
    /// the mod is not loaded or declares no such segment.
    #[must_use]
    pub fn state_snapshot(&self, mod_id: &str, segment: &str) -> Option<Vec<u8>> {
        self.segments.peek(mod_id, segment)
    }

    /// Saves the persisted segments that changed since they were last saved.
    pub fn flush_state(&self) {
        self.segments.flush_all();
    }

    /// Whether some enabled mod declares `hook`; call sites guard on this so
    /// an unused hook costs one branch.
    #[must_use]
    pub fn wants(&self, hook: Hook) -> bool {
        self.chain(hook).next().is_some()
    }

    /// Passes the view through every enabled `build_view` mod in the order of
    /// `chain`, each getting what the previous one returned; a mod that fails
    /// leaves it as the previous mod returned it.
    pub fn build_view(&mut self, view: &mut ModView) {
        self.run_hook(Hook::BuildView, |loaded| loaded.build_view(view));
    }

    /// Passes the frame through every enabled `filter_input` mod in turn, so a
    /// frame an earlier mod cleared reaches the later mods cleared.
    pub fn filter_input(&mut self, input: &mut ModInput) {
        self.run_hook(Hook::FilterInput, |loaded| loaded.filter_input(input));
    }

    /// What every enabled `draw_hud` mod wants drawn this frame, in chain
    /// order, and the vanilla layers they replace. A mod that fails
    /// contributes nothing; the others still draw. While the gui is hidden
    /// only the elements that ask for it are kept.
    pub fn draw_hud(&mut self, frame: &HudFrame) -> HudDrawn {
        let mut drawn = HudDrawn::default();
        self.run_hook(Hook::Hud, |loaded| loaded.draw_hud(frame, &mut drawn));
        drawn
    }

    /// The strings mods asked the width of that the client has not measured
    /// yet. Measure them, hand them to `set_text_widths` and draw again, so
    /// the frame holds exact widths.
    pub fn unmeasured_text(&self) -> Vec<String> {
        self.text.take_wanted()
    }

    /// Tells the mods how many states each vanilla block of the connection's
    /// version has, in registry order, for a bridge to place the blocks of a
    /// registry sync (`registry.state-counts`).
    pub fn set_vanilla_state_counts(&self, counts: Vec<(String, u32)>) {
        self.layouts.set_vanilla(counts);
    }

    fn publish_layouts(&self) {
        let declared = self
            .enabled_packages()
            .flat_map(|package| {
                package.blocks.blocks.iter().map(|block| {
                    let layout = block
                        .properties
                        .iter()
                        .map(|property| (property.name.clone(), property.values.clone()))
                        .collect();
                    (format!("{}:{}", package.manifest.id, block.id), layout)
                })
            })
            .collect();
        self.layouts.set_declared(declared);
    }

    /// Records the widths of strings, in gui units, for the mods' `text`
    /// import.
    pub fn set_text_widths(&self, widths: impl IntoIterator<Item = (String, i32)>) {
        self.text.set(widths);
    }

    /// Forgets the measured widths, after the font changed.
    pub fn forget_text_widths(&self) {
        self.text.clear();
    }

    /// What the mods asked the local player to do since the last call, in
    /// chain order.
    pub fn take_player_actions(&mut self) -> Vec<PlayerAction> {
        let mut actions = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            actions.extend(loaded.store.data_mut().actions.take());
        });
        actions
    }

    /// What every enabled `screens` mod adds to the screen `frame` names, in
    /// chain order, each contribution tagged with its mod. A mod that fails
    /// contributes nothing; the others still draw.
    pub fn draw_screen(&mut self, frame: &ScreenFrame) -> Vec<ScreenContribution> {
        let mut contributions = Vec::new();
        self.run_hook(Hook::Screens, |loaded| {
            loaded.draw_screen(frame, &mut contributions);
        });
        contributions
    }

    /// Tells the mod `mod_id` the player pressed its button `button` on
    /// `screen`. A mod that is off or declares no `screens` hook is not called.
    pub fn screen_clicked(&mut self, mod_id: &str, screen: &str, button: &str) {
        if let Some(loaded) = self
            .mods
            .iter_mut()
            .find(|loaded| loaded.id() == mod_id && loaded.wants(Hook::Screens))
        {
            loaded.screen_clicked(screen, button);
        }
    }

    /// The screens mods asked to open or close since the last call, in the
    /// order of the mods and of their asks.
    pub fn take_screen_requests(&mut self) -> Vec<ScreenRequest> {
        let mut requests = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            requests.extend(loaded.store.data_mut().screens.take());
        });
        requests
    }

    /// Tells the `events` mods a screen closed and another opened, in that
    /// order.
    pub fn screen_changed(&mut self, opened: Option<&str>, closed: Option<&str>) {
        let events = closed
            .map(|name| ModEvent::ScreenClosed(name.to_owned()))
            .into_iter()
            .chain(opened.map(|name| ModEvent::ScreenOpened(name.to_owned())));
        for event in events {
            let _ = self.event(&event);
        }
    }

    /// The layout of the container menu `menu` (`<mod id>:<name>`) of an
    /// enabled mod.
    #[must_use]
    pub fn screen_layout(&self, menu: &str) -> Option<Arc<ScreenLayout>> {
        let (mod_id, _) = menu.split_once(':')?;
        self.enabled_packages()
            .find(|package| package.manifest.id == mod_id)
            .and_then(|package| package.screens.layout(menu))
            .cloned()
    }

    /// The lines every enabled `item_tooltip` mod appends to `stack`'s
    /// tooltip, in chain order.
    pub fn item_tooltip(&mut self, stack: &ItemView, advanced: bool) -> Vec<TooltipLine> {
        let mut lines = Vec::new();
        self.run_hook(Hook::ItemTooltip, |loaded| {
            loaded.item_tooltip(stack, advanced, &mut lines);
        });
        lines
    }

    /// The values the mod `mod_id` computes for the cache of a block it owns,
    /// or none when the mod is not running or declares no `block_cache` hook.
    /// A mod that fails the call is disabled, as in every hook.
    pub fn compute_block_cache(
        &mut self,
        mod_id: &str,
        query: &CacheQuery,
    ) -> Option<Result<Vec<CacheValue>, String>> {
        self.mods
            .iter_mut()
            .find(|loaded| loaded.id() == mod_id && loaded.wants(Hook::BlockCache))?
            .compute_block_cache(query)
    }

    /// Hands the mods that declare `local_player` a read-only copy of the
    /// local player, or none outside a world. Call once per frame; a mod
    /// reads it through its `player` import.
    pub fn sync_player(&mut self, player: Option<&PlayerView>) {
        for loaded in self.mods.iter_mut().filter(|m| m.wants(Hook::LocalPlayer)) {
            loaded.store.data_mut().player = player.cloned();
        }
    }

    /// The images the running mods package outside the folders of their
    /// blocks, items and entities, as `<mod id>:<path>`: what a mod may
    /// draw on the gui.
    #[must_use]
    pub fn gui_texture_names(&self) -> Vec<String> {
        const WORLD_TEXTURES: [&str; 3] = ["textures/block/", "textures/item/", "textures/entity/"];
        self.mods
            .iter()
            .flat_map(|loaded| {
                let id = loaded.id();
                loaded
                    .package
                    .read_namespace_assets()
                    .into_iter()
                    .map(|(path, _)| path)
                    .filter(|path| {
                        path.ends_with(".png")
                            && !WORLD_TEXTURES.iter().any(|folder| path.starts_with(folder))
                    })
                    .map(move |path| format!("{id}:{path}"))
            })
            .collect()
    }

    /// `assets/<mod_id>/<path>` of the mod `mod_id`'s package, or none when
    /// there is no such mod or file.
    #[must_use]
    pub fn read_asset(&self, mod_id: &str, path: &str) -> Option<Vec<u8>> {
        let loaded = self.mods.iter().find(|loaded| loaded.id() == mod_id)?;
        loaded.package.read_asset(&format!("{mod_id}/{path}")).ok()
    }

    /// Tells every enabled mod, in lifecycle order; teardown events
    /// (`Unload`, `Disconnect`) go in the reverse order.
    pub fn notify(&mut self, event: Lifecycle) {
        self.notify_where(event, |_| true);
    }

    fn notify_where(&mut self, event: Lifecycle, mut include: impl FnMut(&str) -> bool) {
        if event == Lifecycle::TickEnd {
            self.ticks_since_flush += 1;
            if self.ticks_since_flush >= STATE_FLUSH_TICKS {
                self.ticks_since_flush = 0;
                self.segments.flush_all();
            }
        }
        each_in_chain(
            &mut self.mods,
            &self.lifecycle_chain,
            event.is_teardown(),
            |loaded| {
                if !loaded.is_disabled() && include(loaded.id()) {
                    loaded.notify(event);
                }
            },
        );
    }

    /// Every mod that loaded, for the mod list.
    pub fn entries(&self) -> impl Iterator<Item = ModEntry<'_>> {
        self.mods.iter().map(|loaded| ModEntry {
            manifest: &loaded.package.manifest,
            source: &loaded.package.source,
            disabled: loaded.disabled.as_deref(),
            settings: &loaded.store.data().settings,
            verification: &loaded.verification,
            reload_error: self.reload_error(loaded.id()),
            block_problems: &loaded.package.blocks.problems,
            screen_problems: &loaded.package.screens.problems,
        })
    }

    /// The packages of every mod that is on: the running mods and the ones
    /// that only bring data, in the order the mods started.
    pub fn enabled_packages(&self) -> impl Iterator<Item = &ModPackage> {
        let running = self
            .mods
            .iter()
            .filter(|loaded| !loaded.is_disabled())
            .map(|loaded| &loaded.package);
        let data_only = self
            .data_only
            .iter()
            .map(|data| &data.package)
            .filter(|package| {
                !self.disabled.contains(&package.manifest.id)
                    && !self.refused.contains_key(&package.manifest.id)
            });
        running.chain(data_only)
    }

    /// The mods that only bring data, as the mod list shows them.
    pub fn data_only_entries(&self) -> impl Iterator<Item = DataEntry<'_>> {
        self.data_only.iter().map(|data| DataEntry {
            manifest: &data.package.manifest,
            source: &data.package.source,
            verification: &data.verification,
            reload_error: self.reload_error(&data.package.manifest.id),
            turned_off: self.disabled.contains(&data.package.manifest.id),
            block_problems: &data.package.blocks.problems,
            screen_problems: &data.package.screens.problems,
        })
    }

    /// Changes whenever the mods that are on, or what they bring, may have.
    #[must_use]
    pub fn packages_revision(&self) -> u64 {
        self.packages_revision
    }

    /// The mods that were found but did not load.
    #[must_use]
    pub fn load_failures(&self) -> &[LoadFailure] {
        &self.failures
    }

    /// Every keybind the loaded mods declare, with the id of the mod that owns
    /// it.
    pub fn keybinds(&self) -> impl Iterator<Item = (&str, &KeybindDecl)> {
        self.mods.iter().flat_map(|loaded| {
            loaded
                .package
                .manifest
                .keybinds
                .iter()
                .map(|keybind| (loaded.id(), keybind))
        })
    }

    /// Hands the mods the state of their keybinds, as `read` reports it for
    /// a mod id and keybind id. Call once per frame; a mod reads it through
    /// its `keybinds` import.
    pub fn sync_keys(&mut self, mut read: impl FnMut(&str, &str) -> KeyState) {
        for loaded in self.mods.iter_mut().filter(|m| !m.is_disabled()) {
            let id = loaded.package.manifest.id.as_str();
            for keybind in &loaded.package.manifest.keybinds {
                loaded
                    .store
                    .data_mut()
                    .keys
                    .update(&keybind.id, read(id, &keybind.id));
            }
        }
    }

    /// Checks, saves and applies a setting of the mod `mod_id`, then tells the
    /// mod with `config-changed`.
    pub fn set_setting(
        &mut self,
        mod_id: &str,
        setting: &str,
        value: SettingValue,
    ) -> Result<(), SettingError> {
        let Some(loaded) = self.mods.iter_mut().find(|loaded| loaded.id() == mod_id) else {
            let manifest = self
                .inactive
                .iter()
                .map(|inactive| &inactive.package.manifest)
                .find(|manifest| manifest.id == mod_id)
                .ok_or_else(|| SettingError::UnknownMod(mod_id.to_owned()))?;
            let path = self
                .storage
                .as_ref()
                .ok_or_else(|| SettingError::UnknownMod(mod_id.to_owned()))?
                .config_file(mod_id);
            return self
                .inactive_settings
                .entry(mod_id.to_owned())
                .or_insert_with(|| ModSettings::load(&manifest.settings, path))
                .set(setting, value)
                .map(drop);
        };
        if loaded.store.data_mut().settings.set(setting, value)? {
            if let Some(workers) = &loaded.workers {
                workers.settings_changed();
            }
            loaded.notify(Lifecycle::ConfigChanged);
        }
        Ok(())
    }

    fn knows(&self, mod_id: &str) -> bool {
        self.mods.iter().any(|loaded| loaded.id() == mod_id)
            || self
                .inactive
                .iter()
                .any(|inactive| inactive.package.manifest.id == mod_id)
    }

    fn storage(&self) -> io::Result<&ModStorage> {
        self.storage
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no profile folder"))
    }

    /// The bytes a mod, running or not, has saved under its data folder.
    #[must_use]
    pub fn data_size(&self, mod_id: &str) -> Option<u64> {
        let storage = self.storage.as_ref().filter(|_| self.knows(mod_id))?;
        Some(storage.data_size(mod_id))
    }

    /// Deletes everything a mod, running or not, saved under its data folder.
    pub fn clear_data(&self, mod_id: &str) -> io::Result<()> {
        if !self.knows(mod_id) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such mod"));
        }
        let storage = self.storage()?;
        self.segments.clear(mod_id, &storage.state_file(mod_id))?;
        storage.clear_data(mod_id)
    }

    /// Tells a mod and every loaded mod that requires it (directly or not) to
    /// unload, in the reverse of lifecycle order, then drops them with
    /// everything they held; their packages stay in `inactive`, so
    /// `load_enabled` can start them again. Returns their ids in unload order,
    /// empty when no such mod is loaded; the caller unregisters each one's
    /// keybinds and other namespaced registrations.
    pub fn unload(&mut self, mod_id: &str) -> Vec<String> {
        if !self.mods.iter().any(|loaded| loaded.id() == mod_id) {
            return Vec::new();
        }
        let mut gone = HashSet::from([mod_id.to_owned()]);
        while let Some(dependent) = self.mods.iter().find(|loaded| {
            !gone.contains(loaded.id())
                && loaded
                    .package
                    .manifest
                    .depends
                    .keys()
                    .any(|dependency| dependency != HOST_API_ID && gone.contains(dependency))
        }) {
            gone.insert(dependent.id().to_owned());
        }
        let mut unloaded = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, true, |loaded| {
            if gone.contains(loaded.id()) {
                if !loaded.is_disabled() {
                    loaded.notify(Lifecycle::Unload);
                }
                unloaded.push(loaded.id().to_owned());
            }
        });
        let (stopped, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.mods)
            .into_iter()
            .partition(|loaded| gone.contains(loaded.id()));
        self.mods = kept;
        self.grants
            .forget_pending(|request| gone.contains(&request.mod_id));
        self.inactive
            .extend(stopped.into_iter().map(|loaded| InactiveMod {
                verification: loaded.verification,
                package: loaded.package,
            }));
        self.rebuild_chains();
        unloaded
    }

    /// Whether the player turned the mod off, so it stays off at the next
    /// start.
    #[must_use]
    pub fn is_turned_off(&self, mod_id: &str) -> bool {
        self.disabled.contains(mod_id)
    }

    /// Saves whether the mod stays off. This only records the choice: `unload`
    /// stops a running mod and `load_enabled` starts one that is no longer off.
    pub fn set_turned_off(&mut self, mod_id: &str, off: bool) -> io::Result<()> {
        let changed = self.disabled.set(mod_id, off);
        self.packages_revision += 1;
        let saved = self
            .storage()
            .and_then(|storage| self.disabled.save(&storage.config_dir));
        if saved.is_err() && changed {
            self.disabled.set(mod_id, !off);
        }
        saved
    }

    /// Loads every inactive mod that the player has not turned off and whose
    /// requirements are running, and tells them `register`. Returns their ids
    /// in load order; the caller registers their keybinds.
    pub fn load_enabled(&mut self) -> Vec<String> {
        let mut waiting = std::mem::take(&mut self.inactive);
        waiting.sort_by_key(|inactive| {
            self.start_order
                .iter()
                .position(|id| *id == inactive.package.manifest.id)
        });
        self.failures
            .retain(|failure| waiting.iter().all(|w| w.package.manifest.id != failure.id));
        let mut loaded = Vec::new();
        loop {
            let packages = waiting.drain(..).map(|inactive| inactive.package).collect();
            let started = self.load_packages(packages, HashMap::new());
            let progressed = !started.is_empty();
            self.start(&started);
            loaded.extend(
                self.start_order
                    .iter()
                    .filter(|id| started.contains(*id))
                    .cloned(),
            );
            waiting = std::mem::take(&mut self.inactive);
            if !progressed || waiting.is_empty() {
                break;
            }
        }
        self.inactive = waiting;
        loaded
    }

    /// The installed mods that are not running.
    pub fn inactive(&self) -> impl Iterator<Item = InactiveEntry<'_>> {
        self.inactive.iter().map(|inactive| InactiveEntry {
            manifest: &inactive.package.manifest,
            source: &inactive.package.source,
            verification: &inactive.verification,
            reload_error: self.reload_error(&inactive.package.manifest.id),
            turned_off: self.disabled.contains(&inactive.package.manifest.id),
            refused: self
                .refused
                .get(&inactive.package.manifest.id)
                .map(String::as_str),
            blocked_by: self
                .blocking_dependency(&inactive.package)
                .and_then(|id| self.start_order.iter().find(|known| **known == id))
                .map(String::as_str),
            block_problems: &inactive.package.blocks.problems,
            screen_problems: &inactive.package.screens.problems,
            settings: self.inactive_settings.get(&inactive.package.manifest.id),
        })
    }

    /// Reads the config files of the mods that changed on disk since they
    /// were read or written, so a file edited outside the game takes effect,
    /// and the settings of mods that are not running. The ids of the running
    /// mods whose values changed are told with `config-changed`.
    pub fn refresh_settings(&mut self) -> Vec<String> {
        let mut changed = Vec::new();
        for loaded in &mut self.mods {
            if loaded.store.data_mut().settings.refresh() {
                if let Some(workers) = &loaded.workers {
                    workers.settings_changed();
                }
                loaded.notify(Lifecycle::ConfigChanged);
                changed.push(loaded.id().to_owned());
            }
        }
        let Some(storage) = &self.storage else {
            return changed;
        };
        self.inactive_settings.retain(|id, _| {
            self.inactive
                .iter()
                .any(|inactive| inactive.package.manifest.id == *id)
        });
        for inactive in &self.inactive {
            let manifest = &inactive.package.manifest;
            if manifest.settings.is_empty() {
                continue;
            }
            self.inactive_settings
                .entry(manifest.id.clone())
                .or_insert_with(|| {
                    ModSettings::load(&manifest.settings, storage.config_file(&manifest.id))
                })
                .refresh();
        }
        changed
    }

    /// The keys the player trusts.
    #[must_use]
    pub fn trusted_keys(&self) -> &TrustedKeys {
        &self.trusted
    }

    /// Trusts the key that signed the mods with key id `key_id`, saves
    /// `trusted-keys.json` and checks every mod signed by it again.
    pub fn trust_key(&mut self, key_id: &str, label: Option<String>) -> Result<(), TrustError> {
        let public = self
            .mods
            .iter()
            .map(|loaded| (&loaded.verification, &loaded.package.source))
            .chain(
                self.inactive
                    .iter()
                    .map(|inactive| (&inactive.verification, &inactive.package.source)),
            )
            .find(|(verification, _)| verification.key_id() == Some(key_id))
            .and_then(|(_, source)| signer(source))
            .ok_or_else(|| TrustError::Unknown(key_id.to_owned()))?;
        let previous = self.trusted.clone();
        self.trusted.trust(public, label);
        self.save_trusted(previous, key_id)
    }

    /// Stops trusting a key, saves `trusted-keys.json` and checks every mod
    /// signed by it again; `Ok(false)` when it was not trusted.
    pub fn untrust_key(&mut self, key_id: &str) -> Result<bool, TrustError> {
        let previous = self.trusted.clone();
        if !self.trusted.revoke(key_id) {
            return Ok(false);
        }
        self.save_trusted(previous, key_id).map(|()| true)
    }

    fn save_trusted(&mut self, previous: TrustedKeys, key_id: &str) -> Result<(), TrustError> {
        let saved = self
            .storage()
            .and_then(|storage| self.trusted.save(&storage.config_dir));
        if let Err(error) = saved {
            self.trusted = previous;
            return Err(error.into());
        }
        let trusted = &self.trusted;
        let again = |verification: &mut Verification, source: &ModSource| {
            if verification.key_id() == Some(key_id) {
                *verification = verify(source, trusted);
            }
        };
        for loaded in &mut self.mods {
            again(&mut loaded.verification, &loaded.package.source);
        }
        for inactive in &mut self.inactive {
            again(&mut inactive.verification, &inactive.package.source);
        }
        for failure in &mut self.failures {
            if let (Some(verification), Some(source)) = (&mut failure.verification, &failure.source)
            {
                again(verification, source);
            }
        }
        Ok(())
    }

    /// The player's priorities and pins from `mod-order.json`.
    #[must_use]
    pub fn order(&self) -> &ModOrder {
        &self.order
    }

    /// The mods that run on `hook`, or in lifecycle order for `None`, first
    /// to run first, as ids.
    fn order_ids(&self, hook: Option<Hook>) -> Vec<String> {
        match hook {
            Some(hook) => self.chain(hook).map(str::to_owned).collect(),
            None => self.lifecycle_order().map(str::to_owned).collect(),
        }
    }

    fn replace_order(&mut self, order: ModOrder) -> Result<(), OrderError> {
        order.save(&self.storage()?.config_dir)?;
        self.order = order;
        self.rebuild_chains();
        Ok(())
    }

    /// Moves a mod one place earlier or later in the order it runs on `hook`
    /// (`None`: lifecycle calls and hooks without a priority of their own).
    /// The new order of that chain is saved to `mod-order.json` as the
    /// player's priorities. `Ok(false)` when the mod is not in the chain or is
    /// already at that end.
    pub fn move_in_order(
        &mut self,
        hook: Option<Hook>,
        mod_id: &str,
        earlier: bool,
    ) -> Result<bool, OrderError> {
        let mut ids = self.order_ids(hook);
        let Some(at) = ids.iter().position(|id| id == mod_id) else {
            return Ok(false);
        };
        let Some(to) = (if earlier {
            at.checked_sub(1)
        } else {
            Some(at + 1).filter(|to| *to < ids.len())
        }) else {
            return Ok(false);
        };
        ids.swap(at, to);
        let mut order = self.order.clone();
        order.set_hook_order(hook, &ids);
        self.replace_order(order)?;
        Ok(true)
    }

    /// Drops the player's priorities for `hook` (`None`: the defaults) from
    /// `mod-order.json`, so the manifests decide again.
    pub fn reset_order(&mut self, hook: Option<Hook>) -> Result<(), OrderError> {
        let mut order = self.order.clone();
        order.clear_hook_order(hook);
        self.replace_order(order)
    }

    /// The ids of the payload channels the running mods use, for the client to
    /// announce to a server.
    #[must_use]
    pub fn payload_channels(&self) -> Vec<String> {
        self.mods
            .iter()
            .filter(|loaded| !loaded.is_disabled())
            .flat_map(|loaded| loaded.store.data().payloads.channel_ids())
            .collect()
    }

    fn set_server_channels(&mut self, change: impl FnOnce(&mut HashSet<String>)) {
        change(&mut self.server_channels);
        for loaded in &mut self.mods {
            loaded
                .store
                .data_mut()
                .payloads
                .set_registered(&self.server_channels);
        }
    }

    /// The server announced channels with `minecraft:register`.
    pub fn server_registered(&mut self, ids: impl IntoIterator<Item = String>) {
        self.set_server_channels(|channels| channels.extend(ids));
    }

    /// The server withdrew channels with `minecraft:unregister`.
    pub fn server_unregistered(&mut self, ids: &[String]) {
        self.set_server_channels(|channels| channels.retain(|id| !ids.contains(id)));
    }

    /// Hands a payload from the server to the mod whose namespace and declared
    /// channels it matches; any other payload is not a mod's and is dropped.
    pub fn receive_payload(&mut self, id: &str, data: &[u8]) {
        let target = self.mods.iter().position(|loaded| {
            !loaded.is_disabled() && loaded.store.data().payloads.path_of(id).is_some()
        });
        if let Some(loaded) = target.map(|index| &mut self.mods[index]) {
            let path = loaded.store.data().payloads.path_of(id).map(str::to_owned);
            if let Some(path) = path {
                loaded.receive(&path, data);
            }
        }
    }

    /// The payloads the mods sent since the last call, in the order the mods
    /// run, for the client to write to the connection.
    pub fn take_payloads(&mut self) -> Vec<OutgoingPayload> {
        let mut out = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            out.extend(loaded.store.data_mut().payloads.take());
        });
        out
    }

    /// Why a running mod that needs a companion server cannot work on this
    /// connection, if it cannot.
    fn server_refusal(&self, loaded: &LoadedMod, integrated: bool) -> Option<String> {
        let server = loaded
            .package
            .manifest
            .server
            .as_ref()
            .filter(|s| s.requires)?;
        let namespace = server.namespace.as_str();
        if integrated {
            return Some(format!(
                "needs the companion server mod {namespace:?}, which singleplayer does not have"
            ));
        }
        let prefix = format!("{namespace}:");
        if !self
            .server_channels
            .iter()
            .any(|id| id.starts_with(&prefix))
        {
            return Some(format!(
                "the server has no companion for the namespace {namespace:?}: it registered no channel there"
            ));
        }
        server
            .channels
            .iter()
            .map(|path| server.channel_id(path))
            .find(|id| !self.server_channels.contains(id))
            .map(|id| format!("the server did not register the channel {id:?}"))
    }

    /// Checks every running mod that needs a companion server against the one
    /// this connection reached (`integrated` for singleplayer) and turns the
    /// ones that fail away until the connection ends, with their dependents.
    /// Returns every mod unloaded, in unload order, for the client to remove
    /// their keybinds.
    pub fn refuse_for_server(&mut self, integrated: bool) -> Vec<String> {
        let refusals: Vec<(String, String)> = self
            .lifecycle_chain
            .iter()
            .map(|&index| &self.mods[index])
            .filter(|loaded| !loaded.is_disabled())
            .filter_map(|loaded| {
                self.server_refusal(loaded, integrated)
                    .map(|check| (loaded.id().to_owned(), check))
            })
            .collect();
        let mut unloaded = Vec::new();
        for (id, check) in refusals {
            tracing::warn!("Mod {id} refused for this connection: {check}");
            self.refused.insert(id.clone(), check);
            unloaded.extend(self.unload(&id));
        }
        unloaded
    }

    /// The names of the mods that are on and need a companion server.
    #[must_use]
    pub fn mods_needing_server(&self) -> Vec<String> {
        self.enabled_packages()
            .filter(|package| package.manifest.server.as_ref().is_some_and(|s| s.requires))
            .map(|package| package.manifest.display_name().to_owned())
            .collect()
    }

    /// The mods turned away from the current connection and why.
    pub fn refusals(&self) -> impl Iterator<Item = (&str, &str)> {
        self.refused
            .iter()
            .map(|(id, reason)| (id.as_str(), reason.as_str()))
            .chain(self.block_refusals())
    }

    /// The blocks a mod declares that the connected server's property
    /// layout does not match, by owning mod and reason.
    pub fn block_refusals(&self) -> impl Iterator<Item = (&str, &str)> {
        self.block_refusals
            .iter()
            .map(|(id, reason)| (id.as_str(), reason.as_str()))
    }

    /// The bindings the bridges made since the last call that the mods' block
    /// files agree with, for the client to bind. A binding whose property
    /// layout differs from its block's declaration is refused for this
    /// connection with a reason naming the mod and the block, and one for a
    /// block no mod declares is dropped: servers know blocks a client may
    /// not have.
    pub fn take_block_bindings(&mut self) -> Vec<BlockBinding> {
        let mut bindings = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            let taken = loaded.store.data_mut().bindings.take();
            bindings.extend(
                taken
                    .into_iter()
                    .map(|binding| (loaded.id().to_owned(), binding)),
            );
        });
        let mut accepted = Vec::new();
        for (bridge, binding) in bindings {
            match self.check_binding(&binding) {
                Ok(()) => {
                    self.remember_bindings(&bridge, std::slice::from_ref(&binding), &[]);
                    accepted.push(binding);
                }
                Err(Some(reason)) => {
                    tracing::warn!("{reason}");
                    let owner = binding.block.split_once(':').map_or("", |(id, _)| id);
                    self.block_refusals.push((owner.to_owned(), reason));
                }
                Err(None) => tracing::debug!("No mod declares {}", binding.block),
            }
        }
        accepted
    }

    /// The menu bindings the bridges made since the last call whose menu has a
    /// layout in an enabled package of its mod, for the client to bind. The
    /// rest are dropped: servers know menus a client may not have.
    pub fn take_menu_bindings(&mut self) -> Vec<MenuBinding> {
        let mut bindings = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            let taken = loaded.store.data_mut().bindings.take_menus();
            bindings.extend(
                taken
                    .into_iter()
                    .map(|binding| (loaded.id().to_owned(), binding)),
            );
        });
        bindings.retain(|(_, binding)| {
            let known = self.screen_layout(&binding.menu).is_some();
            if !known {
                tracing::debug!("No mod has a layout for the menu {}", binding.menu);
            }
            known
        });
        bindings
            .into_iter()
            .map(|(bridge, binding)| {
                self.remember_bindings(&bridge, &[], std::slice::from_ref(&binding));
                binding
            })
            .collect()
    }

    /// The item bindings the bridges made since the last call whose item an
    /// enabled package of its mod declares, for the client to bind. The rest
    /// are dropped: servers know items a client may not have.
    pub fn take_item_bindings(&mut self) -> Vec<ItemBinding> {
        let mut bindings = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            let taken = loaded.store.data_mut().bindings.take_items();
            bindings.extend(
                taken
                    .into_iter()
                    .map(|binding| (loaded.id().to_owned(), binding)),
            );
        });
        bindings.retain(|(_, binding)| {
            let known = self.declares_item(&binding.item);
            if !known {
                tracing::debug!("No mod declares the item {}", binding.item);
            }
            known
        });
        bindings
            .into_iter()
            .map(|(bridge, binding)| {
                if let Some(loaded) = self.mods.iter().find(|loaded| loaded.id() == bridge) {
                    loaded
                        .store
                        .data()
                        .bindings
                        .remember_items(std::slice::from_ref(&binding));
                }
                binding
            })
            .collect()
    }

    fn declares_item(&self, name: &str) -> bool {
        name.split_once(':').is_some_and(|(mod_id, id)| {
            self.enabled_packages()
                .find(|package| package.manifest.id == mod_id)
                .is_some_and(|package| package.items.items.iter().any(|item| item.id == id))
        })
    }

    /// Notes that the connected server cannot give the mod's content what it
    /// declares, for the Mods screen to say.
    pub fn refuse_content(&mut self, mod_id: &str, reason: String) {
        tracing::warn!("{reason}");
        self.block_refusals.push((mod_id.to_owned(), reason));
    }

    /// How many block states the server numbers, if a bridge declared it
    /// since the last call.
    pub fn take_state_count(&mut self) -> Option<u32> {
        let mut count = None;
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            let bindings = &loaded.store.data().bindings;
            if let Some(declared) = bindings.take_state_count() {
                bindings.remember_state_count(declared);
                count = Some(declared);
            }
        });
        count
    }

    fn remember_bindings(&self, bridge: &str, blocks: &[BlockBinding], menus: &[MenuBinding]) {
        if let Some(loaded) = self.mods.iter().find(|loaded| loaded.id() == bridge) {
            loaded.store.data().bindings.remember(blocks, menus);
        }
    }

    fn check_binding(&self, binding: &BlockBinding) -> Result<(), Option<String>> {
        let (mod_id, id) = binding.block.split_once(':').ok_or(None)?;
        let block = self
            .enabled_packages()
            .find(|package| package.manifest.id == mod_id)
            .and_then(|package| package.blocks.blocks.iter().find(|block| block.id == id))
            .ok_or(None)?;
        registry::layout_difference(&block.properties, &binding.properties).map_or(
            Ok(()),
            |difference| {
                Err(Some(format!(
                    "Mod {mod_id} cannot use its block {}: {difference}",
                    binding.block
                )))
            },
        )
    }

    /// A connection reached its login: payloads can be sent.
    pub fn connection_started(&mut self) {
        self.connected = true;
        for loaded in &mut self.mods {
            loaded.store.data_mut().payloads.set_connected(true);
        }
    }

    /// Forgets the channels the server announced, as a new configuration
    /// phase starts over.
    pub fn forget_server_channels(&mut self) {
        self.set_server_channels(HashSet::clear);
    }

    /// Forgets what the server announced and what it turned away;
    /// `load_enabled` brings the refused mods back. Returns whether any were
    /// refused.
    pub fn end_connection(&mut self) -> bool {
        let refused = !self.refused.is_empty();
        self.connected = false;
        self.refused.clear();
        self.block_refusals.clear();
        self.forget_server_channels();
        for loaded in &mut self.mods {
            loaded.store.data().bindings.forget();
            loaded.store.data_mut().payloads.set_connected(false);
        }
        refused
    }

    /// Mounts every mod's `/world` at `world`, then tells the mods.
    pub fn join(&mut self, world: &WorldKey) {
        for loaded in self.mods.iter_mut().filter(|m| !m.is_disabled()) {
            loaded.mount_world(Some(world));
        }
        self.world = Some(world.clone());
        self.notify(Lifecycle::Join);
    }

    /// Tells the mods, so they can save, then unmounts every `/world`.
    pub fn disconnect(&mut self) {
        if self.world.take().is_none() {
            return;
        }
        self.notify(Lifecycle::Disconnect);
        for loaded in self.mods.iter_mut().filter(|m| !m.is_disabled()) {
            loaded.mount_world(None);
            loaded.store.data_mut().payloads.set_connected(false);
        }
    }
}

impl Drop for ModHost {
    fn drop(&mut self) {
        self.notify(Lifecycle::Unload);
        while self.mods.pop().is_some() {}
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::blocks::BlockSet;
    use crate::discovery::ModSource;
    use crate::keys::SecretKey;
    use crate::manifest::Manifest;
    use crate::order::ORDER_FILE;
    use crate::screens::ScreenSet;
    use crate::segments::SegmentChange;
    use crate::signature::{InvalidSignature, SIGNATURE_FILE, sign_package};
    use crate::storage::DEFAULT_QUOTA_BYTES;

    const SET_VIEW: &str = r#"
        (f64.store (i32.const 0) (f64.const 10))
        (f64.store (i32.const 8) (f64.const 64))
        (f64.store (i32.const 16) (f64.const -5))
        (f32.store (i32.const 24) (f32.const 90))
        (f32.store (i32.const 28) (f32.const 10))
        (f32.store (i32.const 32) (f32.const 70))
        (i32.const 0)"#;
    const NAN_VIEW: &str = r#"
        (f64.store (i32.const 0) (f64.const nan))
        (i32.const 0)"#;
    const SWALLOW: &str = "(i32.const 0)";
    const TRAP: &str = "unreachable";
    const SPIN: &str = "(loop $spin (br $spin)) (i32.const 0)";

    const REGISTER_RESULT: u32 = 4000;
    const REGISTER_TYPE: &str = "(result (result (error string)))";

    fn register_func(body: &str, result_at: u32) -> String {
        format!(r#"(func (export "register") (result i32) {body} (i32.const {result_at}))"#)
    }

    #[derive(Default)]
    struct Wasm<'a> {
        view: Option<&'a str>,
        input: Option<&'a str>,
        trap_in_lifecycle: Option<&'a str>,
        register_error: Option<&'a str>,
        memory_pages: u32,
        component: Option<String>,
    }

    impl Wasm<'_> {
        fn wat(&self) -> String {
            if let Some(component) = &self.component {
                return component.clone();
            }
            let pages = self.memory_pages.max(1);
            let mut module = format!("(memory (export \"memory\") {pages})");
            let mut exports = String::new();
            if let Some(body) = self.view {
                module += &format!(
                    r#"(func (export "build-view") (param f64 f64 f64 f32 f32 f32 f32) (result i32) {body})"#
                );
                exports += r#"
                    (type $rv (record (field "x" f64) (field "y" f64) (field "z" f64)
                        (field "yaw" f32) (field "pitch" f32) (field "fov" f32)
                        (field "delta-seconds" f32)))
                    (func $bv (param "view" $rv) (result $rv)
                        (canon lift (core func $i "build-view") (memory (core memory $i "memory"))))
                    (instance $view (export "render-view" (type $rv)) (export "build-view" (func $bv)))
                    (export "pomme:mods/view@1.0.0" (instance $view))"#;
            }
            if let Some(body) = self.input {
                module += &format!(
                    r#"(func (export "filter-input")
                        (param i32 i32 i32 i32 i32 i32 i32 f32 f32 i32 i32 i32 i32 i32) (result i32) {body})"#
                );
                exports += r#"
                    (type $in (record (field "forward" bool) (field "backward" bool)
                        (field "left" bool) (field "right" bool) (field "jump" bool)
                        (field "sneak" bool) (field "sprint" bool)
                        (field "look-yaw" f32) (field "look-pitch" f32)
                        (field "attack" bool) (field "use-item" bool) (field "drop" bool)
                        (field "swap-hands" bool) (field "lock-hotbar" bool)))
                    (func $fi (param "frame" $in) (result $in)
                        (canon lift (core func $i "filter-input") (memory (core memory $i "memory"))))
                    (instance $input (export "input-frame" (type $in)) (export "filter-input" (func $fi)))
                    (export "pomme:mods/input@1.0.0" (instance $input))"#;
            }
            if self.trap_in_lifecycle.is_some() || self.register_error.is_some() {
                let trap = self.trap_in_lifecycle.unwrap_or_default();
                let mut funcs = String::new();
                let mut lifted = String::new();
                let mut instance = String::new();
                for event in Lifecycle::ALL {
                    let name = event.export();
                    let body = if name == trap { TRAP } else { "" };
                    if event == Lifecycle::Register {
                        funcs += &register_func(body, REGISTER_RESULT);
                        lifted += &format!(
                            r#"(func $register {REGISTER_TYPE}
                                (canon lift (core func $i "register") (memory (core memory $i "memory"))))"#
                        );
                    } else {
                        funcs += &format!(r#"(func (export "{name}") {body})"#);
                        lifted +=
                            &format!(r#"(func ${name} (canon lift (core func $i "{name}")))"#);
                    }
                    instance += &format!(r#"(export "{name}" (func ${name}))"#);
                }
                if let Some(message) = self.register_error {
                    funcs += &format!(
                        r#"(data (i32.const {REGISTER_RESULT}) "\01")
                           (data (i32.const {len_at}) "\{ptr:02x}\{ptr_hi:02x}\00\00\{len:02x}\00\00\00")
                           (data (i32.const {message_at}) "{message}")"#,
                        len_at = REGISTER_RESULT + 4,
                        ptr = (REGISTER_RESULT + 100) & 0xff,
                        ptr_hi = (REGISTER_RESULT + 100) >> 8,
                        len = message.len(),
                        message_at = REGISTER_RESULT + 100,
                    );
                }
                module += &funcs;
                exports += &format!(
                    r#"{lifted} (instance $life {instance}) (export "pomme:mods/lifecycle@1.0.0" (instance $life))"#
                );
            }
            format!(
                r#"(component
                    (core module $m {module})
                    (core instance $i (instantiate $m))
                    {exports})"#
            )
        }
    }

    fn package(dir: &Path, id: &str, hooks: &str, wasm: &Wasm) -> ModPackage {
        package_with(dir, id, hooks, "", wasm)
    }

    fn package_with(dir: &Path, id: &str, hooks: &str, extra: &str, wasm: &Wasm) -> ModPackage {
        let root = dir.join(id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("mod.wasm"), wat::parse_str(wasm.wat()).unwrap()).unwrap();
        let json = format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","wasm":"mod.wasm","hooks":[{hooks}]{extra}}}"#
        );
        folder_package(root, &json)
    }

    fn folder_package(root: PathBuf, json: &str) -> ModPackage {
        let json = targeting_the_api(json);
        std::fs::write(root.join("pomme.mod.json"), &json).unwrap();
        ModPackage {
            manifest: Manifest::parse(&json).unwrap(),
            source: ModSource::Folder(root),
            blocks: BlockSet::default(),
            items: crate::ItemSet::default(),
            screens: ScreenSet::default(),
        }
    }

    fn targeting_the_api(json: &str) -> String {
        let mut manifest: serde_json::Value = serde_json::from_str(json).unwrap();
        manifest
            .as_object_mut()
            .unwrap()
            .entry("depends")
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .unwrap()
            .insert(HOST_API_ID.to_owned(), "1.*".into());
        manifest.to_string()
    }

    fn new_host(dir: &Path, packages: Vec<ModPackage>) -> ModHost {
        host_with_quota(dir, packages, DEFAULT_QUOTA_BYTES)
    }

    fn host_with_quota(dir: &Path, packages: Vec<ModPackage>, quota_bytes: u64) -> ModHost {
        let storage = ModStorage {
            quota_bytes,
            ..ModStorage::new(dir.join("mod-data"), dir.join("config"))
        };
        ModHost::new(packages, &storage)
    }

    fn view() -> ModView {
        ModView {
            x: 1.0,
            y: 2.0,
            z: 3.0,
            yaw: 4.0,
            pitch: 5.0,
            fov: 70.0,
            delta_seconds: 0.0,
        }
    }

    fn held_input() -> ModInput {
        ModInput {
            forward: true,
            backward: true,
            left: true,
            right: true,
            jump: true,
            sneak: true,
            sprint: true,
            look_yaw: 3.0,
            look_pitch: -2.0,
            attack: false,
            use_item: false,
            drop: false,
            swap_hands: false,
            lock_hotbar: false,
        }
    }

    fn overridden_view() -> ModView {
        ModView {
            x: 10.0,
            y: 64.0,
            z: -5.0,
            yaw: 90.0,
            pitch: 10.0,
            fov: 70.0,
            delta_seconds: 0.0,
        }
    }

    #[test]
    fn empty_host_wants_nothing() {
        let host = ModHost::default();
        assert!(!host.wants(Hook::BuildView));
        assert!(!host.wants(Hook::Events));
    }

    #[test]
    fn build_view_override_is_applied() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SET_VIEW),
            ..Wasm::default()
        };
        let mut host = new_host(
            dir.path(),
            vec![package(dir.path(), "cam", r#""build_view""#, &wasm)],
        );
        assert!(host.wants(Hook::BuildView));
        let mut current = view();
        host.build_view(&mut current);
        assert_eq!(current, overridden_view());
    }

    #[test]
    fn filter_input_swallows_movement_and_look() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            input: Some(SWALLOW),
            ..Wasm::default()
        };
        let mut host = new_host(
            dir.path(),
            vec![package(dir.path(), "hold", r#""filter_input""#, &wasm)],
        );
        let mut input = held_input();
        host.filter_input(&mut input);
        assert_eq!(input, ModInput::default());
    }

    #[test]
    fn trap_disables_only_that_mod() {
        let dir = tempfile::tempdir().unwrap();
        let bad = Wasm {
            view: Some(TRAP),
            ..Wasm::default()
        };
        let good = Wasm {
            view: Some(SET_VIEW),
            ..Wasm::default()
        };
        let mut host = new_host(
            dir.path(),
            vec![
                package(dir.path(), "a_bad", r#""build_view""#, &bad),
                package(dir.path(), "b_good", r#""build_view""#, &good),
            ],
        );
        let mut current = view();
        host.build_view(&mut current);
        assert_eq!(current, overridden_view());
        assert!(host.mods[0].is_disabled());
        assert!(!host.mods[1].is_disabled());
        assert!(host.wants(Hook::BuildView));
    }

    #[test]
    fn budget_overrun_disables_the_mod_and_keeps_the_view() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SPIN),
            ..Wasm::default()
        };
        let mut host = new_host(
            dir.path(),
            vec![package(dir.path(), "spin", r#""build_view""#, &wasm)],
        );
        let mut current = view();
        host.build_view(&mut current);
        assert_eq!(current, view());
        assert!(!host.wants(Hook::BuildView));
    }

    #[test]
    fn a_call_that_outlasts_the_wall_clock_budget_is_interrupted_with_fuel_to_spare() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SPIN),
            ..Wasm::default()
        };
        let mut host = new_host(
            dir.path(),
            vec![package(dir.path(), "spin", r#""build_view""#, &wasm)],
        );
        host.set_budgets(Budgets {
            fuel: u64::MAX / 2,
            wall_clock: Duration::from_millis(50),
        });
        let started = Instant::now();
        let mut current = view();
        host.build_view(&mut current);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(host.mods[0].is_disabled());
        assert!(!host.wants(Hook::BuildView));
    }

    #[test]
    fn a_kind_with_its_own_budget_leaves_the_others_on_the_fallback() {
        let host = ModHost::default();
        let own = Budgets {
            fuel: 10,
            wall_clock: Duration::from_millis(5),
        };
        let fallback = Budgets {
            fuel: 20,
            wall_clock: Duration::from_millis(7),
        };
        let view = CallKind::Hook(Hook::BuildView);
        let tick = CallKind::Lifecycle(Lifecycle::TickEnd);
        host.set_kind_budgets(view, own);
        host.set_budgets(fallback);
        assert_eq!(Budgets::current(&host.budgets, view), own);
        assert_eq!(Budgets::current(&host.budgets, tick), fallback);
    }

    #[test]
    fn invalid_return_disables_the_mod_and_keeps_the_view() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(NAN_VIEW),
            ..Wasm::default()
        };
        let mut host = new_host(
            dir.path(),
            vec![package(dir.path(), "nan", r#""build_view""#, &wasm)],
        );
        let mut current = view();
        host.build_view(&mut current);
        assert_eq!(current, view());
        assert!(!host.wants(Hook::BuildView));
    }

    #[test]
    fn undeclared_hook_is_never_called() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SET_VIEW),
            input: Some(TRAP),
            ..Wasm::default()
        };
        let mut host = new_host(
            dir.path(),
            vec![package(dir.path(), "cam", r#""build_view""#, &wasm)],
        );
        assert!(!host.wants(Hook::FilterInput));
        let mut input = held_input();
        host.filter_input(&mut input);
        assert_eq!(input, held_input());
        assert!(!host.mods[0].is_disabled());
    }

    #[test]
    fn declared_hook_without_export_fails_to_load() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SET_VIEW),
            ..Wasm::default()
        };
        let host = new_host(
            dir.path(),
            vec![package(dir.path(), "cam", r#""filter_input""#, &wasm)],
        );
        assert!(host.mods.is_empty());
    }

    #[test]
    fn memory_over_the_cap_fails_to_load() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SET_VIEW),
            memory_pages: 2000,
            ..Wasm::default()
        };
        let host = new_host(
            dir.path(),
            vec![package(dir.path(), "big", r#""build_view""#, &wasm)],
        );
        assert!(host.mods.is_empty());
    }

    #[test]
    fn lifecycle_exports_are_called_and_a_trap_disables() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = |trap| Wasm {
            view: Some(SET_VIEW),
            trap_in_lifecycle: Some(trap),
            ..Wasm::default()
        };
        let host = new_host(
            dir.path(),
            vec![package(
                dir.path(),
                "reg",
                r#""build_view""#,
                &wasm("register"),
            )],
        );
        assert!(host.mods[0].is_disabled());

        let mut host = new_host(
            dir.path(),
            vec![package(
                dir.path(),
                "tick",
                r#""build_view""#,
                &wasm("tick-start"),
            )],
        );
        assert!(host.wants(Hook::BuildView));
        host.notify(Lifecycle::TickEnd);
        assert!(host.wants(Hook::BuildView));
        host.notify(Lifecycle::TickStart);
        assert!(!host.wants(Hook::BuildView));
    }

    #[test]
    fn a_register_error_disables_the_mod_with_its_message() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SET_VIEW),
            register_error: Some("boom"),
            ..Wasm::default()
        };
        let host = new_host(
            dir.path(),
            vec![package(dir.path(), "bad", r#""build_view""#, &wasm)],
        );
        let entry = host.entries().next().unwrap();
        assert_eq!(entry.disabled, Some("failed to register: boom"));
        assert!(!host.wants(Hook::BuildView));
    }

    fn sign_in_place(package: &ModPackage, seed: &str) -> String {
        let key = SecretKey::from_hex(seed).unwrap();
        let ModSource::Folder(root) = &package.source else {
            unreachable!()
        };
        std::fs::write(
            root.join(SIGNATURE_FILE),
            sign_package(&package.source, &key).unwrap(),
        )
        .unwrap();
        key.public().id()
    }

    #[test]
    fn entries_show_the_signature_state_and_never_block_loading() {
        const TRUSTED_SEED: &str =
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
        const OTHER_SEED: &str = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm::default();
        let mods: Vec<ModPackage> = ["aaa", "bbb", "ccc", "ddd"]
            .iter()
            .map(|id| package(dir.path(), id, "", &wasm))
            .collect();
        let trusted_id = sign_in_place(&mods[0], TRUSTED_SEED);
        let untrusted_id = sign_in_place(&mods[1], OTHER_SEED);
        sign_in_place(&mods[3], TRUSTED_SEED);
        let ModSource::Folder(tampered) = &mods[3].source else {
            unreachable!()
        };
        std::fs::write(tampered.join("extra.txt"), "x").unwrap();
        let public = SecretKey::from_hex(TRUSTED_SEED).unwrap().public();
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(
            dir.path().join("config").join(TRUSTED_KEYS_FILE),
            format!(
                r#"{{"keys":{{"{trusted_id}":{{"publicKey":"{}","label":"Me"}}}}}}"#,
                public.to_hex()
            ),
        )
        .unwrap();

        let host = new_host(dir.path(), mods);
        let states: Vec<_> = host
            .entries()
            .map(|entry| {
                assert_eq!(entry.disabled, None);
                entry.verification.clone()
            })
            .collect();
        assert_eq!(
            states,
            [
                Verification::Trusted {
                    key_id: trusted_id,
                    label: Some("Me".to_owned())
                },
                Verification::Untrusted {
                    key_id: untrusted_id
                },
                Verification::Unsigned,
                Verification::Invalid(InvalidSignature::ExtraFile("extra.txt".to_owned())),
            ]
        );
    }

    const FS_REGISTER_RESULT: u32 = 65000;
    const ENUM_CASES: &str = r#""access" "would-block" "already" "bad-descriptor" "busy" "deadlock" "quota" "exist" "file-too-large" "illegal-byte-sequence" "in-progress" "interrupted" "invalid" "io" "is-directory" "loop" "too-many-links" "message-size" "name-too-long" "no-device" "no-entry" "no-lock" "insufficient-memory" "insufficient-space" "not-directory" "not-empty" "not-recoverable" "unsupported" "no-tty" "no-such-device" "overflow" "not-permitted" "pipe" "read-only" "invalid-seek" "text-file-busy" "cross-device""#;
    const FS_GUEST_FUNCS: &str = r#"
        (global $d (mut i32) (i32.const 0))
        (global $f (mut i32) (i32.const 0))
        (global $last (mut i32) (i32.const 0))
        (func $same (param $a i32) (param $b i32) (param $n i32) (result i32)
            (local $i i32)
            (block $done (loop $l
                (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
                (if (i32.ne (i32.load8_u (i32.add (local.get $a) (local.get $i)))
                            (i32.load8_u (i32.add (local.get $b) (local.get $i))))
                    (then (return (i32.const 0))))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $l)))
            (i32.const 1))
        (func $dir (param $name i32) (param $len i32) (result i32)
            (local $i i32) (local $n i32) (local $base i32) (local $e i32) (local $found i32)
            (call $get_dirs (i32.const 0))
            (local.set $base (i32.load (i32.const 0)))
            (local.set $n (i32.load (i32.const 4)))
            (local.set $found (i32.const -1))
            (block $done (loop $l
                (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
                (local.set $e (i32.add (local.get $base) (i32.mul (local.get $i) (i32.const 12))))
                (if (i32.eq (i32.load offset=8 (local.get $e)) (local.get $len))
                    (then (if (call $same (i32.load offset=4 (local.get $e)) (local.get $name) (local.get $len))
                        (then (local.set $found (i32.load (local.get $e)))))))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $l)))
            (local.get $found))
        (func $open (param $dir i32) (param $p i32) (param $l i32) (param $oflags i32) (param $dflags i32) (result i32)
            (call $open_at (local.get $dir) (i32.const 0) (local.get $p) (local.get $l)
                (local.get $oflags) (local.get $dflags) (i32.const 16))
            (if (result i32) (i32.load8_u (i32.const 16))
                (then (i32.sub (i32.const -1) (i32.load8_u (i32.const 20))))
                (else (i32.load (i32.const 20)))))
        (func $put (param $fd i32) (param $p i32) (param $l i32) (param $off i64) (result i32)
            (call $write (local.get $fd) (local.get $p) (local.get $l) (local.get $off) (i32.const 32))
            (if (result i32) (i32.load8_u (i32.const 32))
                (then (i32.sub (i32.const -1) (i32.load8_u (i32.const 40))))
                (else (i32.wrap_i64 (i64.load (i32.const 40))))))
        (func $get (param $fd i32) (param $l i32) (param $off i64) (result i32)
            (call $read (local.get $fd) (i64.extend_i32_u (local.get $l)) (local.get $off) (i32.const 48))
            (if (result i32) (i32.load8_u (i32.const 48))
                (then (i32.sub (i32.const -1) (i32.load8_u (i32.const 52))))
                (else (global.set $last (i32.load (i32.const 52))) (i32.load (i32.const 56)))))
        (func $remove (param $dir i32) (param $p i32) (param $l i32) (result i32)
            (call $unlink (local.get $dir) (local.get $p) (local.get $l) (i32.const 64))
            (if (result i32) (i32.load8_u (i32.const 64))
                (then (i32.sub (i32.const -1) (i32.load8_u (i32.const 65))))
                (else (i32.const 0))))
        (func $stream_put (param $fd i32) (param $p i32) (param $l i32) (param $off i64) (result i32)
            (local $s i32)
            (call $write_stream (local.get $fd) (local.get $off) (i32.const 72))
            (if (i32.load8_u (i32.const 72))
                (then (return (i32.sub (i32.const -1) (i32.load8_u (i32.const 76))))))
            (local.set $s (i32.load (i32.const 76)))
            (call $blocking_write (local.get $s) (local.get $p) (local.get $l) (i32.const 80))
            (if (result i32) (i32.load8_u (i32.const 80)) (then (i32.const -100)) (else (i32.const 0))))
        (func $expect (param $actual i32) (param $want i32)
            (if (i32.ne (local.get $actual) (local.get $want)) (then unreachable)))
        (func $fails (param $actual i32)
            (if (i32.ge_s (local.get $actual) (i32.const 0)) (then unreachable)))
"#;
    const STRINGS: [&str; 19] = [
        "/data",
        "/world",
        "/mod",
        "note.txt",
        "hello",
        "a",
        "b",
        "s",
        "../escape.txt",
        "/etc/passwd",
        "sub/../../escape.txt",
        "mod.wasm",
        "new.txt",
        "w.txt",
        "bye.txt",
        "tick.txt",
        "0",
        "1",
        "kept.txt",
    ];
    const CREATE_TRUNCATE: u32 = 9;
    const READ_WRITE: u32 = 3;
    const QUOTA_ERROR: i32 = -7;
    const ZEROES: &str = "(i32.const 4096)";
    const SMALL_QUOTA: u64 = 4096;

    fn lit(text: &str) -> String {
        let index = STRINGS.iter().position(|s| *s == text).unwrap();
        format!(
            "(i32.const {}) (i32.const {})",
            1024 + 64 * index,
            text.len()
        )
    }

    fn dir_of(mount: &str) -> String {
        format!("(call $dir {})", lit(mount))
    }

    fn open_in(mount: &str, path: &str, open_flags: u32, descriptor_flags: u32) -> String {
        format!(
            "(call $open {} {} (i32.const {open_flags}) (i32.const {descriptor_flags}))",
            dir_of(mount),
            lit(path)
        )
    }

    fn save(mount: &str, file: &str, text: &str) -> String {
        format!(
            "(global.set $f {}) (call $expect (call $put (global.get $f) {} (i64.const 0)) (i32.const {}))",
            open_in(mount, file, CREATE_TRUNCATE, READ_WRITE),
            lit(text),
            text.len()
        )
    }

    fn expect_contents(mount: &str, file: &str, text: &str) -> String {
        format!(
            "(global.set $f {}) (call $expect (call $get (global.get $f) (i32.const 64) (i64.const 0)) (i32.const {}))
             (call $expect (call $same (global.get $last) {}) (i32.const 1))",
            open_in(mount, file, 0, 1),
            text.len(),
            lit(text)
        )
    }

    fn put_zeroes(len: u32, offset: u32) -> String {
        format!("(call $put (global.get $f) {ZEROES} (i32.const {len}) (i64.const {offset}))")
    }

    fn expect_opens(call: &str, opens: bool) -> String {
        format!(
            "(call $expect (i32.ge_s {call} (i32.const 0)) (i32.const {}))",
            i32::from(opens)
        )
    }

    fn lifecycle_parts(lifecycle: &[(&str, String)]) -> (String, String, String) {
        let body = |name: &str| {
            lifecycle
                .iter()
                .find(|(n, _)| *n == name)
                .map_or("", |(_, body)| body.as_str())
        };
        let exports = Lifecycle::ALL
            .iter()
            .map(|event| match event {
                Lifecycle::Register => register_func(body("register"), FS_REGISTER_RESULT),
                _ => format!(
                    r#"(func (export "{0}") {1})"#,
                    event.export(),
                    body(event.export())
                ),
            })
            .collect();
        let lifted = Lifecycle::ALL
            .iter()
            .map(|event| {
                let name = event.export();
                match event {
                    Lifecycle::Register => format!(
                        r#"(func $l_register {REGISTER_TYPE}
                            (canon lift (core func $g "register") (memory $mem)))"#
                    ),
                    _ => format!(r#"(func $l_{name} (canon lift (core func $g "{name}")))"#),
                }
            })
            .collect();
        let instance = Lifecycle::ALL
            .iter()
            .map(|event| format!(r#"(export "{0}" (func $l_{0}))"#, event.export()))
            .collect();
        (exports, lifted, instance)
    }

    fn fs_component(lifecycle: &[(&str, String)]) -> String {
        let strings: String = STRINGS
            .iter()
            .enumerate()
            .map(|(i, s)| format!(r#"(data (i32.const {}) "{s}")"#, 1024 + 64 * i))
            .collect();
        let (exports, lifted, instance) = lifecycle_parts(lifecycle);
        format!(
            r#"(component $c
                (import "wasi:io/error@0.2.12" (instance $ioerr
                    (export "error" (type (sub resource)))))
                (alias export $ioerr "error" (type $error))
                (import "wasi:io/streams@0.2.12" (instance $streams
                    (alias outer 1 $error (type $err))
                    (export "output-stream" (type $os (sub resource)))
                    (type $se0 (variant (case "last-operation-failed" (own $err)) (case "closed")))
                    (export "stream-error" (type $se (eq $se0)))
                    (export "[method]output-stream.blocking-write-and-flush"
                        (func (param "self" (borrow $os)) (param "contents" (list u8))
                            (result (result (error $se)))))))
                (alias export $streams "output-stream" (type $out))
                (import "wasi:filesystem/types@0.2.12" (instance $types
                    (alias outer 1 $out (type $out2))
                    (type $ec0 (enum {ENUM_CASES}))
                    (export "error-code" (type $ec (eq $ec0)))
                    (export "descriptor" (type $d (sub resource)))
                    (type $pf0 (flags "symlink-follow"))
                    (export "path-flags" (type $pf (eq $pf0)))
                    (type $of0 (flags "create" "directory" "exclusive" "truncate"))
                    (export "open-flags" (type $of (eq $of0)))
                    (type $df0 (flags "read" "write" "file-integrity-sync" "data-integrity-sync"
                        "requested-write-sync" "mutate-directory"))
                    (export "descriptor-flags" (type $df (eq $df0)))
                    (export "[method]descriptor.write" (func (param "self" (borrow $d))
                        (param "buffer" (list u8)) (param "offset" u64)
                        (result (result u64 (error $ec)))))
                    (export "[method]descriptor.read" (func (param "self" (borrow $d))
                        (param "length" u64) (param "offset" u64)
                        (result (result (tuple (list u8) bool) (error $ec)))))
                    (export "[method]descriptor.open-at" (func (param "self" (borrow $d))
                        (param "path-flags" $pf) (param "path" string) (param "open-flags" $of)
                        (param "flags" $df) (result (result (own $d) (error $ec)))))
                    (export "[method]descriptor.unlink-file-at" (func (param "self" (borrow $d))
                        (param "path" string) (result (result (error $ec)))))
                    (export "[method]descriptor.write-via-stream" (func (param "self" (borrow $d))
                        (param "offset" u64) (result (result (own $out2) (error $ec)))))))
                (alias export $types "descriptor" (type $desc))
                (import "wasi:filesystem/preopens@0.2.12" (instance $pre
                    (alias outer 1 $desc (type $desc2))
                    (export "get-directories"
                        (func (result (list (tuple (own $desc2) string)))))))
                (core module $envm
                    (memory (export "mem") 1)
                    (global $heap (mut i32) (i32.const 16384))
                    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
                        (local $p i32)
                        (local.set $p (global.get $heap))
                        (global.set $heap (i32.add (local.get $p)
                            (i32.and (i32.add (local.get 3) (i32.const 7)) (i32.const -8))))
                        (local.get $p)))
                (core instance $env (instantiate $envm))
                (alias core export $env "mem" (core memory $mem))
                (alias core export $env "realloc" (core func $realloc))
                (core func $get_dirs (canon lower (func $pre "get-directories")
                    (memory $mem) (realloc $realloc)))
                (core func $open_at (canon lower (func $types "[method]descriptor.open-at")
                    (memory $mem) (realloc $realloc)))
                (core func $write (canon lower (func $types "[method]descriptor.write")
                    (memory $mem) (realloc $realloc)))
                (core func $read (canon lower (func $types "[method]descriptor.read")
                    (memory $mem) (realloc $realloc)))
                (core func $unlink (canon lower (func $types "[method]descriptor.unlink-file-at")
                    (memory $mem) (realloc $realloc)))
                (core func $write_stream (canon lower (func $types "[method]descriptor.write-via-stream")
                    (memory $mem) (realloc $realloc)))
                (core func $blocking_write (canon lower
                    (func $streams "[method]output-stream.blocking-write-and-flush")
                    (memory $mem) (realloc $realloc)))
                (core instance $w
                    (export "get-dirs" (func $get_dirs))
                    (export "open-at" (func $open_at))
                    (export "write" (func $write))
                    (export "read" (func $read))
                    (export "unlink" (func $unlink))
                    (export "write-stream" (func $write_stream))
                    (export "blocking-write" (func $blocking_write)))
                (core module $main
                    (import "env" "mem" (memory 1))
                    (import "w" "get-dirs" (func $get_dirs (param i32)))
                    (import "w" "open-at" (func $open_at (param i32 i32 i32 i32 i32 i32 i32)))
                    (import "w" "write" (func $write (param i32 i32 i32 i64 i32)))
                    (import "w" "read" (func $read (param i32 i64 i64 i32)))
                    (import "w" "unlink" (func $unlink (param i32 i32 i32 i32)))
                    (import "w" "write-stream" (func $write_stream (param i32 i64 i32)))
                    (import "w" "blocking-write" (func $blocking_write (param i32 i32 i32 i32)))
                    {strings}
                    {FS_GUEST_FUNCS}
                    {exports})
                (core instance $g (instantiate $main (with "env" (instance $env)) (with "w" (instance $w))))
                {lifted}
                (instance $life {instance})
                (export "pomme:mods/lifecycle@1.0.0" (instance $life)))"#
        )
    }

    fn fs_package(dir: &Path, id: &str, lifecycle: &[(&str, String)]) -> ModPackage {
        let wasm = Wasm {
            component: Some(fs_component(lifecycle)),
            ..Wasm::default()
        };
        package(dir, id, "", &wasm)
    }

    fn data_file(dir: &Path, id: &str, file: &str) -> std::path::PathBuf {
        dir.join("mod-data").join(id).join(file)
    }

    fn fs_host(dir: &Path, id: &str, lifecycle: &[(&str, String)]) -> ModHost {
        new_host(dir, vec![fs_package(dir, id, lifecycle)])
    }

    #[test]
    fn data_persists_across_reloads() {
        let dir = tempfile::tempdir().unwrap();
        drop(fs_host(
            dir.path(),
            "saver",
            &[("register", save("/data", "note.txt", "hello"))],
        ));
        assert_eq!(
            std::fs::read_to_string(data_file(dir.path(), "saver", "note.txt")).unwrap(),
            "hello"
        );
        let reloaded = fs_host(
            dir.path(),
            "saver",
            &[("register", expect_contents("/data", "note.txt", "hello"))],
        );
        assert_eq!(reloaded.mods.len(), 1);
        assert!(!reloaded.mods[0].is_disabled());
    }

    #[test]
    fn writes_past_the_quota_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let program = format!(
            "(global.set $f {open_a}) (call $expect {first} (i32.const 2000))
             (call $expect {second} (i32.const {QUOTA_ERROR}))
             (call $expect (call $remove {data} {a}) (i32.const 0))
             (global.set $f {open_b}) (call $expect {third} (i32.const 3000))",
            open_a = open_in("/data", "a", CREATE_TRUNCATE, READ_WRITE),
            open_b = open_in("/data", "b", CREATE_TRUNCATE, READ_WRITE),
            first = put_zeroes(2000, 0),
            second = put_zeroes(2000, 2000),
            third = put_zeroes(3000, 0),
            data = dir_of("/data"),
            a = lit("a"),
        );
        let host = host_with_quota(
            dir.path(),
            vec![fs_package(dir.path(), "quota", &[("register", program)])],
            SMALL_QUOTA,
        );
        assert!(!host.mods[0].is_disabled());
        assert!(!data_file(dir.path(), "quota", "a").exists());
        assert_eq!(
            std::fs::metadata(data_file(dir.path(), "quota", "b"))
                .unwrap()
                .len(),
            3000
        );
    }

    #[test]
    fn stream_writes_past_the_quota_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let program = format!(
            "(global.set $f {open}) (call $expect (call $stream_put (global.get $f) {ZEROES} (i32.const 3000) (i64.const 0)) (i32.const 0))
             (call $expect (call $stream_put (global.get $f) {ZEROES} (i32.const 3000) (i64.const 3000)) (i32.const -100))",
            open = open_in("/data", "s", CREATE_TRUNCATE, READ_WRITE),
        );
        let host = host_with_quota(
            dir.path(),
            vec![fs_package(dir.path(), "stream", &[("register", program)])],
            SMALL_QUOTA,
        );
        assert!(!host.mods[0].is_disabled());
        assert_eq!(
            std::fs::metadata(data_file(dir.path(), "stream", "s"))
                .unwrap()
                .len(),
            3000
        );
    }

    #[test]
    fn paths_cannot_leave_the_mounts() {
        let dir = tempfile::tempdir().unwrap();
        let program = [
            open_in("/data", "../escape.txt", CREATE_TRUNCATE, READ_WRITE),
            open_in("/data", "sub/../../escape.txt", CREATE_TRUNCATE, READ_WRITE),
            open_in("/data", "/etc/passwd", 0, 1),
        ]
        .map(|call| expect_opens(&call, false))
        .concat();
        let host = fs_host(dir.path(), "escape", &[("register", program)]);
        assert!(!host.mods[0].is_disabled());
        assert!(!dir.path().join("mod-data/escape.txt").exists());
        assert!(!data_file(dir.path(), "escape", "sub").exists());
    }

    #[test]
    fn the_package_mount_is_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let program = [
            expect_opens(&open_in("/mod", "mod.wasm", 0, 1), true),
            expect_opens(&open_in("/mod", "mod.wasm", 0, READ_WRITE), false),
            expect_opens(
                &open_in("/mod", "new.txt", CREATE_TRUNCATE, READ_WRITE),
                false,
            ),
            format!(
                "(call $fails (call $remove {} {}))",
                dir_of("/mod"),
                lit("mod.wasm")
            ),
        ]
        .concat();
        let host = fs_host(dir.path(), "readonly", &[("register", program)]);
        assert!(!host.mods[0].is_disabled());
        assert!(dir.path().join("readonly/mod.wasm").exists());
        assert!(!dir.path().join("readonly/new.txt").exists());
    }

    #[test]
    fn the_world_mount_exists_only_while_joined() {
        let dir = tempfile::tempdir().unwrap();
        let mark = format!(
            "(global.set $f {open}) (if (i32.ge_s {world} (i32.const 0))
                (then (drop (call $put (global.get $f) {one} (i64.const 0))))
                (else (drop (call $put (global.get $f) {zero} (i64.const 0)))))",
            open = open_in("/data", "tick.txt", CREATE_TRUNCATE, READ_WRITE),
            world = dir_of("/world"),
            one = lit("1"),
            zero = lit("0"),
        );
        let mut host = fs_host(
            dir.path(),
            "worlds",
            &[
                (
                    "register",
                    format!("(call $expect {} (i32.const -1))", dir_of("/world")),
                ),
                ("tick-start", mark),
                ("join", save("/world", "w.txt", "hello")),
                ("disconnect", save("/world", "bye.txt", "hello")),
            ],
        );
        let marker =
            || std::fs::read_to_string(data_file(dir.path(), "worlds", "tick.txt")).unwrap();
        host.notify(Lifecycle::TickStart);
        assert_eq!(marker(), "0");

        let world = WorldKey::server("Play.Example.com:25565");
        host.join(&world);
        host.notify(Lifecycle::TickStart);
        assert_eq!(marker(), "1");
        let world_dir = ModStorage::new(dir.path().join("mod-data"), dir.path().join("config"))
            .world_dir("worlds", &world);
        assert!(world_dir.join("w.txt").exists());

        host.disconnect();
        assert!(world_dir.join("bye.txt").exists());
        host.notify(Lifecycle::TickStart);
        assert_eq!(marker(), "0");
        assert!(!host.mods[0].is_disabled());
    }

    #[test]
    fn a_trap_leaves_the_data_intact() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = fs_host(
            dir.path(),
            "trapper",
            &[
                ("register", save("/data", "kept.txt", "hello")),
                ("tick-start", TRAP.to_owned()),
            ],
        );
        host.notify(Lifecycle::TickStart);
        assert!(host.mods[0].is_disabled());
        drop(host);
        let reloaded = fs_host(
            dir.path(),
            "trapper",
            &[("register", expect_contents("/data", "kept.txt", "hello"))],
        );
        assert!(!reloaded.mods[0].is_disabled());
    }

    #[test]
    fn host_calls_spend_the_fuel_budget() {
        let dir = tempfile::tempdir().unwrap();
        let spin = format!(
            "(loop $spin (drop (call $remove {} {})) (br $spin))",
            dir_of("/data"),
            lit("a")
        );
        let host = fs_host(dir.path(), "spinner", &[("register", spin)]);
        assert!(host.mods[0].is_disabled());
    }

    #[test]
    fn sockets_are_linked_only_for_a_declared_network_capability() {
        let engine = ModHost::engine().unwrap();
        let wasm = wat::parse_str(
            r#"(component (import "wasi:sockets/instance-network@0.2.12"
                (instance (export "instance-network" (func)))))"#,
        )
        .unwrap();
        let component = Component::new(&engine, wasm).unwrap();
        let runtime = Runtime { engine };
        for (declared, linked) in [
            (&[][..], false),
            (&[Capability::AudioPlayback][..], false),
            (&[Capability::NetworkServer][..], true),
            (&[Capability::NetworkHost][..], true),
        ] {
            let linker = runtime.linker(declared).unwrap();
            let result = linker.instantiate_pre(&component);
            let error = format!("{:?}", result.err().unwrap());
            assert_eq!(
                error.contains("function implementation is missing"),
                !linked,
                "{declared:?}: {error}"
            );
        }
    }

    const IMPORT_TYPES: &str = r#"
        (import "pomme:mods/log@1.0.0" (instance $log
            (type $level0 (enum "trace" "debug" "info" "warn" "error"))
            (export "level" (type $level (eq $level0)))
            (export "log" (func (param "level" $level) (param "message" string)))))
        (import "pomme:mods/keybinds@1.0.0" (instance $keys
            (export "held" (func (param "id" string) (result bool)))
            (export "just-pressed" (func (param "id" string) (result bool)))
            (export "take-clicks" (func (param "id" string) (result u32)))))
        (import "pomme:mods/settings@1.0.0" (instance $settings
            (type $value0 (variant (case "boolean" bool) (case "integer" s64)
                (case "decimal" f64) (case "choice" string) (case "text" string)))
            (export "setting-value" (type $value (eq $value0)))
            (export "get" (func (param "id" string) (result (option $value))))))
        (core module $envm
            (memory (export "mem") 2)
            (global $heap (mut i32) (i32.const 16384))
            (func (export "realloc") (param i32 i32 i32 i32) (result i32)
                (local $p i32)
                (local.set $p (global.get $heap))
                (global.set $heap (i32.add (local.get $p)
                    (i32.and (i32.add (local.get 3) (i32.const 7)) (i32.const -8))))
                (local.get $p)))
        (core instance $env (instantiate $envm))
        (alias core export $env "mem" (core memory $mem))
        (alias core export $env "realloc" (core func $realloc))
        (core func $log (canon lower (func $log "log") (memory $mem)))
        (core func $held (canon lower (func $keys "held") (memory $mem)))
        (core func $just_pressed (canon lower (func $keys "just-pressed") (memory $mem)))
        (core func $take_clicks (canon lower (func $keys "take-clicks") (memory $mem)))
        (core func $get (canon lower (func $settings "get") (memory $mem) (realloc $realloc)))
        (core instance $w
            (export "log" (func $log))
            (export "held" (func $held))
            (export "just-pressed" (func $just_pressed))
            (export "take-clicks" (func $take_clicks))
            (export "get" (func $get)))"#;

    const IMPORT_GUEST: &str = r#"
        (import "w" "log" (func $log (param i32 i32 i32)))
        (import "w" "held" (func $held (param i32 i32) (result i32)))
        (import "w" "just-pressed" (func $just_pressed (param i32 i32) (result i32)))
        (import "w" "take-clicks" (func $take_clicks (param i32 i32) (result i32)))
        (import "w" "get" (func $get (param i32 i32 i32)))
        (data (i32.const 1024) "toggle")
        (data (i32.const 1040) "speed")
        (data (i32.const 1056) "mode")
        (data (i32.const 1072) "nothing")
        (data (i32.const 1088) "hello from the mod")
        (global $n (mut i32) (i32.const 0))
        (func $expect (param i32 i32)
            (if (i32.ne (local.get 0) (local.get 1)) (then unreachable)))"#;

    const TOGGLE: &str = "(i32.const 1024) (i32.const 6)";
    const SPEED: &str = "(i32.const 1040) (i32.const 5)";
    const MODE: &str = "(i32.const 1056) (i32.const 4)";
    const NOTHING: &str = "(i32.const 1072) (i32.const 7)";
    const SETTING_AT: u32 = 2048;

    fn imports_package(
        dir: &Path,
        id: &str,
        manifest_extra: &str,
        lifecycle: &[(&str, String)],
    ) -> ModPackage {
        let (exports, lifted, instance) = lifecycle_parts(lifecycle);
        let component = format!(
            r#"(component $c
                {IMPORT_TYPES}
                (core module $main
                    (import "env" "mem" (memory 2))
                    {IMPORT_GUEST}
                    {exports})
                (core instance $g (instantiate $main (with "env" (instance $env)) (with "w" (instance $w))))
                {lifted}
                (instance $life {instance})
                (export "pomme:mods/lifecycle@1.0.0" (instance $life)))"#
        );
        let root = dir.join(id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("mod.wasm"), wat::parse_str(component).unwrap()).unwrap();
        let json = format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","wasm":"mod.wasm"{manifest_extra}}}"#
        );
        folder_package(root, &json)
    }

    const MANIFEST_WITH_KEYS_AND_SETTINGS: &str = r#",
        "keybinds": [{"id": "toggle", "category": "imports"}],
        "settings": [
            {"id": "speed", "type": "float", "default": 0.5, "min": 0, "max": 4},
            {"id": "mode", "type": "enum", "default": "a", "values": ["a", "b"]}
        ]"#;

    fn storage_in(dir: &Path) -> ModStorage {
        ModStorage::new(dir.join("mod-data"), dir.join("config"))
    }

    fn pressed(held: bool, just_pressed: bool, clicks: u32) -> KeyState {
        KeyState {
            held,
            just_pressed,
            clicks,
        }
    }

    #[test]
    fn keybind_imports_read_what_the_client_syncs() {
        let dir = tempfile::tempdir().unwrap();
        let package = imports_package(
            dir.path(),
            "keys",
            MANIFEST_WITH_KEYS_AND_SETTINGS,
            &[
                (
                    "register",
                    format!("(call $expect (call $held {TOGGLE}) (i32.const 0))"),
                ),
                (
                    "tick-start",
                    format!(
                        "(call $expect (call $held {TOGGLE}) (i32.const 1))
                         (call $expect (call $just_pressed {TOGGLE}) (i32.const 1))
                         (call $expect (call $take_clicks {TOGGLE}) (i32.const 3))
                         (call $expect (call $take_clicks {TOGGLE}) (i32.const 0))
                         (call $expect (call $held {NOTHING}) (i32.const 0))
                         (call $expect (call $take_clicks {NOTHING}) (i32.const 0))"
                    ),
                ),
                (
                    "tick-end",
                    format!("(call $expect (call $held {TOGGLE}) (i32.const 0))"),
                ),
            ],
        );
        let mut host = ModHost::new(vec![package], &storage_in(dir.path()));
        assert_eq!(
            host.keybinds()
                .map(|(id, key)| (id, key.id.as_str()))
                .collect::<Vec<_>>(),
            [("keys", "toggle")]
        );
        host.sync_keys(|id, key| {
            assert_eq!((id, key), ("keys", "toggle"));
            pressed(true, true, 1)
        });
        host.sync_keys(|_, _| pressed(true, true, 2));
        host.notify(Lifecycle::TickStart);
        host.sync_keys(|_, _| pressed(false, false, 0));
        host.notify(Lifecycle::TickEnd);
        assert!(!host.mods[0].is_disabled());
    }

    #[test]
    fn settings_import_reads_the_values_and_set_setting_notifies() {
        let dir = tempfile::tempdir().unwrap();
        let changed = format!(
            "(call $get {SPEED} (i32.const {SETTING_AT}))
             (call $expect (f64.eq (f64.load (i32.const {payload})) (f64.const 2.5)) (i32.const 1))",
            payload = SETTING_AT + 16,
        );
        let package = imports_package(
            dir.path(),
            "tuned",
            MANIFEST_WITH_KEYS_AND_SETTINGS,
            &[
                (
                    "register",
                    format!(
                        "(call $get {SPEED} (i32.const {SETTING_AT}))
                         (call $expect (i32.load8_u (i32.const {SETTING_AT})) (i32.const 1))
                         (call $expect (i32.load8_u (i32.const {value})) (i32.const 2))
                         (call $expect (f64.eq (f64.load (i32.const {payload})) (f64.const 0.5)) (i32.const 1))
                         (call $get {MODE} (i32.const {SETTING_AT}))
                         (call $expect (i32.load8_u (i32.add (i32.const {SETTING_AT}) (i32.const 8))) (i32.const 3))
                         (call $get {NOTHING} (i32.const {SETTING_AT}))
                         (call $expect (i32.load8_u (i32.const {SETTING_AT})) (i32.const 0))",
                        value = SETTING_AT + 8,
                        payload = SETTING_AT + 16,
                    ),
                ),
                ("config-changed", changed),
            ],
        );
        let mut host = ModHost::new(vec![package], &storage_in(dir.path()));
        assert!(!host.mods[0].is_disabled());
        host.set_setting("tuned", "speed", SettingValue::Float(2.5))
            .unwrap();
        assert!(!host.mods[0].is_disabled());
        let saved = std::fs::read_to_string(dir.path().join("config/tuned.json")).unwrap();
        assert!(saved.contains("2.5"), "{saved}");
        let entry = host.entries().next().unwrap();
        assert_eq!(entry.settings.get("speed"), Some(&SettingValue::Float(2.5)));
        assert_eq!(entry.settings.decls().len(), 2);
    }

    #[test]
    fn a_turned_off_mod_keeps_editable_settings_and_outside_edits_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let package = imports_package(
            dir.path(),
            "tuned",
            MANIFEST_WITH_KEYS_AND_SETTINGS,
            &[("config-changed", String::new())],
        );
        let mut host = ModHost::new(vec![package], &storage_in(dir.path()));
        assert!(host.refresh_settings().is_empty());
        let config = dir.path().join("config/tuned.json");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(&config, r#"{"speed": 1.5}"#).unwrap();
        assert_eq!(host.refresh_settings(), ["tuned"]);
        let speed = |host: &ModHost| {
            host.entries()
                .next()
                .unwrap()
                .settings
                .get("speed")
                .cloned()
        };
        assert_eq!(speed(&host), Some(SettingValue::Float(1.5)));
        assert!(!host.mods[0].is_disabled());
        host.set_turned_off("tuned", true).unwrap();
        host.unload("tuned");
        host.set_setting("tuned", "speed", SettingValue::Float(0.25))
            .unwrap();
        let inactive = host.inactive().next().unwrap();
        assert_eq!(
            inactive.settings.and_then(|settings| settings.get("speed")),
            Some(&SettingValue::Float(0.25))
        );
        assert!(std::fs::read_to_string(&config).unwrap().contains("0.25"));
    }

    #[test]
    fn pinning_a_mod_is_saved_and_undone() {
        let dir = tempfile::tempdir().unwrap();
        let package = imports_package(dir.path(), "tuned", MANIFEST_WITH_KEYS_AND_SETTINGS, &[]);
        let mut host = ModHost::new(vec![package], &storage_in(dir.path()));
        host.set_pinned("tuned", true).unwrap();
        assert_eq!(host.order().pins(), ["tuned"]);
        assert!(
            std::fs::read_to_string(dir.path().join("config/mod-order.json"))
                .unwrap()
                .contains("tuned")
        );
        host.set_pinned("tuned", false).unwrap();
        assert!(host.order().pins().is_empty());
    }

    #[test]
    fn set_setting_refuses_unknown_mods_and_bad_values_without_notifying() {
        let dir = tempfile::tempdir().unwrap();
        let package = imports_package(
            dir.path(),
            "strict",
            MANIFEST_WITH_KEYS_AND_SETTINGS,
            &[("config-changed", "unreachable".to_owned())],
        );
        let mut host = ModHost::new(vec![package], &storage_in(dir.path()));
        assert_eq!(
            host.set_setting("other", "speed", SettingValue::Float(1.0)),
            Err(SettingError::UnknownMod("other".into()))
        );
        assert!(matches!(
            host.set_setting("strict", "speed", SettingValue::Float(9.0)),
            Err(SettingError::Invalid { .. })
        ));
        host.set_setting("strict", "speed", SettingValue::Float(0.5))
            .unwrap();
        assert!(!host.mods[0].is_disabled());
        host.set_setting("strict", "speed", SettingValue::Float(1.0))
            .unwrap();
        assert!(host.mods[0].is_disabled());
    }

    #[derive(Clone, Default)]
    struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn log_import_tags_the_mod_and_cuts_a_flood() {
        let dir = tempfile::tempdir().unwrap();
        let hello = "(i32.const 1088) (i32.const 18)";
        let package = imports_package(
            dir.path(),
            "logger",
            "",
            &[
                (
                    "register",
                    format!("(call $log (i32.const 3) {hello}) (call $log (i32.const 4) {hello})"),
                ),
                (
                    "tick-start",
                    format!(
                        "(global.set $n (i32.const 200))
                         (loop $again
                            (call $log (i32.const 2) {hello})
                            (global.set $n (i32.sub (global.get $n) (i32.const 1)))
                            (br_if $again (global.get $n)))"
                    ),
                ),
            ],
        );
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(captured.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let mut host = ModHost::new(vec![package], &storage_in(dir.path()));
            host.notify(Lifecycle::TickStart);
            assert!(!host.mods[0].is_disabled());
        });
        let output = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        assert!(
            output.contains("WARN pomme_mods::imports: [mod logger] hello from the mod"),
            "{output}"
        );
        assert!(
            output.contains("ERROR pomme_mods::imports: [mod logger] hello from the mod"),
            "{output}"
        );
        let info = output
            .matches("INFO pomme_mods::imports: [mod logger] hello")
            .count();
        assert_eq!(info, 63, "{output}");
        assert!(output.contains("[mod logger] log output cut for this call"));
    }

    #[test]
    fn unload_drops_the_mod() {
        let dir = tempfile::tempdir().unwrap();
        let package = imports_package(dir.path(), "gone", "", &[]);
        let mut host = ModHost::new(vec![package], &storage_in(dir.path()));
        assert_eq!(host.entries().count(), 1);
        assert_eq!(host.unload("gone"), ["gone"]);
        assert!(host.unload("gone").is_empty());
        assert_eq!(host.entries().count(), 0);
    }

    const COPY_VIEW: &str = r#"
        (f64.store (i32.const 8) (local.get 1)) (f64.store (i32.const 16) (local.get 2))
        (f32.store (i32.const 24) (local.get 3)) (f32.store (i32.const 28) (local.get 4))
        (f32.store (i32.const 32) (local.get 5)) (f32.store (i32.const 36) (local.get 6))"#;
    const SWALLOW_THEN_SPRINT_IF_STILL: &str = r#"
        (i32.store8 (i32.const 0) (local.get 0)) (i32.store8 (i32.const 1) (local.get 1))
        (i32.store8 (i32.const 2) (local.get 2)) (i32.store8 (i32.const 3) (local.get 3))
        (i32.store8 (i32.const 4) (local.get 4)) (i32.store8 (i32.const 5) (local.get 5))
        (i32.store8 (i32.const 6) (i32.eqz (local.get 0)))
        (f32.store (i32.const 8) (local.get 7)) (f32.store (i32.const 12) (local.get 8))
        (i32.store8 (i32.const 16) (local.get 9)) (i32.store8 (i32.const 17) (local.get 10))
        (i32.store8 (i32.const 18) (local.get 11)) (i32.store8 (i32.const 19) (local.get 12))
        (i32.store8 (i32.const 20) (local.get 13))
        (i32.const 0)"#;

    fn add_x(delta: f64) -> String {
        format!(
            "{COPY_VIEW} (f64.store (i32.const 0) (f64.add (local.get 0) (f64.const {delta}))) (i32.const 0)"
        )
    }

    fn double_x() -> String {
        format!(
            "{COPY_VIEW} (f64.store (i32.const 0) (f64.mul (local.get 0) (f64.const 2))) (i32.const 0)"
        )
    }

    fn view_mod(dir: &Path, id: &str, extra: &str, body: &str) -> ModPackage {
        let wasm = Wasm {
            view: Some(body),
            ..Wasm::default()
        };
        package_with(dir, id, r#""build_view""#, extra, &wasm)
    }

    fn input_mod(dir: &Path, id: &str, extra: &str, body: &str) -> ModPackage {
        let wasm = Wasm {
            input: Some(body),
            ..Wasm::default()
        };
        package_with(dir, id, r#""filter_input""#, extra, &wasm)
    }

    fn chain_of(host: &ModHost, hook: Hook) -> Vec<&str> {
        host.chain(hook).collect()
    }

    fn view_x(host: &mut ModHost) -> f64 {
        let mut current = view();
        host.build_view(&mut current);
        current.x
    }

    fn mixed_view_mods(dir: &Path) -> Vec<ModPackage> {
        vec![
            view_mod(dir, "aa", "", &add_x(1.0)),
            view_mod(dir, "bb", "", &double_x()),
            view_mod(dir, "cc", r#","priority":{"build_view":10}"#, &add_x(100.0)),
        ]
    }

    #[test]
    fn higher_priority_runs_first_and_each_mod_gets_the_previous_result() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(dir.path(), mixed_view_mods(dir.path()));
        assert_eq!(chain_of(&host, Hook::BuildView), ["cc", "aa", "bb"]);
        assert_eq!(view_x(&mut host), 204.0);
    }

    #[test]
    fn equal_priorities_run_in_the_same_order_whatever_the_package_order() {
        let dir = tempfile::tempdir().unwrap();
        let packages = mixed_view_mods(dir.path());
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let shuffled = order.iter().map(|&i| packages[i].clone()).collect();
            let mut host = new_host(dir.path(), shuffled);
            assert_eq!(
                chain_of(&host, Hook::BuildView),
                ["cc", "aa", "bb"],
                "{order:?}"
            );
            assert_eq!(view_x(&mut host), 204.0, "{order:?}");
        }
    }

    #[test]
    fn dependency_order_breaks_ties_and_a_priority_only_pulls_the_dependency_along() {
        let dir = tempfile::tempdir().unwrap();
        let make = |extra: &str| {
            vec![
                view_mod(dir.path(), "aa", extra, &add_x(1.0)),
                view_mod(dir.path(), "mm", "", &add_x(1.0)),
                view_mod(dir.path(), "zz", "", &add_x(1.0)),
            ]
        };
        let host = new_host(dir.path(), make(r#","depends":{"zz":"*"}"#));
        assert_eq!(chain_of(&host, Hook::BuildView), ["mm", "zz", "aa"]);
        let host = new_host(
            dir.path(),
            make(r#","depends":{"zz":"*"},"priority":{"default":5}"#),
        );
        assert_eq!(chain_of(&host, Hook::BuildView), ["zz", "aa", "mm"]);
    }

    #[test]
    fn priority_is_per_hook_with_a_default() {
        let dir = tempfile::tempdir().unwrap();
        let both = r#""build_view","filter_input""#;
        let wasm = Wasm {
            view: Some(SET_VIEW),
            input: Some(SWALLOW),
            ..Wasm::default()
        };
        let host = new_host(
            dir.path(),
            vec![
                package_with(
                    dir.path(),
                    "aa",
                    both,
                    r#","priority":{"default":5,"build_view":-5}"#,
                    &wasm,
                ),
                package(dir.path(), "bb", both, &wasm),
            ],
        );
        assert_eq!(chain_of(&host, Hook::BuildView), ["bb", "aa"]);
        assert_eq!(chain_of(&host, Hook::FilterInput), ["aa", "bb"]);
        assert_eq!(host.lifecycle_order().collect::<Vec<_>>(), ["aa", "bb"]);
    }

    #[test]
    fn a_cleared_input_stays_cleared_for_the_later_mods() {
        let dir = tempfile::tempdir().unwrap();
        let make = |swallow_extra: &str| {
            vec![
                input_mod(dir.path(), "swallow", swallow_extra, SWALLOW),
                input_mod(dir.path(), "sprint", "", SWALLOW_THEN_SPRINT_IF_STILL),
            ]
        };
        let mut host = new_host(dir.path(), make(r#","priority":{"default":1}"#));
        assert_eq!(chain_of(&host, Hook::FilterInput), ["swallow", "sprint"]);
        let mut input = held_input();
        host.filter_input(&mut input);
        assert_eq!(
            input,
            ModInput {
                sprint: true,
                ..ModInput::default()
            }
        );
        let mut host = new_host(dir.path(), make(r#","priority":{"default":-1}"#));
        assert_eq!(chain_of(&host, Hook::FilterInput), ["sprint", "swallow"]);
        let mut input = held_input();
        host.filter_input(&mut input);
        assert_eq!(input, ModInput::default());
    }

    #[test]
    fn a_trapped_mod_leaves_the_chain_and_the_others_keep_their_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![
                view_mod(dir.path(), "aa", r#","priority":{"default":10}"#, TRAP),
                view_mod(
                    dir.path(),
                    "bb",
                    r#","priority":{"default":5}"#,
                    &add_x(1.0),
                ),
                view_mod(dir.path(), "cc", "", &double_x()),
            ],
        );
        assert_eq!(chain_of(&host, Hook::BuildView), ["aa", "bb", "cc"]);
        assert_eq!(view_x(&mut host), 4.0);
        assert_eq!(chain_of(&host, Hook::BuildView), ["bb", "cc"]);
        assert_eq!(host.lifecycle_order().collect::<Vec<_>>(), ["bb", "cc"]);
        assert_eq!(view_x(&mut host), 4.0);
        let trapped: Vec<_> = host
            .entries()
            .filter(|entry| entry.disabled.is_some())
            .map(|entry| entry.manifest.id.as_str())
            .collect();
        assert_eq!(trapped, ["aa"]);
    }

    fn write_order_file(dir: &Path, json: &str) {
        std::fs::create_dir_all(dir.join("config")).unwrap();
        std::fs::write(dir.join("config").join(ORDER_FILE), json).unwrap();
    }

    #[test]
    fn the_order_file_pins_and_reprioritises_over_the_manifests() {
        let dir = tempfile::tempdir().unwrap();
        let chain_with = |json: &str| {
            write_order_file(dir.path(), json);
            let host = new_host(
                dir.path(),
                vec![
                    view_mod(
                        dir.path(),
                        "aa",
                        r#","priority":{"build_view":7}"#,
                        &add_x(1.0),
                    ),
                    view_mod(dir.path(), "bb", "", &double_x()),
                    view_mod(dir.path(), "cc", "", &add_x(100.0)),
                ],
            );
            chain_of(&host, Hook::BuildView)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(chain_with("{}"), ["aa", "bb", "cc"]);
        assert_eq!(chain_with(r#"{"order":["cc","bb"]}"#), ["aa", "cc", "bb"]);
        assert_eq!(
            chain_with(r#"{"priority":{"aa":{"build_view":-1},"cc":{"default":3}}}"#),
            ["cc", "bb", "aa"]
        );
        assert_eq!(
            chain_with(
                r#"{"order":["bb"],"priority":{"aa":{"default":100},"cc":{"build_view":8}}}"#
            ),
            ["cc", "aa", "bb"]
        );
    }

    #[test]
    fn a_malformed_order_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        for json in [
            "{ nope",
            r#"{"priority":{"cc":{"build_viw":50}}}"#,
            r#"{"order":["cc","cc"]}"#,
        ] {
            write_order_file(dir.path(), json);
            let mut host = new_host(dir.path(), mixed_view_mods(dir.path()));
            assert_eq!(
                chain_of(&host, Hook::BuildView),
                ["cc", "aa", "bb"],
                "{json}"
            );
            assert_eq!(view_x(&mut host), 204.0);
        }
    }

    #[test]
    fn a_duplicate_id_loads_once_and_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let first = view_mod(dir.path(), "dup", "", &add_x(1.0));
        let mut host = new_host(dir.path(), vec![first.clone(), first]);
        assert_eq!(host.entries().count(), 1);
        assert_eq!(host.load_failures().len(), 1);
        assert_eq!(host.load_failures()[0].id, "dup");
        assert_eq!(view_x(&mut host), 2.0);
    }

    #[test]
    fn unresolved_dependencies_are_load_failures() {
        let dir = tempfile::tempdir().unwrap();
        let broken = Wasm {
            view: Some(SET_VIEW),
            ..Wasm::default()
        };
        let host = new_host(
            dir.path(),
            vec![
                view_mod(
                    dir.path(),
                    "needs_ghost",
                    r#","depends":{"ghost":"*"}"#,
                    TRAP,
                ),
                package(dir.path(), "base", r#""filter_input""#, &broken),
                view_mod(dir.path(), "needs_base", r#","depends":{"base":"*"}"#, TRAP),
                view_mod(dir.path(), "loop_a", r#","depends":{"loop_b":"*"}"#, TRAP),
                view_mod(dir.path(), "loop_b", r#","depends":{"loop_a":"*"}"#, TRAP),
                view_mod(dir.path(), "fine", "", TRAP),
            ],
        );
        assert_eq!(host.entries().count(), 1);
        let error = |id: &str| {
            host.load_failures()
                .iter()
                .find(|failure| failure.id == id)
                .map(|failure| failure.error.clone())
                .unwrap_or_default()
        };
        assert!(error("needs_ghost").contains("ghost"));
        assert!(error("needs_base").contains("failed to load"));
        assert!(error("loop_a").contains("dependency cycle: loop_a -> loop_b -> loop_a"));
        assert_eq!(error("loop_a"), error("loop_b"));
        assert!(!error("base").is_empty());
    }

    const UNLOAD_LOG: [(&str, &str); 1] = [(
        "unload",
        "(call $log (i32.const 2) (i32.const 1088) (i32.const 18))",
    )];

    fn unload_logs(run: impl FnOnce()) -> Vec<String> {
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(captured.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .finish();
        tracing::subscriber::with_default(subscriber, run);
        let output = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        output
            .lines()
            .filter_map(|line| line.split("[mod ").nth(1)?.split(']').next())
            .map(str::to_owned)
            .collect()
    }

    fn logging_mod(dir: &Path, id: &str, extra: &str) -> ModPackage {
        let lifecycle = UNLOAD_LOG.map(|(name, body)| (name, body.to_owned()));
        imports_package(dir, id, extra, &lifecycle)
    }

    #[test]
    fn mods_unload_in_the_reverse_of_the_order_they_start_in() {
        let dir = tempfile::tempdir().unwrap();
        let packages = vec![
            logging_mod(dir.path(), "low", ""),
            logging_mod(dir.path(), "high", r#","priority":{"default":10}"#),
            logging_mod(dir.path(), "mid", r#","priority":{"default":5}"#),
        ];
        let storage = storage_in(dir.path());
        let order = unload_logs(|| {
            let host = ModHost::new(packages, &storage);
            assert_eq!(
                host.lifecycle_order().collect::<Vec<_>>(),
                ["high", "mid", "low"]
            );
        });
        assert_eq!(order, ["low", "mid", "high"]);
    }

    #[test]
    fn disconnect_runs_in_the_reverse_of_the_order_join_does() {
        let dir = tempfile::tempdir().unwrap();
        let call = "(call $log (i32.const 2) (i32.const 1088) (i32.const 18))".to_owned();
        let lifecycle = [("join", call.clone()), ("disconnect", call)];
        let packages = vec![
            imports_package(
                dir.path(),
                "first",
                r#","priority":{"default":1}"#,
                &lifecycle,
            ),
            imports_package(dir.path(), "second", "", &lifecycle),
        ];
        let storage = storage_in(dir.path());
        let mut host = ModHost::new(packages, &storage);
        let joined = unload_logs(|| host.join(&WorldKey::server("example.org")));
        assert_eq!(joined, ["first", "second"]);
        let left = unload_logs(|| host.disconnect());
        assert_eq!(left, ["second", "first"]);
    }

    #[test]
    fn unloading_a_mod_unloads_its_dependents_first_and_leaves_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let packages = vec![
            logging_mod(dir.path(), "lib", ""),
            logging_mod(dir.path(), "app", r#","depends":{"lib":"*"}"#),
            logging_mod(dir.path(), "plugin", r#","depends":{"app":"*"}"#),
            logging_mod(dir.path(), "other", ""),
        ];
        let storage = storage_in(dir.path());
        let mut host = ModHost::new(packages, &storage);
        let mut unloaded = Vec::new();
        let order = unload_logs(|| unloaded = host.unload("lib"));
        assert_eq!(unloaded, ["plugin", "app", "lib"]);
        assert_eq!(order, unloaded);
        assert_eq!(host.entries().count(), 1);
        assert_eq!(host.lifecycle_order().collect::<Vec<_>>(), ["other"]);
        assert!(host.unload("lib").is_empty());
    }

    #[test]
    fn calls_are_timed_per_mod_and_per_hook() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(dir.path(), mixed_view_mods(dir.path()));
        view_x(&mut host);
        view_x(&mut host);
        let view_calls = |id: &str| {
            host.timings()
                .find(|t| t.mod_id == id && t.kind == CallKind::Hook(Hook::BuildView))
                .map(|t| t.stats.calls)
        };
        assert_eq!(view_calls("aa"), Some(2));
        assert_eq!(view_calls("cc"), Some(2));
        let total = host.kind_total(CallKind::Hook(Hook::BuildView));
        assert_eq!(total.calls, 6);
        assert!(total.max <= total.total);
        assert_eq!(host.kind_total(CallKind::Hook(Hook::FilterInput)).calls, 0);
        host.reset_timings();
        assert_eq!(host.timings().count(), 0);
    }

    #[test]
    fn wit_package_matches_the_exports_the_host_looks_up() {
        let mut resolve = wit_parser::Resolve::default();
        let (package, _) = resolve.push_path("wit").unwrap();
        assert_eq!(
            resolve.packages[package].name.to_string(),
            format!("{PACKAGE}@{API_VERSION}")
        );
        let functions = |name: &str| -> Vec<String> {
            let id = resolve.packages[package].interfaces[name];
            resolve.interfaces[id].functions.keys().cloned().collect()
        };
        let lifecycle: Vec<_> = Lifecycle::ALL
            .iter()
            .map(|e| e.export().to_owned())
            .collect();
        assert_eq!(functions("lifecycle"), lifecycle);
        assert_eq!(functions("view"), ["build-view"]);
        assert_eq!(functions("input"), ["filter-input"]);
        assert_eq!(functions("events"), ["on-event"]);
        assert_eq!(functions("log"), ["log"]);
        assert_eq!(
            functions("keybinds"),
            ["held", "just-pressed", "take-clicks"]
        );
        assert_eq!(functions("settings"), ["get"]);
        assert_eq!(functions("player"), ["get"]);
        assert_eq!(
            functions("player-control"),
            ["select-slot", "say", "command"]
        );
        assert_eq!(
            functions("hud-control"),
            ["set-layer-hidden", "layer-hidden"]
        );
        assert_eq!(functions("tooltip-control"), ["add-text"]);
        assert_eq!(functions("text"), ["width"]);
        assert_eq!(functions("hud"), ["draw-hud"]);
        assert_eq!(functions("tooltip"), ["item-tooltip"]);
        assert_eq!(functions("screens"), ["draw-screen", "clicked"]);
        assert_eq!(functions("screen-control"), ["open", "close"]);
        assert_eq!(functions("raw-input"), ["on-raw-input"]);
        assert_eq!(functions("interaction"), ["on-interact"]);
        assert_eq!(functions("chat"), ["on-received", "on-send", "run-command"]);
        assert_eq!(functions("chat-control"), ["register-command", "feedback"]);
        assert_eq!(functions("sound"), ["on-sound"]);
        assert_eq!(
            functions("frames"),
            [
                "on-frame-in",
                "on-frame-out",
                "on-config-frame-in",
                "on-config-frame-out"
            ]
        );
        assert_eq!(
            functions("registry"),
            [
                "bind-block",
                "bind-menu",
                "state-counts",
                "declared-layout",
                "bound-blocks",
                "declare-state-count",
                "bound-state-count",
                "bound-menus",
                "bind-item",
                "bound-items"
            ]
        );
        assert_eq!(functions("block-handler"), ["compute-cache"]);
        assert_eq!(functions("network"), ["server-addresses"]);
        assert_eq!(
            functions("audio-playback"),
            ["open", "set-position", "push", "close"]
        );
        assert_eq!(functions("audio-capture"), ["start", "read", "stop"]);
        assert_eq!(functions("video-capture"), ["start", "read", "stop"]);
        assert_eq!(functions("files-pick"), ["request", "poll"]);
    }

    #[test]
    fn no_interface_reaches_the_account_or_the_session() {
        const FORBIDDEN: [&str; 6] = ["token", "session", "account", "auth", "credential", "uuid"];
        let mut resolve = wit_parser::Resolve::default();
        let (package, _) = resolve.push_path("wit").unwrap();
        let mut names: Vec<String> = Vec::new();
        for (name, &id) in &resolve.packages[package].interfaces {
            names.push(name.clone());
            let interface = &resolve.interfaces[id];
            names.extend(interface.functions.keys().cloned());
            names.extend(interface.types.keys().cloned());
        }
        for name in &names {
            assert!(
                !FORBIDDEN.iter().any(|word| name.contains(word)),
                "{name} names something private"
            );
        }
    }

    #[test]
    fn a_mod_inherits_no_environment_and_no_arguments() {
        let source = include_str!("wasi.rs");
        assert!(!source.contains("inherit_env") && !source.contains("inherit_args"));
        assert!(!source.contains(".env(") && !source.contains(".args("));
    }

    fn app_and_lib(dir: &Path) -> Vec<ModPackage> {
        vec![
            view_mod(dir, "lib", "", &add_x(1.0)),
            view_mod(dir, "app", r#","depends":{"lib":"*"}"#, &add_x(10.0)),
        ]
    }

    fn inactive_ids(host: &ModHost) -> Vec<&str> {
        host.inactive()
            .map(|entry| entry.manifest.id.as_str())
            .collect()
    }

    #[test]
    fn turning_a_mod_off_unloads_its_dependents_and_turning_it_on_brings_them_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(dir.path(), app_and_lib(dir.path()));
        assert_eq!(view_x(&mut host), 12.0);
        host.set_turned_off("lib", true).unwrap();
        assert_eq!(host.unload("lib"), ["app", "lib"]);
        assert_eq!(view_x(&mut host), 1.0);
        assert_eq!(inactive_ids(&host), ["lib", "app"]);
        let state: Vec<_> = host
            .inactive()
            .map(|entry| (entry.turned_off, entry.blocked_by))
            .collect();
        assert_eq!(state, [(true, None), (false, Some("lib"))]);
        assert!(host.load_enabled().is_empty());
        assert_eq!(host.entries().count(), 0);

        let restarted = new_host(dir.path(), app_and_lib(dir.path()));
        assert_eq!(inactive_ids(&restarted), ["lib", "app"]);
        assert!(restarted.load_failures().is_empty());
        drop(restarted);

        host.set_turned_off("lib", false).unwrap();
        assert_eq!(host.load_enabled(), ["lib", "app"]);
        assert_eq!(inactive_ids(&host), Vec::<&str>::new());
        assert_eq!(chain_of(&host, Hook::BuildView), ["lib", "app"]);
        assert_eq!(view_x(&mut host), 12.0);
        assert!(!host.is_turned_off("lib"));
    }

    #[test]
    fn a_mod_that_trapped_loads_again_after_an_unload() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(dir.path(), vec![view_mod(dir.path(), "bad", "", TRAP)]);
        assert_eq!(view_x(&mut host), 1.0);
        assert!(host.entries().all(|entry| entry.disabled.is_some()));
        assert_eq!(host.unload("bad"), ["bad"]);
        assert_eq!(host.load_enabled(), ["bad"]);
        assert!(host.entries().all(|entry| entry.disabled.is_none()));
    }

    #[test]
    fn a_mod_loaded_while_in_a_world_registers_and_joins() {
        let dir = tempfile::tempdir().unwrap();
        let call = "(call $log (i32.const 2) (i32.const 1088) (i32.const 18))".to_owned();
        let lifecycle = [("register", call.clone()), ("join", call)];
        let package = imports_package(dir.path(), "mm", "", &lifecycle);
        let storage = storage_in(dir.path());
        let mut host = ModHost::new(vec![package], &storage);
        host.join(&WorldKey::server("example.org"));
        assert_eq!(host.unload("mm"), ["mm"]);
        let logs = unload_logs(|| {
            assert_eq!(host.load_enabled(), ["mm"]);
        });
        assert_eq!(logs, ["mm", "mm"]);
    }

    #[test]
    fn a_failed_mod_keeps_its_name_version_and_signature_state() {
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm {
            view: Some(SET_VIEW),
            ..Wasm::default()
        };
        let broken = package_with(
            dir.path(),
            "broken",
            r#""filter_input""#,
            r#","name":"Broken Mod""#,
            &wasm,
        );
        let key_id = sign_in_place(
            &broken,
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        );
        let host = new_host(dir.path(), vec![broken]);
        let [failure] = host.load_failures() else {
            panic!("one failure");
        };
        assert_eq!(failure.name.as_deref(), Some("Broken Mod"));
        assert_eq!(failure.version.as_deref(), Some("1.0.0"));
        assert_eq!(
            failure.verification,
            Some(Verification::Untrusted { key_id })
        );
    }

    #[test]
    fn trusting_a_key_saves_it_and_checks_the_mods_signed_by_it_again() {
        const SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
        let dir = tempfile::tempdir().unwrap();
        let wasm = Wasm::default();
        let running = package(dir.path(), "running", "", &wasm);
        let key_id = sign_in_place(&running, SEED);
        let mut host = new_host(dir.path(), vec![running.clone()]);
        let verification = |host: &ModHost| host.entries().next().unwrap().verification.clone();
        assert_eq!(
            verification(&host),
            Verification::Untrusted {
                key_id: key_id.clone()
            }
        );

        assert!(matches!(
            host.trust_key("0000", None),
            Err(TrustError::Unknown(_))
        ));
        host.trust_key(&key_id, Some("Me".to_owned())).unwrap();
        let trusted = Verification::Trusted {
            key_id: key_id.clone(),
            label: Some("Me".to_owned()),
        };
        assert_eq!(verification(&host), trusted);
        assert_eq!(host.trusted_keys().iter().count(), 1);
        assert_eq!(verification(&new_host(dir.path(), vec![running])), trusted);

        assert!(host.untrust_key(&key_id).unwrap());
        assert!(!host.untrust_key(&key_id).unwrap());
        assert_eq!(verification(&host), Verification::Untrusted { key_id });
        assert_eq!(host.trusted_keys().iter().count(), 0);
    }

    #[test]
    fn a_reorder_changes_the_chain_and_is_kept_in_the_order_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(dir.path(), mixed_view_mods(dir.path()));
        let before = chain_of(&host, Hook::BuildView).join(",");
        assert_eq!(before, "cc,aa,bb");
        assert!(
            host.move_in_order(Some(Hook::BuildView), "cc", false)
                .unwrap()
        );
        assert_eq!(chain_of(&host, Hook::BuildView), ["aa", "cc", "bb"]);
        assert!(
            !host
                .move_in_order(Some(Hook::BuildView), "aa", true)
                .unwrap()
        );
        assert!(
            !host
                .move_in_order(Some(Hook::BuildView), "bb", false)
                .unwrap()
        );
        assert!(
            !host
                .move_in_order(Some(Hook::BuildView), "none", true)
                .unwrap()
        );
        assert!(host.order().overrides(Some(Hook::BuildView)));

        let restarted = new_host(dir.path(), mixed_view_mods(dir.path()));
        assert_eq!(chain_of(&restarted, Hook::BuildView), ["aa", "cc", "bb"]);

        host.reset_order(Some(Hook::BuildView)).unwrap();
        assert_eq!(chain_of(&host, Hook::BuildView).join(","), before);
        assert!(!host.order().overrides(Some(Hook::BuildView)));
    }

    #[test]
    fn data_can_be_measured_and_cleared_for_a_mod_that_is_not_running() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![view_mod(dir.path(), "mm", "", &add_x(1.0))],
        );
        let data = dir.path().join("mod-data").join("mm");
        std::fs::write(data.join("save.bin"), [0u8; 100]).unwrap();
        assert_eq!(host.data_size("mm"), Some(100));
        host.unload("mm");
        assert_eq!(host.data_size("mm"), Some(100));
        host.clear_data("mm").unwrap();
        assert_eq!(host.data_size("mm"), Some(0));
        assert_eq!(host.data_size("other"), None);
        assert!(host.clear_data("other").is_err());
    }

    const COMPANION: &str = r#","server":{"requires":true,"namespace":"copperworks"}"#;

    fn companion_mod(dir: &Path, id: &str, extra: &str) -> ModPackage {
        view_mod(dir, id, &format!("{COMPANION}{extra}"), &add_x(1.0))
    }

    fn running(host: &ModHost) -> Vec<&str> {
        host.entries()
            .map(|entry| entry.manifest.id.as_str())
            .collect()
    }

    #[test]
    fn singleplayer_refuses_a_mod_that_needs_a_companion_until_the_connection_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![
                companion_mod(dir.path(), "copperworks", ""),
                view_mod(dir.path(), "qol", "", &add_x(1.0)),
                view_mod(
                    dir.path(),
                    "optional",
                    r#","server":{"requires":false,"namespace":"opt"}"#,
                    &add_x(1.0),
                ),
            ],
        );
        assert_eq!(host.refuse_for_server(true), ["copperworks"]);
        assert_eq!(running(&host), ["optional", "qol"]);
        let (id, reason) = host.refusals().next().unwrap();
        assert_eq!(id, "copperworks");
        assert!(
            reason.contains("copperworks") && reason.contains("singleplayer"),
            "{reason}"
        );
        let inactive: Vec<_> = host
            .inactive()
            .map(|entry| entry.refused.is_some())
            .collect();
        assert_eq!(inactive, [true]);
        assert!(host.load_enabled().is_empty());
        host.end_connection();
        assert_eq!(host.load_enabled(), ["copperworks"]);
        assert_eq!(running(&host).len(), 3);
        assert_eq!(host.refusals().count(), 0);
    }

    #[test]
    fn a_server_without_the_namespace_refuses_the_mod_and_one_with_it_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![
                companion_mod(dir.path(), "copperworks", ""),
                view_mod(
                    dir.path(),
                    "addon",
                    r#","depends":{"copperworks":"*"}"#,
                    &add_x(1.0),
                ),
            ],
        );
        host.server_registered(["other:thing".to_owned()]);
        assert_eq!(host.refuse_for_server(false), ["addon", "copperworks"]);
        let reason = host.refusals().next().unwrap().1;
        assert!(reason.contains("registered no channel"), "{reason}");
        let blocked: Vec<_> = host
            .inactive()
            .map(|entry| (entry.manifest.id.as_str(), entry.blocked_by))
            .collect();
        assert_eq!(
            blocked,
            [("copperworks", None), ("addon", Some("copperworks"))]
        );
        host.end_connection();
        host.load_enabled();
        host.server_registered(["copperworks:anything".to_owned()]);
        assert!(host.refuse_for_server(false).is_empty());
        assert_eq!(running(&host), ["copperworks", "addon"]);
    }

    #[test]
    fn a_mod_with_blocks_and_no_code_is_listed_and_bumps_the_revision_when_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("pipes");
        std::fs::create_dir_all(&root).unwrap();
        let mut package = folder_package(
            root,
            r#"{"schemaVersion":1,"id":"pipes","version":"1.0.0"}"#,
        );
        package.blocks = BlockSet::from_files([("pipe.json", Ok(r#"{"id":"pipe"}"#.to_owned()))]);
        let mut host = new_host(dir.path(), vec![package]);
        assert_eq!(host.enabled_packages().count(), 1);
        assert_eq!(host.data_only_entries().count(), 1);
        assert_eq!(running(&host), Vec::<&str>::new());
        let revision = host.packages_revision();
        host.set_turned_off("pipes", true).unwrap();
        assert_eq!(host.enabled_packages().count(), 0);
        assert_ne!(host.packages_revision(), revision);
    }

    #[test]
    fn announced_channels_follow_register_and_unregister() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![companion_mod(dir.path(), "copperworks", "")],
        );
        host.server_registered(["copperworks:pipes".to_owned(), "x:y".to_owned()]);
        host.server_unregistered(&["copperworks:pipes".to_owned()]);
        assert_eq!(host.refuse_for_server(false), ["copperworks"]);
    }

    #[test]
    fn a_mod_that_needs_no_companion_is_never_refused_and_announces_no_channels() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![view_mod(dir.path(), "qol", "", &add_x(1.0))],
        );
        assert!(host.refuse_for_server(true).is_empty());
        assert!(host.payload_channels().is_empty());
        host.receive_payload("qol:anything", b"x");
        assert!(host.take_payloads().is_empty());
        assert!(!host.mods[0].is_disabled());
    }

    fn set_version(dir: &Path, id: &str, version: &str) {
        let file = dir.join(id).join("pomme.mod.json");
        let json = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            file,
            json.replace(r#""version":"1.0.0""#, &format!(r#""version":"{version}""#)),
        )
        .unwrap();
    }

    fn calls_of(host: &ModHost, id: &str, hook: Hook) -> u64 {
        host.timings()
            .find(|t| t.mod_id == id && t.kind == CallKind::Hook(hook))
            .map_or(0, |t| t.stats.calls)
    }

    #[test]
    fn a_reload_runs_the_new_version_and_keeps_the_chain_and_the_timings() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![
                view_mod(dir.path(), "aa", "", &add_x(1.0)),
                view_mod(dir.path(), "bb", "", &double_x()),
            ],
        );
        assert_eq!(chain_of(&host, Hook::BuildView), ["aa", "bb"]);
        assert_eq!(view_x(&mut host), 4.0);
        view_mod(dir.path(), "aa", "", &add_x(10.0));
        let report = host.reload("aa").unwrap();
        assert_eq!((report.id.as_str(), report.running), ("aa", true));
        assert_eq!(chain_of(&host, Hook::BuildView), ["aa", "bb"]);
        assert_eq!(view_x(&mut host), 22.0);
        assert_eq!(calls_of(&host, "aa", Hook::BuildView), 2);
        assert_eq!(host.reload_error("aa"), None);
    }

    #[test]
    fn a_reload_unloads_the_old_version_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = ModHost::new(
            vec![logging_mod(dir.path(), "solo", "")],
            &storage_in(dir.path()),
        );
        assert_eq!(unload_logs(|| drop(host.reload("solo").unwrap())), ["solo"]);
        assert_eq!(host.entries().count(), 1);
    }

    #[test]
    fn a_new_version_that_traps_in_register_leaves_the_old_one_running() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![view_mod(dir.path(), "aa", "", &add_x(1.0))],
        );
        let broken = Wasm {
            view: Some(SET_VIEW),
            trap_in_lifecycle: Some("register"),
            ..Wasm::default()
        };
        package(dir.path(), "aa", r#""build_view""#, &broken);
        let error = host.reload("aa").unwrap_err();
        assert!(matches!(error, ReloadError::Start(_)), "{error}");
        assert_eq!(host.reload_error("aa"), Some(error.to_string().as_str()));
        assert_eq!(view_x(&mut host), 2.0);
        assert!(!host.mods[0].is_disabled());

        view_mod(dir.path(), "aa", "", &add_x(5.0));
        host.reload("aa").unwrap();
        assert_eq!(host.reload_error("aa"), None);
        assert_eq!(view_x(&mut host), 6.0);
    }

    #[test]
    fn a_new_version_that_does_not_compile_or_registers_an_error_keeps_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![view_mod(dir.path(), "aa", "", &add_x(1.0))],
        );
        std::fs::write(dir.path().join("aa/mod.wasm"), b"not wasm").unwrap();
        assert!(matches!(host.reload("aa"), Err(ReloadError::Compile(_))));
        let refusing = Wasm {
            view: Some(SET_VIEW),
            register_error: Some("boom"),
            ..Wasm::default()
        };
        package(dir.path(), "aa", r#""build_view""#, &refusing);
        let error = host.reload("aa").unwrap_err();
        assert!(error.to_string().contains("boom"), "{error}");
        assert_eq!(view_x(&mut host), 2.0);
    }

    #[test]
    fn a_package_that_changed_its_id_or_is_unknown_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![view_mod(dir.path(), "aa", "", &add_x(1.0))],
        );
        assert!(matches!(host.reload("ghost"), Err(ReloadError::Unknown(_))));
        let file = dir.path().join("aa/pomme.mod.json");
        let json = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, json.replace(r#""id":"aa""#, r#""id":"zz""#)).unwrap();
        assert!(matches!(host.reload("aa"), Err(ReloadError::IdChanged(id)) if id == "zz"));
        assert_eq!(view_x(&mut host), 2.0);
    }

    #[test]
    fn a_new_version_must_keep_the_range_its_dependents_accept() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![
                view_mod(dir.path(), "lib", "", &add_x(1.0)),
                view_mod(
                    dir.path(),
                    "app",
                    r#","depends":{"lib":"1.*"}"#,
                    &add_x(1.0),
                ),
            ],
        );
        set_version(dir.path(), "lib", "2.0.0");
        let error = host.reload("lib").unwrap_err();
        assert!(matches!(error, ReloadError::Requirement(_)), "{error}");
        assert!(error.to_string().contains("app"), "{error}");
        view_mod(dir.path(), "lib", "", &add_x(1.0));
        set_version(dir.path(), "lib", "1.4.0");
        assert!(host.reload("lib").unwrap().running);
        let version = host.entries().find(|e| e.manifest.id == "lib").unwrap();
        assert_eq!(version.manifest.version.to_string(), "1.4.0");
    }

    #[test]
    fn a_new_version_is_checked_against_what_it_depends_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![
                view_mod(dir.path(), "lib", "", &add_x(1.0)),
                view_mod(dir.path(), "app", "", &add_x(1.0)),
            ],
        );
        view_mod(
            dir.path(),
            "app",
            r#","depends":{"ghost":"*"}"#,
            &add_x(1.0),
        );
        assert!(matches!(
            host.reload("app"),
            Err(ReloadError::Requirement(_))
        ));
        let mut ids = running(&host);
        ids.sort_unstable();
        assert_eq!(ids, ["app", "lib"]);
    }

    #[test]
    fn a_reload_reports_what_became_of_each_state_segment() {
        let dir = tempfile::tempdir().unwrap();
        let state = |layout: &str| format!(r#","state":[{{"name":"totals","layout":{layout}}}]"#);
        let mut host = new_host(
            dir.path(),
            vec![view_mod(
                dir.path(),
                "aa",
                &state(r#"[["ticks","u64"]]"#),
                &add_x(1.0),
            )],
        );
        let fingerprint = host.mods[0].package.manifest.state[0].fingerprint();
        let ticks = 7_u64.to_le_bytes().to_vec();
        host.segments
            .write("aa", "totals", &fingerprint, 0, ticks.clone())
            .unwrap();
        let reload = |host: &mut ModHost, extra: &str| {
            view_mod(dir.path(), "aa", extra, &add_x(1.0));
            host.reload("aa").unwrap().segments
        };
        let kept = reload(&mut host, &state(r#"[["ticks","u64"]]"#));
        assert_eq!(kept, [("totals".to_owned(), SegmentChange::Kept)]);
        assert_eq!(host.state_snapshot("aa", "totals"), Some(ticks.clone()));

        let wider = reload(&mut host, &state(r#"[["ticks","u64"],["sum","u64"]]"#));
        assert_eq!(wider, [("totals".to_owned(), SegmentChange::Migrated)]);
        assert_eq!(
            host.state_snapshot("aa", "totals"),
            Some([ticks, 0_u64.to_le_bytes().to_vec()].concat())
        );

        let reset = reload(&mut host, &state(r#"[["other","u8"]]"#));
        assert_eq!(reset, [("totals".to_owned(), SegmentChange::Reset)]);
        assert_eq!(host.state_snapshot("aa", "totals"), Some(vec![0]));

        let removed = reload(&mut host, "");
        assert_eq!(removed, [("totals".to_owned(), SegmentChange::Removed)]);
        assert_eq!(host.state_snapshot("aa", "totals"), None);
    }

    #[test]
    fn a_failed_reload_gives_the_segments_back() {
        let dir = tempfile::tempdir().unwrap();
        let state = r#","state":[{"name":"totals","layout":[["ticks","u64"]]}]"#;
        let mut host = new_host(
            dir.path(),
            vec![view_mod(dir.path(), "aa", state, &add_x(1.0))],
        );
        let fingerprint = host.mods[0].package.manifest.state[0].fingerprint();
        let ticks = 7_u64.to_le_bytes().to_vec();
        host.segments
            .write("aa", "totals", &fingerprint, 0, ticks.clone())
            .unwrap();
        let broken = Wasm {
            view: Some(SET_VIEW),
            trap_in_lifecycle: Some("register"),
            ..Wasm::default()
        };
        package_with(
            dir.path(),
            "aa",
            r#""build_view""#,
            r#","state":[{"name":"totals","layout":[["other","u8"]]}]"#,
            &broken,
        );
        assert!(host.reload("aa").is_err());
        assert_eq!(host.state_snapshot("aa", "totals"), Some(ticks));
    }

    #[test]
    fn a_mod_that_failed_to_load_starts_after_a_reload_of_a_fixed_package() {
        let dir = tempfile::tempdir().unwrap();
        let hollow = Wasm::default();
        let mut host = new_host(
            dir.path(),
            vec![package(dir.path(), "aa", r#""build_view""#, &hollow)],
        );
        assert_eq!(host.load_failures().len(), 1);
        assert!(!host.wants(Hook::BuildView));
        view_mod(dir.path(), "aa", "", &add_x(1.0));
        let report = host.reload("aa").unwrap();
        assert!(report.running);
        assert!(host.load_failures().is_empty());
        assert_eq!(view_x(&mut host), 2.0);
    }

    #[test]
    fn a_mod_that_is_turned_off_is_checked_and_kept_for_its_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![view_mod(dir.path(), "aa", "", &add_x(1.0))],
        );
        host.set_turned_off("aa", true).unwrap();
        host.unload("aa");
        view_mod(dir.path(), "aa", "", &add_x(10.0));
        let report = host.reload("aa").unwrap();
        assert!(!report.running);
        assert_eq!(host.entries().count(), 0);
        host.set_turned_off("aa", false).unwrap();
        assert_eq!(host.load_enabled(), ["aa"]);
        assert_eq!(view_x(&mut host), 11.0);
    }

    #[test]
    fn a_reload_of_a_mod_mid_connection_keeps_the_announced_channels() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(
            dir.path(),
            vec![companion_mod(dir.path(), "copperworks", "")],
        );
        host.connection_started();
        host.server_registered(["copperworks:pipes".to_owned()]);
        companion_mod(dir.path(), "copperworks", "");
        host.reload("copperworks").unwrap();
        assert!(host.refuse_for_server(false).is_empty());
        assert_eq!(running(&host), ["copperworks"]);
    }

    #[test]
    fn mods_at_names_the_mods_whose_package_changed() {
        let dir = tempfile::tempdir().unwrap();
        let host = new_host(
            dir.path(),
            vec![
                view_mod(dir.path(), "aa", "", &add_x(1.0)),
                view_mod(dir.path(), "bb", "", &add_x(1.0)),
            ],
        );
        assert_eq!(host.mods_at(&[dir.path().join("bb")]), ["bb"]);
        assert_eq!(
            host.mods_at(&[dir.path().join("bb"), dir.path().join("aa")]),
            ["aa", "bb"]
        );
        assert!(host.mods_at(&[dir.path().join("zz")]).is_empty());
    }

    #[test]
    fn refused_content_is_listed_until_the_connection_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = new_host(dir.path(), Vec::new());
        host.refuse_content("gems", "Mod gems cannot use its item gems:ruby".to_owned());
        assert_eq!(
            host.refusals().collect::<Vec<_>>(),
            [("gems", "Mod gems cannot use its item gems:ruby")]
        );
        assert!(host.take_item_bindings().is_empty());
    }
}
