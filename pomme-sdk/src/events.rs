//! A Fabric-style event layer: listeners are registered on events from
//! `#[lifecycle(register)]`, and run in phase order when the host calls the
//! mod.

use std::cell::{Cell, RefCell};

use crate::bindings::exports::pomme::mods::events as wire;
use crate::bindings::exports::pomme::mods::events::{Event as WireEvent, EventCall};
use crate::convert::Cross;
use crate::screens::{ScreenFrame, ScreenUi};
use crate::{ActionResult, Identifier, InputFrame, RenderView, error};

mirror! {
    wire::ChatMessage =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct ChatMessage {
        pub text: String,
        pub sender: Option<String>,
    }
}

mirror! {
    wire::BlockChange =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct BlockChange {
        pub x: i32,
        pub y: i32,
        pub z: i32,
        pub block: String,
    }
}

mirror! {
    wire::EntitySpawn =>
    #[derive(Debug, Clone, PartialEq)]
    pub struct EntitySpawn {
        pub id: i32,
        pub kind: String,
        pub x: f64,
        pub y: f64,
        pub z: f64,
    }
}

mirror! {
    wire::PlayerHealth =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct PlayerHealth {
        pub health: f32,
        pub food: u32,
        pub saturation: f32,
    }
}

mirror! {
    wire::PlayerExperience =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct PlayerExperience {
        pub progress: f32,
        pub level: i32,
    }
}

/// The phase of a listener registered without one.
pub const DEFAULT_PHASE: Identifier = Identifier::new("pomme", "default");

pub(crate) const HOOK_EVENTS: &str = "events";
const HOOK_BUILD_VIEW: &str = "build_view";
const HOOK_FILTER_INPUT: &str = "filter_input";
const HOOK_DRAW_HUD: &str = "draw_hud";
const HOOK_ITEM_TOOLTIP: &str = "item_tooltip";
const HOOK_SCREENS: &str = "screens";
pub(crate) const HOOK_RAW_INPUT: &str = "raw_input";
pub(crate) const HOOK_INTERACTION: &str = "interaction";
pub(crate) const HOOK_CHAT: &str = "chat";
pub(crate) const HOOK_SOUND: &str = "sound";
const HOOK_FRAMES_IN: &str = "frames_in";
const HOOK_FRAMES_OUT: &str = "frames_out";

/// The hooks the host calls a mod for: each needs a handler or a listener.
const HANDLED_HOOKS: [&str; 12] = [
    HOOK_FRAMES_IN,
    HOOK_FRAMES_OUT,
    HOOK_EVENTS,
    HOOK_BUILD_VIEW,
    HOOK_FILTER_INPUT,
    HOOK_DRAW_HUD,
    HOOK_ITEM_TOOLTIP,
    HOOK_SCREENS,
    HOOK_RAW_INPUT,
    HOOK_INTERACTION,
    HOOK_CHAT,
    HOOK_SOUND,
];

/// What `register` returns, to take the listener out again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListenerId(u32);

impl ListenerId {
    /// The id of a registration that was refused.
    pub const NONE: Self = Self(u32::MAX);
}

struct Entry<L> {
    id: ListenerId,
    phase: Identifier,
    listener: L,
    removed: Cell<bool>,
}

/// The listeners of one event, in the order they run: by phase, then by
/// registration.
pub struct Registry<L> {
    entries: Vec<Entry<L>>,
    orderings: Vec<(Identifier, Identifier)>,
    order: Vec<usize>,
    next_id: u32,
}

