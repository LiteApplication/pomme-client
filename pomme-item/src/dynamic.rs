//! Items a mod declares, next to the closed [`ItemKind`] enum.
//!
//! A mod item is a stack of a carrier item with a [`ModItemId`], which gives
//! it the components its mod set (name, model, stack size, durability, rarity,
//! lore) over the carrier's defaults. A server numbers the item itself, so
//! stacks go on and come off the wire under the id a bridge bound.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

use pomme_registry::builtin::{DataComponentKind, ItemKind};
use pomme_registry::{Identifier, Registry as _};

use crate::components::{Component, Damage};
use crate::defaults;

/// The item a mod item takes its remaining default components from: no
/// behaviour of its own.
pub const CARRIER: ItemKind = ItemKind::Stick;

/// A mod item of the registry; stable for its name until the client exits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModItemId(u32);

/// An item as a mod declares it: its name and the components it sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModItemDefinition {
    /// `<mod id>:<item id>`.
    pub name: String,
    pub components: Vec<(DataComponentKind, Box<[u8]>)>,
    /// The creative tab the item shows in, by its name.
    pub tab: String,
}

impl ModItemDefinition {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            components: Vec::new(),
            tab: String::new(),
        }
    }

    #[must_use]
    pub fn in_tab(mut self, tab: impl Into<String>) -> Self {
        self.tab = tab.into();
        self
    }

    /// Sets the component `value`.
    #[must_use]
    pub fn with<T: Component>(mut self, value: &T) -> Self {
        self.components.retain(|(kind, _)| *kind != T::KIND);
        self.components.push((T::KIND, value.to_bytes()));
        self
    }
}

/// What a mod item has once registered.
#[derive(Debug)]
pub struct ModItem {
    name: String,
    tab: String,
    own: Vec<(DataComponentKind, Box<[u8]>)>,
    merged: Vec<(DataComponentKind, Box<[u8]>)>,
}

impl ModItem {
    fn new(definition: &ModItemDefinition) -> Self {
        let mut own = definition.components.clone();
        let damageable = own
            .iter()
            .any(|(kind, _)| *kind == DataComponentKind::MaxDamage);
        if damageable
            && !own
                .iter()
                .any(|(kind, _)| *kind == DataComponentKind::Damage)
        {
            own.push((DataComponentKind::Damage, Damage { amount: 0 }.to_bytes()));
        }
        own.sort_by_key(|(kind, _)| *kind);
        let mut merged: Vec<_> = defaults::of(CARRIER)
            .iter()
            .filter(|(kind, _)| own.binary_search_by_key(kind, |(k, _)| *k).is_err())
            .cloned()
            .chain(own.iter().cloned())
            .collect();
        merged.sort_by_key(|(kind, _)| *kind);
        Self {
            name: definition.name.clone(),
            tab: definition.tab.clone(),
            own,
            merged,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn tab(&self) -> &str {
        &self.tab
    }

    /// Every default component, the carrier's and the mod's.
    pub fn components(&self) -> &[(DataComponentKind, Box<[u8]>)] {
        &self.merged
    }

    /// The components the mod set itself.
    pub fn own_components(&self) -> &[(DataComponentKind, Box<[u8]>)] {
        &self.own
    }

    pub fn get(&self, kind: DataComponentKind) -> Option<&[u8]> {
        let at = self.merged.binary_search_by_key(&kind, |(k, _)| *k).ok()?;
        Some(&self.merged[at].1)
    }
}

/// Why a server id was refused for a mod item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemBindError {
    Unknown,
    /// The id belongs to a vanilla item.
    Vanilla(ItemKind),
    /// The id is another mod item's.
    Taken(String),
}

#[derive(Default)]
struct Registry {
    names: Vec<String>,
    by_name: HashMap<String, u32>,
    items: Vec<Option<&'static ModItem>>,
    server_ids: Vec<Option<u32>>,
    by_server: HashMap<u32, u32>,
}

static REGISTRY: RwLock<Option<Registry>> = RwLock::new(None);

fn read<T>(f: impl FnOnce(&Registry) -> T) -> T {
    let guard = REGISTRY.read().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(registry) => f(registry),
        None => f(&Registry::default()),
    }
}

