//! Worker instances: a mod's component instantiated again on its own thread,
//! with its own store, memory and budget, talking to the main instance and to
//! its sibling workers by messages.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wasmtime::component::{ComponentType, InstancePre, Lift, Linker, Lower};
use wasmtime::{Engine, Store, StoreContextMut, StoreLimitsBuilder};

use crate::capabilities::ModCaps;
use crate::chat::ChatControl;
use crate::devices::{Playback, SharedDevices};
use crate::frames::{Direction, FrameCall, FrameTarget, FrameVerdict};
use crate::gate::ModGate;
use crate::host::{
    Budgets, MEMORY_LIMIT_BYTES, ModState, SharedBudgets, interface, interface_export, typed_export,
};
use crate::imports::ModKeys;
use crate::manifest::{FRAMES_INSTANCE, MAIN_INSTANCE};
use crate::overlay_control::OverlayControl;
use crate::payload::ModPayloads;
use crate::player_control::PlayerControl;
use crate::registry::ModBindings;
use crate::screen_ui::ScreenControl;
use crate::segments::{Readable, Segments};
use crate::settings::{ModSettings, SettingDecl};
use crate::storage::Quota;
use crate::text::TextMetrics;
use crate::timing::{CallKind, CallStats, Timings};
use crate::wasi::{ModWasi, Mounts};

/// The most a message may carry.
pub const MAX_MESSAGE_BYTES: usize = 1 << 20;
const QUEUE_MESSAGES: usize = 256;
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(60);
const MAIN_INBOX_BYTES: usize = 4 << 20;

#[derive(ComponentType, Lift, Lower, Debug, Clone, Copy, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
pub(crate) enum WorkerError {
    #[component(name = "unknown-target")]
    UnknownTarget,
    #[component(name = "too-large")]
    TooLarge,
    #[component(name = "full")]
    Full,
    #[component(name = "stopped")]
    Stopped,
}

pub(crate) struct Message {
    pub(crate) from: String,
    pub(crate) data: Vec<u8>,
}

pub(crate) enum Command {
    Message(Message),
    Settings,
    World(Option<PathBuf>),
    Frame(FrameCall),
    Stop,
}

#[derive(Default)]
struct Inbox {
    queue: VecDeque<Message>,
    bytes: usize,
}

/// Where a mod's messages go: the main instance's inbox and one queue per
/// worker.
pub(crate) struct Peers {
    inbox: Mutex<Inbox>,
    workers: HashMap<String, SyncSender<Command>>,
}

impl Peers {
    fn post(&self, from: &str, target: &str, data: Vec<u8>) -> Result<(), WorkerError> {
        if data.len() > MAX_MESSAGE_BYTES {
            return Err(WorkerError::TooLarge);
        }
        let message = Message {
            from: from.to_owned(),
            data,
        };
        if target == MAIN_INSTANCE {
            let mut inbox = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
            if inbox.queue.len() >= QUEUE_MESSAGES
                || inbox.bytes.saturating_add(message.data.len()) > MAIN_INBOX_BYTES
            {
                return Err(WorkerError::Full);
            }
            inbox.bytes += message.data.len();
            inbox.queue.push_back(message);
            return Ok(());
        }
        let queue = self.workers.get(target).ok_or(WorkerError::UnknownTarget)?;
        queue
            .try_send(Command::Message(message))
            .map_err(|error| match error {
                TrySendError::Full(_) => WorkerError::Full,
                TrySendError::Disconnected(_) => WorkerError::Stopped,
            })
    }

    pub(crate) fn take_inbox(&self, limit: usize) -> Vec<Message> {
        let mut inbox = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        let count = limit.min(inbox.queue.len());
        let taken: Vec<Message> = inbox.queue.drain(..count).collect();
        inbox.bytes -= taken
            .iter()
            .map(|message| message.data.len())
            .sum::<usize>();
        taken
    }
}

/// What an instance knows of its siblings.
#[derive(Clone)]
pub(crate) struct WorkerLink {
    name: String,
    peers: Arc<Peers>,
}

impl WorkerLink {
    pub(crate) fn of(name: &str, peers: &Arc<Peers>) -> Self {
        Self {
            name: name.to_owned(),
            peers: Arc::clone(peers),
        }
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut worker = linker.instance(&interface("worker"))?;
    worker.func_wrap("name", |store: StoreContextMut<'_, ModState>, (): ()| {
        Ok((store.data().worker.name.clone(),))
    })?;
    worker.func_wrap(
        "post",
        |store: StoreContextMut<'_, ModState>, (target, data): (String, Vec<u8>)| {
            let link = &store.data().worker;
            Ok((link.peers.post(&link.name, &target, data),))
        },
    )?;
    Ok(())
}

