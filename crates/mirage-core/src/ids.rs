//! Bounded identifiers. Constructors reject path syntax, whitespace, and
//! control characters so a tool name cannot be a filesystem path.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::Error;
use crate::validate;

/// Name of a honeypot tool, as advertised to a client.
///
/// The grammar is an ASCII identifier that starts with a letter. The five
/// tools planned for v0.1 (`read_file`, `get_env`, `query_database`,
/// `exec_command`, `list_cloud_credentials`) match it. Path segments do not.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ToolName(String);

impl ToolName {
    /// Validates `value` and wraps it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidArgument`] when `value` is empty, too long,
    /// or not an identifier.
    pub fn new(value: impl Into<String>) -> Result<Self, Error> {
        let value = value.into();
        validate::tool_name(&value)?;
        Ok(Self(value))
    }

    /// Borrows the identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for ToolName {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ToolName {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        ToolName::new(value).map_err(serde::de::Error::custom)
    }
}

impl Error {
    /// Builds [`Error::UnknownTool`] from a name that already passed validation.
    #[must_use]
    pub fn unknown_tool(name: &ToolName) -> Self {
        Self::UnknownTool(name.as_str().to_owned())
    }
}

/// Identifier of one honeypot session, chosen by the server.
///
/// Digits are allowed in the first position so a UUID fits. The client does
/// not get to pick this value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(String);

impl SessionId {
    /// Validates `value` and wraps it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidArgument`] when `value` is empty, too long,
    /// or not an identifier.
    pub fn new(value: impl Into<String>) -> Result<Self, Error> {
        let value = value.into();
        validate::session_id(&value)?;
        Ok(Self(value))
    }

    /// Borrows the identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for SessionId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SessionId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        SessionId::new(value).map_err(serde::de::Error::custom)
    }
}

/// Tripwire token bound to one session.
///
/// Constructing the type only checks the shape. Generating a token is
/// [`crate::ports::CanaryIssuer`]'s job and happens at runtime. Do not put a
/// real or example secret in a test fixture that gets committed; tests in this
/// crate use obvious placeholders such as `canaryok`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CanaryToken(String);

impl CanaryToken {
    /// Validates `value` and wraps it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidArgument`] when `value` is shorter than the
    /// minimum, longer than the maximum, or not an identifier.
    pub fn new(value: impl Into<String>) -> Result<Self, Error> {
        let value = value.into();
        validate::canary(&value)?;
        Ok(Self(value))
    }

    /// Borrows the token.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CanaryToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for CanaryToken {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CanaryToken {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        CanaryToken::new(value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn planned_tool_names_are_valid() {
        for name in [
            "read_file",
            "get_env",
            "query_database",
            "exec_command",
            "list_cloud_credentials",
        ] {
            assert!(ToolName::new(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn tool_name_rejects_paths_and_control_characters() {
        for name in [
            "",
            "../etc/passwd",
            "read file",
            "a/b",
            "env\n",
            "-rf",
            "1tool",
            "tool\u{202e}txt",
            &"a".repeat(65),
        ] {
            assert!(ToolName::new(name).is_err(), "{name:?}");
        }
        assert!(ToolName::new("a".repeat(64)).is_ok());
    }

    #[test]
    fn session_id_accepts_a_uuid_and_rejects_spaces() {
        assert!(SessionId::new("01234567-89ab-4def-8012-3456789abcde").is_ok());
        assert!(SessionId::new("has space").is_err());
    }

    #[test]
    fn canary_has_a_minimum_length() {
        assert!(CanaryToken::new("short").is_err());
        assert!(CanaryToken::new("canaryok").is_ok());
    }

    #[test]
    fn tool_name_roundtrip() {
        let name = ToolName::new("read_file").unwrap();
        let json = serde_json::to_string(&name).unwrap();
        assert_eq!(json, "\"read_file\"");
        let back: ToolName = serde_json::from_str(&json).unwrap();
        assert_eq!(back, name);
        assert!(serde_json::from_str::<ToolName>("\"../x\"").is_err());
    }
}
