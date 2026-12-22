//! Reloading a mod in place: the package is read and compiled again, the new
//! version starts beside the running one, and only when it has registered does
//! it take the old one's place.

use std::collections::{BTreeMap, HashMap};

use thiserror::Error;
use wasmtime::Engine;
use wasmtime::component::Component;

use super::{InactiveMod, Lifecycle, LoadEnv, LoadedMod, ModHost, Registered, compile};
use crate::discovery::{LoadError, ModPackage, ModSource, read_package};
use crate::order::unmet_requirement;
use crate::segments::SegmentChange;
use crate::signature::verify;

#[derive(Debug, Error)]
pub enum ReloadError {
    #[error("no installed mod has the id {0:?}")]
    Unknown(String),
    #[error("the wasm runtime is not available")]
    NoRuntime,
    #[error("the package could not be read: {0}")]
    Package(#[from] LoadError),
    #[error("the package now holds the mod {0:?}")]
    IdChanged(String),
    #[error("the new version has no wasm entry any more")]
    LostWasm,
    #[error("the new version gained a wasm entry")]
    GainedWasm,
    #[error("the new version does not compile: {0}")]
    Compile(String),
    #[error("the new version {0}")]
    Requirement(String),
    #[error("the new version failed to start: {0}")]
    Start(String),
}

/// What a reload that worked did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadReport {
    pub id: String,
    pub version: String,
    /// Whether the new version is running; a mod the player turned off, or
    /// that waits for another, is only checked and kept for its next start.
    pub running: bool,
    /// What became of each state segment the old or new version declares.
    pub segments: Vec<(String, SegmentChange)>,
}

/// The first half of a reload: it reads the package again and compiles it,
/// needs nothing of the host, and can run on another thread.
pub struct ReloadJob {
    id: String,
    source: ModSource,
    engine: Option<Engine>,
}

impl ReloadJob {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn run(self) -> StagedReload {
        let staged = read_package(self.source)
            .map_err(ReloadError::from)
            .and_then(|package| {
                if package.manifest.id != self.id {
                    return Err(ReloadError::IdChanged(package.manifest.id));
                }
                let component = match (&self.engine, package.manifest.wasm.is_some()) {
                    (Some(engine), true) => Some(
                        compile(engine, &package)
                            .map_err(|error| ReloadError::Compile(format!("{error:#}")))?,
                    ),
                    (None, true) => return Err(ReloadError::NoRuntime),
                    (_, false) => None,
                };
                Ok((package, component))
            });
        StagedReload {
            id: self.id,
            staged,
        }
    }
}

/// A package read and compiled, or why it could not be, ready for
/// `ModHost::finish_reload`.
pub struct StagedReload {
    id: String,
    staged: Result<(ModPackage, Option<Component>), ReloadError>,
}

impl StagedReload {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl ModHost {
    /// Starts reloading a mod, running or not, or one that failed to load
    /// and has a package to read again.
    pub fn reload_job(&self, mod_id: &str) -> Result<ReloadJob, ReloadError> {
        let source = self
            .mods
            .iter()
            .find(|loaded| loaded.id() == mod_id)
            .map(|loaded| &loaded.package.source)
            .or_else(|| {
                self.inactive
                    .iter()
                    .find(|inactive| inactive.package.manifest.id == mod_id)
                    .map(|inactive| &inactive.package.source)
            })
            .or_else(|| {
                self.data_only
                    .iter()
                    .find(|data| data.package.manifest.id == mod_id)
                    .map(|data| &data.package.source)
            })
            .or_else(|| {
                self.failures
                    .iter()
                    .find(|failure| failure.id == mod_id)
                    .and_then(|failure| failure.source.as_ref())
            })
            .ok_or_else(|| ReloadError::Unknown(mod_id.to_owned()))?;
        let engine = self.runtime.as_ref().map(|runtime| runtime.engine.clone());
        Ok(ReloadJob {
            id: mod_id.to_owned(),
            source: source.clone(),
            engine,
        })
    }

    /// Reloads a mod on this thread: see `reload_job` and `finish_reload`.
    pub fn reload(&mut self, mod_id: &str) -> Result<ReloadReport, ReloadError> {
        let staged = match self.reload_job(mod_id) {
            Ok(job) => job.run(),
            Err(error) => return Err(self.refuse_reload(mod_id, error)),
        };
        self.finish_reload(staged)
    }

