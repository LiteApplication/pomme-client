use std::fs;
use std::path::{Path, PathBuf};

use pomme_mods::Manifest;

use crate::error::CliError;
use crate::project::MANIFEST_FILE;

const SDK_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pomme-sdk");
const MANIFEST: &str = include_str!("../template/pomme.mod.json");
const CARGO_TOML: &str = include_str!("../template/Cargo.toml");
const LIB_RS: &str = include_str!("../template/lib.rs");
const GITIGNORE: &str = include_str!("../template/gitignore");
const PLACEHOLDER: &str = ".gitkeep";

/// Where `pomme-sdk` is, when the tool was built from a Pomme checkout.
pub fn default_sdk() -> PathBuf {
    PathBuf::from(SDK_PATH)
}

fn display_name(id: &str) -> String {
    id.split(['_', '-'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn fill(template: &str, id: &str, sdk: &Path) -> String {
    template
        .replace("{{id}}", id)
        .replace("{{name}}", &display_name(id))
        .replace("{{sdk}}", &sdk.display().to_string().replace('\\', "/"))
}

/// Creates `<parent>/<id>` with the manifest, a crate, `assets/<id>/` and
/// `blocks/`.
pub fn scaffold(id: &str, parent: &Path, sdk: &Path) -> Result<PathBuf, CliError> {
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(CliError::message(format!("invalid id {id:?}")));
    }
    if !sdk.join("Cargo.toml").is_file() {
        return Err(CliError::message(format!(
            "pomme-sdk not found at {}; pass --sdk with the path to the pomme-sdk crate",
            sdk.display()
        )));
    }
    let manifest = fill(MANIFEST, id, sdk);
    Manifest::parse(&manifest)?;
    let dir = parent.join(id);
    if dir.exists() {
        return Err(CliError::message(format!(
            "{} already exists",
            dir.display()
        )));
    }
    fs::create_dir_all(dir.join("src"))?;
    fs::create_dir_all(dir.join("assets").join(id))?;
    fs::create_dir_all(dir.join("blocks"))?;
    fs::write(dir.join("assets").join(id).join(PLACEHOLDER), "")?;
    fs::write(dir.join("blocks").join(PLACEHOLDER), "")?;
    fs::write(dir.join(MANIFEST_FILE), manifest)?;
    fs::write(dir.join("Cargo.toml"), fill(CARGO_TOML, id, sdk))?;
    fs::write(dir.join("src/lib.rs"), fill(LIB_RS, id, sdk))?;
    fs::write(dir.join(".gitignore"), GITIGNORE)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ModProject;

    #[test]
    fn scaffolds_a_valid_mod() {
        let dir = tempfile::tempdir().unwrap();
        let root = scaffold("my_mod", dir.path(), &default_sdk()).unwrap();
        let project = ModProject::load(&root).unwrap();
        assert_eq!(project.manifest.display_name(), "My Mod");
        assert_eq!(project.manifest.wasm.as_deref(), Some("mod.wasm"));
        assert!(root.join("assets/my_mod").is_dir() && root.join("blocks").is_dir());
        let cargo = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("name = \"my_mod\"") && !cargo.contains("{{"));
        assert!(
            fs::read_to_string(root.join("src/lib.rs"))
                .unwrap()
                .contains("mod_main!")
        );
    }

    #[test]
    fn refuses_bad_ids_existing_folders_and_a_missing_sdk() {
        let dir = tempfile::tempdir().unwrap();
        for id in ["", "A", "x", "a\"b", "../x", "1abc"] {
            assert!(scaffold(id, dir.path(), &default_sdk()).is_err(), "{id:?}");
        }
        scaffold("taken", dir.path(), &default_sdk()).unwrap();
        assert!(scaffold("taken", dir.path(), &default_sdk()).is_err());
        assert!(scaffold("other", dir.path(), &dir.path().join("nosdk")).is_err());
    }
}
