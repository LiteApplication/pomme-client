//! Runtime registry for mod-registered actions.
//!
//! The registry is owned by [`KeyBindings`](super::super::KeyBindings), never
//! by a process-global. A mod holds a [`DynamicActionHandle`] whose generation
//! is unique per registration, so a handle left over from an unloaded mod can
//! never resolve to an action a later registration put under the same id.

use std::collections::HashMap;
use std::fmt;

use super::{DisplayText, KeybindCategory};
use crate::app::input::{InputKey, ModActionId};

/// Display metadata and default inputs a mod registers for one action.
#[derive(Clone, Debug)]
pub struct DynamicActionDef {
    pub id: ModActionId,
    /// Shown on the Key Binds screen under the action's category.
    pub display: DisplayText<'static>,
    pub category: KeybindCategory,
    pub listed: bool,
    /// Priority within the category; equal priorities sort by localized name.
    pub ui_order: i32,
    /// Initial editable bindings, replaced by saved settings.
    pub defaults: Vec<InputKey>,
    /// Permanent assignments, independent of settings and not editable in the
    /// UI.
    pub fixed_inputs: Vec<InputKey>,
}

#[cfg(test)]
impl DynamicActionDef {
    pub(crate) fn for_test(id: &str, defaults: Vec<InputKey>) -> Self {
        use super::ActionCategory;

        Self {
            id: ModActionId::parse(id).unwrap(),
            display: DisplayText {
                translation_id: None,
                fallback: std::borrow::Cow::Borrowed("Mod Action"),
            },
            category: ActionCategory::Miscellaneous.into(),
            listed: true,
            ui_order: 0,
            defaults,
            fixed_inputs: vec![],
        }
    }
}

/// A registered action's identity, stable only for that registration.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DynamicActionHandle {
    id: ModActionId,
    generation: u64,
}

impl DynamicActionHandle {
    pub fn id(&self) -> &ModActionId {
        &self.id
    }
}

/// Why a registration was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegisterError {
    /// The id is already registered by a live action.
    Duplicate(ModActionId),
}

impl fmt::Display for RegisterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate(id) => write!(formatter, "action {id} is already registered"),
        }
    }
}

impl std::error::Error for RegisterError {}

#[derive(Clone)]
struct LiveAction {
    generation: u64,
    def: DynamicActionDef,
}

/// The app's set of live mod actions, keyed by namespaced id.
#[derive(Clone, Default)]
pub struct ActionRegistry {
    /// Monotonic; a generation is never reused, so handles cannot alias.
    next_generation: u64,
    actions: HashMap<ModActionId, LiveAction>,
}

