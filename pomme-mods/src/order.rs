//! Which mods load, in which order, and who runs first on a hook.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::{fs, io};

use semver::Version;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::discovery::{ModPackage, ModSource};
use crate::manifest::{DEFAULT_PRIORITY_KEY, Hook, Priority};
use crate::settings::write_atomic;
use crate::signature::Verification;

/// The dependency name for the host's own API; it is not a mod.
pub const HOST_API_ID: &str = "pomme-api";
/// The mod API this Pomme provides, which is also the version of the
/// `pomme:mods` WIT package. A change that only adds to the API raises the
/// minor number; a change that breaks a mod built against the old one raises
/// the major number. A mod's `pomme-api` range must contain it.
pub const API_VERSION: Version = Version::new(1, 0, 0);
pub const ORDER_FILE: &str = "mod-order.json";

/// A mod that was found but could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadFailure {
    pub id: String,
    pub error: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub source: Option<ModSource>,
    /// What the package's signature showed; the host fills it in.
    pub verification: Option<Verification>,
}

impl LoadFailure {
    #[must_use]
    pub fn new(id: String, error: String) -> Self {
        Self {
            id,
            error,
            name: None,
            version: None,
            source: None,
            verification: None,
        }
    }

    #[must_use]
    pub fn of(package: &ModPackage, error: String) -> Self {
        Self {
            name: package.manifest.name.clone(),
            version: Some(package.manifest.version.to_string()),
            source: Some(package.source.clone()),
            ..Self::new(package.manifest.id.clone(), error)
        }
    }
}

/// The mods that can load, dependencies before dependents, and those that
/// cannot.
#[derive(Debug, Default)]
pub struct Resolution {
    pub packages: Vec<ModPackage>,
    pub failures: Vec<LoadFailure>,
}

/// Drops duplicate ids, mods with a missing or out-of-range required
/// dependency and mods in a required-dependency cycle, then orders the rest so
/// that a mod comes after every mod it requires or suggests. Mods that do not
/// constrain each other come by id. A mod with a wasm entry must target an API
/// range that contains `API_VERSION`. A suggested mod that is absent or outside
/// its range is ignored.
#[must_use]
pub fn resolve(packages: Vec<ModPackage>) -> Resolution {
    let mut failures = Vec::new();
    let mut by_id = BTreeMap::new();
    for package in packages {
        let id = package.manifest.id.clone();
        match by_id.entry(id) {
            Entry::Vacant(slot) => {
                slot.insert(package);
            }
            Entry::Occupied(slot) => failures.push(LoadFailure::of(
                &package,
                format!("mod id {:?} is already provided by another mod", slot.key()),
            )),
        }
    }
    reject_shared_namespaces(&mut by_id, &mut failures);
    loop {
        let failing = by_id
            .values()
            .find_map(|package| {
                unmet_requirement(package, &by_id)
                    .map(|error| (vec![package.manifest.id.clone()], error))
            })
            .or_else(|| required_cycle(&by_id));
        let Some((ids, error)) = failing else {
            break;
        };
        for id in ids {
            failures.push(match by_id.remove(&id) {
                Some(package) => LoadFailure::of(&package, error.clone()),
                None => LoadFailure::new(id, error.clone()),
            });
        }
    }
    let packages = load_order(by_id);
    Resolution { packages, failures }
}

/// Two mods cannot answer on one server namespace: the first by id keeps it.
fn reject_shared_namespaces(
    by_id: &mut BTreeMap<String, ModPackage>,
    failures: &mut Vec<LoadFailure>,
) {
    let mut owners: HashMap<String, String> = HashMap::new();
    let ids: Vec<String> = by_id.keys().cloned().collect();
    for id in ids {
        let Some(namespace) = by_id[&id]
            .manifest
            .server
            .as_ref()
            .map(|server| server.namespace.clone())
        else {
            continue;
        };
        match owners.entry(namespace) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(id);
            }
            std::collections::hash_map::Entry::Occupied(owner) => {
                let error = format!(
                    "server namespace {:?} is already used by mod {:?}",
                    owner.key(),
                    owner.get()
                );
                if let Some(package) = by_id.remove(&id) {
                    failures.push(LoadFailure::of(&package, error));
                }
            }
        }
    }
}

