use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use zip::ZipArchive;

use crate::discovery::{ModPackage, ModSource};

pub const DEFAULT_QUOTA_BYTES: u64 = 256 << 20;
const ENTRY_COST: u64 = 512;
const WORLDS_DIR: &str = "worlds";
const PACKAGE_CACHE_DIR: &str = ".package-cache";
const PICKED_DIR: &str = ".picked";
const MAX_EXTRACTED_BYTES: u64 = 512 << 20;
const MAX_EXTRACTED_ENTRIES: usize = 20_000;
const MAX_WORLD_NAME_CHARS: usize = 48;
const DEFAULT_SERVER_PORT_SUFFIX: &str = ":25565";
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// A world's name in a mod's data folder, derived from the server address or
/// the singleplayer world so that no input can name another path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldKey(String);

impl WorldKey {
    #[must_use]
    pub fn server(address: &str) -> Self {
        let address = address.trim().to_lowercase();
        let address = address
            .strip_suffix(DEFAULT_SERVER_PORT_SUFFIX)
            .unwrap_or(&address);
        Self::new("server", address)
    }

    #[must_use]
    pub fn singleplayer(world: &str) -> Self {
        Self::new("singleplayer", world)
    }

    fn new(kind: &str, name: &str) -> Self {
        let readable: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .take(MAX_WORLD_NAME_CHARS)
            .collect();
        let hash = [kind, name].iter().fold(FNV_OFFSET, |hash, part| {
            part.bytes().chain([0]).fold(hash, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
            })
        });
        Self(format!("{kind}-{readable}-{hash:016x}"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where mods keep files. `<root>/<id>/` is a mod's `/data` and
/// `<root>/<id>/worlds/<key>/` its `/world`; `<root>/.package-cache/<id>/`
/// holds a zip mod's contents, extracted for its read-only `/mod`. A mod's
/// settings are `<config_dir>/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModStorage {
    pub root: PathBuf,
    pub config_dir: PathBuf,
    pub quota_bytes: u64,
}

impl ModStorage {
    #[must_use]
    pub fn new(root: PathBuf, config_dir: PathBuf) -> Self {
        Self {
            root,
            config_dir,
            quota_bytes: DEFAULT_QUOTA_BYTES,
        }
    }

    #[must_use]
    pub fn config_file(&self, id: &str) -> PathBuf {
        self.config_dir.join(format!("{id}.json"))
    }

    /// A mod's persisted state segments are `<config_dir>/<id>.state.json`.
    #[must_use]
    pub fn state_file(&self, id: &str) -> PathBuf {
        self.config_dir.join(format!("{id}.state.json"))
    }

    #[must_use]
    pub fn data_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    #[must_use]
    pub fn world_dir(&self, id: &str, world: &WorldKey) -> PathBuf {
        self.data_dir(id).join(WORLDS_DIR).join(world.as_str())
    }

    /// The bytes of the files in a mod's data folder, for the mod list.
    #[must_use]
    pub fn data_size(&self, id: &str) -> u64 {
        usage(&self.data_dir(id), 0)
    }

    /// Deletes everything a mod saved. Files the mod still has open go with
    /// the folder's entries but keep working until it closes them.
    pub fn clear_data(&self, id: &str) -> io::Result<()> {
        match fs::read_dir(self.data_dir(id)) {
            Ok(entries) => {
                for entry in entries {
                    let path = entry?.path();
                    if path.is_dir() && !path.is_symlink() {
                        fs::remove_dir_all(path)?;
                    } else {
                        fs::remove_file(path)?;
                    }
                }
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Where the files a mod's player picked are copied to.
    #[must_use]
    pub(crate) fn picked_dir(&self, id: &str) -> PathBuf {
        self.root.join(PICKED_DIR).join(id)
    }

    /// The folder a mod's `/mod` shows: the package folder itself, or a zip
    /// extracted anew so a changed archive is never served stale.
    pub(crate) fn package_dir(&self, package: &ModPackage) -> io::Result<PathBuf> {
        match &package.source {
            ModSource::Folder(dir) => Ok(dir.clone()),
            ModSource::Zip(zip) => {
                let dest = self.root.join(PACKAGE_CACHE_DIR).join(&package.manifest.id);
                extract_zip(zip, &dest)?;
                Ok(dest)
            }
        }
    }
}

/// A mod's size budget, shared by its `/data` and `/world`. `used` counts
/// every byte a write may have added, so it only ever errs high; when a write
/// would pass the limit the folder is measured again before refusing it.
pub(crate) struct Quota {
    root: PathBuf,
    limit: u64,
    used: Mutex<u64>,
}

impl Quota {
    pub(crate) fn new(root: PathBuf, limit: u64) -> Arc<Self> {
        let used = usage(&root, ENTRY_COST);
        Arc::new(Self {
            root,
            limit,
            used: Mutex::new(used),
        })
    }

    pub(crate) fn charge_bytes(&self, bytes: u64) -> bool {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        if used.saturating_add(bytes) > self.limit {
            *used = usage(&self.root, ENTRY_COST);
        }
        match used.checked_add(bytes) {
            Some(total) if total <= self.limit => {
                *used = total;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn charge_entry(&self) -> bool {
        self.charge_bytes(ENTRY_COST)
    }
}

fn usage(root: &Path, entry_cost: u64) -> u64 {
    let mut total = 0u64;
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.path().symlink_metadata() else {
                continue;
            };
            total = total.saturating_add(entry_cost);
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn extract_zip(zip: &Path, dest: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dest) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::create_dir_all(dest)?;
    let mut archive = ZipArchive::new(File::open(zip)?)?;
    if archive.len() > MAX_EXTRACTED_ENTRIES {
        return Err(io::Error::other("zip has too many entries"));
    }
    let mut remaining = MAX_EXTRACTED_BYTES;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        if entry.is_symlink() {
            continue;
        }
        let target = dest.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let written = io::copy(
            &mut (&mut entry).take(remaining + 1),
            &mut File::create(&target)?,
        )?;
        remaining = remaining
            .checked_sub(written)
            .ok_or_else(|| io::Error::other("zip is too large to extract"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::TempDir;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::blocks::BlockSet;
    use crate::manifest::Manifest;
    use crate::screens::ScreenSet;

    fn zip_package(root: &Path, entries: &[&str]) -> ModPackage {
        let path = root.join("pack.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for name in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"data").unwrap();
        }
        zip.finish().unwrap();
        ModPackage {
            manifest: Manifest::parse(
                r#"{"schemaVersion":1,"id":"packed","version":"1.0.0","wasm":"mod.wasm","hooks":[]}"#,
            )
            .unwrap(),
            source: ModSource::Zip(path),
            blocks: BlockSet::default(),
            items: crate::ItemSet::default(),
            screens: ScreenSet::default(),
        }
    }

    #[test]
    fn world_keys_cannot_name_another_path() {
        for hostile in ["../../etc", "a/b", "C:\\x", "..", "", "\0"] {
            let key = WorldKey::server(hostile);
            assert!(
                !key.as_str().contains(['/', '\\', '\0', ':']),
                "{hostile:?}"
            );
            assert!(key.as_str().starts_with("server-"));
        }
    }

    #[test]
    fn world_keys_are_stable_and_distinguish_worlds() {
        assert_eq!(
            WorldKey::server("Play.Example.com:25565"),
            WorldKey::server("play.example.com")
        );
        assert_ne!(WorldKey::server("a_b"), WorldKey::server("a:b"));
        assert_ne!(WorldKey::server("x"), WorldKey::singleplayer("x"));
        assert_eq!(
            WorldKey::singleplayer("New World").as_str().len(),
            "singleplayer-".len() + "New_World".len() + 17
        );
    }

    #[test]
    fn quota_refuses_past_the_limit_and_recounts_after_deletes() {
        let dir = TempDir::new().unwrap();
        let quota = Quota::new(dir.path().to_owned(), 2000);
        fs::write(dir.path().join("f"), vec![0; 900]).unwrap();
        assert!(quota.charge_bytes(900));
        assert!(quota.charge_bytes(900));
        assert!(quota.charge_bytes(500));
        assert!(!quota.charge_bytes(700));
        fs::remove_file(dir.path().join("f")).unwrap();
        assert!(quota.charge_bytes(700));
        assert!(!quota.charge_bytes(u64::MAX));
    }

    #[test]
    fn quota_counts_entries_so_empty_files_are_bounded() {
        let dir = TempDir::new().unwrap();
        let quota = Quota::new(dir.path().to_owned(), ENTRY_COST * 3);
        let created = (0..10)
            .filter(|i| {
                let allowed = quota.charge_entry();
                if allowed {
                    File::create(dir.path().join(i.to_string())).unwrap();
                }
                allowed
            })
            .count();
        assert_eq!(created, 3);
    }

    #[test]
    fn size_and_clear_cover_nested_files() {
        let root = TempDir::new().unwrap();
        let storage = ModStorage::new(root.path().to_owned(), root.path().join("config"));
        let nested = storage.world_dir("m", &WorldKey::singleplayer("w"));
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("a"), [0; 10]).unwrap();
        fs::write(storage.data_dir("m").join("b"), [0; 5]).unwrap();
        assert_eq!(storage.data_size("m"), 15);
        storage.clear_data("m").unwrap();
        assert_eq!(storage.data_size("m"), 0);
        assert!(storage.data_dir("m").is_dir());
        storage.clear_data("never_loaded").unwrap();
    }

    #[test]
    fn zip_packages_extract_without_escaping() {
        let root = TempDir::new().unwrap();
        let storage = ModStorage::new(root.path().join("mod-data"), root.path().join("config"));
        let package = zip_package(root.path(), &["mod.wasm", "sub/x.txt", "../evil.txt"]);
        let dir = storage.package_dir(&package).unwrap();
        assert!(dir.join("mod.wasm").is_file());
        assert!(dir.join("sub/x.txt").is_file());
        assert!(!dir.parent().unwrap().join("evil.txt").exists());
        assert!(!root.path().join("mod-data/evil.txt").exists());

        let replaced = zip_package(root.path(), &["other.txt"]);
        let dir = storage.package_dir(&replaced).unwrap();
        assert!(dir.join("other.txt").is_file());
        assert!(!dir.join("mod.wasm").exists());
    }
}
