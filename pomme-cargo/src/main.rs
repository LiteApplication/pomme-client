mod compile;
mod error;
mod package;
mod project;
mod run;
mod template;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::error::CliError;
use crate::package::{keygen, loot_zip, pack};
use crate::project::ModProject;
use crate::run::{RunOptions, run};
use crate::template::{default_sdk, scaffold};

const DEFAULT_KEY_FILE: &str = "pomme-mod.key";
const DEFAULT_CLIENT: &str = "pomme-client";

#[derive(Parser)]
#[command(name = "cargo-pomme", bin_name = "cargo pomme", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Creates a mod from the template in a new folder named after its id.
    New {
        id: String,
        /// The folder to create it in.
        #[arg(long, default_value = ".")]
        path: PathBuf,
        /// The pomme-sdk crate the new mod depends on; defaults to the one this
        /// tool was built from.
        #[arg(long)]
        sdk: Option<PathBuf>,
    },
    /// Builds the mod and writes a zip, signed when given a key.
    Pack {
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// A key made by `keygen`.
        #[arg(long)]
        key: Option<PathBuf>,
        /// The zip to write; defaults to target/pomme/<id>-<version>.zip.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Builds without --release.
        #[arg(long)]
        debug: bool,
    },
    /// Makes a signing key and its public half.
    Keygen {
        #[arg(long, default_value = DEFAULT_KEY_FILE)]
        out: PathBuf,
    },
    /// Runs the client on a dev profile with the mod, rebuilding the mod and
    /// reloading it in the running client when a source or asset is saved.
    Run {
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// The client binary.
        #[arg(long, env = "POMME_CLIENT", default_value = DEFAULT_CLIENT)]
        client: PathBuf,
        /// The game folder; defaults to target/pomme/dev-profile.
        #[arg(long)]
        profile: Option<PathBuf>,
        #[arg(long)]
        debug: bool,
        /// Passed to the client.
        #[arg(last = true)]
        client_args: Vec<String>,
    },
}

fn execute(command: Command) -> Result<ExitCode, CliError> {
    match command {
        Command::New { id, path, sdk } => {
            let dir = scaffold(&id, &path, &sdk.unwrap_or_else(default_sdk))?;
            println!("Created {}", dir.display());
        }
        Command::Pack {
            dir,
            key,
            out,
            debug,
        } => {
            let project = ModProject::load(&dir)?;
            let (zip, key_id) = pack(&project, key.as_deref(), out, debug)?;
            println!("Wrote {}", zip.display());
            if let Some(loot) = loot_zip(&project, &zip)? {
                println!("Wrote {}, the loot tables for a server", loot.display());
            }
            match key_id {
                Some(id) => println!("Signed with key {id}"),
                None => println!("Unsigned; pass --key to sign"),
            }
        }
        Command::Keygen { out } => {
            let public = keygen(&out)?;
            println!("Secret key: {}", out.display());
            println!("Key id: {}", public.id());
            println!("Public key: {}", public.to_hex());
            println!(
                "To trust it, add to <profile>/config/trusted-keys.json under \"keys\": \"{}\": {{\"publicKey\": \"{}\"}}",
                public.id(),
                public.to_hex()
            );
        }
        Command::Run {
            dir,
            client,
            profile,
            debug,
            client_args,
        } => {
            let project = ModProject::load(&dir)?;
            let options = RunOptions {
                client,
                profile,
                debug,
                client_args,
            };
            let status = run(&project, &options)?;
            if !status.success() {
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let args = std::env::args()
        .enumerate()
        .filter_map(|(at, arg)| (at != 1 || arg != "pomme").then_some(arg));
    match execute(Cli::parse_from(args).command) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