fn required(package: &ModPackage) -> impl Iterator<Item = &String> {
    package
        .manifest
        .depends
        .keys()
        .filter(|dependency| *dependency != HOST_API_ID)
}

fn unsupported_api(package: &ModPackage) -> Option<String> {
    package.manifest.wasm.as_ref()?;
    match package.manifest.depends.get(HOST_API_ID) {
        None => Some(format!(
            "does not declare a {HOST_API_ID:?} version in \"depends\""
        )),
        Some(range) if !range.matches(&API_VERSION) => Some(format!(
            "targets {HOST_API_ID} {range}, this Pomme provides {HOST_API_ID} {API_VERSION}"
        )),
        Some(_) => None,
    }
}

/// Whether `package` suggests `id` and the mod is present inside the range.
fn suggested_and_present(
    package: &ModPackage,
    id: &str,
    present: &BTreeMap<String, ModPackage>,
) -> bool {
    package
        .manifest
        .suggests
        .get(id)
        .zip(present.get(id))
        .is_some_and(|(range, found)| range.matches(&found.manifest.version))
}

pub(crate) fn unmet_requirement(
    package: &ModPackage,
    present: &BTreeMap<String, ModPackage>,
) -> Option<String> {
    if let Some(error) = unsupported_api(package) {
        return Some(error);
    }
    package.manifest.depends.iter().find_map(|(id, range)| {
        if id == HOST_API_ID {
            return None;
        }
        match present.get(id) {
            None => Some(format!(
                "requires {id:?}, which is not installed or did not load"
            )),
            Some(found) if !range.matches(&found.manifest.version) => Some(format!(
                "requires {id:?} in range {range}, found {}",
                found.manifest.version
            )),
            Some(_) => None,
        }
    })
}

/// The mods of one required-dependency cycle, with the cycle as the error.
fn required_cycle(present: &BTreeMap<String, ModPackage>) -> Option<(Vec<String>, String)> {
    present.keys().find_map(|start| {
        let mut path = vec![start.clone()];
        find_cycle(start, start, present, &mut path).then(|| {
            let error = format!("dependency cycle: {}", path.join(" -> "));
            path.pop();
            (path, error)
        })
    })
}

fn find_cycle(
    start: &str,
    at: &str,
    present: &BTreeMap<String, ModPackage>,
    path: &mut Vec<String>,
) -> bool {
    let Some(package) = present.get(at) else {
        return false;
    };
    for dependency in required(package) {
        if dependency == start {
            path.push(start.to_owned());
            return true;
        }
        if path.contains(dependency) {
            continue;
        }
        path.push(dependency.clone());
        if find_cycle(start, dependency, present, path) {
            return true;
        }
        path.pop();
    }
    false
}

/// Kahn's algorithm taking the smallest id among the mods that are ready. A
/// suggested mod orders its suggester only when that adds no cycle.
fn load_order(mut by_id: BTreeMap<String, ModPackage>) -> Vec<ModPackage> {
    let mut before: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for package in by_id.values() {
        for dependency in required(package) {
            before
                .entry(dependency.clone())
                .or_default()
                .insert(package.manifest.id.clone());
        }
    }
    for package in by_id.values() {
        for suggested in package.manifest.suggests.keys() {
            let id = &package.manifest.id;
            if suggested_and_present(package, suggested, &by_id) && !reaches(&before, id, suggested)
            {
                before
                    .entry(suggested.clone())
                    .or_default()
                    .insert(id.clone());
            }
        }
    }
    let mut waiting: BTreeMap<&String, usize> = by_id.keys().map(|id| (id, 0)).collect();
    for after in before.values().flatten() {
        if let Some(count) = waiting.get_mut(after) {
            *count += 1;
        }
    }
    let mut ready: BTreeSet<String> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| (*id).clone())
        .collect();
    let mut waiting: HashMap<String, usize> = waiting
        .into_iter()
        .map(|(id, count)| (id.clone(), count))
        .collect();
    let mut ordered = Vec::with_capacity(by_id.len());
    while let Some(id) = ready.pop_first() {
        for after in before.get(&id).into_iter().flatten() {
            if let Some(count) = waiting.get_mut(after) {
                *count -= 1;
                if *count == 0 {
                    ready.insert(after.clone());
                }
            }
        }
        ordered.extend(by_id.remove(&id));
    }
    ordered
}