/// What a worker needs to build its own state, which cannot move between
/// threads.
#[derive(Clone)]
pub(crate) struct WorkerSeed {
    pub(crate) id: String,
    pub(crate) display_name: String,
    pub(crate) gate: ModGate,
    pub(crate) devices: SharedDevices,
    pub(crate) playback: Playback,
    pub(crate) quota: Arc<Quota>,
    pub(crate) data: PathBuf,
    pub(crate) package: PathBuf,
    pub(crate) staging: PathBuf,
    pub(crate) world: Option<PathBuf>,
    pub(crate) settings: (Vec<SettingDecl>, PathBuf),
    pub(crate) segments: Arc<Segments>,
    pub(crate) text: Arc<TextMetrics>,
    pub(crate) readable: Readable,
    pub(crate) keybinds: Vec<String>,
    pub(crate) bindings: ModBindings,
}

impl WorkerSeed {
    fn build(&self, link: WorkerLink) -> wasmtime::Result<ModState> {
        let mounts = Mounts {
            id: self.id.clone(),
            data: self.data.clone(),
            package: self.package.clone(),
            world: self.world.clone(),
            picks: 0,
            staging: self.staging.clone(),
            gate: self.gate.clone(),
        };
        let wasi = ModWasi::new(mounts.build()?, Arc::clone(&self.quota));
        let mut keys = ModKeys::default();
        for keybind in &self.keybinds {
            keys.declare(keybind);
        }
        Ok(ModState {
            limits: StoreLimitsBuilder::new()
                .memory_size(MEMORY_LIMIT_BYTES)
                .trap_on_grow_failure(true)
                .build(),
            wasi,
            id: self.id.clone(),
            keys,
            settings: self.settings(),
            log_lines_left: 0,
            player: None,
            caps: ModCaps::new(
                self.gate.clone(),
                self.devices.clone(),
                self.playback.clone(),
                &self.id,
                &self.display_name,
            ),
            mounts,
            payloads: ModPayloads::default(),
            bindings: self.bindings.clone(),
            screens: ScreenControl::default(),
            chat: ChatControl::default(),
            segments: Arc::clone(&self.segments),
            readable: self.readable.clone(),
            worker: link,
            text: Arc::clone(&self.text),
            actions: PlayerControl::default(),
            overlay: OverlayControl::default(),
        })
    }

    fn settings(&self) -> ModSettings {
        ModSettings::load(&self.settings.0, self.settings.1.clone())
    }
}

struct Running {
    name: String,
    commands: SyncSender<Command>,
    thread: Option<JoinHandle<()>>,
}

/// The worker instances of one mod; dropping it stops them.
pub(crate) struct WorkerSet {
    running: Vec<Running>,
    stop: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
    timings: Arc<Mutex<Timings>>,
}

pub(crate) struct WorkerEnv<'a> {
    pub(crate) engine: &'a Engine,
    pub(crate) pre: &'a InstancePre<ModState>,
    pub(crate) budgets: &'a SharedBudgets,
    pub(crate) seed: &'a WorkerSeed,
}

pub(crate) type Queues = Vec<(String, Receiver<Command>)>;

impl WorkerSet {
    /// Makes the queues of the workers a mod declares, for its main instance
    /// to be linked to.
    pub(crate) fn channels(names: &[String]) -> (Arc<Peers>, Queues) {
        let mut workers = HashMap::new();
        let mut receivers = Vec::new();
        for name in names {
            let (tx, rx) = sync_channel(QUEUE_MESSAGES);
            workers.insert(name.clone(), tx);
            receivers.push((name.clone(), rx));
        }
        let peers = Arc::new(Peers {
            inbox: Mutex::default(),
            workers,
        });
        (peers, receivers)
    }

    pub(crate) fn start(env: &WorkerEnv<'_>, peers: &Arc<Peers>, receivers: Queues) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let failure = Arc::new(Mutex::new(None));
        let timings = Arc::new(Mutex::new(Timings::default()));
        let running = receivers
            .into_iter()
            .map(|(name, commands)| {
                let sender = peers.workers.get(&name).cloned();
                let job = Job {
                    name: name.clone(),
                    engine: env.engine.clone(),
                    pre: env.pre.clone(),
                    budgets: Arc::clone(env.budgets),
                    seed: env.seed.clone(),
                    link: WorkerLink::of(&name, peers),
                    stop: Arc::clone(&stop),
                    failure: Arc::clone(&failure),
                    timings: Arc::clone(&timings),
                };
                let thread = std::thread::Builder::new()
                    .name(format!("mod-{}-{name}", env.seed.id))
                    .spawn(move || job.run(&commands))
                    .map_err(|error| tracing::warn!("Could not start worker {name}: {error}"))
                    .ok();
                (name, sender, thread)
            })
            .filter_map(|(name, sender, thread)| {
                Some(Running {
                    name,
                    commands: sender?,
                    thread,
                })
            })
            .collect();
        Self {
            running,
            stop,
            failure,
            timings,
        }
    }

    /// Where the connection sends the frames the mod's hooks see.
    pub(crate) fn frame_target(&self, mod_id: &str) -> Option<FrameTarget> {
        self.running
            .iter()
            .find(|worker| worker.name == FRAMES_INSTANCE)
            .map(|worker| FrameTarget::new(mod_id.to_owned(), worker.commands.clone()))
    }