impl<L> Registry<L> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            orderings: Vec::new(),
            order: Vec::new(),
            next_id: 0,
        }
    }

    pub(crate) fn add(&mut self, phase: Identifier, listener: L) -> ListenerId {
        self.entries.retain(|entry| !entry.removed.get());
        let id = ListenerId(self.next_id);
        self.next_id += 1;
        self.entries.push(Entry {
            id,
            phase,
            listener,
            removed: Cell::new(false),
        });
        self.reorder();
        id
    }

    /// Stops a listener from running again, also while the event runs.
    pub(crate) fn remove(&self, id: ListenerId) -> bool {
        self.entries
            .iter()
            .find(|entry| entry.id == id && !entry.removed.get())
            .is_some_and(|entry| {
                entry.removed.set(true);
                true
            })
    }

    /// Makes the listeners of `first` run before those of `second`. Refused
    /// when it would make the phases wait on each other.
    pub(crate) fn add_ordering(
        &mut self,
        first: Identifier,
        second: Identifier,
    ) -> Result<(), String> {
        if first == second || self.runs_before(second, first) {
            return Err(format!(
                "phase ordering {first} before {second} contradicts an earlier one"
            ));
        }
        self.orderings.push((first, second));
        self.reorder();
        Ok(())
    }

    fn runs_before(&self, first: Identifier, second: Identifier) -> bool {
        let mut pending = vec![first];
        let mut seen = Vec::new();
        while let Some(phase) = pending.pop() {
            if phase == second {
                return true;
            }
            if seen.contains(&phase) {
                continue;
            }
            seen.push(phase);
            pending.extend(
                self.orderings
                    .iter()
                    .filter(|(before, _)| *before == phase)
                    .map(|(_, after)| *after),
            );
        }
        false
    }

    fn phases(&self) -> Vec<Identifier> {
        let mut phases: Vec<Identifier> = Vec::new();
        let named = self.entries.iter().map(|entry| entry.phase).chain(
            self.orderings
                .iter()
                .flat_map(|(first, second)| [*first, *second]),
        );
        for phase in named {
            if !phases.contains(&phase) {
                phases.push(phase);
            }
        }
        phases
    }

    fn reorder(&mut self) {
        let mut remaining = self.phases();
        let mut ranked = Vec::with_capacity(remaining.len());
        while !remaining.is_empty() {
            let next = remaining
                .iter()
                .position(|phase| {
                    !self
                        .orderings
                        .iter()
                        .any(|(first, second)| second == phase && remaining.contains(first))
                })
                .unwrap_or(0);
            ranked.push(remaining.remove(next));
        }
        let rank = |entry: &Entry<L>| ranked.iter().position(|phase| *phase == entry.phase);
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_by_key(|index| (rank(&self.entries[*index]), *index));
        self.order = order;
    }

    pub(crate) fn listeners(&self) -> impl Iterator<Item = &L> {
        self.order
            .iter()
            .map(|index| &self.entries[*index])
            .filter(|entry| !entry.removed.get())
            .map(|entry| &entry.listener)
    }
}

impl<L> Default for Registry<L> {
    fn default() -> Self {
        Self::new()
    }
}

/// What registration checks against the manifest, and what it found wrong.
pub struct Registration {
    mod_id: &'static str,
    hooks: &'static [&'static str],
    keybinds: &'static [&'static str],
    handled: Vec<&'static str>,
    errors: Vec<String>,
    finished: bool,
}

impl Registration {
    #[must_use]
    pub const fn new(
        mod_id: &'static str,
        hooks: &'static [&'static str],
        keybinds: &'static [&'static str],
    ) -> Self {
        Self {
            mod_id,
            hooks,
            keybinds,
            handled: Vec::new(),
            errors: Vec::new(),
            finished: false,
        }
    }

    fn fail(&mut self, message: String) {
        if self.finished {
            error(&message);
        } else {
            self.errors.push(message);
        }
    }

    fn declares(&self, hook: &str) -> bool {
        self.hooks.contains(&hook)
    }

    /// Whether a listener on `event`, which the host calls for `hook`, may be
    /// added; `None` for events the host always sends.
    fn allow_listener(&mut self, event: &str, hook: Option<&'static str>) -> bool {
        let Some(hook) = hook else {
            return true;
        };
        if !self.declares(hook) {
            self.fail(format!(
                "registers {event} but pomme.mod.json does not declare the hook \"{hook}\""
            ));
            return false;
        }
        self.note_handler(hook);
        true
    }

    fn note_handler(&mut self, hook: &'static str) {
        if !self.handled.contains(&hook) {
            self.handled.push(hook);
        }
    }

    fn check_namespace(&mut self, id: Identifier) {
        if id.namespace != self.mod_id {
            self.fail(format!(
                "uses the id {id} of another mod, ids of this mod start with {}:",
                self.mod_id
            ));
        }
    }

    fn check_key(&mut self, key: Identifier) {
        if key.namespace != self.mod_id {
            self.fail(format!(
                "registers the key mapping {key} of another mod, ids of this mod start with {}:",
                self.mod_id
            ));
        } else if !self.keybinds.contains(&key.path) {
            self.fail(format!(
                "registers the key mapping {key} but pomme.mod.json declares no keybind {:?}",
                key.path
            ));
        }
    }

    fn finish(&mut self, own: Result<(), String>) -> Result<(), String> {
        for hook in HANDLED_HOOKS {
            if self.declares(hook) && !self.handled.contains(&hook) {
                self.errors.push(format!(
                    "pomme.mod.json declares the hook \"{hook}\" but the mod registers no handler for it"
                ));
            }
        }
        self.finished = true;
        own?;
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.join("; "))
        }
    }
}