fn write<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    let mut guard = REGISTRY.write().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(Registry::default))
}

/// The registry of mod items; one per client.
pub struct ModItems;

impl ModItems {
    /// Makes `definitions` the registered items. An item that is not in them
    /// any more is unloaded, and keeps its id and binding for when it returns.
    /// Returns the names whose definition changed or went.
    pub fn register(definitions: &[ModItemDefinition]) -> Vec<String> {
        write(|registry| {
            let mut changed = Vec::new();
            let mut present = vec![false; registry.items.len()];
            for definition in definitions {
                let id = match registry.by_name.get(&definition.name) {
                    Some(&id) => id,
                    None => {
                        let id = registry.names.len() as u32;
                        registry.names.push(definition.name.clone());
                        registry.by_name.insert(definition.name.clone(), id);
                        registry.items.push(None);
                        registry.server_ids.push(None);
                        present.push(false);
                        id
                    }
                };
                present[id as usize] = true;
                let item = ModItem::new(definition);
                let slot = &mut registry.items[id as usize];
                let same = slot.is_some_and(|known| known.own == item.own);
                if !same {
                    *slot = Some(Box::leak(Box::new(item)));
                    changed.push(definition.name.clone());
                }
            }
            for (id, slot) in registry.items.iter_mut().enumerate() {
                if !present[id] && slot.take().is_some() {
                    changed.push(registry.names[id].clone());
                }
            }
            changed
        })
    }

    /// Numbers `name` as `server_id` on the connection.
    pub fn bind(name: &str, server_id: u32) -> Result<(), ItemBindError> {
        write(|registry| {
            let id = *registry.by_name.get(name).ok_or(ItemBindError::Unknown)?;
            if let Some(kind) = ItemKind::from_u32(server_id) {
                return Err(ItemBindError::Vanilla(kind));
            }
            if let Some(&other) = registry.by_server.get(&server_id)
                && other != id
            {
                return Err(ItemBindError::Taken(registry.names[other as usize].clone()));
            }
            if let Some(old) = registry.server_ids[id as usize].replace(server_id) {
                registry.by_server.remove(&old);
            }
            registry.by_server.insert(server_id, id);
            Ok(())
        })
    }

    /// Forgets every server id, as a connection ends.
    pub fn clear_bindings() {
        write(|registry| {
            registry.server_ids.iter_mut().for_each(|id| *id = None);
            registry.by_server.clear();
        });
    }

    pub fn id_of(name: &str) -> Option<ModItemId> {
        read(|registry| {
            let id = *registry.by_name.get(name)?;
            registry.items[id as usize].map(|_| ModItemId(id))
        })
    }

    /// The item a server's `server_id` is bound to, if it is loaded.
    pub fn id_of_server(server_id: u32) -> Option<ModItemId> {
        read(|registry| {
            let id = *registry.by_server.get(&server_id)?;
            registry.items[id as usize].map(|_| ModItemId(id))
        })
    }

    /// Whether the server numbers the item, so a stack of it can be used.
    pub fn is_available(name: &str) -> bool {
        Self::id_of(name).is_some_and(|id| id.server_id().is_some())
    }

    /// The loaded items that are bound, in registration order.
    pub fn available() -> Vec<ModItemId> {
        Self::available_where(|_| true)
    }

    /// The bound items of the creative tab `tab`.
    pub fn available_in(tab: &str) -> Vec<ModItemId> {
        Self::available_where(|item| item.tab == tab)
    }

    fn available_where(wanted: impl Fn(&ModItem) -> bool) -> Vec<ModItemId> {
        read(|registry| {
            (0..registry.items.len())
                .filter(|&id| {
                    registry.server_ids[id].is_some() && registry.items[id].is_some_and(&wanted)
                })
                .map(|id| ModItemId(id as u32))
                .collect()
        })
    }
}

