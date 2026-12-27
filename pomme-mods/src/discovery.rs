use std::borrow::Cow;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use thiserror::Error;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::blocks::{BLOCKS_DIR, BlockError, BlockSet, MAX_BLOCK_FILE_BYTES};
use crate::items::{ITEMS_DIR, ItemError, ItemSet, MAX_ITEM_FILE_BYTES};
use crate::manifest::{Manifest, ManifestError};
use crate::screens::{MAX_SCREEN_FILE_BYTES, SCREENS_DIR, ScreenError, ScreenSet};

pub const MANIFEST_FILE: &str = "pomme.mod.json";
const MAX_MANIFEST_BYTES: u64 = 1 << 20;
const MAX_WASM_BYTES: u64 = 64 << 20;
const MAX_ASSET_BYTES: u64 = 8 << 20;
const ASSETS_DIR: &str = "assets";
const MAX_PACKAGE_ASSET_BYTES: u64 = 256 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSource {
    Folder(PathBuf),
    Zip(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModPackage {
    pub manifest: Manifest,
    pub source: ModSource,
    pub blocks: BlockSet,
    pub items: ItemSet,
    pub screens: ScreenSet,
}

impl ModPackage {
    /// The bytes of the manifest's wasm entry, capped at `MAX_WASM_BYTES`.
    pub fn read_wasm(&self) -> Result<Vec<u8>, LoadError> {
        let Some(wasm) = &self.manifest.wasm else {
            return Err(LoadError::MissingWasm(String::new()));
        };
        let mut bytes = Vec::new();
        let read = match &self.source {
            ModSource::Folder(dir) => File::open(dir.join(wasm))?
                .take(MAX_WASM_BYTES + 1)
                .read_to_end(&mut bytes)?,
            ModSource::Zip(path) => ZipArchive::new(File::open(path)?)?
                .by_name(wasm)?
                .take(MAX_WASM_BYTES + 1)
                .read_to_end(&mut bytes)?,
        };
        if read as u64 > MAX_WASM_BYTES {
            return Err(LoadError::WasmTooLarge);
        }
        Ok(bytes)
    }

    /// The bytes of `assets/<path>` in the package, capped at
    /// `MAX_ASSET_BYTES`. A path that leaves the folder is refused.
    pub fn read_asset(&self, path: &str) -> Result<Vec<u8>, LoadError> {
        let relative = Path::new(path);
        if relative.is_absolute()
            || relative
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(LoadError::Io(io::Error::from(io::ErrorKind::InvalidInput)));
        }
        let name = format!("{ASSETS_DIR}/{path}");
        let mut bytes = Vec::new();
        let read = match &self.source {
            ModSource::Folder(dir) => File::open(dir.join(&name))?
                .take(MAX_ASSET_BYTES + 1)
                .read_to_end(&mut bytes)?,
            ModSource::Zip(zip) => ZipArchive::new(File::open(zip)?)?
                .by_name(&name)?
                .take(MAX_ASSET_BYTES + 1)
                .read_to_end(&mut bytes)?,
        };
        if read as u64 > MAX_ASSET_BYTES {
            return Err(LoadError::AssetTooLarge);
        }
        Ok(bytes)
    }
}

impl ModPackage {
    /// Every file under `assets/<mod id>/`, by its path inside that folder,
    /// in path order. A file over `MAX_ASSET_BYTES` or past
    /// `MAX_PACKAGE_ASSET_BYTES` in all is left out.
    #[must_use]
    pub fn read_namespace_assets(&self) -> Vec<(String, Vec<u8>)> {
        let prefix = format!("{ASSETS_DIR}/{}/", self.manifest.id);
        let mut files = match &self.source {
            ModSource::Folder(dir) => {
                let mut found = Vec::new();
                collect_files(&dir.join(&prefix), "", &mut found);
                found
            }
            ModSource::Zip(path) => read_zip_assets(path, &prefix),
        };
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut total = 0u64;
        files.retain(|(_, bytes)| {
            total += bytes.len() as u64;
            total <= MAX_PACKAGE_ASSET_BYTES
        });
        files
    }
}

fn collect_files(dir: &Path, relative: &str, found: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{relative}{name}");
        if kind.is_dir() {
            collect_files(&entry.path(), &format!("{path}/"), found);
        } else if kind.is_file() {
            let mut bytes = Vec::new();
            let read = File::open(entry.path())
                .and_then(|file| file.take(MAX_ASSET_BYTES + 1).read_to_end(&mut bytes));
            if read.is_ok_and(|read| read as u64 <= MAX_ASSET_BYTES) {
                found.push((path, bytes));
            }
        }
    }
}