impl ActionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register `def`, returning a handle valid until it or its namespace is
    /// unregistered.
    pub fn register(
        &mut self,
        def: DynamicActionDef,
    ) -> Result<DynamicActionHandle, RegisterError> {
        if self.actions.contains_key(&def.id) {
            return Err(RegisterError::Duplicate(def.id));
        }
        self.next_generation += 1;
        let generation = self.next_generation;
        let handle = DynamicActionHandle {
            id: def.id.clone(),
            generation,
        };
        self.actions
            .insert(def.id.clone(), LiveAction { generation, def });
        Ok(handle)
    }

    /// The definition `handle` was issued for, or `None` once it is stale or
    /// unregistered (including a re-registration under the same id).
    pub fn resolve(&self, handle: &DynamicActionHandle) -> Option<&DynamicActionDef> {
        self.actions
            .get(&handle.id)
            .filter(|live| live.generation == handle.generation)
            .map(|live| &live.def)
    }

    /// The currently registered definition for `id`, whatever handle issued it.
    pub fn get(&self, id: &ModActionId) -> Option<&DynamicActionDef> {
        self.actions.get(id).map(|live| &live.def)
    }

    pub fn contains(&self, id: &ModActionId) -> bool {
        self.actions.contains_key(id)
    }

    /// A handle to the current registration for `id`, if one is live.
    pub fn handle(&self, id: &ModActionId) -> Option<DynamicActionHandle> {
        self.actions.get(id).map(|live| DynamicActionHandle {
            id: id.clone(),
            generation: live.generation,
        })
    }

    /// Remove the registration `handle` was issued for. A stale handle leaves a
    /// newer registration under the same id alone.
    pub fn unregister(&mut self, handle: &DynamicActionHandle) -> bool {
        match self.actions.get(&handle.id) {
            Some(live) if live.generation == handle.generation => {
                self.actions.remove(&handle.id);
                true
            }
            _ => false,
        }
    }

    /// Remove the current registration for `id`, from any handle.
    pub fn unregister_id(&mut self, id: &ModActionId) -> bool {
        self.actions.remove(id).is_some()
    }

    /// Remove every live action of `namespace`, as unloading a mod does.
    pub fn unregister_namespace(&mut self, namespace: &str) -> usize {
        let before = self.actions.len();
        self.actions.retain(|id, _| id.namespace() != namespace);
        before - self.actions.len()
    }

    pub fn len(&self) -> usize {
        self.actions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &DynamicActionDef> {
        self.actions.values().map(|live| &live.def)
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::app::input::action::ActionCategory;
    use crate::app::input::{Action, ActionId};

    fn id(namespace: &str, path: &str) -> ModActionId {
        ModActionId::new(namespace, path).unwrap()
    }

    fn def(id: ModActionId) -> DynamicActionDef {
        DynamicActionDef {
            id,
            display: DisplayText {
                translation_id: None,
                fallback: Cow::Borrowed("Test Action"),
            },
            category: ActionCategory::Miscellaneous.into(),
            listed: true,
            ui_order: 0,
            defaults: vec![],
            fixed_inputs: vec![],
        }
    }

    #[test]
    fn namespaced_ids_parse_and_reject_malformed_text() {
        let parsed = ModActionId::parse("mymod:do_thing").unwrap();
        assert_eq!(parsed.namespace(), "mymod");
        assert_eq!(parsed.path(), "do_thing");
        assert_eq!(parsed.as_str(), "mymod:do_thing");
        for bad in [
            "nocolon",
            ":path",
            "ns:",
            "ns:path:more",
            "NS:path",
            "ns:a b",
        ] {
            assert!(ModActionId::parse(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn registering_twice_fails_and_a_new_id_succeeds() {
        let mut registry = ActionRegistry::new();
        let handle = registry.register(def(id("mymod", "act"))).unwrap();
        assert_eq!(registry.resolve(&handle).unwrap().id, id("mymod", "act"));
        assert_eq!(
            registry.register(def(id("mymod", "act"))),
            Err(RegisterError::Duplicate(id("mymod", "act")))
        );
        assert_eq!(
            registry.register(def(id("other", "act"))).unwrap().id(),
            &id("other", "act")
        );
    }

    #[test]
    fn an_unregistered_handle_goes_stale_even_after_reregistration() {
        let mut registry = ActionRegistry::new();
        let first = registry.register(def(id("mymod", "act"))).unwrap();
        assert!(registry.unregister(&first));
        assert!(registry.resolve(&first).is_none());
        assert!(!registry.unregister(&first));

        let second = registry.register(def(id("mymod", "act"))).unwrap();
        assert!(registry.resolve(&second).is_some());
        assert!(registry.resolve(&first).is_none());
        assert!(!registry.unregister(&first));
        assert!(registry.resolve(&second).is_some());
    }

    #[test]
    fn unregister_id_removes_the_current_registration() {
        let mut registry = ActionRegistry::new();
        let handle = registry.register(def(id("mymod", "act"))).unwrap();
        assert!(registry.unregister_id(&id("mymod", "act")));
        assert!(registry.resolve(&handle).is_none());
        assert!(!registry.unregister_id(&id("mymod", "act")));
    }

    #[test]
    fn unloading_a_namespace_removes_only_its_actions() {
        let mut registry = ActionRegistry::new();
        let mine = registry.register(def(id("mymod", "a"))).unwrap();
        registry.register(def(id("mymod", "b"))).unwrap();
        let other = registry.register(def(id("other", "a"))).unwrap();
        assert_eq!(registry.unregister_namespace("mymod"), 2);
        assert!(registry.resolve(&mine).is_none());
        assert!(registry.resolve(&other).is_some());
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn a_static_action_id_is_never_a_dynamic_id() {
        // `key.jump` has no colon, so it cannot even parse as a mod id.
        assert!(Action::from_id(ActionId::new("key.jump").as_str()).is_some());
        assert!(ModActionId::parse("key.jump").is_err());
    }
}