fn reaches(before: &BTreeMap<String, BTreeSet<String>>, from: &str, to: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![from];
    while let Some(id) = stack.pop() {
        if id == to {
            return true;
        }
        if seen.insert(id) {
            stack.extend(before.get(id).into_iter().flatten().map(String::as_str));
        }
    }
    false
}

#[derive(Debug, Error)]
pub enum OrderError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0:?} is pinned twice")]
    DuplicatePin(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderFile {
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    priority: BTreeMap<String, Priority>,
}

/// The player's `<profile>/config/mod-order.json`: `order` pins mods, first
/// to last, ahead of the rest wherever priorities tie; `priority` replaces a
/// mod's manifest priority per hook or as its default. The file wins over
/// manifests. The mod ids need not be installed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModOrder {
    pins: Vec<String>,
    priorities: BTreeMap<String, Priority>,
}

impl ModOrder {
    pub fn parse(json: &str) -> Result<Self, OrderError> {
        let file: OrderFile = serde_json::from_str(json)?;
        let mut seen = BTreeSet::new();
        if let Some(twice) = file.order.iter().find(|id| !seen.insert(id.as_str())) {
            return Err(OrderError::DuplicatePin(twice.clone()));
        }
        Ok(Self {
            pins: file.order,
            priorities: file.priority,
        })
    }

