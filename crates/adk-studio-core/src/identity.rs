//! Schema versions, validated keys, and digest identities.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, str::FromStr};

/// The only canonical schema major this crate can interpret.
pub const CURRENT_SCHEMA_MAJOR: u16 = 1;
/// The current canonical schema minor written by this crate.
pub const CURRENT_SCHEMA_MINOR: u16 = 0;

/// A major/minor canonical document version serialized as `major.minor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchemaVersion {
    /// Breaking schema generation.
    pub major: u16,
    /// Backward-compatible schema revision.
    pub minor: u16,
}

impl SchemaVersion {
    /// The current version written by this crate.
    pub const CURRENT: Self = Self {
        major: CURRENT_SCHEMA_MAJOR,
        minor: CURRENT_SCHEMA_MINOR,
    };
}

impl fmt::Display for SchemaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl FromStr for SchemaVersion {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (major, minor) = value
            .split_once('.')
            .ok_or_else(|| "schema_version_invalid: expected `major.minor`".to_string())?;
        let major = major
            .parse::<u16>()
            .map_err(|_| "schema_version_invalid: major is not an integer".to_string())?;
        let minor = minor
            .parse::<u16>()
            .map_err(|_| "schema_version_invalid: minor is not an integer".to_string())?;
        if major != CURRENT_SCHEMA_MAJOR {
            return Err(format!(
                "schema_version_unsupported_major: expected {}, received {major}",
                CURRENT_SCHEMA_MAJOR
            ));
        }
        Ok(Self { major, minor })
    }
}

impl Serialize for SchemaVersion {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for SchemaVersion {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}

/// A validated route/export/binding key local to its owning entity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct StableKey(String);

impl StableKey {
    /// Construct a key containing lowercase ASCII letters, digits, `_`, or `-`.
    pub fn new(value: impl Into<String>) -> Result<Self, String> {
        let value = value.into();
        let mut chars = value.chars();
        let valid_first = chars.next().is_some_and(|c| c.is_ascii_lowercase());
        let valid_rest =
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        if value.len() > 64 || !valid_first || !valid_rest {
            return Err(format!(
                "stable_key_invalid: `{value}` must start with a lowercase letter, use only lowercase ASCII letters, digits, `_` or `-`, and be at most 64 bytes"
            ));
        }
        Ok(Self(value))
    }

    /// Borrow the validated string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StableKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for StableKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

/// A lowercase hexadecimal SHA-256 digest.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Sha256Digest(String);

impl Sha256Digest {
    /// Parse a canonical lowercase 64-character SHA-256 hex digest.
    pub fn new(value: impl Into<String>) -> Result<Self, String> {
        let value = value.into();
        if value.len() != 64
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(
                "sha256_digest_invalid: expected 64 lowercase hexadecimal characters".into(),
            );
        }
        Ok(Self(value))
    }

    /// Borrow the canonical hexadecimal representation.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Sha256Digest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
