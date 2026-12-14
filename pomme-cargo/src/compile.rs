use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::error::CliError;
use crate::project::ModProject;

pub const WASM_TARGET: &str = "wasm32-wasip2";

#[derive(Deserialize)]
struct Message {
    reason: String,
    #[serde(default)]
    manifest_path: PathBuf,
    #[serde(default)]
    filenames: Vec<PathBuf>,
    #[serde(default)]
    target: Option<ArtifactTarget>,
}

#[derive(Deserialize)]
struct ArtifactTarget {
    crate_types: Vec<String>,
}

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Builds the mod's crate for wasm32-wasip2 and returns the wasm cargo wrote,
/// or `None` for a mod without code.
pub fn build_wasm(project: &ModProject, debug: bool) -> Result<Option<PathBuf>, CliError> {
    if project.manifest.wasm.is_none() {
        return Ok(None);
    }
    let manifest_path = project.dir.join("Cargo.toml");
    let mut command = cargo();
    command
        .args(["build", "--target", WASM_TARGET])
        .args(["--message-format", "json-render-diagnostics"])
        .arg("--manifest-path")
        .arg(&manifest_path);
    if !debug {
        command.arg("--release");
    }
    let mut child = command.stdout(Stdio::piped()).spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| CliError::message("cargo gave no output"))?;
    let wasm = find_wasm(BufReader::new(stdout), &manifest_path);
    if !child.wait()?.success() {
        return Err(CliError::message(format!(
            "cargo build failed; the {WASM_TARGET} target is installed with `rustup target add {WASM_TARGET}`"
        )));
    }
    wasm.map(Some).ok_or_else(|| {
        CliError::message("the crate built no cdylib; set crate-type = [\"cdylib\"] in Cargo.toml")
    })
}

fn find_wasm(lines: impl BufRead, manifest_path: &Path) -> Option<PathBuf> {
    let same_manifest = |path: &Path| path.canonicalize().ok() == manifest_path.canonicalize().ok();
    lines
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Message>(&line).ok())
        .filter(|message| message.reason == "compiler-artifact")
        .filter(|message| same_manifest(&message.manifest_path))
        .filter(|message| {
            message
                .target
                .as_ref()
                .is_some_and(|target| target.crate_types.iter().any(|kind| kind == "cdylib"))
        })
        .flat_map(|message| message.filenames)
        .filter(|file| file.extension().is_some_and(|ext| ext == "wasm"))
        .last()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_cdylib_wasm_of_this_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("Cargo.toml");
        std::fs::write(&manifest, "").unwrap();
        let other = dir.path().join("dep/Cargo.toml");
        let line = |reason: &str, manifest: &Path, kind: &str, file: &str| {
            serde_json::json!({
                "reason": reason,
                "manifest_path": manifest,
                "target": { "crate_types": [kind] },
                "filenames": [file],
            })
            .to_string()
        };
        let output = [
            line("compiler-artifact", &other, "cdylib", "/t/dep.wasm"),
            line("compiler-artifact", &manifest, "rlib", "/t/libmod.rlib"),
            line("compiler-artifact", &manifest, "cdylib", "/t/mod.wasm"),
            "not json".to_owned(),
            line("build-finished", &manifest, "cdylib", "/t/late.wasm"),
        ]
        .join("\n");
        assert_eq!(
            find_wasm(output.as_bytes(), &manifest),
            Some(PathBuf::from("/t/mod.wasm"))
        );
        assert_eq!(find_wasm("".as_bytes(), &manifest), None);
    }
}
