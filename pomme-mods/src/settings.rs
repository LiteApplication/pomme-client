use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{fs, io};

use serde::Deserialize;
use serde_json::{Map, Number, Value};
use thiserror::Error;

pub const MAX_SETTINGS: usize = 128;
pub const DEFAULT_TEXT_LENGTH: usize = 256;
const MAX_TEXT_LENGTH: usize = 4096;
const MAX_CONFIG_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingKind {
    Bool {
        default: bool,
    },
    Int {
        default: i64,
        min: i64,
        max: i64,
        #[serde(default = "default_int_step")]
        step: i64,
    },
    Float {
        default: f64,
        min: f64,
        max: f64,
        #[serde(default)]
        step: Option<f64>,
    },
    Enum {
        default: String,
        values: Vec<String>,
    },
    String {
        default: String,
        #[serde(default = "default_text_length")]
        max_length: usize,
    },
}

const fn default_text_length() -> usize {
    DEFAULT_TEXT_LENGTH
}

const fn default_int_step() -> i64 {
    1
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SettingDecl {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(flatten)]
    pub kind: SettingKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Choice(String),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SettingError {
    #[error("unknown mod {0:?}")]
    UnknownMod(String),
    #[error("unknown setting {0:?}")]
    Unknown(String),
    #[error("setting {id:?} {reason}")]
    Invalid { id: String, reason: String },
    #[error("setting {id:?} could not be saved: {message}")]
    Save { id: String, message: String },
}

impl SettingDecl {
    #[must_use]
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.id)
    }

    #[must_use]
    pub fn default_value(&self) -> SettingValue {
        match &self.kind {
            SettingKind::Bool { default } => SettingValue::Bool(*default),
            SettingKind::Int { default, .. } => SettingValue::Int(*default),
            SettingKind::Float { default, .. } => SettingValue::Float(*default),
            SettingKind::Enum { default, .. } => SettingValue::Choice(default.clone()),
            SettingKind::String { default, .. } => SettingValue::Text(default.clone()),
        }
    }

    /// Whether `value` has this setting's type and sits inside its range,
    /// choices and length.
    pub fn check(&self, value: &SettingValue) -> Result<(), String> {
        match (&self.kind, value) {
            (SettingKind::Bool { .. }, SettingValue::Bool(_)) => Ok(()),
            (SettingKind::Int { min, max, .. }, SettingValue::Int(v)) => {
                if (min..=max).contains(&v) {
                    Ok(())
                } else {
                    Err(format!("must be between {min} and {max}, not {v}"))
                }
            }
            (SettingKind::Float { min, max, .. }, SettingValue::Float(v)) => {
                if v.is_finite() && (min..=max).contains(&v) {
                    Ok(())
                } else {
                    Err(format!("must be between {min} and {max}, not {v}"))
                }
            }
            (SettingKind::Enum { values, .. }, SettingValue::Choice(v)) => {
                if values.contains(v) {
                    Ok(())
                } else {
                    Err(format!("must be one of {values:?}, not {v:?}"))
                }
            }
            (SettingKind::String { max_length, .. }, SettingValue::Text(v)) => {
                if v.chars().count() <= *max_length {
                    Ok(())
                } else {
                    Err(format!("is longer than {max_length} characters"))
                }
            }
            _ => Err("has a value of the wrong type".to_owned()),
        }
    }

    /// The JSON written to the config file; the inverse of `from_json`.
    #[must_use]
    pub fn to_json(&self, value: &SettingValue) -> Value {
        match value {
            SettingValue::Bool(v) => Value::Bool(*v),
            SettingValue::Int(v) => Value::from(*v),
            SettingValue::Float(v) => Number::from_f64(*v).map_or(Value::Null, Value::Number),
            SettingValue::Choice(v) | SettingValue::Text(v) => Value::String(v.clone()),
        }
    }

    /// Reads and checks a config file's JSON value for this setting.
    pub fn from_json(&self, json: &Value) -> Result<SettingValue, String> {
        let value = match (&self.kind, json) {
            (SettingKind::Bool { .. }, Value::Bool(v)) => SettingValue::Bool(*v),
            (SettingKind::Int { .. }, Value::Number(v)) => {
                SettingValue::Int(v.as_i64().ok_or("must be a whole number")?)
            }
            (SettingKind::Float { .. }, Value::Number(v)) => {
                SettingValue::Float(v.as_f64().ok_or("must be a number")?)
            }
            (SettingKind::Enum { .. }, Value::String(v)) => SettingValue::Choice(v.clone()),
            (SettingKind::String { .. }, Value::String(v)) => SettingValue::Text(v.clone()),
            _ => return Err("has a value of the wrong type".to_owned()),
        };
        self.check(&value)?;
        Ok(value)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        match &self.kind {
            SettingKind::Int { min, max, .. } if min > max => {
                return Err(format!("has min {min} above max {max}"));
            }
            SettingKind::Int { step, .. } if *step < 1 => {
                return Err(format!("has step {step}, which is below 1"));
            }
            SettingKind::Float {
                step: Some(step), ..
            } if !step.is_finite() || *step <= 0.0 => {
                return Err(format!("has step {step}, which is not above 0"));
            }
            SettingKind::Float { min, max, .. }
                if !min.is_finite() || !max.is_finite() || min > max =>
            {
                return Err(format!("has an invalid range {min} to {max}"));
            }
            SettingKind::Enum { values, .. } => {
                let mut seen = HashSet::new();
                if values.is_empty() || !values.iter().all(|v| seen.insert(v)) {
                    return Err("needs a non-empty list of distinct values".to_owned());
                }
            }
            SettingKind::String { max_length, .. } if *max_length > MAX_TEXT_LENGTH => {
                return Err(format!("allows more than {MAX_TEXT_LENGTH} characters"));
            }
            _ => {}
        }
        self.check(&self.default_value())
            .map_err(|reason| format!("has a default that {reason}"))
    }
}

