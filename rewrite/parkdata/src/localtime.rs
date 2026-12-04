//! Wall-clock time in the user's local time zone, as Python's `time.localtime` and
//! `datetime.datetime.now()` give it.

use chrono::{Local, LocalResult, NaiveDateTime, TimeZone};
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the epoch now.
pub fn now_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Milliseconds since the epoch now.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The local date and time of a Unix time (seconds, fraction dropped). Falls back to UTC for a time
/// the zone cannot place.
pub fn local(secs: f64) -> NaiveDateTime {
    let whole = if secs.is_finite() { secs.floor() as i64 } else { 0 };
    match Local.timestamp_opt(whole, 0) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.naive_local(),
        LocalResult::None => chrono::DateTime::from_timestamp(whole, 0).unwrap_or_default().naive_utc(),
    }
}

/// `strftime` of a Unix time in local time (chrono's format codes, which match Python's for
/// `%Y %m %d %H %M %S`).
pub fn format(secs: f64, pattern: &str) -> String {
    local(secs).format(pattern).to_string()
}

/// `time.strftime("%Y-%m-%d %H:%M", time.localtime(secs))`
pub fn minute_stamp(secs: f64) -> String {
    format(secs, "%Y-%m-%d %H:%M")
}

/// `time.strftime("%Y%m%d-%H%M%S", time.localtime(secs))`
pub fn file_stamp(secs: f64) -> String {
    format(secs, "%Y%m%d-%H%M%S")
}

/// `datetime.datetime.now().isoformat(timespec="seconds")`
pub fn iso_now() -> String {
    format(now_secs(), "%Y-%m-%dT%H:%M:%S")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_have_python_shapes() {
        let t = 1_700_000_000.0;
        assert_eq!(minute_stamp(t).len(), 16);
        assert_eq!(file_stamp(t).len(), 15);
        assert_eq!(iso_now().len(), 19);
    }
}