    /// Puts a staged reload in place. A running mod is replaced by the new
    /// version once that has registered; if the package cannot be read or
    /// compiled, breaks a requirement or fails to start, the mod that ran
    /// keeps running and the reason is kept for the mod list.
    pub fn finish_reload(&mut self, staged: StagedReload) -> Result<ReloadReport, ReloadError> {
        let StagedReload { id, staged } = staged;
        match staged.and_then(|(package, component)| self.apply_reload(package, component)) {
            Ok(report) => {
                self.reload_errors.remove(&id);
                Ok(report)
            }
            Err(error) => Err(self.refuse_reload(&id, error)),
        }
    }

    fn refuse_reload(&mut self, id: &str, error: ReloadError) -> ReloadError {
        tracing::warn!("Mod {id} was not reloaded: {error}");
        self.reload_errors.insert(id.to_owned(), error.to_string());
        error
    }

    /// Why the last reload of the mod was refused, if it was.
    #[must_use]
    pub fn reload_error(&self, mod_id: &str) -> Option<&str> {
        self.reload_errors.get(mod_id).map(String::as_str)
    }

    /// The installed mods whose package is one of `entries`: the folders and
    /// zip files of the mods folder that changed.
    #[must_use]
    pub fn mods_at(&self, entries: &[std::path::PathBuf]) -> Vec<String> {
        let sources = self
            .mods
            .iter()
            .map(|loaded| (loaded.id(), &loaded.package.source))
            .chain(self.inactive.iter().map(|inactive| {
                (
                    inactive.package.manifest.id.as_str(),
                    &inactive.package.source,
                )
            }))
            .chain(
                self.data_only
                    .iter()
                    .map(|data| (data.package.manifest.id.as_str(), &data.package.source)),
            )
            .chain(
                self.failures
                    .iter()
                    .filter_map(|failure| Some((failure.id.as_str(), failure.source.as_ref()?))),
            );
        let mut found: Vec<String> = sources
            .filter(|(_, source)| {
                let (ModSource::Folder(path) | ModSource::Zip(path)) = source;
                entries.contains(path)
            })
            .map(|(id, _)| id.to_owned())
            .collect();
        found.sort_by_key(|id| self.start_order.iter().position(|known| known == id));
        found.dedup();
        found
    }

    fn known_packages(&self) -> BTreeMap<String, ModPackage> {
        self.mods
            .iter()
            .map(|loaded| &loaded.package)
            .chain(self.inactive.iter().map(|inactive| &inactive.package))
            .chain(self.data_only.iter().map(|data| &data.package))
            .map(|package| (package.manifest.id.clone(), package.clone()))
            .collect()
    }

    /// What the new version asks of the others, and what they ask of it.
    fn check_reload(&self, package: &ModPackage) -> Result<(), ReloadError> {
        let id = package.manifest.id.as_str();
        let mut others = self.known_packages();
        others.remove(id);
        if let Some(error) = unmet_requirement(package, &others) {
            return Err(ReloadError::Requirement(error));
        }
        let version = &package.manifest.version;
        for other in others.values() {
            let Some(range) = other.manifest.depends.get(id) else {
                continue;
            };
            if !range.matches(version) {
                return Err(ReloadError::Requirement(format!(
                    "is {version}, which mod {:?} does not accept ({range})",
                    other.manifest.id
                )));
            }
        }
        Ok(())
    }