/// A mod's setting values, persisted to `<profile>/config/<id>.json`. Values
/// the file lacks or that no longer fit the schema fall back to the default;
/// keys the schema does not declare are kept when saving.
#[derive(Debug, Clone, PartialEq)]
pub struct ModSettings {
    decls: Vec<SettingDecl>,
    values: BTreeMap<String, SettingValue>,
    unknown: Map<String, Value>,
    path: PathBuf,
    problems: Vec<String>,
    stamp: Option<FileStamp>,
}

type FileStamp = (SystemTime, u64);

fn stamp_of(path: &Path) -> Option<FileStamp> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

impl ModSettings {
    #[must_use]
    pub fn load(decls: &[SettingDecl], path: PathBuf) -> Self {
        let mut problems = Vec::new();
        let mut file = read_object(&path).unwrap_or_else(|problem| {
            problems.push(problem);
            Map::new()
        });
        let mut values = BTreeMap::new();
        for decl in decls {
            let value = match file.remove(&decl.id).map(|json| decl.from_json(&json)) {
                Some(Ok(value)) => value,
                Some(Err(reason)) => {
                    problems.push(format!("setting {:?} {reason}", decl.id));
                    decl.default_value()
                }
                None => decl.default_value(),
            };
            values.insert(decl.id.clone(), value);
        }
        Self {
            decls: decls.to_vec(),
            values,
            unknown: file,
            stamp: stamp_of(&path),
            path,
            problems,
        }
    }

    /// Reads the config file again when it changed on disk since this copy
    /// last read or wrote it; true when a value is different now.
    pub fn refresh(&mut self) -> bool {
        let stamp = stamp_of(&self.path);
        if stamp == self.stamp {
            return false;
        }
        let fresh = Self::load(&self.decls, self.path.clone());
        let changed = fresh.values != self.values;
        *self = fresh;
        changed
    }