thread_local! {
    static REGISTRATION: RefCell<Registration> = const {
        RefCell::new(Registration::new("", &[], &[]))
    };
}

fn registration<R>(f: impl FnOnce(&mut Registration) -> R) -> R {
    REGISTRATION.with_borrow_mut(f)
}

pub(crate) fn begin(
    mod_id: &'static str,
    hooks: &'static [&'static str],
    keybinds: &'static [&'static str],
) {
    registration(|state| *state = Registration::new(mod_id, hooks, keybinds));
}

pub(crate) fn note_handler(hook: &'static str) {
    registration(|state| state.note_handler(hook));
}

pub(crate) fn finish(own: Result<(), String>) -> Result<(), String> {
    registration(|state| state.finish(own))
}

pub(crate) fn allow_listener(event: &str, hook: Option<&'static str>) -> bool {
    registration(|state| state.allow_listener(event, hook))
}

pub(crate) fn fail(message: String) {
    registration(|state| state.fail(message));
}

pub(crate) fn check_namespace(id: Identifier) {
    registration(|state| state.check_namespace(id));
}

pub(crate) fn check_key(key: Identifier) {
    registration(|state| state.check_key(key));
}

macro_rules! event {
    (
        $(#[$meta:meta])*
        $group:ident::$accessor:ident -> $name:ident, $hook:expr, ($($arg:ident: $ty:ty),*)
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy)]
        pub struct $name;

        impl $group {
            #[must_use]
            pub fn $accessor() -> $name {
                $name
            }
        }

        impl $name {
            fn slot<R>(f: impl FnOnce(&RefCell<Registry<Box<dyn Fn($($ty),*)>>>) -> R) -> R {
                thread_local! {
                    static SLOT: RefCell<Registry<Box<dyn Fn($($ty),*)>>> =
                        const { RefCell::new(Registry::new()) };
                }
                SLOT.with(f)
            }

            pub fn register(self, listener: impl Fn($($ty),*) + 'static) -> ListenerId {
                self.register_phase(DEFAULT_PHASE, listener)
            }

            pub fn register_phase(
                self,
                phase: Identifier,
                listener: impl Fn($($ty),*) + 'static,
            ) -> ListenerId {
                if !allow_listener(stringify!($name), $hook) {
                    return ListenerId::NONE;
                }
                let added = Self::slot(|slot| {
                    slot.try_borrow_mut()
                        .map(|mut registry| registry.add(phase, Box::new(listener)))
                        .ok()
                });
                added.unwrap_or_else(|| {
                    registration(|state| {
                        state.fail(format!("registers {} while it runs", stringify!($name)));
                    });
                    ListenerId::NONE
                })
            }

            /// Takes a listener out again, even from inside the event.
            pub fn unregister(self, id: ListenerId) -> bool {
                Self::slot(|slot| slot.borrow().remove(id))
            }

            /// Runs the listeners of `first` before those of `second`.
            pub fn add_phase_ordering(self, first: Identifier, second: Identifier) {
                let ordered = Self::slot(|slot| {
                    slot.try_borrow_mut()
                        .map_err(|_| format!("orders the phases of {} while it runs", stringify!($name)))
                        .and_then(|mut registry| registry.add_ordering(first, second))
                });
                if let Err(message) = ordered {
                    registration(|state| state.fail(message));
                }
            }

            #[doc(hidden)]
            pub fn invoke(self, $($arg: $ty),*) {
                Self::slot(|slot| {
                    for listener in slot.borrow().listeners() {
                        listener($($arg),*);
                    }
                });
            }
        }
    };
}

