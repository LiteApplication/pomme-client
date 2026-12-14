use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::action::{
    ActionRegistry, DynamicActionDef, DynamicActionHandle, KeybindCategory, RegisterError,
};
use super::{Action, InputKey, ModActionId};

/// Borrowed view of an action and all of its configured physical inputs.
#[derive(Clone, Copy)]
pub struct ActionBindingsRef<'a> {
    pub action: Action,
    pub inputs: &'a [InputKey],
}

/// Borrowed view of a mod action's definition and configured inputs.
#[derive(Clone, Copy)]
pub struct DynamicBindingsRef<'a> {
    pub id: &'a ModActionId,
    pub def: &'a DynamicActionDef,
    pub inputs: &'a [InputKey],
}

/// Which action the Key Binds screen captures a new input for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeybindTarget {
    Static(Action),
    Dynamic(ModActionId),
}

impl From<Action> for KeybindTarget {
    fn from(action: Action) -> Self {
        Self::Static(action)
    }
}

impl KeybindTarget {
    /// Replace the editable inputs; Escape's empty vector unbinds.
    pub fn set(&self, bindings: &mut KeyBindings, inputs: Vec<InputKey>) {
        match self {
            Self::Static(action) => bindings.set(*action, inputs),
            Self::Dynamic(id) => {
                bindings.set_dynamic(id, inputs);
            }
        }
    }

    pub fn reset(&self, bindings: &mut KeyBindings) {
        match self {
            Self::Static(action) => bindings.reset(*action),
            Self::Dynamic(id) => {
                bindings.reset_dynamic(id);
            }
        }
    }
}

/// One Key Binds row: a catalog or live mod action, its first configured
/// input and whether that is its default.
#[derive(Clone)]
pub struct KeybindRow {
    pub target: KeybindTarget,
    pub category: KeybindCategory,
    pub display: Cow<'static, str>,
    pub bound: Option<InputKey>,
    pub is_default: bool,
    ui_order: i32,
}

impl KeybindRow {
    /// `KeyEntry.refreshEntry`: the other rows on this row's key, unless both
    /// are at their defaults, catalog actions first in declaration order.
    pub fn collisions<'a>(&self, rows: &'a [KeybindRow]) -> Vec<&'a KeybindRow> {
        let Some(bound) = self.bound else {
            return Vec::new();
        };
        let catalog = Action::ALL.iter().filter_map(|&action| {
            rows.iter()
                .find(|row| row.target == KeybindTarget::Static(action))
        });
        let mods = rows
            .iter()
            .filter(|row| matches!(row.target, KeybindTarget::Dynamic(_)));
        catalog
            .chain(mods)
            .filter(|other| {
                other.target != self.target
                    && other.bound == Some(bound)
                    && !(other.is_default && self.is_default)
            })
            .collect()
    }

    /// `KeyMapping.compareTo`: category, action priority, localized name.
    fn compare_ui(&self, other: &Self) -> std::cmp::Ordering {
        self.category
            .sort_key()
            .cmp(&other.category.sort_key())
            .then_with(|| self.ui_order.cmp(&other.ui_order))
            .then_with(|| self.display.cmp(&other.display))
    }
}

/// Persistent action-to-input mappings. The settings field `key_bindings`
/// serializes as `"key_bindings": { "key.jump": ["key.keyboard.space", ...] }`.
/// Missing actions use defaults; saved arrays replace those defaults, and an
/// empty array explicitly unbinds an action. Vector order is preserved. Fixed
/// catalog inputs always apply, are never saved, and can't be bound here.
///
/// Its [`ActionRegistry`] owns the live mod actions. Saved bindings for a
/// namespaced id whose mod is not loaded are kept in `unresolved` and written
/// back untouched, so a temporarily absent mod does not lose them.
#[derive(Clone)]
pub struct KeyBindings {
    static_bindings: HashMap<Action, Vec<InputKey>>,
    registry: ActionRegistry,
    dynamic_bindings: HashMap<ModActionId, Vec<InputKey>>,
    /// Saved bindings for namespaced ids with no live registration.
    unresolved: BTreeMap<ModActionId, Vec<InputKey>>,
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self {
            static_bindings: Action::ALL
                .iter()
                .map(|&action| (action, action.defaults().to_vec()))
                .collect(),
            registry: ActionRegistry::new(),
            dynamic_bindings: HashMap::new(),
            unresolved: BTreeMap::new(),
        }
    }
}