    #[must_use]
    pub fn decls(&self) -> &[SettingDecl] {
        &self.decls
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&SettingValue> {
        self.values.get(id)
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What was wrong with the config file when it was loaded.
    #[must_use]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Checks, stores and saves `value`; `Ok(false)` when it was already the
    /// current value, in which case nothing is written.
    pub fn set(&mut self, id: &str, value: SettingValue) -> Result<bool, SettingError> {
        let decl = self
            .decls
            .iter()
            .find(|decl| decl.id == id)
            .ok_or_else(|| SettingError::Unknown(id.to_owned()))?;
        decl.check(&value).map_err(|reason| SettingError::Invalid {
            id: id.to_owned(),
            reason,
        })?;
        if self.values.get(id) == Some(&value) {
            return Ok(false);
        }
        let previous = self.values.insert(id.to_owned(), value);
        if let Err(error) = self.save() {
            if let Some(previous) = previous {
                self.values.insert(id.to_owned(), previous);
            }
            return Err(SettingError::Save {
                id: id.to_owned(),
                message: error.to_string(),
            });
        }
        Ok(true)
    }

    fn save(&mut self) -> io::Result<()> {
        let mut object = self.unknown.clone();
        for decl in &self.decls {
            if let Some(value) = self.values.get(&decl.id) {
                object.insert(decl.id.clone(), decl.to_json(value));
            }
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        write_atomic(&self.path, &serde_json::to_string_pretty(&object)?)?;
        self.stamp = stamp_of(&self.path);
        Ok(())
    }
}

/// Writes `text` to `path` through a temporary file, creating the folder.
pub(crate) fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

fn read_object(path: &Path) -> Result<Map<String, Value>, String> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    if metadata.len() > MAX_CONFIG_BYTES {
        return Err(format!(
            "{} is larger than {MAX_CONFIG_BYTES} bytes",
            path.display()
        ));
    }
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    match serde_json::from_str(&text) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(format!("{} is not a JSON object", path.display())),
        Err(error) => Err(format!("{} is not valid JSON: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn decls() -> Vec<SettingDecl> {
        serde_json::from_str(
            r#"[
                {"id": "enabled", "type": "bool", "default": true},
                {"id": "count", "type": "int", "default": 3, "min": 1, "max": 5},
                {"id": "speed", "type": "float", "default": 0.5, "min": 0.1, "max": 4},
                {"id": "mode", "type": "enum", "default": "a", "values": ["a", "b"]},
                {"id": "name", "type": "string", "default": "x", "max_length": 4,
                 "label": "Name", "category": "Misc"}
            ]"#,
        )
        .unwrap()
    }

    fn settings(dir: &TempDir) -> ModSettings {
        ModSettings::load(&decls(), dir.path().join("config/mod.json"))
    }

    #[test]
    fn steps_and_descriptions_are_read_and_a_bad_step_is_refused() {
        let parse = |json: &str| serde_json::from_str::<SettingDecl>(json).unwrap();
        let int = parse(
            r#"{"id":"a","type":"int","default":0,"min":0,"max":10,"step":5,"description":"Tip"}"#,
        );
        assert_eq!(int.description.as_deref(), Some("Tip"));
        assert!(matches!(int.kind, SettingKind::Int { step: 5, .. }));
        assert!(matches!(decls()[1].kind, SettingKind::Int { step: 1, .. }));
        assert!(matches!(
            decls()[2].kind,
            SettingKind::Float { step: None, .. }
        ));
        let float = parse(r#"{"id":"a","type":"float","default":0,"min":0,"max":1,"step":0.25}"#);
        assert!(float.validate().is_ok());
        for bad in [
            r#"{"id":"a","type":"int","default":0,"min":0,"max":1,"step":0}"#,
            r#"{"id":"a","type":"float","default":0,"min":0,"max":1,"step":-1}"#,
        ] {
            assert!(parse(bad).validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = TempDir::new().unwrap();
        let settings = settings(&dir);
        assert_eq!(settings.get("enabled"), Some(&SettingValue::Bool(true)));
        assert_eq!(settings.get("speed"), Some(&SettingValue::Float(0.5)));
        assert_eq!(
            settings.get("mode"),
            Some(&SettingValue::Choice("a".into()))
        );
        assert!(settings.problems().is_empty());
        assert!(!settings.path().exists());
    }

    #[test]
    fn set_saves_and_a_reload_reads_it_back() {
        let dir = TempDir::new().unwrap();
        let mut settings = settings(&dir);
        assert_eq!(settings.set("count", SettingValue::Int(5)), Ok(true));
        assert_eq!(settings.set("count", SettingValue::Int(5)), Ok(false));
        assert_eq!(
            settings.set("mode", SettingValue::Choice("b".into())),
            Ok(true)
        );
        let reloaded = self::settings(&dir);
        assert_eq!(reloaded.get("count"), Some(&SettingValue::Int(5)));
        assert_eq!(
            reloaded.get("mode"),
            Some(&SettingValue::Choice("b".into()))
        );
        assert_eq!(reloaded.get("speed"), Some(&SettingValue::Float(0.5)));
    }

    #[test]
    fn set_refuses_what_the_schema_forbids() {
        let dir = TempDir::new().unwrap();
        let mut settings = settings(&dir);
        for (id, value) in [
            ("count", SettingValue::Int(6)),
            ("speed", SettingValue::Float(f64::NAN)),
            ("speed", SettingValue::Float(9.0)),
            ("mode", SettingValue::Choice("c".into())),
            ("name", SettingValue::Text("too long".into())),
            ("enabled", SettingValue::Int(1)),
        ] {
            assert!(
                matches!(settings.set(id, value), Err(SettingError::Invalid { .. })),
                "{id}"
            );
        }
        assert_eq!(
            settings.set("nope", SettingValue::Bool(true)),
            Err(SettingError::Unknown("nope".into()))
        );
        assert!(!settings.path().exists());
    }

    #[test]
    fn bad_values_fall_back_and_unknown_keys_survive_a_save() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config/mod.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"count": 99, "speed": 2, "mode": 7, "extra": {"keep": true}}"#,
        )
        .unwrap();
        let mut settings = ModSettings::load(&decls(), path.clone());
        assert_eq!(settings.get("count"), Some(&SettingValue::Int(3)));
        assert_eq!(settings.get("speed"), Some(&SettingValue::Float(2.0)));
        assert_eq!(
            settings.get("mode"),
            Some(&SettingValue::Choice("a".into()))
        );
        assert_eq!(settings.problems().len(), 2);
        settings.set("enabled", SettingValue::Bool(false)).unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["extra"]["keep"], true);
        assert_eq!(saved["enabled"], false);
        assert_eq!(saved["count"], 3);
    }

    #[test]
    fn a_file_edited_outside_is_read_again_but_our_own_saves_are_not() {
        let dir = TempDir::new().unwrap();
        let mut settings = settings(&dir);
        assert!(!settings.refresh());
        settings.set("count", SettingValue::Int(4)).unwrap();
        assert!(!settings.refresh());
        fs::write(settings.path(), r#"{"count": 5, "extra": 1}"#).unwrap();
        assert!(settings.refresh());
        assert_eq!(settings.get("count"), Some(&SettingValue::Int(5)));
        assert!(!settings.refresh());
        fs::write(settings.path(), r#"{"count": 5, "extra": 2}"#).unwrap();
        assert!(!settings.refresh());
    }

    #[test]
    fn a_corrupt_file_is_reported_and_replaced_by_defaults() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config/mod.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ not json").unwrap();
        let settings = ModSettings::load(&decls(), path);
        assert_eq!(settings.problems().len(), 1);
        assert_eq!(settings.get("count"), Some(&SettingValue::Int(3)));
    }

    #[test]
    fn declarations_carry_label_and_category() {
        let decls = decls();
        assert_eq!(decls[4].label(), "Name");
        assert_eq!(decls[4].category.as_deref(), Some("Misc"));
        assert_eq!(decls[0].label(), "enabled");
    }

    #[test]
    fn invalid_declarations_are_rejected() {
        let parse = |json: &str| -> SettingDecl { serde_json::from_str(json).unwrap() };
        for json in [
            r#"{"id":"a","type":"int","default":9,"min":1,"max":5}"#,
            r#"{"id":"a","type":"int","default":1,"min":5,"max":1}"#,
            r#"{"id":"a","type":"float","default":1,"min":0,"max":1e999}"#,
            r#"{"id":"a","type":"enum","default":"x","values":["y"]}"#,
            r#"{"id":"a","type":"enum","default":"y","values":["y","y"]}"#,
            r#"{"id":"a","type":"enum","default":"y","values":[]}"#,
            r#"{"id":"a","type":"string","default":"toolong","max_length":3}"#,
        ] {
            let result = serde_json::from_str::<SettingDecl>(json).map(|d| d.validate());
            assert!(!matches!(result, Ok(Ok(()))), "{json}");
        }
        assert!(
            parse(r#"{"id":"a","type":"bool","default":false}"#)
                .validate()
                .is_ok()
        );
    }
}