impl ModItemId {
    pub fn item(self) -> Option<&'static ModItem> {
        read(|registry| registry.items.get(self.0 as usize).copied().flatten())
    }

    pub fn name(self) -> String {
        read(|registry| {
            registry
                .names
                .get(self.0 as usize)
                .cloned()
                .unwrap_or_default()
        })
    }

    pub fn identifier(self) -> Identifier {
        Identifier::new(self.name())
    }

    pub fn server_id(self) -> Option<u32> {
        read(|registry| registry.server_ids.get(self.0 as usize).copied().flatten())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::ItemStackData;
    use crate::components::{ItemModel, MaxDamage, MaxStackSize, Rarity};

    /// The registry is global, so tests that use it take turns.
    pub(crate) static SERIAL: Mutex<()> = Mutex::new(());

    pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ruby() -> ModItemDefinition {
        ModItemDefinition::new("gems:ruby")
            .with(&MaxStackSize { count: 16 })
            .with(&MaxDamage { amount: 40 })
            .with(&Rarity::Rare)
            .with(&ItemModel {
                id: Identifier::new("gems:ruby"),
            })
    }

    const FIRST_FREE_SERVER_ID: u32 = 1_000_000;

    #[test]
    fn a_mod_item_has_its_own_components_over_the_carriers() {
        let _guard = serial();
        ModItems::register(&[ruby()]);
        let id = ModItems::id_of("gems:ruby").unwrap();
        let stack = ItemStackData::of_mod(id, 3);
        assert_eq!(stack.default_max_stack_size(), 16);
        assert_eq!(stack.durability(), Some((0, 40)));
        assert_eq!(stack.component::<Rarity>(), Some(Rarity::Rare));
        assert_eq!(stack.registry_name(), "gems:ruby");
        assert_eq!(
            stack
                .component::<ItemModel>()
                .map(|model| model.id.to_string()),
            Some("gems:ruby".to_owned())
        );
        assert!(
            stack
                .component_kinds()
                .contains(&DataComponentKind::ItemModel)
        );
        ModItems::register(&[]);
    }

    #[test]
    fn ids_are_stable_and_an_unloaded_item_is_gone_until_it_returns() {
        let _guard = serial();
        ModItems::register(&[ruby()]);
        let first = ModItems::id_of("gems:ruby").unwrap();
        assert_eq!(ModItems::register(&[]), ["gems:ruby"]);
        assert_eq!(ModItems::id_of("gems:ruby"), None);
        assert!(ModItems::register(&[ruby()]).contains(&"gems:ruby".to_owned()));
        assert_eq!(ModItems::id_of("gems:ruby"), Some(first));
        assert!(ModItems::register(&[ruby()]).is_empty());
        ModItems::register(&[]);
    }

    #[test]
    fn a_bound_item_goes_on_and_comes_off_the_wire_under_the_servers_id() {
        let _guard = serial();
        ModItems::register(&[ruby()]);
        assert!(!ModItems::is_available("gems:ruby"));
        ModItems::bind("gems:ruby", FIRST_FREE_SERVER_ID).unwrap();
        assert!(ModItems::is_available("gems:ruby"));
        let stack = ItemStackData::of_mod(ModItems::id_of("gems:ruby").unwrap(), 2);
        let wire = stack.to_wire();
        assert_eq!((wire.item, wire.count), (FIRST_FREE_SERVER_ID, 2));
        let back = crate::ItemStack::from_wire(&wire);
        assert_eq!(back.as_present(), Some(&stack));
        ModItems::clear_bindings();
        assert!(crate::ItemStack::from_wire(&wire).is_empty());
        ModItems::register(&[]);
    }

    #[test]
    fn a_vanilla_or_taken_id_is_refused() {
        let _guard = serial();
        let other = ModItemDefinition::new("gems:opal").with(&MaxStackSize { count: 1 });
        ModItems::register(&[ruby(), other]);
        assert_eq!(
            ModItems::bind("gems:ruby", ItemKind::Stone.to_u32()),
            Err(ItemBindError::Vanilla(ItemKind::Stone))
        );
        assert_eq!(
            ModItems::bind("gems:none", FIRST_FREE_SERVER_ID),
            Err(ItemBindError::Unknown)
        );
        ModItems::bind("gems:ruby", FIRST_FREE_SERVER_ID).unwrap();
        assert_eq!(
            ModItems::bind("gems:opal", FIRST_FREE_SERVER_ID),
            Err(ItemBindError::Taken("gems:ruby".to_owned()))
        );
        ModItems::clear_bindings();
        ModItems::register(&[]);
    }
}
