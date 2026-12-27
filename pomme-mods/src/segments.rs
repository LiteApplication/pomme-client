//! The state segments of the loaded mods: host-owned blocks of bytes, one lock
//! each, that every instance of a mod and the mods that may read it share.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::{fs, io};

use serde_json::{Map, Value, json};
use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, Lower};

use crate::host::{ModState, interface};
use crate::state::{Field, StateDecl};

#[derive(ComponentType, Lift, Lower, Debug, Clone, Copy, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
pub(crate) enum StateError {
    #[component(name = "absent")]
    Absent,
    #[component(name = "no-access")]
    NoAccess,
    #[component(name = "not-declared")]
    NotDeclared,
    #[component(name = "layout-mismatch")]
    LayoutMismatch,
    #[component(name = "conflict")]
    Conflict,
    #[component(name = "bad-data")]
    BadData,
}

#[derive(ComponentType, Lift, Lower, Debug, Clone, PartialEq, Eq)]
#[component(record)]
pub(crate) struct Snapshot {
    revision: u64,
    data: Vec<u8>,
}

struct Cell {
    revision: u64,
    data: Vec<u8>,
    dirty: bool,
}

struct Slot {
    decl: StateDecl,
    fingerprint: String,
    cell: Mutex<Cell>,
}

impl Slot {
    fn lock(&self) -> std::sync::MutexGuard<'_, Cell> {
        self.cell.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn checked(&self, layout: &str) -> Result<(), StateError> {
        if layout == self.fingerprint {
            Ok(())
        } else {
            Err(StateError::LayoutMismatch)
        }
    }
}

struct ModSegments {
    slots: HashMap<String, Arc<Slot>>,
    file: PathBuf,
}

#[derive(Default)]
pub(crate) struct Segments {
    mods: RwLock<HashMap<String, Arc<ModSegments>>>,
}

fn read_saved(file: &Path) -> Map<String, Value> {
    match fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            tracing::warn!("Ignoring {}: {error}", file.display());
            Map::new()
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Map::new(),
        Err(error) => {
            tracing::warn!("Ignoring {}: {error}", file.display());
            Map::new()
        }
    }
}

/// What a saved segment held, carried over to `decl`'s layout; a segment that
/// cannot be read starts zero.
fn restored(decl: &StateDecl, saved: Option<&Value>) -> Vec<u8> {
    let carried = saved.and_then(|saved| {
        let layout: Vec<Field> = serde_json::from_value(saved.get("layout")?.clone()).ok()?;
        let values = saved.get("values")?.as_array()?;
        let old = StateDecl {
            name: decl.name.clone(),
            layout,
            persist: true,
        };
        if values.len() != old.layout.len() {
            return None;
        }
        let data = old.from_json(|field| {
            old.layout
                .iter()
                .position(|known| known == field)
                .map(|at| &values[at])
        });
        Some(decl.migrate(&old, &data))
    });
    carried
        .filter(|data| decl.validate(data).is_ok())
        .unwrap_or_else(|| decl.zero())
}

impl Segments {
    /// Starts the segments a mod declares, persisted ones from `file`.
    pub(crate) fn register(&self, id: &str, decls: &[StateDecl], file: PathBuf) {
        let saved = if decls.iter().any(|decl| decl.persist) {
            read_saved(&file)
        } else {
            Map::new()
        };
        let slots = decls
            .iter()
            .map(|decl| {
                let data = if decl.persist {
                    restored(decl, saved.get(&decl.name))
                } else {
                    decl.zero()
                };
                let slot = Slot {
                    fingerprint: decl.fingerprint(),
                    decl: decl.clone(),
                    cell: Mutex::new(Cell {
                        revision: 0,
                        data,
                        dirty: false,
                    }),
                };
                (decl.name.clone(), Arc::new(slot))
            })
            .collect();
        self.write_lock()
            .insert(id.to_owned(), Arc::new(ModSegments { slots, file }));
    }

    /// Saves what the mod's persisted segments hold and removes the mod.
    pub(crate) fn unregister(&self, id: &str) {
        self.flush(id);
        self.write_lock().remove(id);
    }

    fn write_lock(&self) -> std::sync::RwLockWriteGuard<'_, HashMap<String, Arc<ModSegments>>> {
        self.mods.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn slot(&self, owner: &str, segment: &str) -> Result<Arc<Slot>, StateError> {
        let mods = self.mods.read().unwrap_or_else(PoisonError::into_inner);
        mods.get(owner)
            .ok_or(StateError::Absent)?
            .slots
            .get(segment)
            .cloned()
            .ok_or(StateError::NotDeclared)
    }

