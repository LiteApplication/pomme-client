//! The registry import of bridge mods: a bridge learns from its loader's own
//! packets which state ids a server gave the blocks of a content mod, and
//! binds them here. The host compares the server's property layout with the
//! one the mod declared before the client uses the ids.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, Lower};

use crate::blocks::BlockProperty;
use crate::host::{ModState, interface};

const MAX_QUEUED_BINDINGS: usize = 8192;

/// A block's properties and their values, in the order its states are numbered.
pub type Layout = Vec<(String, Vec<String>)>;

/// What a bridge needs to place the blocks of a registry sync in the state id
/// space: how many states each block the client knows has. The client gives
/// the vanilla blocks in registry order, the host the blocks the installed mods
/// declare; both are shared by every mod and worker of a host.
#[derive(Default)]
pub(crate) struct BlockLayouts(Mutex<KnownBlocks>);

#[derive(Default)]
struct KnownBlocks {
    vanilla: Vec<(String, u32)>,
    declared: Vec<(String, Layout)>,
}

impl BlockLayouts {
    fn lock(&self) -> MutexGuard<'_, KnownBlocks> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_vanilla(&self, counts: Vec<(String, u32)>) {
        self.lock().vanilla = counts;
    }

    pub(crate) fn set_declared(&self, declared: Vec<(String, Layout)>) {
        self.lock().declared = declared;
    }

    fn state_counts(&self) -> Vec<(String, u32)> {
        let known = self.lock();
        let declared = known
            .declared
            .iter()
            .map(|(block, layout)| (block.clone(), state_count(layout)));
        known.vanilla.iter().cloned().chain(declared).collect()
    }

    fn declared_layout(&self, block: &str) -> Option<Layout> {
        let known = self.lock();
        known
            .declared
            .iter()
            .find(|(name, _)| name == block)
            .map(|(_, layout)| layout.clone())
    }
}

/// How many states a block with these properties has.
#[must_use]
pub fn state_count(layout: &[(String, Vec<String>)]) -> u32 {
    layout
        .iter()
        .map(|(_, values)| u32::try_from(values.len()).unwrap_or(u32::MAX))
        .fold(1, u32::saturating_mul)
}

/// A block of a content mod and where a server numbers its states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockBinding {
    /// `<mod id>:<block id>`.
    pub block: String,
    pub first_state: u32,
    /// The server's properties of the block, with their values, in the
    /// order its states are numbered.
    pub properties: Vec<(String, Vec<String>)>,
}

/// A menu type of a content mod and the registry id the server gives it,
/// as its open-screen packet carries it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuBinding {
    /// `<mod id>:<menu name>`.
    pub menu: String,
    pub id: u32,
}

/// An item of a content mod and the registry id the server gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemBinding {
    /// `<mod id>:<item id>`.
    pub item: String,
    pub id: u32,
}

#[derive(ComponentType, Lift, Lower, Debug, Clone, Copy, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
pub(crate) enum BindError {
    #[component(name = "not-a-bridge")]
    NotABridge,
    #[component(name = "full")]
    Full,
}

#[derive(Default)]
struct Queued {
    blocks: Vec<BlockBinding>,
    menus: Vec<MenuBinding>,
    items: Vec<ItemBinding>,
    bound_items: Vec<ItemBinding>,
    bound_blocks: Vec<BlockBinding>,
    bound_menus: Vec<MenuBinding>,
    state_count: Option<u32>,
    bound_state_count: Option<u32>,
}

/// The block and menu bindings a bridge made since the client last took them.
/// A mod's worker instances share the queue of its main instance.
#[derive(Clone, Default)]
pub(crate) struct ModBindings {
    bridge: bool,
    queued: Arc<Mutex<Queued>>,
    layouts: Arc<BlockLayouts>,
}

impl ModBindings {
    pub(crate) fn new(bridge: bool, layouts: &Arc<BlockLayouts>) -> Self {
        Self {
            bridge,
            queued: Arc::default(),
            layouts: Arc::clone(layouts),
        }
    }

    fn queue(&self) -> MutexGuard<'_, Queued> {
        self.queued.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check_room(&self, queued: usize) -> Result<(), BindError> {
        if !self.bridge {
            return Err(BindError::NotABridge);
        }
        if queued >= MAX_QUEUED_BINDINGS {
            return Err(BindError::Full);
        }
        Ok(())
    }

    fn bind(&mut self, binding: BlockBinding) -> Result<(), BindError> {
        let mut queue = self.queue();
        self.check_room(queue.blocks.len())?;
        queue.blocks.push(binding);
        Ok(())
    }