fn read_zip_assets(path: &Path, prefix: &str) -> Vec<(String, Vec<u8>)> {
    let Some(mut archive) = File::open(path).ok().and_then(|f| ZipArchive::new(f).ok()) else {
        return Vec::new();
    };
    let names: Vec<String> = archive
        .file_names()
        .filter_map(Result::ok)
        .filter(|name| name.starts_with(prefix) && !name.ends_with('/'))
        .map(Cow::into_owned)
        .collect();
    names
        .into_iter()
        .filter_map(|name| {
            let mut bytes = Vec::new();
            let read = archive
                .by_name(&name)
                .ok()?
                .take(MAX_ASSET_BYTES + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            (read as u64 <= MAX_ASSET_BYTES).then(|| (name[prefix.len()..].to_owned(), bytes))
        })
        .collect()
}

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Zip(#[from] ZipError),
    #[error("no {MANIFEST_FILE}")]
    MissingManifest,
    #[error("{MANIFEST_FILE} is larger than {MAX_MANIFEST_BYTES} bytes")]
    ManifestTooLarge,
    #[error("{MANIFEST_FILE} is not valid UTF-8")]
    ManifestEncoding,
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error("missing wasm entry {0:?}")]
    MissingWasm(String),
    #[error("wasm entry is larger than {MAX_WASM_BYTES} bytes")]
    WasmTooLarge,
    #[error("asset is larger than {MAX_ASSET_BYTES} bytes")]
    AssetTooLarge,
    #[error("mod id {0:?} is already provided by another mod")]
    DuplicateId(String),
}

#[derive(Debug)]
pub struct DiscoveryFailure {
    pub path: PathBuf,
    pub source: ModSource,
    pub error: LoadError,
}

#[derive(Debug, Default)]
pub struct Discovery {
    pub mods: Vec<ModPackage>,
    pub failures: Vec<DiscoveryFailure>,
}

/// Reads every folder and `.zip` in `dir`, in name order. A missing `dir` has
/// no mods; anything else that is not a mod is skipped.
pub fn discover(dir: &Path) -> Discovery {
    let mut discovery = Discovery::default();
    let Ok(entries) = fs::read_dir(dir) else {
        return discovery;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    let mut ids = HashSet::new();
    for path in paths {
        let Some(source) = classify(&path) else {
            continue;
        };
        match load(source.clone()).and_then(|package| claim_id(&mut ids, package)) {
            Ok(package) => discovery.mods.push(package),
            Err(error) => discovery.failures.push(DiscoveryFailure {
                path,
                source,
                error,
            }),
        }
    }
    discovery
}

fn classify(path: &Path) -> Option<ModSource> {
    if path.is_dir() {
        return path
            .join(MANIFEST_FILE)
            .is_file()
            .then(|| ModSource::Folder(path.to_owned()));
    }
    let is_zip = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    (is_zip && path.is_file()).then(|| ModSource::Zip(path.to_owned()))
}

fn claim_id(ids: &mut HashSet<String>, package: ModPackage) -> Result<ModPackage, LoadError> {
    if ids.insert(package.manifest.id.clone()) {
        Ok(package)
    } else {
        Err(LoadError::DuplicateId(package.manifest.id))
    }
}

/// Reads the package at `source` again, as `discover` read it.
pub fn read_package(source: ModSource) -> Result<ModPackage, LoadError> {
    load(source)
}

fn load(source: ModSource) -> Result<ModPackage, LoadError> {
    let manifest = match &source {
        ModSource::Folder(dir) => load_folder(dir)?,
        ModSource::Zip(path) => load_zip(path)?,
    };
    let blocks = read_blocks(&source);
    let items = read_items(&source, &blocks);
    let screens = read_screens(&source, &manifest.id);
    Ok(ModPackage {
        manifest,
        source,
        blocks,
        items,
        screens,
    })
}

/// Why a package file could not be read as text.
enum ReadFailure {
    Io(String),
    TooLarge(String),
}

impl From<ReadFailure> for ItemError {
    fn from(failure: ReadFailure) -> Self {
        match failure {
            ReadFailure::Io(message) => Self::Json(message),
            ReadFailure::TooLarge(name) => Self::TooLarge(name),
        }
    }
}

impl From<ReadFailure> for BlockError {
    fn from(failure: ReadFailure) -> Self {
        match failure {
            ReadFailure::Io(message) => Self::Json(message),
            ReadFailure::TooLarge(name) => Self::TooLarge(name),
        }
    }
}

impl From<ReadFailure> for ScreenError {
    fn from(failure: ReadFailure) -> Self {
        match failure {
            ReadFailure::Io(message) => Self::Json(message),
            ReadFailure::TooLarge(name) => Self::TooLarge(name),
        }
    }
}

fn read_limited(reader: impl Read, name: &str, limit: u64) -> Result<String, ReadFailure> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| ReadFailure::Io(error.to_string()))?;
    if bytes.len() as u64 > limit {
        return Err(ReadFailure::TooLarge(name.to_owned()));
    }
    String::from_utf8(bytes).map_err(|_| ReadFailure::Io("not valid UTF-8".to_owned()))
}