    pub(crate) fn read(
        &self,
        owner: &str,
        segment: &str,
        layout: &str,
    ) -> Result<Snapshot, StateError> {
        let slot = self.slot(owner, segment)?;
        slot.checked(layout)?;
        let cell = slot.lock();
        Ok(Snapshot {
            revision: cell.revision,
            data: cell.data.clone(),
        })
    }

    pub(crate) fn write(
        &self,
        owner: &str,
        segment: &str,
        layout: &str,
        revision: u64,
        data: Vec<u8>,
    ) -> Result<(), StateError> {
        let slot = self.slot(owner, segment)?;
        slot.checked(layout)?;
        slot.decl.validate(&data).map_err(|_| StateError::BadData)?;
        let mut cell = slot.lock();
        if cell.revision != revision {
            return Err(StateError::Conflict);
        }
        cell.revision += 1;
        cell.data = data;
        cell.dirty = slot.decl.persist;
        Ok(())
    }

    /// The bytes of a segment, for the host's own use.
    pub(crate) fn peek(&self, owner: &str, segment: &str) -> Option<Vec<u8>> {
        Some(self.slot(owner, segment).ok()?.lock().data.clone())
    }

    /// Writes a mod's persisted segments to its state file when one changed.
    pub(crate) fn flush(&self, id: &str) {
        let Some(segments) = self
            .mods
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
        else {
            return;
        };
        let dirty = segments
            .slots
            .values()
            .any(|slot| slot.decl.persist && slot.lock().dirty);
        if !dirty {
            return;
        }
        let mut out = Map::new();
        for slot in segments.slots.values().filter(|slot| slot.decl.persist) {
            let cell = slot.lock();
            if let Some(values) = slot.decl.to_json(&cell.data) {
                let layout: Vec<Value> = slot
                    .decl
                    .layout
                    .iter()
                    .map(|field| json!([field.name, field.ty.name()]))
                    .collect();
                out.insert(
                    slot.decl.name.clone(),
                    json!({ "layout": layout, "values": values }),
                );
            }
        }
        match save(&segments.file, &Value::Object(out)) {
            Ok(()) => {
                for slot in segments.slots.values() {
                    slot.lock().dirty = false;
                }
            }
            Err(error) => tracing::warn!(
                "Could not save the state of mod {id} to {}: {error}",
                segments.file.display()
            ),
        }
    }

    /// Forgets everything a mod saved: the state file goes and a running
    /// mod's persisted segments start zero.
    pub(crate) fn clear(&self, id: &str, file: &Path) -> io::Result<()> {
        if let Some(segments) = self
            .mods
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
        {
            for slot in segments.slots.values().filter(|slot| slot.decl.persist) {
                let mut cell = slot.lock();
                cell.revision += 1;
                cell.data = slot.decl.zero();
                cell.dirty = false;
            }
        }
        match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub(crate) fn flush_all(&self) {
        let ids: Vec<String> = self
            .mods
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        for id in ids {
            self.flush(&id);
        }
    }
}

fn save(file: &Path, value: &Value) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = file.with_extension("json.tmp");
    fs::write(&staged, serde_json::to_vec_pretty(value)?)?;
    fs::rename(staged, file)
}

/// The mods a mod may reach the segments of: the ones it requires and the ones
/// it suggests that are present in range.
pub(crate) type Readable = HashSet<String>;