/// How the answers of the listeners of one mod add up: the first one that is
/// not neutral stops the rest.
pub(crate) trait Chained {
    fn neutral() -> Self;

    fn stops(&self) -> bool;
}

impl Chained for ActionResult {
    fn neutral() -> Self {
        Self::Pass
    }

    fn stops(&self) -> bool {
        self.is_cancel()
    }
}

impl Chained for bool {
    fn neutral() -> Self {
        true
    }

    fn stops(&self) -> bool {
        !*self
    }
}

impl Chained for () {
    fn neutral() -> Self {}

    fn stops(&self) -> bool {
        false
    }
}

/// An event the host lets the mod cancel or change. Its listeners run in
/// phase order and the first that cancels stops the others of this mod; the
/// listeners of `register_cancelled` run instead when an earlier mod already
/// cancelled the event, with that mod's id.
macro_rules! cancellable {
    (
        $(#[$meta:meta])*
        $group:ident::$accessor:ident -> $name:ident, $hook:expr,
        ($($arg:ident: $ty:ty),*) -> $ret:ty, observed ($($oarg:ident: $oty:ty),*)
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy)]
        pub struct $name;

        impl $group {
            #[must_use]
            pub fn $accessor() -> $name {
                $name
            }
        }

        impl $name {
            fn slot<R>(
                f: impl FnOnce(
                    &::std::cell::RefCell<$crate::events::Registry<Box<dyn Fn($($ty),*) -> $ret>>>,
                ) -> R,
            ) -> R {
                thread_local! {
                    static SLOT: ::std::cell::RefCell<$crate::events::Registry<Box<dyn Fn($($ty),*) -> $ret>>> =
                        const { ::std::cell::RefCell::new($crate::events::Registry::new()) };
                }
                SLOT.with(f)
            }

            fn observers<R>(
                f: impl FnOnce(
                    &::std::cell::RefCell<$crate::events::Registry<Box<dyn Fn($($oty,)* &str)>>>,
                ) -> R,
            ) -> R {
                thread_local! {
                    static OBSERVERS: ::std::cell::RefCell<$crate::events::Registry<Box<dyn Fn($($oty,)* &str)>>> =
                        const { ::std::cell::RefCell::new($crate::events::Registry::new()) };
                }
                OBSERVERS.with(f)
            }

            pub fn register(
                self,
                listener: impl Fn($($ty),*) -> $ret + 'static,
            ) -> $crate::events::ListenerId {
                self.register_phase($crate::events::DEFAULT_PHASE, listener)
            }

            pub fn register_phase(
                self,
                phase: $crate::Identifier,
                listener: impl Fn($($ty),*) -> $ret + 'static,
            ) -> $crate::events::ListenerId {
                if !$crate::events::allow_listener(stringify!($name), $hook) {
                    return $crate::events::ListenerId::NONE;
                }
                let added = Self::slot(|slot| {
                    slot.try_borrow_mut()
                        .map(|mut registry| registry.add(phase, Box::new(listener)))
                        .ok()
                });
                added.unwrap_or_else(|| {
                    $crate::events::fail(format!("registers {} while it runs", stringify!($name)));
                    $crate::events::ListenerId::NONE
                })
            }

            /// Takes a listener out again, even from inside the event.
            pub fn unregister(self, id: $crate::events::ListenerId) -> bool {
                Self::slot(|slot| slot.borrow().remove(id))
            }

            /// Runs the listeners of `first` before those of `second`.
            pub fn add_phase_ordering(self, first: $crate::Identifier, second: $crate::Identifier) {
                let ordered = Self::slot(|slot| {
                    slot.try_borrow_mut()
                        .map_err(|_| format!("orders the phases of {} while it runs", stringify!($name)))
                        .and_then(|mut registry| registry.add_ordering(first, second))
                });
                if let Err(message) = ordered {
                    $crate::events::fail(message);
                }
            }

            /// Runs `listener` instead of the others when a mod before this
            /// one cancelled the event; it gets that mod's id and cannot
            /// change the outcome.
            pub fn register_cancelled(
                self,
                listener: impl Fn($($oty,)* &str) + 'static,
            ) -> $crate::events::ListenerId {
                if !$crate::events::allow_listener(stringify!($name), $hook) {
                    return $crate::events::ListenerId::NONE;
                }
                let added = Self::observers(|slot| {
                    slot.try_borrow_mut()
                        .map(|mut registry| {
                            registry.add($crate::events::DEFAULT_PHASE, Box::new(listener))
                        })
                        .ok()
                });
                added.unwrap_or_else(|| {
                    $crate::events::fail(format!("registers {} while it runs", stringify!($name)));
                    $crate::events::ListenerId::NONE
                })
            }

            /// Takes a `register_cancelled` listener out again.
            pub fn unregister_cancelled(self, id: $crate::events::ListenerId) -> bool {
                Self::observers(|slot| slot.borrow().remove(id))
            }

            #[doc(hidden)]
            pub fn invoke(self, $($arg: $ty),*) -> $ret {
                Self::slot(|slot| {
                    let mut answer = <$ret as $crate::events::Chained>::neutral();
                    for listener in slot.borrow().listeners() {
                        answer = listener($($arg),*);
                        if $crate::events::Chained::stops(&answer) {
                            break;
                        }
                    }
                    answer
                })
            }

            #[doc(hidden)]
            pub fn notify(self, $($oarg: $oty,)* cancelled_by: &str) {
                Self::observers(|slot| {
                    for listener in slot.borrow().listeners() {
                        listener($($oarg,)* cancelled_by);
                    }
                });
            }
        }
    };
}

