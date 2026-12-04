//! Python's text and number rules the generator's messages and options rely on.

use serde_json::Value;

/// `"%g" % x`: six significant digits, no trailing zeros, an exponent for very large or small numbers.
pub fn percent_g(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    if !x.is_finite() {
        return if x.is_nan() { "nan".into() } else if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let sci = format!("{x:.5e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if !(-4..6).contains(&exp) {
        let mantissa = strip_zeros(mantissa);
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exp.abs());
    }
    let decimals = (5 - exp).max(0) as usize;
    strip_zeros(&format!("{x:.decimals$}")).to_owned()
}

fn strip_zeros(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

/// `repr()` of a text, as a ValueError message shows a name.
pub fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `repr()` of a JSON value as Python would show it.
pub fn python_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => parkdata::pyjson::float_repr(f),
            _ => n.to_string(),
        },
        Value::String(s) => quoted(s),
        Value::Array(items) => format!("[{}]", items.iter().map(python_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => format!("{{{}}}", m.iter().map(|(k, x)| format!("{}: {}", quoted(k), python_repr(x))).collect::<Vec<_>>().join(", ")),
    }
}

/// `bool(value)`.
pub fn truthy(v: &Value) -> bool {
    parkdata::pyval::truthy(v)
}

/// Python's `%` on integers: the result has the divisor's sign.
pub fn modulo(a: i64, m: i64) -> i64 {
    a.rem_euclid(m)
}

/// `str()` of a JSON value as Python would show it.
pub fn python_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => python_repr(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_g_follows_c() {
        assert_eq!(percent_g(60.0), "60");
        assert_eq!(percent_g(80.5), "80.5");
        assert_eq!(percent_g(0.0001), "0.0001");
        assert_eq!(percent_g(0.00001), "1e-05");
        assert_eq!(percent_g(1234567.0), "1.23457e+06");
        assert_eq!(percent_g(123456.0), "123456");
        assert_eq!(percent_g(-2.5), "-2.5");
    }

    #[test]
    fn quoting_picks_the_quote_python_does() {
        assert_eq!(quoted("abc"), "'abc'");
        assert_eq!(quoted("it's"), "\"it's\"");
    }
}