    fn bind_menu(&mut self, binding: MenuBinding) -> Result<(), BindError> {
        let mut queue = self.queue();
        self.check_room(queue.menus.len())?;
        queue.menus.push(binding);
        Ok(())
    }

    fn bind_item(&mut self, binding: ItemBinding) -> Result<(), BindError> {
        let mut queue = self.queue();
        self.check_room(queue.items.len())?;
        queue.items.push(binding);
        Ok(())
    }

    pub(crate) fn take_items(&mut self) -> Vec<ItemBinding> {
        std::mem::take(&mut self.queue().items)
    }

    /// Notes the item bindings the client took up, for `bound-items`.
    pub(crate) fn remember_items(&self, items: &[ItemBinding]) {
        let mut queue = self.queue();
        for binding in items {
            queue.bound_items.retain(|known| known.item != binding.item);
            queue.bound_items.push(binding.clone());
        }
    }

    fn bound_items(&self) -> Vec<(String, u32)> {
        self.queue()
            .bound_items
            .iter()
            .map(|binding| (binding.item.clone(), binding.id))
            .collect()
    }

    pub(crate) fn take(&mut self) -> Vec<BlockBinding> {
        std::mem::take(&mut self.queue().blocks)
    }

    pub(crate) fn take_menus(&mut self) -> Vec<MenuBinding> {
        std::mem::take(&mut self.queue().menus)
    }

    /// Notes the bindings the client took up, for `bound-blocks` and
    /// `bound-menus`.
    pub(crate) fn remember(&self, blocks: &[BlockBinding], menus: &[MenuBinding]) {
        let mut queue = self.queue();
        for binding in blocks {
            queue
                .bound_blocks
                .retain(|known| known.block != binding.block);
            queue.bound_blocks.push(binding.clone());
        }
        for binding in menus {
            queue.bound_menus.retain(|known| known.menu != binding.menu);
            queue.bound_menus.push(binding.clone());
        }
    }

    pub(crate) fn forget(&self) {
        let mut queue = self.queue();
        queue.bound_blocks.clear();
        queue.bound_menus.clear();
        queue.bound_items.clear();
        queue.bound_state_count = None;
    }

    fn declare_state_count(&self, count: u32) -> Result<(), BindError> {
        self.check_room(0)?;
        self.queue().state_count = Some(count);
        Ok(())
    }

    /// The server's block state count a bridge declared since the last call.
    pub(crate) fn take_state_count(&self) -> Option<u32> {
        self.queue().state_count.take()
    }

    pub(crate) fn remember_state_count(&self, count: u32) {
        self.queue().bound_state_count = Some(count);
    }

    /// What `from` had taken up, for a new instance of the same mod.
    pub(crate) fn inherit(&self, from: &Self) {
        let (blocks, menus) = {
            let queue = from.queue();
            (queue.bound_blocks.clone(), queue.bound_menus.clone())
        };
        self.remember(&blocks, &menus);
        let items = from.queue().bound_items.clone();
        self.remember_items(&items);
        if let Some(count) = from.queue().bound_state_count {
            self.remember_state_count(count);
        }
    }

    fn bound_blocks(&self) -> Vec<(String, u32)> {
        self.queue()
            .bound_blocks
            .iter()
            .map(|binding| (binding.block.clone(), binding.first_state))
            .collect()
    }

    fn bound_menus(&self) -> Vec<(String, u32)> {
        self.queue()
            .bound_menus
            .iter()
            .map(|binding| (binding.menu.clone(), binding.id))
            .collect()
    }
}

/// How the server's properties differ from the declared ones, or none when
/// they are the same names with the same values in the same order.
#[must_use]
pub fn layout_difference(
    declared: &[BlockProperty],
    server: &[(String, Vec<String>)],
) -> Option<String> {
    let same = declared.len() == server.len()
        && declared
            .iter()
            .zip(server)
            .all(|(own, (name, values))| own.name == *name && own.values == *values);
    (!same).then(|| {
        format!(
            "the server numbers its states by {}, the mod declares {}",
            describe(
                server
                    .iter()
                    .map(|(name, values)| (name.as_str(), values.as_slice()))
            ),
            describe(
                declared
                    .iter()
                    .map(|own| (own.name.as_str(), own.values.as_slice()))
            ),
        )
    })
}