pub(crate) use cancellable;

pub struct ClientTickEvents;
pub struct ClientPlayConnectionEvents;
pub struct ClientLifecycleEvents;
pub struct ConfigEvents;
pub struct ClientReceiveMessageEvents;
pub struct ClientLevelEvents;
pub struct ClientEntityEvents;
pub struct ClientPlayerEvents;
pub struct WorldRenderEvents;
pub struct ClientInputEvents;
pub struct ClientScreenEvents;
pub struct ScreenEvents;

event!(
    /// Before the game ticks.
    ClientTickEvents::start_client_tick -> StartClientTick, None, ()
);
event!(
    /// After the game ticked.
    ClientTickEvents::end_client_tick -> EndClientTick, None, ()
);
event!(
    /// The player joined a world or server.
    ClientPlayConnectionEvents::join -> Join, None, ()
);
event!(
    /// The player left the world or server; save what belongs to it.
    ClientPlayConnectionEvents::disconnect -> Disconnect, None, ()
);
event!(
    /// The mod is about to be unloaded, or the game is closing.
    ClientLifecycleEvents::client_stopping -> ClientStopping, None, ()
);
event!(
    /// The resource packs were reloaded.
    ClientLifecycleEvents::resources_reloaded -> ResourcesReloaded, None, ()
);
event!(
    /// A setting of the mod changed; read it again.
    ConfigEvents::changed -> ConfigChanged, None, ()
);
event!(
    /// A chat line was received. Needs the `events` hook.
    ClientReceiveMessageEvents::chat -> ChatReceived, Some(HOOK_EVENTS), (message: &ChatMessage)
);
event!(
    /// The server changed blocks. Needs the `events` hook.
    ClientLevelEvents::blocks_changed -> BlocksChanged, Some(HOOK_EVENTS), (changes: &[BlockChange])
);
event!(
    /// An entity was added to the world. Needs the `events` hook.
    ClientEntityEvents::entity_load -> EntityLoad, Some(HOOK_EVENTS), (entity: &EntitySpawn)
);
event!(
    /// Entities were removed, by id. Needs the `events` hook.
    ClientEntityEvents::entities_unload -> EntitiesUnload, Some(HOOK_EVENTS), (ids: &[i32])
);
event!(
    /// The player's health, food or saturation changed. Needs the `events` hook.
    ClientPlayerEvents::health_changed -> HealthChanged, Some(HOOK_EVENTS), (status: &PlayerHealth)
);
event!(
    /// The player's experience changed. Needs the `events` hook.
    ClientPlayerEvents::experience_changed -> ExperienceChanged, Some(HOOK_EVENTS), (status: &PlayerExperience)
);
cancellable!(
    /// The server is about to change blocks; a result other than `Pass` keeps
    /// the client from applying the change, so it keeps its blocks until the
    /// server sends them again. Needs the `events` hook.
    ClientLevelEvents::before_blocks_change -> BeforeBlocksChange, Some(HOOK_EVENTS),
    (changes: &[BlockChange]) -> ActionResult, observed (changes: &[BlockChange])
);
cancellable!(
    /// An entity is about to be added to the world; a result other than
    /// `Pass` keeps the client from adding it. Needs the `events` hook.
    ClientEntityEvents::before_entity_load -> BeforeEntityLoad, Some(HOOK_EVENTS),
    (entity: &EntitySpawn) -> ActionResult, observed (entity: &EntitySpawn)
);
cancellable!(
    /// The player's experience is about to change; a result other than `Pass`
    /// keeps the client from showing the change. Needs the `events` hook.
    ClientPlayerEvents::before_experience_change -> BeforeExperienceChange, Some(HOOK_EVENTS),
    (status: &PlayerExperience) -> ActionResult, observed (status: &PlayerExperience)
);
event!(
    /// The game mode changed: 0 survival, 1 creative, 2 adventure, 3 spectator.
    /// Needs the `events` hook.
    ClientPlayerEvents::game_mode_changed -> GameModeChanged, Some(HOOK_EVENTS), (game_mode: u8)
);
event!(
    /// The player entered a dimension. Needs the `events` hook.
    ClientPlayerEvents::dimension_changed -> DimensionChanged, Some(HOOK_EVENTS), (dimension: &str)
);
event!(
    /// The frame's view, before it is drawn. Needs the `build_view` hook.
    WorldRenderEvents::build_view -> BuildViewEvent, Some(HOOK_BUILD_VIEW), (view: &mut RenderView)
);
event!(
    /// An input frame, before the player uses it. Needs the `filter_input` hook.
    ClientInputEvents::filter_input -> FilterInputEvent, Some(HOOK_FILTER_INPUT), (frame: &mut InputFrame)
);
event!(
    /// A screen opened: `minecraft:pause`, `minecraft:container` for the game's
    /// own container menus, the menu of a mod, or a screen of a mod. Needs the
    /// `events` hook.
    ClientScreenEvents::opened -> ScreenOpened, Some(HOOK_EVENTS), (screen: &str)
);
event!(
    /// A screen closed, named as when it opened. Needs the `events` hook.
    ClientScreenEvents::closed -> ScreenClosed, Some(HOOK_EVENTS), (screen: &str)
);
event!(
    /// A screen is drawn: add what it should show. Needs the `screens` hook.
    ScreenEvents::draw -> DrawScreen, Some(HOOK_SCREENS), (frame: &ScreenFrame, ui: &mut ScreenUi)
);
event!(
    /// The player pressed a button this mod added to `screen`. Needs the
    /// `screens` hook.
    ScreenEvents::button_clicked -> ButtonClicked, Some(HOOK_SCREENS), (screen: &str, button: &str)
);

