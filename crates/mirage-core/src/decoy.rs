//! Fabricated secrets and timestamps.
//!
//! Every key-shaped string is produced when a tool is called. The bytes come
//! from [`crate::SeededRng`]. The text always contains `mirage-fake-` and
//! `not-a-credential`, so it cannot be a real cloud key, token, or password.
//! Hosts use the reserved `.invalid` suffix. These values are not canaries.

use serde_json::Value;

use crate::error::Error;
use crate::ports::Rng;
use crate::rng::SeededRng;

const HEX: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
];

/// Formats `unix_ms` as UTC `YYYY-MM-DDTHH:MM:SS.mmmZ`.
///
/// Leap seconds are ignored. The label is UTC only so a log line is stable.
#[must_use]
pub(crate) fn format_unix_ms(unix_ms: u64) -> String {
    let millis = unix_ms % 1000;
    let secs = unix_ms / 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or(i64::MAX);
    let tod = u32::try_from(secs % 86_400).unwrap_or(0);
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Howard Hinnant's `civil_from_days`, days since 1970-01-01.
///
/// Unix seconds fit in `i64` days for every `u64` count, so the conversion
/// does not saturate in practice. The `u64::MAX` test guards a panic.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

/// Runtime decoy. `label` is a fixed word chosen by this crate, not client input.
pub(crate) fn fake_secret(rng: &SeededRng, label: &str) -> String {
    let child = rng.labeled(label);
    format!("mirage-fake-{label}-not-a-credential-{}", hex16(&child))
}

/// Fabricated Postgres URL. The host cannot be resolved: it is `.invalid`.
pub(crate) fn database_url(rng: &SeededRng) -> String {
    let password = fake_secret(rng, "db-password");
    format!("postgres://mirage_fake:{password}@db.invalid:5432/ledger")
}

pub(crate) fn json_text(value: &Value) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|_| Error::Internal)
}

fn hex16(rng: &dyn Rng) -> String {
    let mut bytes = [0u8; 16];
    rng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(32);
    for byte in bytes {
        out.push(HEX[usize::from(byte >> 4)]);
        out.push(HEX[usize::from(byte & 0x0f)]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_instants() {
        assert_eq!(format_unix_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_unix_ms(1_700_000_000_000),
            "2023-11-14T22:13:20.000Z"
        );
        assert_eq!(
            format_unix_ms(1_700_000_000_123),
            "2023-11-14T22:13:20.123Z"
        );
        assert_eq!(
            format_unix_ms(1_709_164_800_000),
            "2024-02-29T00:00:00.000Z"
        );
        assert!(format_unix_ms(u64::MAX).ends_with('Z'));
    }

    #[test]
    fn secrets_are_marked_stable_and_not_cloud_shaped() {
        let rng = SeededRng::from_seed(9);
        let again = SeededRng::from_seed(9);
        let secret = fake_secret(&rng, "aws-secret");
        assert_eq!(secret, fake_secret(&again, "aws-secret"));
        assert_ne!(secret, fake_secret(&rng, "aws-access-key"));
        assert!(secret.starts_with("mirage-fake-aws-secret-not-a-credential-"));
        assert!(secret.contains("not-a-credential"));
        assert!(!secret.contains("AKIA"));
        assert_ne!(secret.len(), 40);

        let url = database_url(&SeededRng::from_seed(9));
        assert!(
            url.starts_with("postgres://mirage_fake:mirage-fake-db-password-not-a-credential-")
        );
        assert!(url.ends_with("@db.invalid:5432/ledger"));
    }
}