impl Serialize for KeyBindings {
    /// Sorted by action id so options.json stays stable across saves.
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut entries: Vec<(String, Vec<_>)> = Vec::new();
        entries.extend(self.static_bindings.iter().map(|(action, inputs)| {
            let ids: Vec<_> = inputs.iter().filter_map(InputKey::input_id).collect();
            (action.id().as_str().to_owned(), ids)
        }));
        entries.extend(
            self.dynamic_bindings
                .iter()
                .chain(self.unresolved.iter())
                .map(|(id, inputs)| {
                    let ids: Vec<_> = inputs.iter().filter_map(InputKey::input_id).collect();
                    (id.as_str(), ids)
                }),
        );
        entries.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
        serializer.collect_map(entries)
    }
}

impl<'de> Deserialize<'de> for KeyBindings {
    /// Lenient like vanilla `Options.load`: an unknown action or input is
    /// skipped (logged) rather than failing, so one stale entry can't reset
    /// the rest of options.json. An array whose inputs are all unknown
    /// leaves the action unbound, as vanilla's unparsable key does.
    /// Namespaced ids with no live action survive in `unresolved`.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let mut bindings = Self::default();
        let serde_json::Value::Object(saved) = serde_json::Value::deserialize(deserializer)? else {
            tracing::warn!("Ignoring key_bindings that isn't an object");
            return Ok(bindings);
        };
        for (id, value) in saved {
            let serde_json::Value::Array(values) = value else {
                tracing::warn!("Ignoring key binding for {id} that isn't an array");
                continue;
            };
            let inputs = values
                .iter()
                .filter_map(|value| match value.as_str().map(InputKey::from_input_id) {
                    Some(Ok(input)) => Some(input),
                    Some(Err(error)) => {
                        tracing::warn!("Ignoring {error} bound to {id}");
                        None
                    }
                    None => {
                        tracing::warn!("Ignoring non-string input {value} bound to {id}");
                        None
                    }
                })
                .collect::<Vec<_>>();
            if let Some(action) = Action::from_id(&id) {
                bindings.set(action, inputs);
            } else if let Ok(dynamic_id) = ModActionId::parse(&id) {
                bindings.store_dynamic(dynamic_id, inputs);
            } else {
                tracing::warn!("Ignoring key binding for unknown action {id}");
            }
        }
        Ok(bindings)
    }
}

impl KeyBindings {
    /// Configured physical inputs followed by permanent assignments.
    pub fn inputs_for_action(&self, action: Action) -> impl Iterator<Item = &InputKey> {
        self.static_bindings
            .get(&action)
            .map(Vec::as_slice)
            .unwrap_or_else(|| action.defaults())
            .iter()
            .chain(action.fixed_inputs())
    }