fn describe<'a>(properties: impl Iterator<Item = (&'a str, &'a [String])>) -> String {
    let parts: Vec<String> = properties
        .map(|(name, values)| format!("{name} [{}]", values.join(", ")))
        .collect();
    if parts.is_empty() {
        "no properties".to_owned()
    } else {
        parts.join(", ")
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut registry = linker.instance(&interface("registry"))?;
    registry.func_wrap(
        "bind-block",
        |mut store: StoreContextMut<'_, ModState>,
         (block, first_state, properties): (String, u32, Vec<(String, Vec<String>)>)| {
            let binding = BlockBinding {
                block,
                first_state,
                properties,
            };
            Ok((store.data_mut().bindings.bind(binding),))
        },
    )?;
    registry.func_wrap(
        "bind-menu",
        |mut store: StoreContextMut<'_, ModState>, (menu, id): (String, u32)| {
            let binding = MenuBinding { menu, id };
            Ok((store.data_mut().bindings.bind_menu(binding),))
        },
    )?;
    registry.func_wrap(
        "bind-item",
        |mut store: StoreContextMut<'_, ModState>, (item, id): (String, u32)| {
            let binding = ItemBinding { item, id };
            Ok((store.data_mut().bindings.bind_item(binding),))
        },
    )?;
    registry.func_wrap(
        "bound-items",
        |store: StoreContextMut<'_, ModState>, (): ()| Ok((store.data().bindings.bound_items(),)),
    )?;
    registry.func_wrap(
        "declare-state-count",
        |store: StoreContextMut<'_, ModState>, (count,): (u32,)| {
            Ok((store.data().bindings.declare_state_count(count),))
        },
    )?;
    registry.func_wrap(
        "bound-state-count",
        |store: StoreContextMut<'_, ModState>, (): ()| {
            Ok((store.data().bindings.queue().bound_state_count,))
        },
    )?;
    registry.func_wrap(
        "state-counts",
        |store: StoreContextMut<'_, ModState>, (): ()| {
            Ok((store.data().bindings.layouts.state_counts(),))
        },
    )?;
    registry.func_wrap(
        "declared-layout",
        |store: StoreContextMut<'_, ModState>, (block,): (String,)| {
            Ok((store.data().bindings.layouts.declared_layout(&block),))
        },
    )?;
    registry.func_wrap(
        "bound-blocks",
        |store: StoreContextMut<'_, ModState>, (): ()| Ok((store.data().bindings.bound_blocks(),)),
    )?;
    registry.func_wrap(
        "bound-menus",
        |store: StoreContextMut<'_, ModState>, (): ()| Ok((store.data().bindings.bound_menus(),)),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bindings(bridge: bool) -> ModBindings {
        ModBindings::new(bridge, &Arc::default())
    }

    #[test]
    fn a_blocks_state_count_is_the_product_of_its_values() {
        let layout = |properties: &[(&str, usize)]| -> Layout {
            properties
                .iter()
                .map(|(name, count)| {
                    (
                        (*name).to_owned(),
                        (0..*count).map(|n| n.to_string()).collect(),
                    )
                })
                .collect()
        };
        assert_eq!(state_count(&layout(&[])), 1);
        assert_eq!(state_count(&layout(&[("axis", 3), ("lit", 2)])), 6);
        let layouts = BlockLayouts::default();
        layouts.set_vanilla(vec![("minecraft:air".to_owned(), 1)]);
        layouts.set_declared(vec![("pipes:pipe".to_owned(), layout(&[("axis", 3)]))]);
        assert_eq!(
            layouts.state_counts(),
            [
                ("minecraft:air".to_owned(), 1),
                ("pipes:pipe".to_owned(), 3)
            ]
        );
        assert_eq!(
            layouts.declared_layout("pipes:pipe"),
            Some(layout(&[("axis", 3)]))
        );
        assert_eq!(layouts.declared_layout("minecraft:air"), None);
    }

    fn declared() -> Vec<BlockProperty> {
        vec![
            BlockProperty {
                name: "axis".into(),
                values: vec!["x".into(), "y".into(), "z".into()],
            },
            BlockProperty {
                name: "lit".into(),
                values: vec!["true".into(), "false".into()],
            },
        ]
    }

    fn server(properties: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        properties
            .iter()
            .map(|(name, values)| {
                (
                    (*name).to_owned(),
                    values.iter().map(|value| (*value).to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn the_same_names_values_and_order_are_the_same_layout() {
        let same = server(&[("axis", &["x", "y", "z"]), ("lit", &["true", "false"])]);
        assert_eq!(layout_difference(&declared(), &same), None);
        assert_eq!(layout_difference(&[], &[]), None);
    }

    #[test]
    fn a_different_order_value_or_property_is_named() {
        let swapped = server(&[("lit", &["true", "false"]), ("axis", &["x", "y", "z"])]);
        let reordered = server(&[("axis", &["z", "y", "x"]), ("lit", &["true", "false"])]);
        let fewer = server(&[("axis", &["x", "y", "z"])]);
        for given in [swapped, reordered, fewer] {
            assert!(layout_difference(&declared(), &given).is_some());
        }
        let message = layout_difference(&declared(), &[]).unwrap();
        assert!(message.contains("no properties") && message.contains("axis [x, y, z]"));
    }

    #[test]
    fn only_a_bridge_binds_and_the_queue_is_bounded() {
        let binding = |n: u32| BlockBinding {
            block: "pipes:pipe".into(),
            first_state: n,
            properties: Vec::new(),
        };
        let mut plain = bindings(false);
        assert_eq!(plain.bind(binding(1)), Err(BindError::NotABridge));
        let mut bridge = bindings(true);
        for n in 0..MAX_QUEUED_BINDINGS {
            assert_eq!(bridge.bind(binding(n as u32)), Ok(()));
        }
        assert_eq!(bridge.bind(binding(0)), Err(BindError::Full));
        assert_eq!(bridge.take().len(), MAX_QUEUED_BINDINGS);
        assert!(bridge.take().is_empty());
    }

    #[test]
    fn a_workers_bindings_reach_the_main_instances_queue() {
        let mut main = bindings(true);
        let mut worker = main.clone();
        let binding = BlockBinding {
            block: "pipes:pipe".into(),
            first_state: 3,
            properties: Vec::new(),
        };
        assert_eq!(worker.bind(binding.clone()), Ok(()));
        assert_eq!(main.take(), vec![binding]);
        assert!(worker.take().is_empty());
    }

    #[test]
    fn only_a_bridge_declares_the_state_count_and_it_is_taken_once() {
        assert_eq!(
            bindings(false).declare_state_count(5),
            Err(BindError::NotABridge)
        );
        let bridge = bindings(true);
        assert_eq!(bridge.declare_state_count(40000), Ok(()));
        assert_eq!(bridge.take_state_count(), Some(40000));
        assert_eq!(bridge.take_state_count(), None);
        let reloaded = bindings(true);
        bridge.remember_state_count(40000);
        reloaded.inherit(&bridge);
        assert_eq!(reloaded.queue().bound_state_count, Some(40000));
    }

    #[test]
    fn item_bindings_are_for_bridges_bounded_apart_and_remembered() {
        let item = |n: u32| ItemBinding {
            item: "gems:ruby".into(),
            id: n,
        };
        let mut plain = bindings(false);
        assert_eq!(plain.bind_item(item(1)), Err(BindError::NotABridge));
        let mut bridge = bindings(true);
        for n in 0..MAX_QUEUED_BINDINGS {
            assert_eq!(bridge.bind_item(item(n as u32)), Ok(()));
        }
        assert_eq!(bridge.bind_item(item(0)), Err(BindError::Full));
        assert_eq!(
            bridge.bind(BlockBinding {
                block: "a:b".into(),
                first_state: 1,
                properties: Vec::new()
            }),
            Ok(())
        );
        assert_eq!(bridge.take_items().len(), MAX_QUEUED_BINDINGS);
        bridge.remember_items(&[item(7), item(8)]);
        assert_eq!(bridge.bound_items(), [("gems:ruby".to_owned(), 8)]);
        let reloaded = bindings(true);
        reloaded.inherit(&bridge);
        assert_eq!(reloaded.bound_items(), [("gems:ruby".to_owned(), 8)]);
        reloaded.forget();
        assert!(reloaded.bound_items().is_empty());
    }

    #[test]
    fn menu_bindings_are_for_bridges_and_bounded_apart_from_the_blocks() {
        let menu = |n: u32| MenuBinding {
            menu: "vault:vault".into(),
            id: n,
        };
        let mut plain = bindings(false);
        assert_eq!(plain.bind_menu(menu(1)), Err(BindError::NotABridge));
        let mut bridge = bindings(true);
        for n in 0..MAX_QUEUED_BINDINGS {
            assert_eq!(bridge.bind_menu(menu(n as u32)), Ok(()));
        }
        assert_eq!(bridge.bind_menu(menu(0)), Err(BindError::Full));
        let block = BlockBinding {
            block: "vault:vault".into(),
            first_state: 1,
            properties: Vec::new(),
        };
        assert_eq!(bridge.bind(block), Ok(()));
        assert_eq!(bridge.take_menus().len(), MAX_QUEUED_BINDINGS);
        assert!(bridge.take_menus().is_empty());
        assert_eq!(bridge.take().len(), 1);
    }
}
