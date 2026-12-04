//! Python's rules for dynamically typed JSON values: truth, `int()`, `float()`, `==`, `dict.get`.

use serde_json::{Map, Number, Value};

use crate::error::{Error, Result};
use crate::pytext;

pub static NULL: Value = Value::Null;

/// `bool(value)`.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `value.get(key)` for a dict (a missing key is `None`); anything else raises.
pub fn get<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    match v {
        Value::Object(m) => Ok(m.get(key).unwrap_or(&NULL)),
        _ => Err(Error::value("not a dict")),
    }
}

/// `(value.get(key) or {})` as a table; a non-empty non-table raises.
pub fn get_table<'a>(v: &'a Value, key: &str) -> Result<Option<&'a Map<String, Value>>> {
    let inner = get(v, key)?;
    match inner {
        Value::Object(m) => Ok(Some(m)),
        other if !truthy(other) => Ok(None),
        _ => Err(Error::value("not a dict")),
    }
}

/// The items of a list (or a `null`/missing value as an empty one: `value or []`); other values raise.
pub fn items(v: &Value) -> Result<&[Value]> {
    match v {
        Value::Array(a) => Ok(a),
        other if !truthy(other) => Ok(&[]),
        _ => Err(Error::value("not a list")),
    }
}

fn parse_int_text(s: &str) -> Option<i64> {
    let t = pytext::strip(s);
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    if !digits.chars().all(|c| c.is_ascii_digit() || c == '_') {
        return None;
    }
    t.replace('_', "").parse().ok()
}

/// `int(value)`.
pub fn to_int(v: &Value) -> Result<i64> {
    match v {
        Value::Number(n) => match n.as_i64() {
            Some(i) => Ok(i),
            None => n
                .as_f64()
                .filter(|f| f.is_finite() && f.abs() < 9.2e18)
                .map(|f| f.trunc() as i64)
                .ok_or_else(|| Error::value("cannot convert to int")),
        },
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::String(s) => parse_int_text(s).ok_or_else(|| Error::value(format!("invalid literal for int(): {s:?}"))),
        _ => Err(Error::value("int() argument must be a string or a number")),
    }
}

/// `float(value)`.
pub fn to_float(v: &Value) -> Result<f64> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| Error::value("float too large")),
        Value::Bool(b) => Ok(f64::from(u8::from(*b))),
        Value::String(s) => parse_float_text(s).ok_or_else(|| Error::value(format!("could not convert string to float: {s:?}"))),
        _ => Err(Error::value("float() argument must be a string or a number")),
    }
}

pub fn parse_float_text(s: &str) -> Option<f64> {
    let t = pytext::strip(s).to_ascii_lowercase();
    match t.as_str() {
        "nan" | "+nan" | "-nan" => return Some(f64::NAN),
        "inf" | "+inf" | "infinity" | "+infinity" => return Some(f64::INFINITY),
        "-inf" | "-infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    if t.starts_with('_') || t.ends_with('_') || t.contains("__") || t.contains("_.") || t.contains("._") {
        return None;
    }
    t.replace('_', "").parse::<f64>().ok().filter(|_| !t.contains(['n', 'i']))
}

/// A float as a JSON number (non-finite values have none and become `null`).
pub fn float_value(f: f64) -> Value {
    Number::from_f64(f).map_or(Value::Null, Value::Number)
}

/// The integer a value stands for when used as a dict or set member (`1`, `1.0` and `True` are equal).
pub fn as_key_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9e18).map(|f| f as i64)),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// Python's `==` on JSON values.
pub fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_) | Value::Bool(_), Value::Number(_) | Value::Bool(_)) => {
            let num = |v: &Value| match v {
                Value::Bool(b) => f64::from(u8::from(*b)),
                Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
                _ => f64::NAN,
            };
            match (as_key_int(a), as_key_int(b)) {
                (Some(x), Some(y)) => x == y,
                _ => num(a) == num(b),
            }
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w)))
        }
        _ => a == b,
    }
}

/// `dict.pop(key, None)` keeping the order of the other keys.
pub fn remove(map: &mut Map<String, Value>, key: &str) -> Option<Value> {
    map.shift_remove(key)
}