    /// Vanilla `KeyMapping.getTranslatedKeyMessage`: the first assigned
    /// input's name, or "Not Bound".
    pub fn key_name(&self, action: Action) -> std::borrow::Cow<'static, str> {
        self.inputs_for_action(action)
            .next()
            .map_or_else(|| super::NOT_BOUND.resolve(), InputKey::display_name)
    }

    /// Whether a physical input is assigned to this action.
    pub fn matches(&self, action: Action, input: &InputKey) -> bool {
        self.inputs_for_action(action)
            .any(|assigned| assigned == input)
    }

    /// Whether keyboard `code` is assigned to this action.
    pub fn matches_key(&self, action: Action, code: winit::keyboard::KeyCode) -> bool {
        self.matches(action, &InputKey::Keyboard(code))
    }

    /// Replace editable inputs; an empty vector leaves only fixed assignments.
    pub fn set(&mut self, action: Action, mut inputs: Vec<InputKey>) {
        inputs.retain(|input| !self.is_fixed(input));
        self.static_bindings.insert(action, inputs);
    }

    pub fn reset(&mut self, action: Action) {
        self.set(action, action.defaults().to_vec());
    }

    /// Reset static and live mod bindings. Registration is lifetime, not a
    /// binding, so live mod actions stay registered (a mod can still be
    /// unloaded later), and absent mods keep their saved inputs.
    pub fn reset_all(&mut self) {
        self.static_bindings = Self::default().static_bindings;
        let ids: Vec<_> = self.registry.iter().map(|def| def.id.clone()).collect();
        self.dynamic_bindings.clear();
        for id in ids {
            self.reset_dynamic(&id);
        }
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.static_bindings
            .get(&action)
            .is_none_or(|inputs| inputs.as_slice() == action.defaults())
    }

    /// Every live action is at its default. Bindings of absent mods don't
    /// count: they are not active, so they can't make "Reset Keys" light up.
    pub fn all_default(&self) -> bool {
        Action::ALL.iter().all(|&action| self.is_default(action))
            && self
                .dynamic_bindings
                .keys()
                .all(|id| self.is_default_dynamic(id))
    }

    /// Effective bindings: configured and fixed assignments, once per action.
    pub fn actions_for_input<'a>(
        &'a self,
        input: &'a InputKey,
    ) -> impl Iterator<Item = &'a Action> {
        self.static_bindings
            .iter()
            .filter_map(move |(action, inputs)| {
                (inputs.contains(input) || action.fixed_inputs().contains(input)).then_some(action)
            })
    }

    /// Configured bindings; callers choose the UI's category and display order.
    pub fn iter(&self) -> impl Iterator<Item = ActionBindingsRef<'_>> {
        self.static_bindings
            .iter()
            .map(|(&action, inputs)| ActionBindingsRef {
                action,
                inputs: inputs.as_slice(),
            })
    }

    /// The live mod-action registry.
    pub fn registry(&self) -> &ActionRegistry {
        &self.registry
    }

    /// Register a mod action, then give it its saved inputs if any were
    /// waiting, else its defaults. Everything the app queries through the
    /// [`InputState`](super::InputState) sees it from here on.
    pub fn register(
        &mut self,
        mut def: DynamicActionDef,
    ) -> Result<DynamicActionHandle, RegisterError> {
        def.defaults.retain(|input| !self.is_fixed(input));
        def.fixed_inputs.retain(|input| !self.is_fixed(input));
        let defaults = def.defaults.clone();
        let handle = self.registry.register(def)?;
        let id = handle.id().clone();
        self.adopt_saved(id, defaults);
        Ok(handle)
    }

    /// Drop `handle`'s action. Its saved inputs move to `unresolved`, keeping
    /// them for the next load if the mod comes back. A stale handle does
    /// nothing.
    pub fn unregister(&mut self, handle: &DynamicActionHandle) -> bool {
        let id = handle.id().clone();
        if !self.registry.unregister(handle) {
            return false;
        }
        if let Some(inputs) = self.dynamic_bindings.remove(&id) {
            self.unresolved.insert(id, inputs);
        }
        true
    }

    /// `unregister` every live action of `namespace`, as a mod unload does.
    pub fn unregister_namespace(&mut self, namespace: &str) -> usize {
        let ids: Vec<_> = self
            .registry
            .iter()
            .filter(|def| def.id.namespace() == namespace)
            .map(|def| def.id.clone())
            .collect();
        for id in &ids {
            if let Some(handle) = self.registry.handle(id) {
                self.unregister(&handle);
            }
        }
        ids.len()
    }

    /// Configured inputs of a live mod action, plus its fixed assignments.
    pub fn dynamic_inputs(&self, id: &ModActionId) -> Option<impl Iterator<Item = &InputKey>> {
        let def = self.registry.get(id)?;
        Some(
            self.dynamic_bindings
                .get(id)
                .map(Vec::as_slice)
                .unwrap_or(def.defaults.as_slice())
                .iter()
                .chain(&def.fixed_inputs),
        )
    }

    /// Whether a physical input is assigned to a live mod action.
    pub fn dynamic_matches(&self, id: &ModActionId, input: &InputKey) -> bool {
        self.dynamic_inputs(id)
            .is_some_and(|mut inputs| inputs.any(|assigned| assigned == input))
    }

    /// Every live mod action a physical input is assigned to.
    pub fn dynamic_actions_for_input<'a>(
        &'a self,
        input: &'a InputKey,
    ) -> impl Iterator<Item = &'a ModActionId> {
        self.registry
            .iter()
            .filter_map(move |def| self.dynamic_matches(&def.id, input).then_some(&def.id))
    }

    /// Replace a live mod action's editable inputs.
    pub fn set_dynamic(&mut self, id: &ModActionId, mut inputs: Vec<InputKey>) -> bool {
        if !self.registry.contains(id) {
            return false;
        }
        inputs.retain(|input| !self.is_fixed(input));
        self.dynamic_bindings.insert(id.clone(), inputs);
        true
    }

    pub fn reset_dynamic(&mut self, id: &ModActionId) -> bool {
        let Some(defaults) = self.registry.get(id).map(|def| def.defaults.clone()) else {
            return false;
        };
        self.set_dynamic(id, defaults)
    }

    /// Whether a live mod action holds its defaults, like
    /// [`Self::is_default`] for the catalog.
    pub fn is_default_dynamic(&self, id: &ModActionId) -> bool {
        self.registry.get(id).is_none_or(|def| {
            self.dynamic_bindings
                .get(id)
                .is_none_or(|inputs| inputs.as_slice() == def.defaults)
        })
    }

    /// Saved inputs for a namespaced id with no live action, if the mod is
    /// absent. Never exposed as an active binding.
    pub fn unresolved(&self, id: &ModActionId) -> Option<&[InputKey]> {
        if self.registry.contains(id) {
            return None;
        }
        self.unresolved.get(id).map(Vec::as_slice)
    }

    /// Live, listed mod actions with their configured inputs.
    pub fn dynamic_iter(&self) -> impl Iterator<Item = DynamicBindingsRef<'_>> {
        self.registry.iter().filter_map(|def| {
            let inputs = self.dynamic_bindings.get(&def.id)?;
            Some(DynamicBindingsRef {
                id: &def.id,
                def,
                inputs: inputs.as_slice(),
            })
        })
    }

    /// Every listed Key Binds row, catalog and live mod actions together, in
    /// `KeyMapping` order.
    pub fn rows(&self) -> Vec<KeybindRow> {
        let mut rows: Vec<KeybindRow> = self
            .iter()
            .filter(|binding| binding.action.listed())
            .map(|binding| KeybindRow {
                target: KeybindTarget::Static(binding.action),
                category: binding.action.category().into(),
                display: binding.action.display_name(),
                bound: binding.inputs.first().copied(),
                is_default: self.is_default(binding.action),
                ui_order: binding.action.metadata().ui_order,
            })
            .chain(
                self.dynamic_iter()
                    .filter(|entry| entry.def.listed)
                    .map(|entry| KeybindRow {
                        target: KeybindTarget::Dynamic(entry.id.clone()),
                        category: entry.def.category.clone(),
                        display: entry.def.display.clone().resolve(),
                        bound: entry.inputs.first().copied(),
                        is_default: self.is_default_dynamic(entry.id),
                        ui_order: entry.def.ui_order,
                    }),
            )
            .collect();
        rows.sort_by(KeybindRow::compare_ui);
        rows
    }

    /// Adopt a set loaded from disk without dropping live registrations, which
    /// the menu does at boot: an action a mod registered before the menu was
    /// built stays live and takes its saved inputs.
    pub fn apply_saved(&mut self, saved: KeyBindings) {
        self.static_bindings = saved.static_bindings;
        self.unresolved = saved.unresolved;
        self.dynamic_bindings.clear();
        let live: Vec<ModActionId> = self.registry.iter().map(|def| def.id.clone()).collect();
        for id in live {
            let defaults = self
                .registry
                .get(&id)
                .map(|def| def.defaults.clone())
                .unwrap_or_default();
            self.adopt_saved(id, defaults);
        }
    }

    /// Give a just-registered action its saved inputs if any were waiting, else
    /// `defaults`, with fixed inputs stripped out.
    fn adopt_saved(&mut self, id: ModActionId, defaults: Vec<InputKey>) {
        let inputs = self
            .unresolved
            .remove(&id)
            .unwrap_or(defaults)
            .into_iter()
            .filter(|input| !self.is_fixed(input))
            .collect();
        self.dynamic_bindings.insert(id, inputs);
    }

    /// The saved inputs for a dynamic id, or its defaults while unresolved.
    fn store_dynamic(&mut self, id: ModActionId, inputs: Vec<InputKey>) {
        let inputs = inputs
            .into_iter()
            .filter(|input| !self.is_fixed(input))
            .collect();
        if self.registry.contains(&id) {
            self.dynamic_bindings.insert(id, inputs);
        } else {
            self.unresolved.insert(id, inputs);
        }
    }

    /// Whether any action, static or dynamic, permanently owns `input`.
    fn is_fixed(&self, input: &InputKey) -> bool {
        Action::ALL
            .iter()
            .any(|action| action.fixed_inputs().contains(input))
            || self
                .registry
                .iter()
                .any(|def| def.fixed_inputs.contains(input))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use winit::keyboard::KeyCode;

    use super::super::action::ActionCategory;
    use super::*;

    fn load(json: &str) -> KeyBindings {
        serde_json::from_str(json).unwrap()
    }

    fn inputs(bindings: &KeyBindings, action: Action) -> Vec<String> {
        bindings.static_bindings[&action]
            .iter()
            .filter_map(|input| input.input_id().map(|id| id.into_owned()))
            .collect()
    }

    /// Escape stays on Close and OpenMenu whatever is saved.
    fn assert_escape_fixed(bindings: &KeyBindings) {
        let actions: HashSet<_> = bindings
            .actions_for_input(&InputKey::Keyboard(KeyCode::Escape))
            .copied()
            .collect();
        assert_eq!(actions, HashSet::from([Action::Close, Action::OpenMenu]));
    }

    #[test]
    fn fixed_catalog_inputs_survive_editing_and_reset_without_duplicates() {
        let escape = InputKey::Keyboard(KeyCode::Escape);
        let replacement = InputKey::Keyboard(KeyCode::KeyC);
        assert_eq!(Action::Close.fixed_inputs(), &[escape]);
        assert_eq!(Action::OpenMenu.fixed_inputs(), &[escape]);
        assert_eq!(Action::OpenMenu.id().as_str(), "key.menu");
        assert_eq!(Action::OpenMenu.display_name(), "Open Pause Menu");
        assert!(!Action::OpenMenu.listed());
        assert_eq!(Action::Close.id().as_str(), "key.close");
        assert_eq!(Action::Close.display_name(), "Cancel/Close");
        let mut bindings = KeyBindings::default();
        for inputs in [vec![replacement], vec![], vec![escape, escape]] {
            bindings.set(Action::Close, inputs.clone());
            bindings.set(Action::OpenMenu, inputs);
            assert_escape_fixed(&bindings);
            assert!(!bindings.static_bindings[&Action::Close].contains(&escape));
            assert!(!bindings.static_bindings[&Action::OpenMenu].contains(&escape));
        }
        bindings.set(Action::Close, vec![replacement]);
        assert!(
            bindings
                .actions_for_input(&replacement)
                .any(|action| *action == Action::Close)
        );
        bindings.reset_all();
        assert!(bindings.all_default());
        assert_eq!(inputs(&bindings, Action::OpenMenu), ["key.gamepad.start"]);
        assert_eq!(inputs(&bindings, Action::Close), ["key.gamepad.east"]);
        assert_escape_fixed(&bindings);
        for action in Action::ALL {
            let fixed = action.fixed_inputs();
            assert!(fixed.iter().enumerate().all(|(index, input)| {
                !fixed[..index].contains(input) && !action.defaults().contains(input)
            }));
        }
    }

    #[test]
    fn fixed_assignments_are_reserved_and_not_serialized_as_editable_bindings() {
        let bindings = load(
            r#"{
                "key.close": ["key.keyboard.escape", "key.keyboard.c"],
                "key.menu": ["key.keyboard.escape", "key.gamepad.start"],
                "key.jump": ["key.keyboard.escape", "key.keyboard.j"]
            }"#,
        );
        assert_eq!(inputs(&bindings, Action::Close), ["key.keyboard.c"]);
        assert_eq!(inputs(&bindings, Action::Jump), ["key.keyboard.j"]);
        assert_eq!(inputs(&bindings, Action::OpenMenu), ["key.gamepad.start"]);
        assert_escape_fixed(&bindings);
        let json = serde_json::to_string(&bindings).unwrap();
        assert!(!json.contains("key.keyboard.escape"));
        let loaded = load(&json);
        assert_eq!(inputs(&loaded, Action::Close), ["key.keyboard.c"]);
        assert_eq!(inputs(&loaded, Action::OpenMenu), ["key.gamepad.start"]);
        assert_escape_fixed(&loaded);
    }

    #[test]
    fn unknown_entries_skip_without_losing_others() {
        let bindings = load(
            r#"{
                "key.unknownAction": ["key.keyboard.a"],
                "key.jump": ["key.keyboard.unknown.thing", "key.keyboard.j", null],
                "key.sneak": null,
                "key.drop": []
            }"#,
        );
        assert_eq!(inputs(&bindings, Action::Jump), ["key.keyboard.j"]);
        assert!(bindings.is_default(Action::Sneak));
        assert!(inputs(&bindings, Action::DropItem).is_empty());
    }

    #[test]
    fn non_object_keeps_defaults() {
        assert!(load("[1, 2]").all_default());
    }

    #[test]
    fn save_is_sorted_and_round_trips() {
        let mut bindings = KeyBindings::default();
        bindings.set(Action::Jump, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
        let json = serde_json::to_string(&bindings).unwrap();
        let mut ids: Vec<_> = Action::ALL
            .iter()
            .map(|action| action.id().as_str())
            .collect();
        ids.sort_unstable();
        let positions: Vec<_> = ids
            .iter()
            .map(|id| json.find(&format!("\"{id}\"")).unwrap())
            .collect();
        assert!(positions.is_sorted());

        let loaded = load(&json);
        assert_eq!(inputs(&loaded, Action::Jump), ["key.keyboard.j"]);
        assert!(
            Action::ALL
                .iter()
                .filter(|&&action| action != Action::Jump)
                .all(|&action| loaded.is_default(action))
        );
    }

    #[test]
    fn reset_restores_defaults() {
        let mut bindings = KeyBindings::default();
        bindings.set(Action::Jump, Vec::new());
        bindings.set(Action::DropItem, Vec::new());
        assert!(!bindings.all_default());
        bindings.reset(Action::Jump);
        assert!(bindings.is_default(Action::Jump));
        bindings.reset_all();
        assert!(bindings.all_default());
    }

    fn dynamic_inputs(bindings: &KeyBindings, id: &str) -> Vec<String> {
        let id = ModActionId::parse(id).unwrap();
        bindings
            .dynamic_inputs(&id)
            .unwrap()
            .filter_map(|input| input.input_id().map(|id| id.into_owned()))
            .collect()
    }

    #[test]
    fn a_registered_action_gets_defaults_then_reset_and_iteration() {
        let mut bindings = KeyBindings::default();
        let handle = bindings
            .register(DynamicActionDef::for_test(
                "mymod:wave",
                vec![InputKey::Keyboard(KeyCode::KeyG)],
            ))
            .unwrap();
        assert_eq!(dynamic_inputs(&bindings, "mymod:wave"), ["key.keyboard.g"]);
        assert!(bindings.dynamic_iter().any(|entry| entry.id == handle.id()));

        assert!(bindings.set_dynamic(handle.id(), vec![InputKey::Keyboard(KeyCode::KeyH)]));
        assert_eq!(dynamic_inputs(&bindings, "mymod:wave"), ["key.keyboard.h"]);
        assert!(bindings.reset_dynamic(handle.id()));
        assert_eq!(dynamic_inputs(&bindings, "mymod:wave"), ["key.keyboard.g"]);

        assert!(!bindings.set_dynamic(&ModActionId::parse("mymod:absent").unwrap(), vec![]));
        assert!(!bindings.reset_dynamic(&ModActionId::parse("mymod:absent").unwrap()));
    }

    #[test]
    fn dynamic_fixed_inputs_reserve_their_key_from_static_and_dynamic_edits() {
        let escape = InputKey::Keyboard(KeyCode::Escape);
        let mut bindings = KeyBindings::default();
        let mut def =
            DynamicActionDef::for_test("mymod:wave", vec![InputKey::Keyboard(KeyCode::KeyG)]);
        def.fixed_inputs = vec![InputKey::Keyboard(KeyCode::KeyJ)];
        bindings.register(def).unwrap();

        // A fixed mod key is stripped from edits to static actions too.
        bindings.set(Action::Jump, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
        assert!(inputs(&bindings, Action::Jump).is_empty());
        // ... and from the mod action's own edits, as do static fixed keys.
        let id = ModActionId::parse("mymod:wave").unwrap();
        bindings.set_dynamic(
            &id,
            vec![
                InputKey::Keyboard(KeyCode::KeyJ),
                escape,
                InputKey::Keyboard(KeyCode::KeyK),
            ],
        );
        // The configured list is "k"; "j" comes back only as its permanent
        // assignment, and Escape was stripped by the static Close binding.
        assert_eq!(
            dynamic_inputs(&bindings, "mymod:wave"),
            ["key.keyboard.k", "key.keyboard.j"]
        );
    }

    #[test]
    fn unknown_namespaced_bindings_survive_a_mod_being_absent() {
        let mut bindings = load(
            r#"{
                "mymod:wave": ["key.keyboard.g"],
                "othermod:absent": ["key.keyboard.x"],
                "key.jump": ["key.keyboard.j"]
            }"#,
        );
        let wave = ModActionId::parse("mymod:wave").unwrap();
        assert_eq!(
            bindings.unresolved(&wave),
            Some([InputKey::Keyboard(KeyCode::KeyG)].as_slice())
        );
        // An absent mod's action is not active.
        assert!(bindings.dynamic_inputs(&wave).is_none());
        assert!(bindings.dynamic_iter().next().is_none());
        assert_eq!(inputs(&bindings, Action::Jump), ["key.keyboard.j"]);

        // Loading it back with the mod present reuses the saved inputs.
        let handle = bindings
            .register(DynamicActionDef::for_test(
                "mymod:wave",
                vec![InputKey::Keyboard(KeyCode::KeyZ)],
            ))
            .unwrap();
        assert!(bindings.unresolved(&wave).is_none());
        assert_eq!(dynamic_inputs(&bindings, "mymod:wave"), ["key.keyboard.g"]);
        assert!(bindings.unregister(&handle));
        assert_eq!(
            bindings.unresolved(&wave),
            Some([InputKey::Keyboard(KeyCode::KeyG)].as_slice())
        );
    }

    #[test]
    fn unregistering_invalidates_the_handle_and_keeps_it_from_aliasing() {
        let mut bindings = KeyBindings::default();
        let first = bindings
            .register(DynamicActionDef::for_test("mymod:wave", vec![]))
            .unwrap();
        assert!(bindings.unregister(&first));
        assert!(!bindings.unregister(&first));
        let second = bindings
            .register(DynamicActionDef::for_test("mymod:wave", vec![]))
            .unwrap();
        assert_ne!(first, second);
        assert!(!bindings.unregister(&first));
        assert!(bindings.registry().resolve(&second).is_some());
        assert_eq!(bindings.unregister_namespace("mymod"), 1);
        assert!(bindings.registry().resolve(&second).is_none());
    }

    #[test]
    fn dynamic_round_trip_keeps_namespaced_ids_and_sorting() {
        let mut bindings = KeyBindings::default();
        let handle = bindings
            .register(DynamicActionDef::for_test(
                "mymod:wave",
                vec![InputKey::Keyboard(KeyCode::KeyG)],
            ))
            .unwrap();
        bindings.set_dynamic(handle.id(), vec![InputKey::Keyboard(KeyCode::KeyH)]);
        let json = serde_json::to_string(&bindings).unwrap();
        assert!(json.contains("\"mymod:wave\":[\"key.keyboard.h\"]"));
        let mut ids: Vec<_> = Action::ALL
            .iter()
            .map(|action| action.id().as_str().to_owned())
            .chain([handle.id().as_str()])
            .collect();
        ids.sort_unstable();
        let positions: Vec<_> = ids
            .iter()
            .map(|id| json.find(&format!("\"{id}\":")).unwrap())
            .collect();
        assert!(positions.is_sorted());
    }

    #[test]
    fn an_absent_mod_binding_is_written_back_across_a_round_trip() {
        // Registration is runtime, so a reload has neither mod loaded and both
        // ids must come back as unresolved, not as active bindings.
        let bindings =
            load(r#"{"mymod:wave": ["key.keyboard.g"], "absentmod:gone": ["key.keyboard.k"]}"#);
        let json = serde_json::to_string(&bindings).unwrap();
        let loaded = load(&json);
        assert_eq!(
            loaded.unresolved(&ModActionId::parse("mymod:wave").unwrap()),
            Some([InputKey::Keyboard(KeyCode::KeyG)].as_slice())
        );
        assert_eq!(
            loaded.unresolved(&ModActionId::parse("absentmod:gone").unwrap()),
            Some([InputKey::Keyboard(KeyCode::KeyK)].as_slice())
        );
        assert!(loaded.dynamic_iter().next().is_none());
        // An absent mod's binding is inactive and must not light up "Reset
        // Keys", nor be dropped by it.
        assert!(loaded.all_default());
        let mut reset = loaded;
        reset.reset_all();
        assert_eq!(
            reset.unresolved(&ModActionId::parse("absentmod:gone").unwrap()),
            Some([InputKey::Keyboard(KeyCode::KeyK)].as_slice())
        );
    }

    fn live(bindings: &mut KeyBindings, id: &str, defaults: Vec<InputKey>) -> ModActionId {
        let handle = bindings
            .register(DynamicActionDef::for_test(id, defaults))
            .unwrap();
        handle.id().clone()
    }

    #[test]
    fn apply_saved_keeps_a_live_registration_and_adopts_its_saved_inputs() {
        let mut bindings = KeyBindings::default();
        let wave = live(
            &mut bindings,
            "mymod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        bindings.apply_saved(load(
            r#"{"mymod:wave": ["key.keyboard.h"], "key.jump": ["key.keyboard.j"], "absentmod:gone": ["key.keyboard.k"]}"#,
        ));
        assert!(bindings.registry().contains(&wave));
        assert_eq!(dynamic_inputs(&bindings, "mymod:wave"), ["key.keyboard.h"]);
        assert_eq!(inputs(&bindings, Action::Jump), ["key.keyboard.j"]);
        assert!(
            bindings
                .unresolved(&ModActionId::parse("absentmod:gone").unwrap())
                .is_some()
        );

        bindings.apply_saved(KeyBindings::default());
        assert_eq!(dynamic_inputs(&bindings, "mymod:wave"), ["key.keyboard.g"]);
    }

    #[test]
    fn mod_categories_follow_the_catalog_and_sort_by_name() {
        let mut bindings = KeyBindings::default();
        for (id, category) in [("zed:a", "Zed"), ("alpha:a", "Alpha"), ("alpha:b", "Alpha")] {
            let mut def = DynamicActionDef::for_test(id, vec![]);
            def.category = KeybindCategory::Mod(category.to_owned());
            bindings.register(def).unwrap();
        }
        let rows = bindings.rows();
        let tail: Vec<_> = rows
            .iter()
            .rev()
            .take(3)
            .map(|row| row.category.display_name().into_owned())
            .collect();
        assert_eq!(tail, ["Zed", "Alpha", "Alpha"]);
        let last_catalog = rows
            .iter()
            .rposition(|row| matches!(row.category, KeybindCategory::Catalog(_)))
            .unwrap();
        assert_eq!(last_catalog, rows.len() - 4);
    }

    #[test]
    fn rows_list_a_mod_action_under_its_category_and_target_edits_it() {
        let mut bindings = KeyBindings::default();
        let wave = live(
            &mut bindings,
            "mymod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        let target = KeybindTarget::Dynamic(wave.clone());
        let rows = bindings.rows();
        let row = rows.iter().find(|row| row.target == target).unwrap();
        assert_eq!(row.category, ActionCategory::Miscellaneous.into());
        assert!(row.is_default);
        assert_eq!(
            rows.iter()
                .filter(|row| matches!(row.target, KeybindTarget::Static(_)))
                .count(),
            Action::ALL.iter().filter(|action| action.listed()).count()
        );
        let position = rows.iter().position(|row| row.target == target).unwrap();
        let order = row.category.sort_key();
        assert!(
            rows[..position]
                .iter()
                .all(|row| row.category.sort_key() <= order)
        );
        assert!(
            rows[position..]
                .iter()
                .all(|row| row.category.sort_key() >= order)
        );

        target.set(&mut bindings, vec![InputKey::Keyboard(KeyCode::KeyH)]);
        let rows = bindings.rows();
        let row = rows.iter().find(|row| row.target == target).unwrap();
        assert_eq!(row.bound, Some(InputKey::Keyboard(KeyCode::KeyH)));
        assert!(!row.is_default);
        target.reset(&mut bindings);
        assert!(bindings.is_default_dynamic(&wave));

        bindings.unregister_namespace("mymod");
        assert!(
            bindings
                .rows()
                .iter()
                .all(|row| row.target != KeybindTarget::Dynamic(wave.clone()))
        );
    }

    fn row_of<'a>(rows: &'a [KeybindRow], target: &KeybindTarget) -> &'a KeybindRow {
        rows.iter().find(|row| &row.target == target).unwrap()
    }

    #[test]
    fn a_mod_action_collides_with_a_catalog_action_unless_both_are_default() {
        let mut bindings = KeyBindings::default();
        let jump_default = Action::Jump.defaults()[0];
        let wave = live(&mut bindings, "mymod:wave", vec![jump_default]);
        let wave_target = KeybindTarget::Dynamic(wave.clone());
        let jump_target = KeybindTarget::Static(Action::Jump);
        let rows = bindings.rows();
        assert!(row_of(&rows, &wave_target).collisions(&rows).is_empty());
        assert!(row_of(&rows, &jump_target).collisions(&rows).is_empty());

        let other = InputKey::Keyboard(KeyCode::KeyJ);
        wave_target.set(&mut bindings, vec![other]);
        KeybindTarget::Static(Action::Sneak).set(&mut bindings, vec![other]);
        let rows = bindings.rows();
        let collisions: Vec<_> = row_of(&rows, &wave_target)
            .collisions(&rows)
            .iter()
            .map(|row| row.target.clone())
            .collect();
        assert_eq!(collisions, [KeybindTarget::Static(Action::Sneak)]);
        let collisions: Vec<_> = row_of(&rows, &KeybindTarget::Static(Action::Sneak))
            .collisions(&rows)
            .iter()
            .map(|row| row.target.clone())
            .collect();
        assert_eq!(collisions, [wave_target]);
    }
}
