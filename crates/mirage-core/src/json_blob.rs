//! JSON values with a hard serialized-size ceiling.

use std::io::Write;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Error;
use crate::limits::MAX_JSON_BYTES;

/// A JSON value whose serialized form is at most [`MAX_JSON_BYTES`].
///
/// The check counts bytes as they would be written and stops past the limit,
/// so a rejected value does not get a second full buffer. The HTTP adapter
/// must still refuse an oversized body before parsing; this type is the
/// domain's own ceiling.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct JsonBlob(Value);

impl JsonBlob {
    /// Accepts `value` when its JSON encoding fits in [`MAX_JSON_BYTES`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::LimitExceeded`] when the encoding is too large, and
    /// [`Error::InvalidArgument`] when `value` cannot be encoded (for example
    /// a non-finite float).
    pub fn new(value: Value) -> Result<Self, Error> {
        let mut writer = LimitWriter {
            written: 0,
            limit: MAX_JSON_BYTES,
        };
        match serde_json::to_writer(&mut writer, &value) {
            Ok(()) => Ok(Self(value)),
            Err(err) if err.is_io() => Err(Error::LimitExceeded { limit: "json" }),
            Err(_) => Err(Error::InvalidArgument {
                field: "json",
                reason: "not serializable",
            }),
        }
    }

    /// Borrows the JSON value.
    #[must_use]
    pub fn get(&self) -> &Value {
        &self.0
    }
}

impl<'de> Deserialize<'de> for JsonBlob {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        JsonBlob::new(value).map_err(serde::de::Error::custom)
    }
}

struct LimitWriter {
    written: usize,
    limit: usize,
}

impl Write for LimitWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let next = self.written.saturating_add(buf.len());
        if next > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "json limit",
            ));
        }
        self.written = next;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn small_object_is_kept() {
        let blob = JsonBlob::new(serde_json::json!({"path": "/tmp/decoy"})).unwrap();
        assert_eq!(blob.get()["path"], "/tmp/decoy");
    }

    #[test]
    fn oversized_string_is_rejected() {
        let huge = "x".repeat(MAX_JSON_BYTES + 1);
        let err = JsonBlob::new(Value::String(huge)).unwrap_err();
        assert!(matches!(err, Error::LimitExceeded { limit: "json" }));
    }
}
