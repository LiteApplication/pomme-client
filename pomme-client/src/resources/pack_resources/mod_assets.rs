//! The assets a mod brings: `assets/<mod id>/` of its package, held in memory
//! as a resource pack that only ever has the mod's own namespace.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, Cursor};
use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value;

use super::path::{validate_namespace, validate_path, validate_root_path};
use super::{IoSupplier, PackMetadataResources, PackResources, PackType, ResourceOutput};
use crate::resources::packs::{PackLocationInfo, PackMetadata, ResourcesSupplier};
use crate::resources::resource::{ReadStream, ResourceId};

type Files = Arc<BTreeMap<ResourceId, Arc<[u8]>>>;

pub(crate) struct ModPackResources {
    location: PackLocationInfo,
    namespace: String,
    files: Files,
}

/// The files of one mod, read from its package when the pack is made. A file
/// whose path is not a valid resource path is left out.
pub(crate) struct ModResourcesSupplier {
    namespace: String,
    files: Files,
}

impl ModResourcesSupplier {
    pub(crate) fn new(namespace: String, files: Vec<(String, Vec<u8>)>) -> Self {
        let files = files
            .into_iter()
            .filter_map(|(path, bytes)| {
                let id = ResourceId::from_parts(&namespace, &path).ok()?;
                Some((id, Arc::from(bytes)))
            })
            .collect();
        Self {
            namespace,
            files: Arc::new(files),
        }
    }

    fn open(&self, location: &PackLocationInfo) -> ModPackResources {
        ModPackResources {
            location: location.clone(),
            namespace: self.namespace.clone(),
            files: Arc::clone(&self.files),
        }
    }
}

impl ResourcesSupplier for ModResourcesSupplier {
    fn open_metadata(
        &self,
        location: &PackLocationInfo,
    ) -> io::Result<Rc<dyn PackMetadataResources>> {
        Ok(Rc::new(self.open(location)))
    }

    fn open_resources(
        &self,
        location: &PackLocationInfo,
        _metadata: &PackMetadata,
    ) -> io::Result<Vec<Rc<dyn PackResources>>> {
        Ok(vec![Rc::new(self.open(location))])
    }
}

impl PackMetadataResources for ModPackResources {
    fn location(&self) -> &PackLocationInfo {
        &self.location
    }

    fn get_root_resource(&self, path: &[&str]) -> io::Result<Option<IoSupplier<ReadStream>>> {
        validate_root_path(path)?;
        let ["assets", namespace, resource_path @ ..] = path else {
            return Ok(None);
        };
        Ok(ResourceId::from_parts(namespace, &resource_path.join("/"))
            .ok()
            .and_then(|id| self.supplier(&id)))
    }

    fn metadata_section_json(&self, _name: &str) -> io::Result<Option<Value>> {
        Ok(None)
    }

    fn close(&self) -> io::Result<()> {
        Ok(())
    }
}

impl ModPackResources {
    fn supplier(&self, id: &ResourceId) -> Option<IoSupplier<ReadStream>> {
        let bytes = Arc::clone(self.files.get(id)?);
        Some(Arc::new(move || {
            Ok(Box::new(Cursor::new(Arc::clone(&bytes))) as ReadStream)
        }))
    }
}

impl PackResources for ModPackResources {
    fn get_resource(
        &self,
        _pack_type: PackType,
        id: &ResourceId,
    ) -> io::Result<Option<IoSupplier<ReadStream>>> {
        validate_namespace(id.namespace())?;
        validate_path(id.path())?;
        Ok(self.supplier(id))
    }

    fn list_resources(
        &self,
        _pack_type: PackType,
        namespace: &str,
        directory: &str,
        output: &mut ResourceOutput<'_>,
    ) -> io::Result<()> {
        validate_namespace(namespace)?;
        if directory.is_empty() || namespace != self.namespace {
            return Ok(());
        }
        validate_path(directory)?;
        for id in self.files.keys().filter(|id| id.is_under(directory)) {
            if let Some(supplier) = self.supplier(id) {
                output(id.clone(), supplier);
            }
        }
        Ok(())
    }

    fn get_namespaces(&self, _pack_type: PackType) -> io::Result<HashSet<String>> {
        Ok(HashSet::from([self.namespace.clone()]))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;
    use crate::resources::resource_id;

    fn pack() -> ModPackResources {
        let supplier = ModResourcesSupplier::new(
            "copperworks".to_owned(),
            vec![
                ("textures/block/pipe.png".to_owned(), b"png".to_vec()),
                ("blockstates/pipe.json".to_owned(), b"{}".to_vec()),
                ("Bad Name.txt".to_owned(), b"x".to_vec()),
            ],
        );
        supplier.open(&PackLocationInfo::test("mod/copperworks"))
    }

    #[test]
    fn a_mod_pack_serves_its_files_in_its_own_namespace_only() {
        let pack = pack();
        let read = |id: &ResourceId| {
            let mut bytes = Vec::new();
            pack.get_resource(PackType::ClientResources, id)
                .unwrap()
                .map(|supplier| supplier().unwrap().read_to_end(&mut bytes).unwrap());
            bytes
        };
        assert_eq!(
            read(&resource_id!("copperworks:textures/block/pipe.png")),
            b"png"
        );
        assert!(read(&resource_id!("minecraft:textures/block/pipe.png")).is_empty());
        assert_eq!(
            pack.get_namespaces(PackType::ClientResources).unwrap(),
            HashSet::from(["copperworks".to_owned()])
        );
    }

    #[test]
    fn listing_stays_under_the_directory_and_skips_invalid_paths() {
        let pack = pack();
        let mut listed = Vec::new();
        pack.list_resources(
            PackType::ClientResources,
            "copperworks",
            "textures",
            &mut |id, _| {
                listed.push(id.to_string());
            },
        )
        .unwrap();
        assert_eq!(listed, ["copperworks:textures/block/pipe.png"]);
        let mut other = 0;
        pack.list_resources(
            PackType::ClientResources,
            "minecraft",
            "textures",
            &mut |_, _| {
                other += 1;
            },
        )
        .unwrap();
        assert_eq!(other, 0);
        assert_eq!(pack.files.len(), 2);
    }
}
