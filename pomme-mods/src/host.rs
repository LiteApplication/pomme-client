use std::fs;
use std::path::PathBuf;

use wasmtime::component::{
    Component, ComponentExportIndex, ComponentType, Instance, Lift, Linker, Lower, TypedFunc,
};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};

use crate::discovery::ModPackage;
use crate::manifest::Hook;
use crate::storage::{ModStorage, Quota, WorldKey};
use crate::wasi::{self, ModWasi};

const PACKAGE: &str = "pomme:mods";
const API_VERSION: &str = "0.1.0";
const FUEL_PER_CALL: u64 = 5_000_000;
const MEMORY_LIMIT_BYTES: usize = 64 << 20;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

fn interface(name: &str) -> String {
    format!("{PACKAGE}/{name}@{API_VERSION}")
}

fn typed_export<P, R>(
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

fn interface_export(
    instance: &Instance,
    store: &mut Store<ModState>,
    name: &str,
) -> Option<ComponentExportIndex> {
    instance.get_export_index(&mut *store, None, &interface(name))
}

pub(crate) struct ModState {
    limits: StoreLimits,
    pub(crate) wasi: ModWasi,
}

struct LoadedMod {
    package: ModPackage,
    storage: ModStorage,
    package_dir: PathBuf,
    store: Store<ModState>,
    lifecycle: Option<Vec<TypedFunc<(), ()>>>,
    view: Option<TypedFunc<(WireView,), (WireView,)>>,
    input: Option<TypedFunc<(WireInput,), (WireInput,)>>,
    disabled: bool,
}

impl LoadedMod {
    fn load(
        engine: &Engine,
        linker: &Linker<ModState>,
        package: ModPackage,
        storage: &ModStorage,
    ) -> wasmtime::Result<Self> {
        let component = Component::new(engine, package.read_wasm()?)?;
        let pre = linker.instantiate_pre(&component)?;
        let id = package.manifest.id.as_str();
        let data = storage.data_dir(id);
        fs::create_dir_all(&data)?;
        let package_dir = storage.package_dir(&package)?;
        let wasi = ModWasi::new(
            wasi::build_ctx(id, &data, &package_dir, None)?,
            Quota::new(data, storage.quota_bytes),
        );
        let mut store = Store::new(
            engine,
            ModState {
                wasi,
                limits: StoreLimitsBuilder::new()
                    .memory_size(MEMORY_LIMIT_BYTES)
                    .trap_on_grow_failure(true)
                    .build(),
            },
        );
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL_PER_CALL)?;
        let instance = pre.instantiate(&mut store)?;
        let lifecycle = match interface_export(&instance, &mut store, "lifecycle") {
            Some(iface) => Some(
                Lifecycle::ALL
                    .iter()
                    .map(|event| typed_export(&instance, &mut store, &iface, event.export()))
                    .collect::<wasmtime::Result<Vec<_>>>()?,
            ),
            None => None,
        };
        let declared = |hook| package.manifest.declares(hook);
        let view = declared(Hook::BuildView)
            .then(|| hook_export(&instance, &mut store, "view", "build-view"))
            .transpose()?;
        let input = declared(Hook::FilterInput)
            .then(|| hook_export(&instance, &mut store, "input", "filter-input"))
            .transpose()?;
        Ok(Self {
            package,
            storage: storage.clone(),
            package_dir,
            store,
            lifecycle,
            view,
            input,
            disabled: false,
        })
    }

    fn id(&self) -> &str {
        &self.package.manifest.id
    }

    fn wants(&self, hook: Hook) -> bool {
        !self.disabled && self.package.manifest.declares(hook)
    }

    /// Mounts `/world` at the folder for `world`, or unmounts it.
    fn mount_world(&mut self, world: Option<&WorldKey>) {
        let id = self.id();
        let dir = world.map(|key| self.storage.world_dir(id, key));
        let mounted = (|| {
            if let Some(dir) = &dir {
                fs::create_dir_all(dir)?;
            }
            wasi::build_ctx(
                id,
                &self.storage.data_dir(id),
                &self.package_dir,
                dir.as_deref(),
            )
        })();
        match mounted {
            Ok(ctx) => self.store.data_mut().wasi.set_ctx(ctx),
            Err(error) => tracing::warn!("Mod {id} could not mount its world folder: {error}"),
        }
    }

    /// Runs one guest call on a fresh fuel budget. A trap, an overrun or an
    /// error disables the mod for the session.
    fn call<R>(
        &mut self,
        call: impl FnOnce(&mut Store<ModState>) -> wasmtime::Result<R>,
    ) -> Option<R> {
        let result = self
            .store
            .set_fuel(FUEL_PER_CALL)
            .and_then(|()| call(&mut self.store));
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
        self.disabled = true;
    }

    fn build_view(&mut self, current: &mut ModView) {
        let Some(func) = self.view else {
            return;
        };
        let Some((returned,)) = self.call(|store| func.call(store, ((*current).into(),))) else {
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
        let Some((returned,)) = self.call(|store| func.call(store, ((*current).into(),))) else {
            return;
        };
        let returned = ModInput::from(returned);
        if returned.is_valid() {
            *current = returned;
        } else {
            self.disable(&"returned an invalid input frame");
        }
    }

    fn notify(&mut self, event: Lifecycle) {
        let Some(func) = self.lifecycle.as_ref().map(|funcs| funcs[event as usize]) else {
            return;
        };
        self.call(|store| func.call(store, ()));
    }
}

#[derive(Default)]
pub struct ModHost {
    mods: Vec<LoadedMod>,
    joined: bool,
}

impl ModHost {
    /// Compiles and instantiates every package that has a wasm entry, each
    /// with its folders under `storage`. A mod that fails to load is skipped;
    /// the rest still run.
    #[must_use]
    pub fn new(packages: Vec<ModPackage>, storage: &ModStorage) -> Self {
        let mut packages = packages
            .into_iter()
            .filter(|package| package.manifest.wasm.is_some())
            .peekable();
        if packages.peek().is_none() {
            return Self::default();
        }
        let engine = match Self::engine() {
            Ok(engine) => engine,
            Err(error) => {
                tracing::warn!("Mods are disabled, the wasm runtime failed to start: {error}");
                return Self::default();
            }
        };
        let mut linker = Linker::<ModState>::new(&engine);
        if let Err(error) = wasi::add_to_linker(&mut linker) {
            tracing::warn!("Mods are disabled, WASI failed to link: {error}");
            return Self::default();
        }
        let mut mods = Vec::new();
        for package in packages {
            let id = package.manifest.id.clone();
            match LoadedMod::load(&engine, &linker, package, storage) {
                Ok(loaded) => mods.push(loaded),
                Err(error) => tracing::warn!("Mod {id} failed to load: {error}"),
            }
        }
        let mut host = Self {
            mods,
            joined: false,
        };
        host.notify(Lifecycle::Register);
        host
    }

    fn engine() -> wasmtime::Result<Engine> {
        let mut config = Config::new();
        config.consume_fuel(true).wasm_component_model(true);
        Engine::new(&config)
    }

    /// Whether some enabled mod declares `hook`; call sites guard on this so
    /// an unused hook costs one branch.
    #[must_use]
    pub fn wants(&self, hook: Hook) -> bool {
        self.mods.iter().any(|m| m.wants(hook))
    }

    /// Passes the view through every enabled `build_view` mod in turn; a mod
    /// that fails leaves it as the previous mod returned it.
    pub fn build_view(&mut self, view: &mut ModView) {
        for loaded in self.mods.iter_mut().filter(|m| m.wants(Hook::BuildView)) {
            loaded.build_view(view);
        }
    }

    /// Passes the frame through every enabled `filter_input` mod in turn.
    pub fn filter_input(&mut self, input: &mut ModInput) {
        for loaded in self.mods.iter_mut().filter(|m| m.wants(Hook::FilterInput)) {
            loaded.filter_input(input);
        }
    }

    pub fn notify(&mut self, event: Lifecycle) {
        for loaded in self.mods.iter_mut().filter(|m| !m.disabled) {
            loaded.notify(event);
        }
    }

    /// Mounts every mod's `/world` at `world`, then tells the mods.
    pub fn join(&mut self, world: &WorldKey) {
        for loaded in self.mods.iter_mut().filter(|m| !m.disabled) {
            loaded.mount_world(Some(world));
        }
        self.joined = true;
        self.notify(Lifecycle::Join);
    }

    /// Tells the mods, so they can save, then unmounts every `/world`.
    pub fn disconnect(&mut self) {
        if !std::mem::take(&mut self.joined) {
            return;
        }
        self.notify(Lifecycle::Disconnect);
        for loaded in self.mods.iter_mut().filter(|m| !m.disabled) {
            loaded.mount_world(None);
        }
    }
}

impl Drop for ModHost {
    fn drop(&mut self) {
        self.notify(Lifecycle::Unload);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::discovery::ModSource;
    use crate::manifest::Manifest;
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

    #[derive(Default)]
    struct Wasm<'a> {
        view: Option<&'a str>,
        input: Option<&'a str>,
        trap_in_lifecycle: Option<&'a str>,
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
                    (export "pomme:mods/view@0.1.0" (instance $view))"#;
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
                    (export "pomme:mods/input@0.1.0" (instance $input))"#;
            }
            if let Some(trap) = self.trap_in_lifecycle {
                let mut funcs = String::new();
                let mut lifted = String::new();
                let mut instance = String::new();
                for event in Lifecycle::ALL {
                    let name = event.export();
                    let body = if name == trap { TRAP } else { "" };
                    funcs += &format!(r#"(func (export "{name}") {body})"#);
                    lifted += &format!(r#"(func ${name} (canon lift (core func $i "{name}")))"#);
                    instance += &format!(r#"(export "{name}" (func ${name}))"#);
                }
                module += &funcs;
                exports += &format!(
                    r#"{lifted} (instance $life {instance}) (export "pomme:mods/lifecycle@0.1.0" (instance $life))"#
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
        let root = dir.join(id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("mod.wasm"), wat::parse_str(wasm.wat()).unwrap()).unwrap();
        let json = format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","wasm":"mod.wasm","hooks":[{hooks}]}}"#
        );
        ModPackage {
            manifest: Manifest::parse(&json).unwrap(),
            source: ModSource::Folder(root),
        }
    }

    fn new_host(dir: &Path, packages: Vec<ModPackage>) -> ModHost {
        host_with_quota(dir, packages, DEFAULT_QUOTA_BYTES)
    }

    fn host_with_quota(dir: &Path, packages: Vec<ModPackage>, quota_bytes: u64) -> ModHost {
        let storage = ModStorage {
            quota_bytes,
            ..ModStorage::new(dir.join("mod-data"))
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
        assert!(host.mods[0].disabled);
        assert!(!host.mods[1].disabled);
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
        assert!(!host.mods[0].disabled);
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
        assert!(host.mods[0].disabled);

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

    fn fs_component(lifecycle: &[(&str, String)]) -> String {
        let strings: String = STRINGS
            .iter()
            .enumerate()
            .map(|(i, s)| format!(r#"(data (i32.const {}) "{s}")"#, 1024 + 64 * i))
            .collect();
        let body = |name: &str| {
            lifecycle
                .iter()
                .find(|(n, _)| *n == name)
                .map_or("", |(_, body)| body.as_str())
        };
        let exports: String = Lifecycle::ALL
            .iter()
            .map(|event| {
                format!(
                    r#"(func (export "{0}") {1})"#,
                    event.export(),
                    body(event.export())
                )
            })
            .collect();
        let lifted: String = Lifecycle::ALL
            .iter()
            .map(|event| {
                let name = event.export();
                format!(r#"(func $l_{name} (canon lift (core func $g "{name}")))"#)
            })
            .collect();
        let instance: String = Lifecycle::ALL
            .iter()
            .map(|event| format!(r#"(export "{0}" (func $l_{0}))"#, event.export()))
            .collect();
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
                (export "pomme:mods/lifecycle@0.1.0" (instance $life)))"#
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
        assert!(!reloaded.mods[0].disabled);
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
        assert!(!host.mods[0].disabled);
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
        assert!(!host.mods[0].disabled);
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
        assert!(!host.mods[0].disabled);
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
        assert!(!host.mods[0].disabled);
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
        let world_dir = ModStorage::new(dir.path().join("mod-data")).world_dir("worlds", &world);
        assert!(world_dir.join("w.txt").exists());

        host.disconnect();
        assert!(world_dir.join("bye.txt").exists());
        host.notify(Lifecycle::TickStart);
        assert_eq!(marker(), "0");
        assert!(!host.mods[0].disabled);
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
        assert!(host.mods[0].disabled);
        drop(host);
        let reloaded = fs_host(
            dir.path(),
            "trapper",
            &[("register", expect_contents("/data", "kept.txt", "hello"))],
        );
        assert!(!reloaded.mods[0].disabled);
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
        assert!(host.mods[0].disabled);
    }

    #[test]
    fn sockets_are_not_linked() {
        let engine = ModHost::engine().unwrap();
        let mut linker = Linker::<ModState>::new(&engine);
        wasi::add_to_linker(&mut linker).unwrap();
        let wasm = wat::parse_str(
            r#"(component (import "wasi:sockets/instance-network@0.2.12"
                (instance (export "instance-network" (func)))))"#,
        )
        .unwrap();
        let component = Component::new(&engine, wasm).unwrap();
        let error = linker.instantiate_pre(&component).err().unwrap();
        assert!(format!("{error:?}").contains("wasi:sockets"));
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
    }
}
