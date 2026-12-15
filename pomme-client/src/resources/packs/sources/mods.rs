//! The packs of the mods that are on: each holds one mod's assets, is
//! required, and sits just above the stock assets, below the player's packs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

use super::RepositorySource;
use crate::chat_component::Component;
use crate::resources::pack_resources::ModResourcesSupplier;
use crate::resources::packs::{
    Pack, PackCompat, PackEnablementConfig, PackId, PackLocationInfo, PackMetadata, PackPosition,
};

const ENABLEMENT: PackEnablementConfig = PackEnablementConfig {
    required: true,
    default_position: PackPosition::Bottom,
    fixed_position: true,
};

/// One mod's files, by path under `assets/<mod id>/`.
pub(crate) struct ModAssets {
    pub(crate) mod_id: String,
    pub(crate) title: String,
    pub(crate) files: Vec<(String, Vec<u8>)>,
}

/// Box a clone in the repository and keep this handle to set the mods; the
/// repository takes them on its next reload.
#[derive(Clone, Default)]
pub(crate) struct ModRepositorySource {
    state: Rc<RefCell<ModState>>,
}

#[derive(Default)]
struct ModState {
    mods: Vec<(String, String, Rc<ModResourcesSupplier>)>,
    ids: HashMap<String, PackId>,
}

impl ModRepositorySource {
    pub(crate) fn set_mods(&self, mods: Vec<ModAssets>) {
        self.state.borrow_mut().mods = mods
            .into_iter()
            .map(|assets| {
                let supplier = ModResourcesSupplier::new(assets.mod_id.clone(), assets.files);
                (assets.mod_id, assets.title, Rc::new(supplier))
            })
            .collect();
    }

    pub(crate) fn is_mod_pack(&self, id: &PackId) -> bool {
        self.state.borrow().ids.values().any(|known| known == id)
    }
}

impl RepositorySource for ModRepositorySource {
    fn load_packs(&mut self) -> io::Result<Vec<Pack>> {
        let mut state = self.state.borrow_mut();
        let ModState { mods, ids } = &mut *state;
        let packs = mods
            .iter()
            .map(|(mod_id, title, resources)| {
                let id = ids
                    .entry(mod_id.clone())
                    .or_insert_with(PackId::allocate)
                    .clone();
                let location = PackLocationInfo {
                    id: format!("mod/{mod_id}"),
                    title: Component::text(title.clone()),
                    known_pack_info: None,
                };
                let metadata = PackMetadata {
                    description: Component::text(title.clone()),
                    compatibility: PackCompat::Compatible,
                    overlays: Vec::new(),
                };
                Pack::with_id(id, location, metadata, ENABLEMENT, resources.clone())
            })
            .collect();
        Ok(packs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets(mod_id: &str) -> ModAssets {
        ModAssets {
            mod_id: mod_id.to_owned(),
            title: mod_id.to_owned(),
            files: Vec::new(),
        }
    }

    #[test]
    fn a_mod_keeps_its_pack_id_across_loads() {
        let mut source = ModRepositorySource::default();
        source.set_mods(vec![assets("a"), assets("b")]);
        let first: Vec<_> = source
            .load_packs()
            .unwrap()
            .iter()
            .map(|p| p.id().clone())
            .collect();
        source.set_mods(vec![assets("b")]);
        let second = source.load_packs().unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].id(), &first[1]);
        assert_eq!(source.load_packs().unwrap().len(), 1);
        assert!(source.is_mod_pack(&first[0]));
    }

    #[test]
    fn mod_packs_are_required_and_fixed_at_the_bottom() {
        let mut source = ModRepositorySource::default();
        source.set_mods(vec![assets("a")]);
        let packs = source.load_packs().unwrap();
        assert_eq!(packs[0].enablement_config(), ENABLEMENT);
        assert_eq!(packs[0].location().id, "mod/a");
    }
}