impl ModState {
    fn segment_owner(&self, owner: &str) -> Result<(), StateError> {
        if owner == self.id || self.readable.contains(owner) {
            Ok(())
        } else {
            Err(StateError::NoAccess)
        }
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut state = linker.instance(&interface("state"))?;
    state.func_wrap(
        "read",
        |store: StoreContextMut<'_, ModState>,
         (owner, segment, layout): (String, String, String)| {
            let state = store.data();
            let result = state
                .segment_owner(&owner)
                .and_then(|()| state.segments.read(&owner, &segment, &layout));
            Ok((result,))
        },
    )?;
    state.func_wrap(
        "write",
        |store: StoreContextMut<'_, ModState>,
         (owner, segment, layout, revision, data): (String, String, String, u64, Vec<u8>)| {
            let state = store.data();
            let result = state.segment_owner(&owner).and_then(|()| {
                state
                    .segments
                    .write(&owner, &segment, &layout, revision, data)
            });
            Ok((result,))
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(layout: &str, persist: bool) -> StateDecl {
        serde_json::from_str(&format!(
            r#"{{"name":"cam","persist":{persist},"layout":{layout}}}"#
        ))
        .unwrap()
    }

    const LAYOUT: &str = r#"[["x","f64"],["on","bool"]]"#;

    fn data(x: f64, on: bool) -> Vec<u8> {
        [x.to_le_bytes().as_slice(), &[u8::from(on)]].concat()
    }

    fn hub(dir: &Path, decl: &StateDecl) -> Segments {
        let segments = Segments::default();
        segments.register(
            "owner",
            std::slice::from_ref(decl),
            dir.join("owner.state.json"),
        );
        segments
    }

    #[test]
    fn a_segment_starts_zero_and_a_write_needs_the_revision_it_read() {
        let dir = tempfile::tempdir().unwrap();
        let decl = decl(LAYOUT, false);
        let segments = hub(dir.path(), &decl);
        let fingerprint = decl.fingerprint();
        let first = segments.read("owner", "cam", &fingerprint).unwrap();
        assert_eq!((first.revision, first.data), (0, decl.zero()));
        segments
            .write("owner", "cam", &fingerprint, 0, data(2.5, true))
            .unwrap();
        assert_eq!(
            segments.write("owner", "cam", &fingerprint, 0, data(9.0, false)),
            Err(StateError::Conflict)
        );
        let now = segments.read("owner", "cam", &fingerprint).unwrap();
        assert_eq!((now.revision, now.data), (1, data(2.5, true)));
    }

    #[test]
    fn a_write_of_the_wrong_layout_or_size_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let decl = decl(LAYOUT, false);
        let segments = hub(dir.path(), &decl);
        let fingerprint = decl.fingerprint();
        assert_eq!(
            segments.read("owner", "cam", "x:f32").unwrap_err(),
            StateError::LayoutMismatch
        );
        assert_eq!(
            segments.write("owner", "cam", &fingerprint, 0, vec![1, 2]),
            Err(StateError::BadData)
        );
        assert_eq!(
            segments.write(
                "owner",
                "cam",
                &fingerprint,
                0,
                data(1.0, true)[..8].to_vec()
            ),
            Err(StateError::BadData)
        );
        assert_eq!(
            segments.read("owner", "none", &fingerprint).unwrap_err(),
            StateError::NotDeclared
        );
        assert_eq!(
            segments.read("ghost", "cam", &fingerprint).unwrap_err(),
            StateError::Absent
        );
    }

    #[test]
    fn a_persisted_segment_is_saved_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let decl = decl(LAYOUT, true);
        let segments = hub(dir.path(), &decl);
        segments
            .write("owner", "cam", &decl.fingerprint(), 0, data(7.0, true))
            .unwrap();
        segments.unregister("owner");
        assert_eq!(segments.peek("owner", "cam"), None);
        let again = hub(dir.path(), &decl);
        assert_eq!(again.peek("owner", "cam"), Some(data(7.0, true)));
    }

    #[test]
    fn a_layout_change_keeps_the_fields_that_still_fit_and_zeroes_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let old = decl(LAYOUT, true);
        let segments = hub(dir.path(), &old);
        segments
            .write("owner", "cam", &old.fingerprint(), 0, data(7.0, true))
            .unwrap();
        segments.unregister("owner");
        let new = decl(r#"[["x","f64"],["on","u8"],["y","f32"]]"#, true);
        let migrated = hub(dir.path(), &new);
        let expected = [
            7.0_f64.to_le_bytes().as_slice(),
            &[0],
            &0.0_f32.to_le_bytes(),
        ]
        .concat();
        assert_eq!(migrated.peek("owner", "cam"), Some(expected));
    }

    #[test]
    fn an_unreadable_state_file_starts_the_segment_zero() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("owner.state.json"), "not json").unwrap();
        let decl = decl(LAYOUT, true);
        let segments = hub(dir.path(), &decl);
        assert_eq!(segments.peek("owner", "cam"), Some(decl.zero()));
    }

    #[test]
    fn clearing_removes_the_file_and_zeroes_the_running_segment() {
        let dir = tempfile::tempdir().unwrap();
        let decl = decl(LAYOUT, true);
        let segments = hub(dir.path(), &decl);
        segments
            .write("owner", "cam", &decl.fingerprint(), 0, data(7.0, true))
            .unwrap();
        segments.flush_all();
        let file = dir.path().join("owner.state.json");
        assert!(file.exists());
        segments.clear("owner", &file).unwrap();
        assert!(!file.exists());
        assert_eq!(segments.peek("owner", "cam"), Some(decl.zero()));
        segments.clear("owner", &file).unwrap();
    }

    #[test]
    fn a_segment_that_does_not_persist_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let decl = decl(LAYOUT, false);
        let segments = hub(dir.path(), &decl);
        segments
            .write("owner", "cam", &decl.fingerprint(), 0, data(7.0, true))
            .unwrap();
        segments.flush_all();
        assert!(!dir.path().join("owner.state.json").exists());
    }
}
