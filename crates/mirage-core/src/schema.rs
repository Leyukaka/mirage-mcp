//! Subset of JSON Schema used by the five tool descriptors.
//!
//! Supported keywords: `type` (`object`, `string`, `integer`, `boolean`),
//! `properties`, `required`, `additionalProperties`, `enum`, `minLength`,
//! `maxLength`, `minimum`, `maximum`. Unknown keywords, including `$schema`,
//! are ignored. This module does not fetch a schema URL.
//!
//! Failures use a static field name and a static reason. Client text is not
//! copied into the error.

use serde_json::{Map, Value};

use crate::error::Error;

/// Checks `value` against `schema`.
///
/// # Errors
///
/// Returns [`Error::InvalidArgument`] when `value` does not match, and
/// [`Error::Internal`] when `schema` is not an object or uses a type this
/// subset does not implement.
pub(crate) fn validate(schema: &Value, value: &Value) -> Result<(), Error> {
    let Some(schema) = schema.as_object() else {
        return Err(Error::Internal);
    };
    check_value(schema, value, "arguments")
}

fn check_value(schema: &Map<String, Value>, value: &Value, field: &str) -> Result<(), Error> {
    if let Some(kind) = schema.get("type").and_then(Value::as_str) {
        match kind {
            "object" => {
                let Some(object) = value.as_object() else {
                    return Err(invalid(field, "wrong type"));
                };
                check_object(schema, object)?;
            }
            "string" => {
                let Some(text) = value.as_str() else {
                    return Err(invalid(field, "wrong type"));
                };
                check_string(schema, text, field)?;
            }
            "integer" => check_integer(schema, value, field)?,
            "boolean" => {
                if !value.is_boolean() {
                    return Err(invalid(field, "wrong type"));
                }
            }
            _ => return Err(Error::Internal),
        }
    }
    if let Some(choices) = schema.get("enum").and_then(Value::as_array)
        && !choices.iter().any(|choice| choice == value)
    {
        return Err(invalid(field, "not in set"));
    }
    Ok(())
}

fn check_object(schema: &Map<String, Value>, object: &Map<String, Value>) -> Result<(), Error> {
    let properties = schema.get("properties").and_then(Value::as_object);
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for item in required {
            let Some(name) = item.as_str() else {
                continue;
            };
            if !object.contains_key(name) {
                return Err(invalid(name, "missing"));
            }
        }
    }
    let allow_extra = schema
        .get("additionalProperties")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    for (key, child) in object {
        match properties
            .and_then(|props| props.get(key))
            .and_then(Value::as_object)
        {
            Some(child_schema) => check_value(child_schema, child, key)?,
            None if allow_extra => {}
            None => return Err(invalid("arguments", "unexpected property")),
        }
    }
    Ok(())
}

fn check_string(schema: &Map<String, Value>, text: &str, field: &str) -> Result<(), Error> {
    let len = text.chars().count();
    if let Some(min) = schema_usize(schema, "minLength")
        && len < min
    {
        return Err(invalid(field, "too short"));
    }
    if let Some(max) = schema_usize(schema, "maxLength")
        && len > max
    {
        return Err(invalid(field, "too long"));
    }
    Ok(())
}

fn check_integer(schema: &Map<String, Value>, value: &Value, field: &str) -> Result<(), Error> {
    let Some(number) = value.as_number() else {
        return Err(invalid(field, "wrong type"));
    };
    if number.as_i64().is_none() && number.as_u64().is_none() {
        return Err(invalid(field, "wrong type"));
    }
    let Some(integer) = number.as_i64() else {
        return Err(invalid(field, "out of range"));
    };
    if let Some(min) = schema.get("minimum").and_then(Value::as_i64)
        && integer < min
    {
        return Err(invalid(field, "out of range"));
    }
    if let Some(max) = schema.get("maximum").and_then(Value::as_i64)
        && integer > max
    {
        return Err(invalid(field, "out of range"));
    }
    Ok(())
}

