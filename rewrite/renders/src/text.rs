//! Small text and number helpers that behave as the Python's built-ins do.

use serde_json::Value;

/// `html.escape(text)` with quotes escaped.
pub fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            other => out.push(other),
        }
    }
    out
}

/// `round(x, digits)`: the nearest decimal to the exact binary value, ties to even.
pub fn round_to(x: f64, digits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.digits$}").parse().unwrap_or(x)
}

/// Python's `min(a, b)` (keeps `a` unless `b` is smaller).
pub fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// Python's `max(a, b)` (keeps `a` unless `b` is larger).
pub fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// Python's `round(x)` to a whole number.
pub fn round_whole(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `int(value)` of a JSON value.
pub fn int_of(v: &Value) -> crate::Result<i64> {
    Ok(parkdata::pyval::to_int(v)?)
}

/// `float(value)` of a JSON value.
pub fn float_of(v: &Value) -> crate::Result<f64> {
    Ok(parkdata::pyval::to_float(v)?)
}

/// `int(text)`.
pub fn int_text(text: &str) -> crate::Result<i64> {
    parkdata::pyval::to_int(&Value::String(text.to_owned())).map_err(|_| {
        crate::Error::value(format!("invalid literal for int() with base 10: {}", pipeline::text::quoted(text)))
    })
}

/// `time.strftime("%Y-%m-%d %H:%M", ...)` for a Unix time (taken as UTC).
pub fn clock(seconds: f64) -> String {
    let secs = seconds.floor() as i64;
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // civil date from a day count (days since 1970-01-01)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", rest / 3600, rest % 3600 / 60)
}

/// The seconds since the epoch now.
pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_like_python() {
        assert_eq!(round_to(70.123, 2), 70.12);
        assert_eq!(round_to(0.125, 2), 0.12);
        assert_eq!(round_whole(2.5), 2);
        assert_eq!(round_whole(-0.5), 0);
    }

    #[test]
    fn clock_text() {
        assert_eq!(clock(0.0), "1970-01-01 00:00");
        assert_eq!(clock(1_700_000_000.0), "2023-11-14 22:13");
    }

    #[test]
    fn escapes() {
        assert_eq!(html_escape("a<b & 'c'"), "a&lt;b &amp; &#x27;c&#x27;");
    }
}
