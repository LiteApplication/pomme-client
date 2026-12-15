use std::fs;
use std::path::{Path, PathBuf};

use pomme_mods::{BLOCKS_DIR, ITEMS_DIR, Manifest, SCREENS_DIR};

use crate::error::CliError;

pub const MANIFEST_FILE: &str = "pomme.mod.json";
const TARGET_SUBDIR: &str = "target/pomme";
const ASSET_DIRS: [&str; 4] = ["assets", BLOCKS_DIR, ITEMS_DIR, SCREENS_DIR];

pub struct ModProject {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl ModProject {
    pub fn load(dir: &Path) -> Result<Self, CliError> {
        let path = dir.join(MANIFEST_FILE);
        let json = fs::read_to_string(&path)
            .map_err(|error| CliError::message(format!("{}: {error}", path.display())))?;
        Ok(Self {
            dir: dir.to_owned(),
            manifest: Manifest::parse(&json)?,
        })
    }

    /// Where the build writes the staged package, the zip and the dev profile.
    pub fn output_dir(&self) -> PathBuf {
        self.dir.join(TARGET_SUBDIR)
    }

    pub fn asset_dirs(&self) -> impl Iterator<Item = PathBuf> + '_ {
        ASSET_DIRS.iter().map(|name| self.dir.join(name))
    }

    /// What a rebuild depends on that exists now.
    pub fn watched(&self) -> Vec<PathBuf> {
        let mut paths = vec![self.dir.join(MANIFEST_FILE)];
        if self.manifest.wasm.is_some() {
            paths.push(self.dir.join("Cargo.toml"));
            paths.push(self.dir.join("src"));
        }
        paths.extend(self.asset_dirs());
        paths.retain(|path| path.exists());
        paths
    }
}
