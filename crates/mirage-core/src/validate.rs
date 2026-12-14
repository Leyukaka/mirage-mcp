//! Shared field checks. Messages are static so logs cannot be stuffed with
//! attacker-controlled sentences.

use crate::error::Error;
use crate::limits::{MAX_CANARY_LEN, MAX_SESSION_ID_LEN, MAX_TOOL_NAME_LEN, MIN_CANARY_LEN};

pub(crate) fn tool_name(value: &str) -> Result<(), Error> {
    token("tool name", value, 1, MAX_TOOL_NAME_LEN, First::Letter)
}

pub(crate) fn session_id(value: &str) -> Result<(), Error> {
    token(
        "session id",
        value,
        1,
        MAX_SESSION_ID_LEN,
        First::Alphanumeric,
    )
}

pub(crate) fn canary(value: &str) -> Result<(), Error> {
    token(
        "canary",
        value,
        MIN_CANARY_LEN,
        MAX_CANARY_LEN,
        First::Alphanumeric,
    )
}

#[derive(Clone, Copy)]
enum First {
    Letter,
    Alphanumeric,
}

fn token(
    field: &'static str,
    value: &str,
    min: usize,
    max: usize,
    first: First,
) -> Result<(), Error> {
    if value.len() < min || value.len() > max || !is_token(value, first) {
        return Err(Error::InvalidArgument {
            field,
            reason: "expected a bounded ascii identifier",
        });
    }
    Ok(())
}

fn is_token(value: &str, first: First) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(ch) if ch.is_ascii_alphabetic() => {}
        Some(ch) if matches!(first, First::Alphanumeric) && ch.is_ascii_digit() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

/// Free text that may contain spaces and punctuation, but not control or
/// bidi characters (those break a single log line or spoof it).
pub(crate) fn optional_line(
    field: &'static str,
    value: Option<String>,
    max: usize,
) -> Result<Option<String>, Error> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.trim().is_empty() || value.len() > max || value.chars().any(rejected_line_char) {
        return Err(Error::InvalidArgument {
            field,
            reason: "empty, too long, or contains a control character",
        });
    }
    Ok(Some(value))
}

pub(crate) fn required_line(field: &'static str, value: &str, max: usize) -> Result<(), Error> {
    if value.trim().is_empty() || value.len() > max || value.chars().any(rejected_line_char) {
        return Err(Error::InvalidArgument {
            field,
            reason: "empty, too long, or contains a control character",
        });
    }
    Ok(())
}

/// Tool output. Newlines are allowed (a fake file listing). NUL is not,
/// because it truncates C-string logs and some collectors.
pub(crate) fn payload(field: &'static str, value: &str, max: usize) -> Result<(), Error> {
    if value.contains('\0') {
        return Err(Error::InvalidArgument {
            field,
            reason: "contains NUL",
        });
    }
    if value.len() > max {
        return Err(Error::LimitExceeded { limit: field });
    }
    Ok(())
}

fn rejected_line_char(ch: char) -> bool {
    if ch.is_control() {
        return true;
    }
    matches!(
        ch,
        '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}