    fn apply_reload(
        &mut self,
        package: ModPackage,
        component: Option<Component>,
    ) -> Result<ReloadReport, ReloadError> {
        self.check_reload(&package)?;
        let wasm_before = self.has_wasm(&package.manifest.id);
        let Some(component) = component else {
            return self.apply_data_reload(package, wasm_before);
        };
        if wasm_before == Some(false) {
            return Err(ReloadError::GainedWasm);
        }
        let id = package.manifest.id.clone();
        let version = package.manifest.version.to_string();
        let report = |running, segments| ReloadReport {
            id: id.clone(),
            version: version.clone(),
            running,
            segments,
        };
        if let Some(index) = self.mods.iter().position(|loaded| loaded.id() == id) {
            let segments = self.swap_running(index, package, component)?;
            return Ok(report(true, segments));
        }
        if let Some(at) = self
            .inactive
            .iter()
            .position(|inactive| inactive.package.manifest.id == id)
        {
            let verification = verify(&package.source, &self.trusted);
            self.inactive[at] = InactiveMod {
                package,
                verification,
            };
            return Ok(report(false, Vec::new()));
        }
        self.failures.retain(|failure| failure.id != id);
        if !self.start_order.contains(&id) {
            self.start_order.push(id.clone());
        }
        let compiled = HashMap::from([(id.clone(), Ok(component))]);
        let started = self.load_packages(vec![package], compiled);
        self.start(&started);
        if started.contains(&id) || self.inactive.iter().any(|i| i.package.manifest.id == id) {
            return Ok(report(started.contains(&id), Vec::new()));
        }
        let error = self
            .failures
            .iter()
            .find(|failure| failure.id == id)
            .map_or_else(String::new, |failure| failure.error.clone());
        Err(ReloadError::Start(error))
    }

    fn has_wasm(&self, id: &str) -> Option<bool> {
        if self
            .data_only
            .iter()
            .any(|data| data.package.manifest.id == id)
        {
            return Some(false);
        }
        self.known_packages().contains_key(id).then_some(true)
    }

    fn apply_data_reload(
        &mut self,
        package: ModPackage,
        wasm_before: Option<bool>,
    ) -> Result<ReloadReport, ReloadError> {
        if wasm_before == Some(true) {
            return Err(ReloadError::LostWasm);
        }
        let report = ReloadReport {
            id: package.manifest.id.clone(),
            version: package.manifest.version.to_string(),
            running: !self.disabled.contains(&package.manifest.id),
            segments: Vec::new(),
        };
        let verification = verify(&package.source, &self.trusted);
        let data = InactiveMod {
            package,
            verification,
        };
        match self
            .data_only
            .iter_mut()
            .find(|known| known.package.manifest.id == data.package.manifest.id)
        {
            Some(known) => *known = data,
            None => self.data_only.push(data),
        }
        self.packages_revision += 1;
        Ok(report)
    }

    /// Starts `package` beside the running mod at `index`, and swaps it in
    /// when it has registered. The old version hears `unload` after that.
    fn swap_running(
        &mut self,
        index: usize,
        package: ModPackage,
        component: Component,
    ) -> Result<Vec<(String, SegmentChange)>, ReloadError> {
        let id = package.manifest.id.clone();
        let runtime = self.runtime.as_ref().ok_or(ReloadError::NoRuntime)?;
        let storage = self.storage.as_ref().ok_or(ReloadError::NoRuntime)?;
        let readable = self.readable_by(&package);
        let (registered, replaced) = Registered::replace(
            &self.segments,
            &id,
            &package.manifest.state,
            storage.state_file(&id),
        );
        let env = LoadEnv {
            runtime,
            storage,
            trusted: &self.trusted,
            grants: &self.grants,
            devices: &self.devices,
            playback: &self.playback,
            budgets: &self.budgets,
            segments: &self.segments,
            claims: &self.command_claims,
            text: &self.text,
            layouts: &self.layouts,
        };
        let mut fresh = match LoadedMod::load(&env, package, component, readable, registered) {
            Ok(fresh) => fresh,
            Err(error) => {
                self.segments.restore(&id, replaced);
                return Err(ReloadError::Start(format!("{error:#}")));
            }
        };
        fresh
            .store
            .data()
            .bindings
            .inherit(&self.mods[index].store.data().bindings);
        fresh.sync_connection(&self.server_channels, self.connected);
        fresh.notify(Lifecycle::Register);
        if let Some(world) = self.world.clone() {
            fresh.mount_world(Some(&world));
            fresh.notify(Lifecycle::Join);
        }
        if let Some(reason) = fresh.disabled.take() {
            self.segments.restore(&id, replaced);
            return Err(ReloadError::Start(reason));
        }
        fresh.timings = std::mem::take(&mut self.mods[index].timings);
        fresh.registered.arm();
        let mut old = std::mem::replace(&mut self.mods[index], fresh);
        old.registered.release();
        old.notify(Lifecycle::Unload);
        drop(old);
        self.rebuild_chains();
        Ok(replaced.changes)
    }
}