fn schema_usize(schema: &Map<String, Value>, key: &str) -> Option<usize> {
    usize::try_from(schema.get(key)?.as_i64()?).ok()
}

fn invalid(field: &str, reason: &'static str) -> Error {
    Error::InvalidArgument {
        field: static_field(field),
        reason,
    }
}

fn static_field(name: &str) -> &'static str {
    match name {
        "path" => "path",
        "offset" => "offset",
        "limit" => "limit",
        "name" => "name",
        "statement" => "statement",
        "database" => "database",
        "command" => "command",
        "cwd" => "cwd",
        "provider" => "provider",
        "mode" => "mode",
        "flag" => "flag",
        _ => "arguments",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    fn schema() -> Value {
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "additionalProperties": false,
            "required": ["path"],
            "properties": {
                "path": {"type": "string", "minLength": 1, "maxLength": 4},
                "offset": {"type": "integer", "minimum": 0, "maximum": 10},
                "flag": {"type": "boolean"},
                "mode": {"type": "string", "enum": ["r", "w"]}
            }
        })
    }

    #[test]
    fn accepts_a_matching_object() {
        assert!(validate(&schema(), &json!({"path": "ab", "mode": "r", "flag": true})).is_ok());
    }

    #[test]
    fn rejects_shape_problems_without_echoing_client_text() {
        let missing = validate(&schema(), &json!({})).unwrap_err();
        assert!(matches!(
            missing,
            Error::InvalidArgument {
                field: "path",
                reason: "missing",
            }
        ));

        let nested = json!({"path": {"UNIQUELEAK": true}});
        let wrong = validate(&schema(), &nested).unwrap_err();
        assert!(matches!(
            wrong,
            Error::InvalidArgument {
                field: "path",
                reason: "wrong type",
            }
        ));
        assert!(!wrong.to_string().contains("UNIQUELEAK"));

        let extra = validate(&schema(), &json!({"path": "ab", "evil": 1})).unwrap_err();
        assert!(matches!(
            extra,
            Error::InvalidArgument {
                field: "arguments",
                reason: "unexpected property",
            }
        ));
        assert!(!extra.to_string().contains("evil"));
    }

    #[test]
    fn enforces_string_integer_and_enum_bounds() {
        let short = validate(&schema(), &json!({"path": ""})).unwrap_err();
        assert!(matches!(
            short,
            Error::InvalidArgument {
                field: "path",
                reason: "too short",
            }
        ));
        let long = validate(&schema(), &json!({"path": "abcde"})).unwrap_err();
        assert!(matches!(
            long,
            Error::InvalidArgument {
                field: "path",
                reason: "too long",
            }
        ));
        let range = validate(&schema(), &json!({"path": "ab", "offset": -1})).unwrap_err();
        assert!(matches!(
            range,
            Error::InvalidArgument {
                field: "offset",
                reason: "out of range",
            }
        ));
        let fraction = validate(&schema(), &json!({"path": "ab", "offset": 1.5})).unwrap_err();
        assert!(matches!(
            fraction,
            Error::InvalidArgument {
                field: "offset",
                reason: "wrong type",
            }
        ));
        let huge = validate(&schema(), &json!({"path": "ab", "offset": u64::MAX})).unwrap_err();
        assert!(matches!(
            huge,
            Error::InvalidArgument {
                field: "offset",
                reason: "out of range",
            }
        ));
        let enum_err = validate(&schema(), &json!({"path": "ab", "mode": "x"})).unwrap_err();
        assert!(matches!(
            enum_err,
            Error::InvalidArgument {
                field: "mode",
                reason: "not in set",
            }
        ));
    }

    #[test]
    fn unknown_schema_type_is_internal() {
        let err = validate(&json!({"type": "array"}), &json!([])).unwrap_err();
        assert!(matches!(err, Error::Internal));
    }
}
