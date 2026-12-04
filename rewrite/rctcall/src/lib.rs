//! The driver side of the rewrite's call suites (`rewrite/check/protocol.md`, "Call suites").
//!
//! A port's driver binary calls [`serve`] with a handler that maps a call (a Python function name and its
//! arguments as tagged JSON) to the port's own code. The [`tagged`] module reads and writes the tagged
//! values the protocol uses for tuples, sets, dicts with non-string keys, bytes and paths.
#![forbid(unsafe_code)]

use serde_json::{json, Map, Value};
use std::io::{self, BufRead, Write};

pub use serde_json;

/// One call: `func` is the Python name (`"tomlwrite.patch"`), `params` the parameter names and `args` the
/// values bound to them (defaults filled in), in order.
#[derive(Debug, Clone)]
pub struct Call {
    pub func: String,
    pub params: Vec<String>,
    pub args: Vec<Value>,
}

impl Call {
    /// The argument bound to a parameter name.
    pub fn arg(&self, name: &str) -> Result<&Value, Failure> {
        self.params
            .iter()
            .position(|p| p == name)
            .and_then(|i| self.args.get(i))
            .ok_or_else(|| Failure::Raised(format!("no argument {name}")))
    }
}

/// What a call gave back.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    /// The return value, tagged as the Python's would be.
    pub result: Value,
    /// The arguments after the call, when the call changes some of them in place (all of them, in order).
    pub args: Option<Vec<Value>>,
    /// What the call printed to standard output.
    pub stdout: String,
}

impl Answer {
    pub fn of(result: Value) -> Self {
        Answer { result, ..Default::default() }
    }
}

/// Why a call has no answer.
#[derive(Debug, Clone)]
pub enum Failure {
    /// The port does not carry this function (yet).
    Unsupported,
    /// The call failed where the Python raises an exception.
    Raised(String),
}

impl<E: std::fmt::Display> From<E> for Failure {
    fn from(e: E) -> Self {
        Failure::Raised(e.to_string())
    }
}

const ENV_KEYS: [&str; 3] = ["HOME", "XDG_CONFIG_HOME", "RCT_SCREENSAVER_HOME"];

/// Answers requests from standard input until it closes. Each call's `env` is applied first (the listed
/// variables set, the other protocol variables removed).
pub fn serve<F>(name: &str, mut handler: F) -> io::Result<()>
where
    F: FnMut(&Call) -> Result<Answer, Failure>,
{
    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Err(e) => json!({"ok": false, "found": true, "error": format!("bad request: {e}")}),
            Ok(req) => answer(name, &req, &mut handler),
        };
        writeln!(out, "{answer}")?;
        out.flush()?;
    }
    Ok(())
}