pub(crate) fn dispatch(call: EventCall) -> ActionResult {
    let EventCall {
        event,
        cancelled_by,
    } = call;
    if let Some(by) = cancelled_by {
        match event {
            WireEvent::BlockChanges(changes) => {
                let changes: Vec<BlockChange> = changes.cross();
                ClientLevelEvents::before_blocks_change().notify(&changes, &by);
            }
            WireEvent::EntitySpawned(entity) => {
                ClientEntityEvents::before_entity_load().notify(&entity.cross(), &by);
            }
            WireEvent::PlayerExperience(status) => {
                ClientPlayerEvents::before_experience_change().notify(&status.cross(), &by);
            }
            _ => {}
        }
        return ActionResult::Pass;
    }
    match event {
        WireEvent::ChatMessage(message) => {
            ClientReceiveMessageEvents::chat().invoke(&message.cross());
        }
        WireEvent::BlockChanges(changes) => {
            let changes: Vec<BlockChange> = changes.cross();
            let answer = ClientLevelEvents::before_blocks_change().invoke(&changes);
            if !answer.is_cancel() {
                ClientLevelEvents::blocks_changed().invoke(&changes);
            }
            return answer;
        }
        WireEvent::EntitySpawned(entity) => {
            let entity = entity.cross();
            let answer = ClientEntityEvents::before_entity_load().invoke(&entity);
            if !answer.is_cancel() {
                ClientEntityEvents::entity_load().invoke(&entity);
            }
            return answer;
        }
        WireEvent::EntitiesRemoved(ids) => ClientEntityEvents::entities_unload().invoke(&ids),
        WireEvent::PlayerHealth(status) => {
            ClientPlayerEvents::health_changed().invoke(&status.cross());
        }
        WireEvent::PlayerExperience(status) => {
            let status = status.cross();
            let answer = ClientPlayerEvents::before_experience_change().invoke(&status);
            if !answer.is_cancel() {
                ClientPlayerEvents::experience_changed().invoke(&status);
            }
            return answer;
        }
        WireEvent::GameModeChanged(mode) => ClientPlayerEvents::game_mode_changed().invoke(mode),
        WireEvent::DimensionChanged(name) => {
            ClientPlayerEvents::dimension_changed().invoke(&name);
        }
        WireEvent::ScreenOpened(name) => ClientScreenEvents::opened().invoke(&name),
        WireEvent::ScreenClosed(name) => ClientScreenEvents::closed().invoke(&name),
    }
    ActionResult::Pass
}

