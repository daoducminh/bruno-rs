//! Clock and date formats.

use std::time::Duration;

use chrono::{DateTime, Datelike, Utc};

/// After 400 years the calendar repeats itself.
pub(crate) const CYCLE: i64 = 146_097 * 86_400_000;

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// How long `setTimeout` waits: a millisecond if the number is too small, too large or none.
pub fn timer(ms: f64) -> Duration {
    let ms = if (1.0..=f64::from(i32::MAX)).contains(&ms) { ms.trunc() } else { 1.0 };
    Duration::from_millis(ms as u64)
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