    /// Reads the file in `config_dir`; a missing file is no override.
    pub fn load(config_dir: &Path) -> Result<Self, OrderError> {
        match fs::read_to_string(config_dir.join(ORDER_FILE)) {
            Ok(json) => Self::parse(&json),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    /// The priority of `id` for `hook`, or for lifecycle calls with `None`:
    /// the player's entry for the hook, the manifest's, the player's default,
    /// the manifest's default, then 0.
    #[must_use]
    pub fn priority(&self, id: &str, manifest: &Priority, hook: Option<Hook>) -> i32 {
        let player = self.priorities.get(id);
        hook.and_then(|hook| player.and_then(|p| p.hook(hook)))
            .or_else(|| hook.and_then(|hook| manifest.hook(hook)))
            .or_else(|| player.and_then(|p| p.default))
            .or(manifest.default)
            .unwrap_or(0)
    }

    /// Makes the mods run in the order of `ids` on `hook` (lifecycle calls and
    /// hooks without an entry for `None`): the player's priority for each is
    /// set from the last, 0, to the first, `ids.len() - 1`.
    pub fn set_hook_order(&mut self, hook: Option<Hook>, ids: &[String]) {
        for (rank, id) in ids.iter().rev().enumerate() {
            let priority = self.priorities.entry(id.clone()).or_default();
            let value = i32::try_from(rank).unwrap_or(i32::MAX);
            match hook {
                Some(hook) => {
                    priority.hooks.insert(hook, value);
                }
                None => priority.default = Some(value),
            }
        }
    }

    /// Drops the player's priorities for `hook` (or the defaults for `None`)
    /// so the manifests decide again.
    pub fn clear_hook_order(&mut self, hook: Option<Hook>) {
        for priority in self.priorities.values_mut() {
            match hook {
                Some(hook) => {
                    priority.hooks.remove(&hook);
                }
                None => priority.default = None,
            }
        }
        self.priorities
            .retain(|_, priority| priority.default.is_some() || !priority.hooks.is_empty());
    }

    /// Whether the player set a priority for `hook` (or a default for
    /// `None`) on any mod.
    #[must_use]
    pub fn overrides(&self, hook: Option<Hook>) -> bool {
        self.priorities.values().any(|priority| match hook {
            Some(hook) => priority.hook(hook).is_some(),
            None => priority.default.is_some(),
        })
    }

    /// Writes the file in `config_dir`.
    pub fn save(&self, config_dir: &Path) -> io::Result<()> {
        let priority: Map<String, Value> = self
            .priorities
            .iter()
            .map(|(id, priority)| {
                let mut entry = Map::new();
                if let Some(default) = priority.default {
                    entry.insert(DEFAULT_PRIORITY_KEY.to_owned(), json!(default));
                }
                for hook in Hook::ALL {
                    if let Some(value) = priority.hook(hook) {
                        entry.insert(hook.name().to_owned(), json!(value));
                    }
                }
                (id.clone(), Value::Object(entry))
            })
            .collect();
        let text = serde_json::to_string_pretty(&json!({
            "order": self.pins,
            "priority": priority,
        }))?;
        write_atomic(&config_dir.join(ORDER_FILE), &text)
    }

    /// The pinned mods, first to last.
    #[must_use]
    pub fn pins(&self) -> &[String] {
        &self.pins
    }

    /// Pins `id` after the mods pinned so far, or takes its pin away.
    pub fn set_pinned(&mut self, id: &str, pinned: bool) {
        self.pins.retain(|pin| pin != id);
        if pinned {
            self.pins.push(id.to_owned());
        }
    }

    /// The place of `id` in the pinned list, after every pinned mod when it is
    /// not pinned.
    #[must_use]
    pub fn pin_rank(&self, id: &str) -> usize {
        self.pins
            .iter()
            .position(|pinned| pinned == id)
            .unwrap_or(self.pins.len())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::discovery::ModSource;
    use crate::manifest::Manifest;
    use crate::{BlockSet, ScreenSet};

    fn pkg(id: &str, version: &str, extra: &str) -> ModPackage {
        let json = format!(r#"{{"schemaVersion":1,"id":"{id}","version":"{version}"{extra}}}"#);
        ModPackage {
            manifest: Manifest::parse(&json).unwrap(),
            source: ModSource::Folder(PathBuf::from(id)),
            blocks: BlockSet::default(),
            items: crate::ItemSet::default(),
            screens: ScreenSet::default(),
        }
    }

    fn requires(dependencies: &[&str]) -> String {
        let list: Vec<String> = dependencies
            .iter()
            .map(|d| format!(r#""{d}":"*""#))
            .collect();
        format!(r#","depends":{{{}}}"#, list.join(","))
    }

    fn ids(packages: &[ModPackage]) -> Vec<&str> {
        packages.iter().map(|p| p.manifest.id.as_str()).collect()
    }

    fn failure<'a>(resolution: &'a Resolution, id: &str) -> &'a str {
        &resolution
            .failures
            .iter()
            .find(|failure| failure.id == id)
            .unwrap_or_else(|| panic!("no failure for {id}: {:?}", resolution.failures))
            .error
    }

    #[test]
    fn independent_mods_come_by_id_and_dependencies_come_first() {
        let resolution = resolve(vec![
            pkg("mm", "1.0.0", ""),
            pkg("aa", "1.0.0", &requires(&["zz"])),
            pkg("zz", "1.0.0", ""),
        ]);
        assert_eq!(ids(&resolution.packages), ["mm", "zz", "aa"]);
        assert!(resolution.failures.is_empty());
    }

    #[test]
    fn the_order_does_not_depend_on_the_input_order() {
        let make = || {
            vec![
                pkg("cc", "1.0.0", &requires(&["aa"])),
                pkg("aa", "1.0.0", ""),
                pkg("bb", "1.0.0", r#","suggests":{"cc":"*"}"#),
            ]
        };
        let expected = ids(&resolve(make()).packages)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(expected, ["aa", "cc", "bb"]);
        for rotation in 0..3 {
            let mut packages = make();
            packages.rotate_left(rotation);
            let resolution = resolve(packages);
            assert_eq!(ids(&resolution.packages), expected);
        }
        let mut reversed = make();
        reversed.reverse();
        assert_eq!(ids(&resolve(reversed).packages), expected);
    }

    #[test]
    fn a_suggested_mod_orders_its_suggester_only_when_present() {
        let with = resolve(vec![
            pkg("aa", "1.0.0", r#","suggests":{"zz":"*"}"#),
            pkg("zz", "1.0.0", ""),
        ]);
        assert_eq!(ids(&with.packages), ["zz", "aa"]);
        let without = resolve(vec![pkg("aa", "1.0.0", r#","suggests":{"zz":"*"}"#)]);
        assert_eq!(ids(&without.packages), ["aa"]);
        assert!(without.failures.is_empty());
    }

    #[test]
    fn mutual_suggestions_are_not_a_cycle() {
        let resolution = resolve(vec![
            pkg("aa", "1.0.0", r#","suggests":{"bb":"*"}"#),
            pkg("bb", "1.0.0", r#","suggests":{"aa":"*"}"#),
        ]);
        assert_eq!(ids(&resolution.packages), ["bb", "aa"]);
        assert!(resolution.failures.is_empty());
    }

    #[test]
    fn a_missing_required_dependency_is_an_error_and_cascades() {
        let resolution = resolve(vec![
            pkg("app", "1.0.0", &requires(&["lib"])),
            pkg("lib", "1.0.0", &requires(&["ghost"])),
            pkg("free", "1.0.0", ""),
        ]);
        assert_eq!(ids(&resolution.packages), ["free"]);
        assert!(failure(&resolution, "lib").contains("\"ghost\""));
        assert!(failure(&resolution, "app").contains("\"lib\""));
    }

    #[test]
    fn a_required_dependency_outside_its_range_is_an_error() {
        let resolution = resolve(vec![
            pkg("app", "1.0.0", r#","depends":{"lib":">=2 <3"}"#),
            pkg("lib", "1.5.0", ""),
        ]);
        assert_eq!(ids(&resolution.packages), ["lib"]);
        assert!(failure(&resolution, "app").contains("found 1.5.0"));
        let suggested = resolve(vec![
            pkg("app", "1.0.0", r#","suggests":{"lib":">=2 <3"}"#),
            pkg("lib", "1.5.0", ""),
        ]);
        assert_eq!(ids(&suggested.packages), ["app", "lib"]);
        assert!(suggested.failures.is_empty());
    }

    fn wasm_mod(id: &str, api: &str) -> ModPackage {
        pkg(
            id,
            "1.0.0",
            &format!(r#","wasm":"mod.wasm","depends":{{"pomme-api":"{api}"}}"#),
        )
    }

    #[test]
    fn a_mod_must_target_an_api_range_that_holds_the_hosts() {
        let resolution = resolve(vec![
            wasm_mod("ok", "1.*"),
            wasm_mod("exact", "=1.0.0"),
            wasm_mod("older_minor", ">=1.0 <2"),
            wasm_mod("future_minor", ">=1.1"),
            wasm_mod("next_major", "2.*"),
            wasm_mod("prerelease", "0.2.*"),
            pkg("silent", "1.0.0", r#","wasm":"mod.wasm""#),
            pkg("data_only", "1.0.0", ""),
        ]);
        assert_eq!(
            ids(&resolution.packages),
            ["data_only", "exact", "ok", "older_minor"]
        );
        assert!(failure(&resolution, "next_major").contains("pomme-api 1.0.0"));
        assert!(failure(&resolution, "next_major").contains("2.*"));
        assert!(failure(&resolution, "future_minor").contains("provides pomme-api 1.0.0"));
        assert!(failure(&resolution, "prerelease").contains("0.2"));
        assert!(failure(&resolution, "silent").contains("does not declare"));
    }

    #[test]
    fn two_mods_cannot_share_a_server_namespace() {
        let server = r#","server":{"requires":false,"namespace":"shared"}"#;
        let resolution = resolve(vec![pkg("bb", "1.0.0", server), pkg("aa", "1.0.0", server)]);
        assert_eq!(ids(&resolution.packages), ["aa"]);
        assert!(failure(&resolution, "bb").contains("already used by mod \"aa\""));
    }

    #[test]
    fn a_dependent_of_a_mod_with_the_wrong_api_fails_too() {
        let resolution = resolve(vec![
            wasm_mod("lib", "2.*"),
            pkg("app", "1.0.0", &requires(&["lib"])),
        ]);
        assert!(resolution.packages.is_empty());
        assert!(failure(&resolution, "app").contains("\"lib\""));
    }

    #[test]
    fn a_suggested_mod_outside_its_range_does_not_order_its_suggester() {
        let resolution = resolve(vec![
            pkg("aa", "1.0.0", r#","suggests":{"zz":">=2"}"#),
            pkg("zz", "1.5.0", ""),
        ]);
        assert_eq!(ids(&resolution.packages), ["aa", "zz"]);
        let in_range = resolve(vec![
            pkg("aa", "1.0.0", r#","suggests":{"zz":">=1"}"#),
            pkg("zz", "1.5.0", ""),
        ]);
        assert_eq!(ids(&in_range.packages), ["zz", "aa"]);
    }

    #[test]
    fn a_dependency_cycle_fails_every_mod_in_it_with_the_cycle() {
        let resolution = resolve(vec![
            pkg("aa", "1.0.0", &requires(&["bb"])),
            pkg("bb", "1.0.0", &requires(&["cc"])),
            pkg("cc", "1.0.0", &requires(&["aa"])),
            pkg("dd", "1.0.0", &requires(&["aa"])),
            pkg("ee", "1.0.0", ""),
        ]);
        assert_eq!(ids(&resolution.packages), ["ee"]);
        for id in ["aa", "bb", "cc"] {
            assert_eq!(
                failure(&resolution, id),
                "dependency cycle: aa -> bb -> cc -> aa"
            );
        }
        assert!(failure(&resolution, "dd").contains("\"aa\""));
        let selfish = resolve(vec![pkg("aa", "1.0.0", &requires(&["aa"]))]);
        assert_eq!(failure(&selfish, "aa"), "dependency cycle: aa -> aa");
    }

    #[test]
    fn duplicate_ids_keep_the_first_package() {
        let resolution = resolve(vec![pkg("aa", "1.0.0", ""), pkg("aa", "2.0.0", "")]);
        assert_eq!(resolution.packages.len(), 1);
        assert_eq!(resolution.packages[0].manifest.version.to_string(), "1.0.0");
        assert!(failure(&resolution, "aa").contains("already provided"));
    }

    #[test]
    fn the_host_api_is_not_looked_up_as_a_mod() {
        let resolution = resolve(vec![pkg(
            "aa",
            "1.0.0",
            r#","depends":{"pomme-api":"1.*"}"#,
        )]);
        assert_eq!(ids(&resolution.packages), ["aa"]);
    }

    #[test]
    fn the_order_file_reads_pins_and_priorities() {
        let order = ModOrder::parse(
            r#"{"order":["bb","aa"],"priority":{"aa":{"default":4,"build_view":9}}}"#,
        )
        .unwrap();
        assert_eq!(order.pin_rank("bb"), 0);
        assert_eq!(order.pin_rank("aa"), 1);
        assert_eq!(order.pin_rank("other"), 2);
        let none = Priority::default();
        assert_eq!(order.priority("aa", &none, Some(Hook::BuildView)), 9);
        assert_eq!(order.priority("aa", &none, Some(Hook::Events)), 4);
        assert_eq!(order.priority("aa", &none, None), 4);
        assert_eq!(order.priority("bb", &none, Some(Hook::Events)), 0);
        assert_eq!(ModOrder::parse("{}").unwrap(), ModOrder::default());
    }

    #[test]
    fn the_player_hook_entry_beats_the_manifest_which_beats_the_player_default() {
        let manifest: Priority = serde_json::from_str(r#"{"default":1,"build_view":7}"#).unwrap();
        let order = ModOrder::parse(
            r#"{"priority":{"mm":{"default":100,"events":-3},"n":{"build_view":-8}}}"#,
        )
        .unwrap();
        assert_eq!(order.priority("mm", &manifest, Some(Hook::BuildView)), 7);
        assert_eq!(order.priority("mm", &manifest, Some(Hook::Events)), -3);
        assert_eq!(
            order.priority("mm", &manifest, Some(Hook::FilterInput)),
            100
        );
        assert_eq!(order.priority("n", &manifest, Some(Hook::BuildView)), -8);
        assert_eq!(order.priority("n", &manifest, Some(Hook::FilterInput)), 1);
        assert_eq!(order.priority("absent", &manifest, None), 1);
    }

    #[test]
    fn a_malformed_order_file_is_an_error() {
        for json in [
            "{ not json",
            r#"{"order":["aa","aa"]}"#,
            r#"{"orders":[]}"#,
            r#"{"priority":{"aa":{"build_viw":1}}}"#,
            r#"{"priority":{"aa":{"default":1.5}}}"#,
            r#"{"priority":{"aa":{"default":4294967296}}}"#,
            r#"{"priority":{"aa":5}}"#,
        ] {
            assert!(ModOrder::parse(json).is_err(), "{json}");
        }
    }

    #[test]
    fn load_reads_the_file_and_a_missing_one_is_no_override() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ModOrder::load(dir.path()).unwrap(), ModOrder::default());
        fs::write(dir.path().join(ORDER_FILE), r#"{"order":["aa"]}"#).unwrap();
        assert_eq!(ModOrder::load(dir.path()).unwrap().pin_rank("aa"), 0);
        fs::write(dir.path().join(ORDER_FILE), "3").unwrap();
        assert!(ModOrder::load(dir.path()).is_err());
    }

    #[test]
    fn a_reorder_is_written_and_read_back_and_can_be_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let mut order = ModOrder::parse(r#"{"order":["a"]}"#).unwrap();
        let ids = ["b".to_owned(), "a".to_owned(), "c".to_owned()];
        order.set_hook_order(Some(Hook::BuildView), &ids);
        order.set_hook_order(None, &ids);
        let manifest = Priority::default();
        let ranked =
            |order: &ModOrder, hook| ids.clone().map(|id| order.priority(&id, &manifest, hook));
        assert_eq!(ranked(&order, Some(Hook::BuildView)), [2, 1, 0]);
        assert_eq!(ranked(&order, None), [2, 1, 0]);
        assert!(order.overrides(Some(Hook::BuildView)));
        assert!(!order.overrides(Some(Hook::Hud)));
        order.save(dir.path()).unwrap();
        let loaded = ModOrder::load(dir.path()).unwrap();
        assert_eq!(loaded, order);
        assert_eq!(loaded.pin_rank("a"), 0);
        let mut loaded = loaded;
        loaded.clear_hook_order(Some(Hook::BuildView));
        assert!(!loaded.overrides(Some(Hook::BuildView)));
        assert!(loaded.overrides(None));
        loaded.clear_hook_order(None);
        assert_eq!(loaded, ModOrder::parse(r#"{"order":["a"]}"#).unwrap());
    }
}
