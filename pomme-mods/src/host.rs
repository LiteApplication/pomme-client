use wasmtime::component::{
    Component, ComponentExportIndex, ComponentType, Instance, Lift, Linker, Lower, TypedFunc,
};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};

use crate::discovery::ModPackage;
use crate::manifest::Hook;

const PACKAGE: &str = "pomme:mod";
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

struct ModState {
    limits: StoreLimits,
}

struct LoadedMod {
    package: ModPackage,
    store: Store<ModState>,
    lifecycle: Option<Vec<TypedFunc<(), ()>>>,
    view: Option<TypedFunc<(WireView,), (WireView,)>>,
    input: Option<TypedFunc<(WireInput,), (WireInput,)>>,
    disabled: bool,
}

impl LoadedMod {
    fn load(engine: &Engine, package: ModPackage) -> wasmtime::Result<Self> {
        let component = Component::new(engine, package.read_wasm()?)?;
        let pre = Linker::<ModState>::new(engine).instantiate_pre(&component)?;
        let mut store = Store::new(
            engine,
            ModState {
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
        let returned = ModView::from(returned);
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
}

impl ModHost {
    /// Compiles and instantiates every package that has a wasm entry. A mod
    /// that fails to load is skipped; the rest still run.
    #[must_use]
    pub fn new(packages: Vec<ModPackage>) -> Self {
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
        let mut mods = Vec::new();
        for package in packages {
            let id = package.manifest.id.clone();
            match LoadedMod::load(&engine, package) {
                Ok(loaded) => mods.push(loaded),
                Err(error) => tracing::warn!("Mod {id} failed to load: {error}"),
            }
        }
        let mut host = Self { mods };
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
    }

    impl Wasm<'_> {
        fn wat(&self) -> String {
            let pages = self.memory_pages.max(1);
            let mut module = format!("(memory (export \"memory\") {pages})");
            let mut exports = String::new();
            if let Some(body) = self.view {
                module += &format!(
                    r#"(func (export "build-view") (param f64 f64 f64 f32 f32 f32) (result i32) {body})"#
                );
                exports += r#"
                    (type $rv (record (field "x" f64) (field "y" f64) (field "z" f64)
                        (field "yaw" f32) (field "pitch" f32) (field "fov" f32)))
                    (func $bv (param "view" $rv) (result $rv)
                        (canon lift (core func $i "build-view") (memory (core memory $i "memory"))))
                    (instance $view (export "render-view" (type $rv)) (export "build-view" (func $bv)))
                    (export "pomme:mod/view@0.1.0" (instance $view))"#;
            }
            if let Some(body) = self.input {
                module += &format!(
                    r#"(func (export "filter-input")
                        (param i32 i32 i32 i32 i32 i32 i32 f32 f32) (result i32) {body})"#
                );
                exports += r#"
                    (type $in (record (field "forward" bool) (field "backward" bool)
                        (field "left" bool) (field "right" bool) (field "jump" bool)
                        (field "sneak" bool) (field "sprint" bool)
                        (field "look-yaw" f32) (field "look-pitch" f32)))
                    (func $fi (param "frame" $in) (result $in)
                        (canon lift (core func $i "filter-input") (memory (core memory $i "memory"))))
                    (instance $input (export "input-frame" (type $in)) (export "filter-input" (func $fi)))
                    (export "pomme:mod/input@0.1.0" (instance $input))"#;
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
                    r#"{lifted} (instance $life {instance}) (export "pomme:mod/lifecycle@0.1.0" (instance $life))"#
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

    fn view() -> ModView {
        ModView {
            x: 1.0,
            y: 2.0,
            z: 3.0,
            yaw: 4.0,
            pitch: 5.0,
            fov: 70.0,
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
        let mut host = ModHost::new(vec![package(dir.path(), "cam", r#""build_view""#, &wasm)]);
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
        let mut host = ModHost::new(vec![package(
            dir.path(),
            "hold",
            r#""filter_input""#,
            &wasm,
        )]);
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
        let mut host = ModHost::new(vec![
            package(dir.path(), "a_bad", r#""build_view""#, &bad),
            package(dir.path(), "b_good", r#""build_view""#, &good),
        ]);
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
        let mut host = ModHost::new(vec![package(dir.path(), "spin", r#""build_view""#, &wasm)]);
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
        let mut host = ModHost::new(vec![package(dir.path(), "nan", r#""build_view""#, &wasm)]);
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
        let mut host = ModHost::new(vec![package(dir.path(), "cam", r#""build_view""#, &wasm)]);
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
        let host = ModHost::new(vec![package(dir.path(), "cam", r#""filter_input""#, &wasm)]);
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
        let host = ModHost::new(vec![package(dir.path(), "big", r#""build_view""#, &wasm)]);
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
        let host = ModHost::new(vec![package(
            dir.path(),
            "reg",
            r#""build_view""#,
            &wasm("register"),
        )]);
        assert!(host.mods[0].disabled);

        let mut host = ModHost::new(vec![package(
            dir.path(),
            "tick",
            r#""build_view""#,
            &wasm("tick-start"),
        )]);
        assert!(host.wants(Hook::BuildView));
        host.notify(Lifecycle::TickEnd);
        assert!(host.wants(Hook::BuildView));
        host.notify(Lifecycle::TickStart);
        assert!(!host.wants(Hook::BuildView));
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
