use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use notify::{EventKind, RecursiveMode, Watcher};
use pomme_dirs::MODS_DIR;

use crate::compile::build_wasm;
use crate::error::CliError;
use crate::package::assemble;
use crate::project::ModProject;

const POLL: Duration = Duration::from_millis(200);
const QUIET: Duration = Duration::from_millis(300);
const PROFILE_DIR: &str = "dev-profile";
const STAGING_DIR: &str = ".staging";

pub struct RunOptions {
    pub client: PathBuf,
    pub profile: Option<PathBuf>,
    pub debug: bool,
    pub client_args: Vec<String>,
}

fn spawn(options: &RunOptions, profile: &Path) -> Result<Child, CliError> {
    Command::new(&options.client)
        .arg("--game-dir")
        .arg(profile)
        .arg("--watch-mods")
        .args(&options.client_args)
        .spawn()
        .map_err(|error| {
            CliError::message(format!(
                "cannot start {}: {error}; pass --client or set POMME_CLIENT",
                options.client.display()
            ))
        })
}

fn stop(client: &mut Child) -> Result<(), CliError> {
    client.kill()?;
    client.wait()?;
    Ok(())
}

/// Builds the mod beside the profile's `mods/` folder and moves it in whole, so
/// the client never sees half a package.
fn install(project: &ModProject, options: &RunOptions, profile: &Path) -> Result<(), CliError> {
    let wasm = build_wasm(project, options.debug)?;
    let staged = profile.join(STAGING_DIR).join(&project.manifest.id);
    assemble(project, wasm.as_deref(), &staged)?;
    let mod_dir = profile.join(MODS_DIR).join(&project.manifest.id);
    if mod_dir.exists() {
        fs::remove_dir_all(&mod_dir)?;
    }
    fs::create_dir_all(profile.join(MODS_DIR))?;
    fs::rename(staged, mod_dir)?;
    Ok(())
}

/// Builds the mod into a dev profile's `mods/` folder and runs the client on
/// it. A saved change rebuilds the mod and installs it again; the client, which
/// watches the folder, reloads the mod without restarting. Returns when the
/// client exits.
pub fn run(project: &ModProject, options: &RunOptions) -> Result<ExitStatus, CliError> {
    let profile = options
        .profile
        .clone()
        .unwrap_or_else(|| project.output_dir().join(PROFILE_DIR));
    install(project, options, &profile)?;

    let (events, changes) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(events)?;
    for path in project.watched() {
        let mode = if path.is_dir() {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        watcher.watch(&path, mode)?;
    }

    let mut client = spawn(options, &profile)?;
    loop {
        if let Some(status) = client.try_wait()? {
            return Ok(status);
        }
        match changes.recv_timeout(POLL) {
            Ok(Ok(event)) if !matches!(event.kind, EventKind::Access(_)) => {
                while changes.recv_timeout(QUIET).is_ok() {}
                println!("Change detected, rebuilding {}", project.manifest.id);
                match install(project, options, &profile) {
                    Ok(()) => println!("Installed {}, the client reloads it", project.manifest.id),
                    Err(error) => eprintln!("error: {error}"),
                }
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                stop(&mut client)?;
                return Err(CliError::message("the file watcher stopped"));
            }
        }
    }
}
