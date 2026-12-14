use std::borrow::Cow;
use std::fmt;

/// A language-table lookup key, not an action or physical-input identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StringId<'a>(&'a str);

impl<'a> StringId<'a> {
    pub const fn new(value: &'a str) -> Self {
        Self(value)
    }

    pub const fn as_str(self) -> &'a str {
        self.0
    }
}

/// Stable identity of a catalog action, used for persistence and lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ActionId(&'static str);

impl ActionId {
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// Stable identity of an action registered by a mod: a non-empty namespace and
/// path joined by one colon. Unlike [`ActionId`] it owns its text because mods
/// register and unregister at runtime.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModActionId {
    namespace: String,
    path: String,
}

/// Why a saved string is not a namespaced mod action id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModActionIdError {
    id: String,
}

impl fmt::Display for ModActionIdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid namespaced action id: {}", self.id)
    }
}

impl std::error::Error for ModActionIdError {}

impl ModActionId {
    /// `namespace:path`, both non-empty and drawn from `[a-z0-9_.-]`, like a
    /// resource location and vanilla's own `key.*` ids.
    pub fn new(namespace: &str, path: &str) -> Result<Self, ModActionIdError> {
        let valid = |part: &str| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-".contains(c))
        };
        if valid(namespace) && valid(path) {
            Ok(Self {
                namespace: namespace.to_owned(),
                path: path.to_owned(),
            })
        } else {
            Err(ModActionIdError {
                id: format!("{namespace}:{path}"),
            })
        }
    }

    pub fn parse(id: &str) -> Result<Self, ModActionIdError> {
        let Some((namespace, path)) = id.split_once(':') else {
            return Err(ModActionIdError { id: id.to_owned() });
        };
        Self::new(namespace, path)
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The serialized form, `namespace:path`.
    pub fn as_str(&self) -> String {
        format!("{}:{}", self.namespace, self.path)
    }
}

impl fmt::Display for ModActionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.namespace, self.path)
    }
}

impl std::str::FromStr for ModActionId {
    type Err = ModActionIdError;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        Self::parse(id)
    }
}

impl serde::Serialize for ModActionId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for ModActionId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = ModActionId;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a namespaced action id like \"modid:action\"")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                ModActionId::parse(value).map_err(|error| E::custom(error.to_string()))
            }
        }

        deserializer.deserialize_str(Visitor)
    }
}

/// Display text explicitly separates translation identity from its fallback.
#[derive(Clone, Debug)]
pub struct DisplayText<'a> {
    pub translation_id: Option<StringId<'a>>,
    pub fallback: Cow<'a, str>,
}

/// Vanilla `InputConstants.UNKNOWN`'s label.
pub const NOT_BOUND: DisplayText<'static> = DisplayText {
    translation_id: Some(StringId::new("key.keyboard.unknown")),
    fallback: Cow::Borrowed("Not Bound"),
};

impl<'a> DisplayText<'a> {
    pub fn resolve(self) -> Cow<'a, str> {
        if let Some(id) = self.translation_id
            && let Some(text) = crate::lang::translate(id.as_str())
        {
            return Cow::Borrowed(text);
        }
        self.fallback
    }
}

/// A serialized input token and its independent human-facing text metadata.
/// This is used by the bindings macros to construct the mapping functions
#[derive(Clone, Debug)]
pub struct BindingMetadata<'a> {
    pub serialized_id: Cow<'a, str>,
    pub display: DisplayText<'a>,
}