#[cfg(test)]
mod tests {
    use super::*;

    const EARLY: Identifier = Identifier::new("mod", "early");
    const LATE: Identifier = Identifier::new("mod", "late");

    fn order(registry: &Registry<&'static str>) -> Vec<&'static str> {
        registry.listeners().copied().collect()
    }

    #[test]
    fn listeners_run_in_registration_order_within_a_phase() {
        let mut registry = Registry::new();
        registry.add(DEFAULT_PHASE, "a");
        registry.add(DEFAULT_PHASE, "b");
        assert_eq!(order(&registry), ["a", "b"]);
    }

    #[test]
    fn a_phase_ordering_moves_a_phase_ahead_whenever_it_is_registered() {
        let mut registry = Registry::new();
        registry.add(LATE, "late");
        registry.add(DEFAULT_PHASE, "default");
        registry.add(EARLY, "early");
        assert_eq!(order(&registry), ["late", "default", "early"]);
        registry.add_ordering(EARLY, DEFAULT_PHASE).unwrap();
        registry.add_ordering(DEFAULT_PHASE, LATE).unwrap();
        assert_eq!(order(&registry), ["early", "default", "late"]);
        registry.add(EARLY, "early too");
        assert_eq!(order(&registry), ["early", "early too", "default", "late"]);
    }

    #[test]
    fn an_ordering_naming_a_phase_before_its_listeners_still_holds() {
        let mut registry = Registry::new();
        registry.add_ordering(EARLY, LATE).unwrap();
        registry.add(LATE, "late");
        registry.add(EARLY, "early");
        assert_eq!(order(&registry), ["early", "late"]);
    }

    #[test]
    fn a_removed_listener_stops_running_and_the_others_keep_their_order() {
        let mut registry = Registry::<&str>::new();
        let first = registry.add(DEFAULT_PHASE, "first");
        let second = registry.add(DEFAULT_PHASE, "second");
        assert!(registry.remove(first));
        assert!(!registry.remove(first));
        assert_eq!(
            registry.listeners().copied().collect::<Vec<_>>(),
            ["second"]
        );
        let third = registry.add(DEFAULT_PHASE, "third");
        assert_eq!(
            registry.listeners().copied().collect::<Vec<_>>(),
            ["second", "third"]
        );
        assert!(registry.remove(second) && registry.remove(third));
        assert!(!registry.remove(ListenerId::NONE));
    }

    #[test]
    fn contradicting_orderings_are_refused() {
        let mut registry = Registry::<&str>::new();
        registry.add_ordering(EARLY, LATE).unwrap();
        assert!(registry.add_ordering(LATE, EARLY).is_err());
        assert!(registry.add_ordering(EARLY, EARLY).is_err());
        let mut chain = Registry::<&str>::new();
        chain.add_ordering(EARLY, DEFAULT_PHASE).unwrap();
        chain.add_ordering(DEFAULT_PHASE, LATE).unwrap();
        assert!(chain.add_ordering(LATE, EARLY).is_err());
    }

    fn registration_for(hooks: &'static [&'static str]) -> Registration {
        Registration::new("demo", hooks, &["toggle"])
    }