fn answer<F>(name: &str, req: &Value, handler: &mut F) -> Value
where
    F: FnMut(&Call) -> Result<Answer, Failure>,
{
    match req.get("op").and_then(Value::as_str) {
        Some("hello") => json!({"ok": true, "protocol": 1, "name": name}),
        Some("call") => {
            let env = req.get("env").and_then(Value::as_object).cloned().unwrap_or_default();
            for key in ENV_KEYS {
                match env.get(key).and_then(Value::as_str) {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            let call = Call {
                func: req.get("fn").and_then(Value::as_str).unwrap_or_default().to_string(),
                params: req
                    .get("params")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect())
                    .unwrap_or_default(),
                args: req.get("args").and_then(Value::as_array).cloned().unwrap_or_default(),
            };
            match handler(&call) {
                Ok(a) => {
                    let mut m = Map::new();
                    m.insert("ok".into(), Value::Bool(true));
                    m.insert("found".into(), Value::Bool(true));
                    m.insert("result".into(), a.result);
                    if let Some(args) = a.args {
                        m.insert("args".into(), Value::Array(args));
                    }
                    if !a.stdout.is_empty() {
                        m.insert("stdout".into(), Value::String(a.stdout));
                    }
                    Value::Object(m)
                }
                Err(Failure::Unsupported) => json!({"ok": false, "found": true, "error": "unsupported"}),
                Err(Failure::Raised(e)) => json!({"ok": false, "found": true, "error": e}),
            }
        }
        _ => json!({"ok": false, "found": true, "error": "unsupported"}),
    }
}

/// Tagged values (protocol.md "Tagged values").
pub mod tagged {
    use serde_json::{json, Map, Value};

    fn single<'a>(v: &'a Value, tag: &str) -> Option<&'a Value> {
        let m = v.as_object()?;
        if m.len() == 1 {
            m.get(tag)
        } else {
            None
        }
    }

    /// The items of a list, a tuple or a set.
    pub fn items(v: &Value) -> Option<&Vec<Value>> {
        v.as_array()
            .or_else(|| single(v, "__tuple__").and_then(Value::as_array))
            .or_else(|| single(v, "__set__").and_then(Value::as_array))
    }

    /// The (key, value) pairs of a dict: a plain object (string keys) or `{"__dict__": [[k, v], ...]}`.
    pub fn pairs(v: &Value) -> Option<Vec<(Value, &Value)>> {
        if let Some(list) = single(v, "__dict__").and_then(Value::as_array) {
            return list
                .iter()
                .map(|p| match p.as_array().map(Vec::as_slice) {
                    Some([k, x]) => Some((k.clone(), x)),
                    _ => None,
                })
                .collect();
        }
        if is_tagged(v) {
            return None;
        }
        v.as_object().map(|m| m.iter().map(|(k, x)| (Value::String(k.clone()), x)).collect())
    }

    /// True for a value written with a `__tag__` (not a plain dict).
    pub fn is_tagged(v: &Value) -> bool {
        v.as_object().is_some_and(|m| {
            (m.len() == 1 && m.keys().all(|k| k.starts_with("__") && k.ends_with("__"))) || m.contains_key("__obj__")
        })
    }

    /// A path or a string.
    pub fn text(v: &Value) -> Option<&str> {
        v.as_str().or_else(|| single(v, "__path__").and_then(Value::as_str))
    }

    /// A float, including `{"__float__": "nan" | "inf" | "-inf"}`.
    pub fn float(v: &Value) -> Option<f64> {
        if let Some(f) = v.as_f64() {
            return Some(f);
        }
        match single(v, "__float__").and_then(Value::as_str)? {
            "nan" => Some(f64::NAN),
            "inf" => Some(f64::INFINITY),
            "-inf" => Some(f64::NEG_INFINITY),
            _ => None,
        }
    }

    /// Bytes: inline base64, or `{"path": ...}` to read.
    pub fn bytes(v: &Value) -> Result<Vec<u8>, String> {
        match single(v, "__bytes__") {
            Some(Value::String(s)) => base64_decode(s),
            Some(Value::Object(m)) => match m.get("path").and_then(Value::as_str) {
                Some(p) => std::fs::read(p).map_err(|e| format!("{p}: {e}")),
                None => Err("bytes without a path".into()),
            },
            _ => Err("not bytes".into()),
        }
    }

    /// The fields of a `{"__obj__": name, "fields": {...}}` value.
    pub fn object<'a>(v: &'a Value, class: &str) -> Option<&'a Map<String, Value>> {
        let m = v.as_object()?;
        if m.get("__obj__")?.as_str()? == class {
            m.get("fields")?.as_object()
        } else {
            None
        }
    }

    pub fn tuple(items: Vec<Value>) -> Value {
        json!({ "__tuple__": items })
    }

    /// A set: items in any order (the judge sorts them).
    pub fn set(items: Vec<Value>) -> Value {
        json!({ "__set__": items })
    }

    /// A dict; string-keyed dicts may also be plain objects.
    pub fn dict(pairs: Vec<(Value, Value)>) -> Value {
        json!({ "__dict__": pairs.into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>() })
    }

    pub fn bytes_value(b: &[u8]) -> Value {
        json!({ "__bytes__": base64_encode(b) })
    }

    pub fn float_value(f: f64) -> Value {
        if f.is_nan() {
            json!({"__float__": "nan"})
        } else if f.is_infinite() {
            json!({"__float__": if f > 0.0 { "inf" } else { "-inf" }})
        } else {
            json!(f)
        }
    }

    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn base64_encode(b: &[u8]) -> String {
        let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
        for chunk in b.chunks(3) {
            let n = (u32::from(chunk[0]) << 16)
                | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
                | u32::from(*chunk.get(2).unwrap_or(&0));
            for i in 0..4 {
                if i <= chunk.len() {
                    s.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(s.len() / 4 * 3);
        let (mut acc, mut bits) = (0u32, 0u32);
        for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
            let v = B64.iter().position(|&x| x == c).ok_or("bad base64")? as u32;
            acc = (acc << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
                acc &= (1 << bits) - 1;
            }
        }
        Ok(out)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn base64_round_trip() {
            for n in 0..20 {
                let b: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
                assert_eq!(base64_decode(&base64_encode(&b)).unwrap(), b);
            }
            assert_eq!(base64_encode(b"Man"), "TWFu");
            assert_eq!(base64_encode(b"Ma"), "TWE=");
        }
    }
}
