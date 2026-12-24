//! Clock and date formats.

use chrono::{DateTime, Datelike, Utc};

/// After 400 years the calendar repeats itself.
pub(crate) const CYCLE: i64 = 146_097 * 86_400_000;

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// `new Date(ms).toISOString()`.
pub fn iso(ms: i64) -> String {
    let at = DateTime::<Utc>::from_timestamp_millis(ms.rem_euclid(CYCLE)).unwrap_or_default();
    let year = match i64::from(at.year()) + ms.div_euclid(CYCLE) * 400 {
        year @ 0..=9999 => format!("{year:04}"),
        year => format!("{year:+07}"),
    };
    format!("{year}-{}", at.format("%m-%dT%H:%M:%S%.3fZ"))
}