    pub(crate) fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn timings(&self) -> Vec<(CallKind, CallStats)> {
        self.timings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .copied()
            .collect()
    }

    pub(crate) fn clear_timings(&self) {
        self.timings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub(crate) fn settings_changed(&self) {
        self.broadcast(|| Command::Settings);
    }

    pub(crate) fn world_changed(&self, world: Option<&PathBuf>) {
        self.broadcast(|| Command::World(world.cloned()));
    }

    fn broadcast(&self, command: impl Fn() -> Command) {
        for worker in &self.running {
            if let Err(TrySendError::Full(_)) = worker.commands.try_send(command()) {
                tracing::warn!("Worker {} is behind, skipping an update", worker.name);
            }
        }
    }
}

impl Drop for WorkerSet {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for worker in &self.running {
            let _ = worker.commands.try_send(Command::Stop);
        }
        for worker in &mut self.running {
            if let Some(thread) = worker.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

struct Job {
    name: String,
    engine: Engine,
    pre: InstancePre<ModState>,
    budgets: SharedBudgets,
    seed: WorkerSeed,
    link: WorkerLink,
    stop: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
    timings: Arc<Mutex<Timings>>,
}

impl Job {
    /// Serves the queue, and starts the instance again after a failure: the
    /// message it died on is lost, the mod is only given up on when the worker
    /// keeps failing.
    fn run(self, commands: &Receiver<Command>) {
        let mut failures: Vec<Instant> = Vec::new();
        while let Err(error) = self.serve(commands) {
            if self.stop.load(Ordering::SeqCst) {
                return;
            }
            let now = Instant::now();
            failures.retain(|at| now.duration_since(*at) < RESTART_WINDOW);
            failures.push(now);
            if failures.len() > MAX_RESTARTS {
                tracing::warn!(
                    "Worker {} of mod {} stopped: {error}",
                    self.name,
                    self.seed.id
                );
                *self.failure.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(format!("worker {:?}: {error}", self.name));
                return;
            }
            tracing::warn!(
                "Worker {} of mod {} failed and starts again: {error}",
                self.name,
                self.seed.id
            );
        }
    }

    fn serve(&self, commands: &Receiver<Command>) -> wasmtime::Result<()> {
        let mut store = Store::new(&self.engine, self.seed.build(self.link.clone())?);
        store.limiter(|state| &mut state.limits);
        Budgets::current(&self.budgets, CallKind::Worker).arm(&mut store)?;
        let instance = self.pre.instantiate(&mut store)?;
        let handler = interface_export(&instance, &mut store, "worker-handler")
            .ok_or_else(|| wasmtime::format_err!("missing export worker-handler"))?;
        let on_message =
            typed_export::<(String, Vec<u8>), ()>(&instance, &mut store, &handler, "on-message")?;
        let frames = (self.name == FRAMES_INSTANCE)
            .then(|| {
                let iface = interface_export(&instance, &mut store, "frames")
                    .ok_or_else(|| wasmtime::format_err!("missing export frames"))?;
                Ok::<_, wasmtime::Error>([
                    typed_export::<(Vec<u8>,), (FrameVerdict,)>(
                        &instance,
                        &mut store,
                        &iface,
                        "on-frame-in",
                    )?,
                    typed_export::<(Vec<u8>,), (FrameVerdict,)>(
                        &instance,
                        &mut store,
                        &iface,
                        "on-frame-out",
                    )?,
                ])
            })
            .transpose()?;
        loop {
            let command = match commands.try_recv() {
                Ok(command) => command,
                Err(TryRecvError::Empty) => match commands.recv() {
                    Ok(command) => command,
                    Err(_) => return Ok(()),
                },
                Err(TryRecvError::Disconnected) => return Ok(()),
            };
            if self.stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            match command {
                Command::Stop => return Ok(()),
                Command::Settings => store.data_mut().settings = self.seed.settings(),
                Command::World(world) => {
                    let state = store.data_mut();
                    state.mounts.world = world;
                    state.remount()?;
                }
                Command::Frame(call) => {
                    let Some(funcs) = &frames else {
                        continue;
                    };
                    let func = match call.direction {
                        Direction::In => &funcs[0],
                        Direction::Out => &funcs[1],
                    };
                    let kind = CallKind::Hook(call.direction.hook());
                    Budgets::current(&self.budgets, kind).arm(&mut store)?;
                    store.data_mut().reset_log_budget();
                    let started = Instant::now();
                    let (verdict,) = func.call(&mut store, (call.frame,))?;
                    self.timings
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .record(kind, started.elapsed());
                    let _ = call.reply.send(verdict);
                }
                Command::Message(message) => {
                    Budgets::current(&self.budgets, CallKind::Worker).arm(&mut store)?;
                    store.data_mut().reset_log_budget();
                    let started = Instant::now();
                    on_message.call(&mut store, (message.from, message.data))?;
                    self.timings
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .record(CallKind::Worker, started.elapsed());
                }
            }
        }
    }
}