/// The `<dir>/*.json` files of a package, in name order, each as text of at
/// most `limit` bytes.
fn read_json_files(
    source: &ModSource,
    dir: &str,
    limit: u64,
) -> Vec<(String, Result<String, ReadFailure>)> {
    let mut files: Vec<(String, Result<String, ReadFailure>)> = match source {
        ModSource::Folder(root) => fs::read_dir(root.join(dir))
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let name = path.file_name()?.to_str()?.to_owned();
                (name.ends_with(".json") && path.is_file()).then(|| {
                    let text = File::open(&path)
                        .map_err(|error| ReadFailure::Io(error.to_string()))
                        .and_then(|file| read_limited(file, &name, limit));
                    (name, text)
                })
            })
            .collect(),
        ModSource::Zip(path) => File::open(path)
            .ok()
            .and_then(|file| ZipArchive::new(file).ok())
            .map(|mut archive| {
                let names: Vec<String> = archive
                    .file_names()
                    .filter_map(Result::ok)
                    .filter(|name| {
                        name.strip_prefix(dir)
                            .and_then(|rest| rest.strip_prefix('/'))
                            .is_some_and(|rest| rest.ends_with(".json") && !rest.contains('/'))
                    })
                    .map(Cow::into_owned)
                    .collect();
                names
                    .into_iter()
                    .map(|name| {
                        let text = archive
                            .by_name(&name)
                            .map_err(|error| ReadFailure::Io(error.to_string()))
                            .and_then(|file| read_limited(file, &name, limit));
                        (name[dir.len() + 1..].to_owned(), text)
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

fn convert_failures<E: From<ReadFailure>>(
    files: Vec<(String, Result<String, ReadFailure>)>,
) -> Vec<(String, Result<String, E>)> {
    files
        .into_iter()
        .map(|(name, text)| (name, text.map_err(E::from)))
        .collect()
}

fn read_blocks(source: &ModSource) -> BlockSet {
    let files = convert_failures(read_json_files(source, BLOCKS_DIR, MAX_BLOCK_FILE_BYTES));
    BlockSet::from_files(
        files
            .iter()
            .map(|(name, text)| (name.as_str(), text.clone())),
    )
}

fn read_items(source: &ModSource, blocks: &BlockSet) -> ItemSet {
    let files = convert_failures(read_json_files(source, ITEMS_DIR, MAX_ITEM_FILE_BYTES));
    ItemSet::from_files(
        files
            .iter()
            .map(|(name, text)| (name.as_str(), text.clone())),
        &blocks.blocks,
    )
}

fn read_screens(source: &ModSource, mod_id: &str) -> ScreenSet {
    let files = convert_failures(read_json_files(source, SCREENS_DIR, MAX_SCREEN_FILE_BYTES));
    ScreenSet::from_files(
        mod_id,
        files
            .iter()
            .map(|(name, text)| (name.as_str(), text.clone())),
    )
}

fn load_folder(dir: &Path) -> Result<Manifest, LoadError> {
    let manifest = parse_manifest(File::open(dir.join(MANIFEST_FILE))?)?;
    match &manifest.wasm {
        Some(wasm) if !dir.join(wasm).is_file() => Err(LoadError::MissingWasm(wasm.clone())),
        _ => Ok(manifest),
    }
}

fn load_zip(path: &Path) -> Result<Manifest, LoadError> {
    let mut archive = ZipArchive::new(File::open(path)?)?;
    let entry = match archive.by_name(MANIFEST_FILE) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Err(LoadError::MissingManifest),
        Err(e) => return Err(e.into()),
    };
    let manifest = parse_manifest(entry)?;
    match &manifest.wasm {
        Some(wasm) if archive.by_name(wasm).is_err() => Err(LoadError::MissingWasm(wasm.clone())),
        _ => Ok(manifest),
    }
}

fn parse_manifest(reader: impl Read) -> Result<Manifest, LoadError> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(LoadError::ManifestTooLarge);
    }
    let json = String::from_utf8(bytes).map_err(|_| LoadError::ManifestEncoding)?;
    Ok(Manifest::parse(&json)?)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::TempDir;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn manifest(id: &str) -> String {
        format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","wasm":"mod.wasm","hooks":["events"]}}"#
        )
    }

    fn folder_mod(root: &Path, dir: &str, id: &str, wasm: bool) {
        let dir = root.join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(MANIFEST_FILE), manifest(id)).unwrap();
        if wasm {
            fs::write(dir.join("mod.wasm"), b"\0asm").unwrap();
        }
    }

    fn zip_mod(root: &Path, file: &str, entries: &[(&str, String)]) {
        let mut zip = ZipWriter::new(File::create(root.join(file)).unwrap());
        for (name, body) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn assets_are_read_from_folders_and_zips_but_not_outside_them() {
        let root = TempDir::new().unwrap();
        folder_mod(root.path(), "folder", "folder", true);
        fs::create_dir_all(root.path().join("folder/assets/img")).unwrap();
        fs::write(root.path().join("folder/assets/img/a.png"), b"folder").unwrap();
        fs::write(root.path().join("secret"), b"secret").unwrap();
        zip_mod(
            root.path(),
            "zipped.zip",
            &[
                (MANIFEST_FILE, manifest("zipped")),
                ("mod.wasm", "\0asm".into()),
                ("assets/img/a.png", "zipped".into()),
            ],
        );
        let discovery = discover(root.path());
        let asset = |id: &str, path: &str| {
            let package = discovery.mods.iter().find(|m| m.manifest.id == id).unwrap();
            package.read_asset(path)
        };
        assert_eq!(asset("folder", "img/a.png").unwrap(), b"folder");
        assert_eq!(asset("zipped", "img/a.png").unwrap(), b"zipped");
        assert!(asset("folder", "img/missing.png").is_err());
        assert!(asset("folder", "../../secret").is_err());
        assert!(asset("folder", "/etc/passwd").is_err());
    }

    #[test]
    fn missing_dir_has_no_mods() {
        let root = TempDir::new().unwrap();
        let discovery = discover(&root.path().join("mods"));
        assert!(discovery.mods.is_empty() && discovery.failures.is_empty());
    }

    #[test]
    fn finds_folder_and_zip_mods_in_name_order() {
        let root = TempDir::new().unwrap();
        folder_mod(root.path(), "b_folder", "bravo", true);
        zip_mod(
            root.path(),
            "a_zip.ZIP",
            &[
                (MANIFEST_FILE, manifest("alpha")),
                ("mod.wasm", String::new()),
            ],
        );
        fs::write(root.path().join("notes.txt"), "x").unwrap();
        fs::create_dir(root.path().join("not_a_mod")).unwrap();

        let discovery = discover(root.path());
        assert!(discovery.failures.is_empty());
        let ids: Vec<_> = discovery
            .mods
            .iter()
            .map(|m| m.manifest.id.as_str())
            .collect();
        assert_eq!(ids, ["alpha", "bravo"]);
        assert!(matches!(discovery.mods[0].source, ModSource::Zip(_)));
        assert!(matches!(discovery.mods[1].source, ModSource::Folder(_)));
    }

    #[test]
    fn reports_bad_mods_without_hiding_good_ones() {
        let root = TempDir::new().unwrap();
        folder_mod(root.path(), "a_good", "good", true);
        folder_mod(root.path(), "b_nowasm", "nowasm", false);
        folder_mod(root.path(), "c_dup", "good", true);
        let broken = root.path().join("d_broken");
        fs::create_dir(&broken).unwrap();
        fs::write(broken.join(MANIFEST_FILE), "{").unwrap();
        zip_mod(root.path(), "e_empty.zip", &[("other.txt", String::new())]);
        zip_mod(
            root.path(),
            "f_nowasm.zip",
            &[(MANIFEST_FILE, manifest("zipped"))],
        );
        fs::write(root.path().join("g_corrupt.zip"), "not a zip").unwrap();

        let discovery = discover(root.path());
        assert_eq!(discovery.mods.len(), 1);
        let errors: Vec<_> = discovery.failures.iter().map(|f| &f.error).collect();
        assert!(matches!(errors[0], LoadError::MissingWasm(_)));
        assert!(matches!(errors[1], LoadError::DuplicateId(_)));
        assert!(matches!(
            errors[2],
            LoadError::Manifest(ManifestError::Json(_))
        ));
        assert!(matches!(errors[3], LoadError::MissingManifest));
        assert!(matches!(errors[4], LoadError::MissingWasm(_)));
        assert!(matches!(errors[5], LoadError::Zip(_)));
    }

    #[test]
    fn rejects_an_oversized_manifest() {
        let root = TempDir::new().unwrap();
        let dir = root.path().join("big");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join(MANIFEST_FILE),
            " ".repeat(MAX_MANIFEST_BYTES as usize + 1),
        )
        .unwrap();
        let discovery = discover(root.path());
        assert!(matches!(
            discovery.failures[0].error,
            LoadError::ManifestTooLarge
        ));
    }
}
