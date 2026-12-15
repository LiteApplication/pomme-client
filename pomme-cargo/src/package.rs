use std::fs;
use std::path::{Path, PathBuf};

use pomme_mods::{
    ModSource, SIGNATURE_FILE, SecretKey, loot_pack, read_package, read_secret_key, sign_package,
    write_zip,
};

use crate::compile::build_wasm;
use crate::error::CliError;
use crate::project::{MANIFEST_FILE, ModProject};

const PLACEHOLDER: &str = ".gitkeep";
const STAGING_DIR: &str = "package";
const LOOT_DIR: &str = "loot";

/// Replaces `out` with the package: the manifest, the wasm at the manifest's
/// `wasm` path, and the asset folders.
pub fn assemble(project: &ModProject, wasm: Option<&Path>, out: &Path) -> Result<(), CliError> {
    if out.exists() {
        fs::remove_dir_all(out)?;
    }
    fs::create_dir_all(out)?;
    fs::copy(project.dir.join(MANIFEST_FILE), out.join(MANIFEST_FILE))?;
    if let (Some(wasm), Some(entry)) = (wasm, &project.manifest.wasm) {
        let dest = out.join(entry);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(wasm, dest)?;
    }
    for dir in project.asset_dirs().filter(|dir| dir.is_dir()) {
        let name = dir.file_name().unwrap_or_default();
        copy_tree(&dir, &out.join(name))?;
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), CliError> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(CliError::message(format!(
                "{} is a link, which a package cannot hold",
                entry.path().display()
            )));
        }
        if kind.is_dir() {
            copy_tree(&entry.path(), &to.join(&name))?;
        } else if name != PLACEHOLDER {
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// Builds the mod, stages the package, signs it when given a key file, and
/// writes the zip. Returns the zip's path and the signing key id.
pub fn pack(
    project: &ModProject,
    key: Option<&Path>,
    out: Option<PathBuf>,
    debug: bool,
) -> Result<(PathBuf, Option<String>), CliError> {
    let key = key.map(read_secret_key).transpose()?;
    let wasm = build_wasm(project, debug)?;
    let staging = project.output_dir().join(STAGING_DIR);
    assemble(project, wasm.as_deref(), &staging)?;
    let key_id = key.map(|key| sign_into(&staging, &key)).transpose()?;
    let out = out.unwrap_or_else(|| {
        project.output_dir().join(format!(
            "{}-{}.zip",
            project.manifest.id, project.manifest.version
        ))
    });
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    write_zip(&staging, &out)?;
    Ok((out, key_id))
}

/// Writes the data pack with the loot tables of the staged package's block
/// drops next to `zip`, for a server to load; none when no block drops
/// anything.
pub fn loot_zip(project: &ModProject, zip: &Path) -> Result<Option<PathBuf>, CliError> {
    let package = read_package(ModSource::Folder(project.output_dir().join(STAGING_DIR)))?;
    let files = loot_pack(&package)?;
    if files.is_empty() {
        return Ok(None);
    }
    let dir = project.output_dir().join(LOOT_DIR);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    for (path, text) in files {
        let dest = dir.join(path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(dest, text)?;
    }
    let out = zip.with_file_name(format!(
        "{}-{}-loot.zip",
        project.manifest.id, project.manifest.version
    ));
    write_zip(&dir, &out)?;
    Ok(Some(out))
}

fn sign_into(staging: &Path, key: &SecretKey) -> Result<String, CliError> {
    let json = sign_package(&ModSource::Folder(staging.to_owned()), key)?;
    fs::write(staging.join(SIGNATURE_FILE), json)?;
    Ok(key.public().id())
}

/// Writes a new key at `path` and its public half at `path` with `.pub`
/// appended; returns the public key.
pub fn keygen(path: &Path) -> Result<pomme_mods::PublicKey, CliError> {
    let key = SecretKey::generate();
    key.write_file(path)?;
    let mut public_path = path.as_os_str().to_owned();
    public_path.push(".pub");
    fs::write(public_path, format!("{}\n", key.public().to_hex()))?;
    Ok(key.public())
}

#[cfg(test)]
mod tests {
    use pomme_mods::{TrustedKeys, Verification, verify};

    use super::*;

    fn project(root: &Path) -> ModProject {
        fs::write(
            root.join(MANIFEST_FILE),
            r#"{"schemaVersion":1,"id":"demo","version":"1.2.3"}"#,
        )
        .unwrap();
        fs::create_dir_all(root.join("assets/demo")).unwrap();
        fs::write(root.join("assets/demo/.gitkeep"), "").unwrap();
        fs::write(root.join("assets/demo/a.txt"), "a").unwrap();
        fs::create_dir_all(root.join("blocks")).unwrap();
        fs::write(root.join("blocks/.gitkeep"), "").unwrap();
        ModProject::load(root).unwrap()
    }

    #[test]
    fn assemble_copies_assets_without_placeholders() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("stale"), "").unwrap();
        assemble(&project(dir.path()), None, &out).unwrap();
        let files = pomme_mods::folder_files(&out).unwrap();
        assert_eq!(files, ["assets/demo/a.txt", MANIFEST_FILE]);
        assert!(out.join("blocks").is_dir());
    }

    #[test]
    fn pack_signs_and_unsigned_pack_is_unsigned() {
        let dir = tempfile::tempdir().unwrap();
        let project = project(dir.path());
        let (zip, key_id) = pack(&project, None, None, false).unwrap();
        assert_eq!(key_id, None);
        assert!(zip.ends_with("demo-1.2.3.zip"));
        assert_eq!(
            verify(&ModSource::Zip(zip), &TrustedKeys::default()),
            Verification::Unsigned
        );

        let key = dir.path().join("k.key");
        let public = keygen(&key).unwrap();
        let (zip, key_id) = pack(&project, Some(&key), None, false).unwrap();
        assert_eq!(key_id, Some(public.id()));
        assert_eq!(
            verify(&ModSource::Zip(zip), &TrustedKeys::default()),
            Verification::Untrusted {
                key_id: public.id()
            }
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("k.key.pub"))
                .unwrap()
                .trim(),
            public.to_hex()
        );
    }

    #[test]
    fn a_pack_with_drops_gives_a_loot_data_pack() {
        let dir = tempfile::tempdir().unwrap();
        let project = project(dir.path());
        let (zip, _) = pack(&project, None, None, false).unwrap();
        assert_eq!(loot_zip(&project, &zip).unwrap(), None);

        fs::write(
            dir.path().join("blocks/ore.json"),
            r#"{"id":"ore","drops":[{"item":"minecraft:diamond","count":[1,2]}]}"#,
        )
        .unwrap();
        pack(&project, None, None, false).unwrap();
        let loot = loot_zip(&project, &zip).unwrap().unwrap();
        assert!(loot.ends_with("demo-1.2.3-loot.zip"));
        let files = pomme_mods::folder_files(&project.output_dir().join(LOOT_DIR)).unwrap();
        assert_eq!(
            files,
            ["data/demo/loot_table/blocks/ore.json", "pack.mcmeta"]
        );

        fs::write(
            dir.path().join("blocks/ore.json"),
            r#"{"id":"ore","drops":[{"item":"gem"}]}"#,
        )
        .unwrap();
        pack(&project, None, None, false).unwrap();
        assert!(loot_zip(&project, &zip).is_err());
    }

    #[test]
    fn keygen_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("k.key");
        keygen(&key).unwrap();
        assert!(keygen(&key).is_err());
    }
}