    #[test]
    fn a_listener_for_an_undeclared_hook_fails_the_registration() {
        let mut state = registration_for(&["build_view"]);
        assert!(!state.allow_listener("ChatReceived", Some(HOOK_EVENTS)));
        state.note_handler("build_view");
        let message = state.finish(Ok(())).unwrap_err();
        assert!(
            message
                .contains("ChatReceived but pomme.mod.json does not declare the hook \"events\""),
            "{message}"
        );
    }

    #[test]
    fn a_declared_hook_without_a_handler_fails_the_registration() {
        let mut state = registration_for(&["events", "filter_input"]);
        assert!(state.allow_listener("ChatReceived", Some(HOOK_EVENTS)));
        let message = state.finish(Ok(())).unwrap_err();
        assert_eq!(
            message,
            "pomme.mod.json declares the hook \"filter_input\" but the mod registers no handler for it"
        );
    }

    #[test]
    fn lifecycle_events_need_no_declaration() {
        let mut state = registration_for(&[]);
        assert!(state.allow_listener("EndClientTick", None));
        assert_eq!(state.finish(Ok(())), Ok(()));
    }

    #[test]
    fn a_registration_error_of_the_mod_wins() {
        let mut state = registration_for(&["events"]);
        assert_eq!(
            state.finish(Err("bad config".into())),
            Err("bad config".into())
        );
    }

    #[test]
    fn key_mappings_must_be_declared_and_belong_to_the_mod() {
        let mut state = registration_for(&[]);
        state.check_key(Identifier::new("demo", "toggle"));
        state.check_key(Identifier::new("demo", "other"));
        state.check_key(Identifier::new("someone", "toggle"));
        let message = state.finish(Ok(())).unwrap_err();
        assert!(
            message.contains("declares no keybind \"other\""),
            "{message}"
        );
        assert!(message.contains("another mod"), "{message}");
        assert_eq!(message.matches("; ").count(), 1, "{message}");
    }

    #[test]
    fn an_event_runs_its_listeners_in_phase_order() {
        use std::rc::Rc;
        begin("demo", &["events"], &[]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let event = ClientTickEvents::end_client_tick();
        for (phase, name) in [(LATE, "late"), (EARLY, "early")] {
            let seen = Rc::clone(&seen);
            event.register_phase(phase, move || seen.borrow_mut().push(name));
        }
        event.add_phase_ordering(EARLY, LATE);
        event.invoke();
        assert_eq!(*seen.borrow(), ["early", "late"]);
        assert_eq!(finish(Ok(())), Err(
            "pomme.mod.json declares the hook \"events\" but the mod registers no handler for it".into()
        ));
    }
}
