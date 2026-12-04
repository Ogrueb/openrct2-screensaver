//! The check's call driver for the route stages. It reads the request itself (rather than `rctcall::serve`)
//! because the rebuild instructions for park data travel in the request's `refs` member, which `Call` lacks.
#![forbid(unsafe_code)]

#[path = "../driver/convert.rs"]
mod convert;
#[path = "../driver/parks.rs"]
mod parks;

use std::io::{self, BufRead, Write};

use rctcall::serde_json::{json, Map, Value};
use rctcall::{Answer, Call, Failure};

fn run(parks: &mut parks::Parks, request: &Value) -> Value {
    match request.get("op").and_then(Value::as_str) {
        Some("hello") => json!({"ok": true, "protocol": 1, "name": "routes"}),
        Some("call") => {
            let env = request.get("env").and_then(Value::as_object).cloned().unwrap_or_default();
            for key in ["HOME", "XDG_CONFIG_HOME", "RCT_SCREENSAVER_HOME"] {
                match env.get(key).and_then(Value::as_str) {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            let strings = |key: &str| -> Vec<String> {
                request.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_owned)).collect()).unwrap_or_default()
            };
            let call = Call {
                func: request.get("fn").and_then(Value::as_str).unwrap_or_default().to_owned(),
                params: strings("params"),
                args: request.get("args").and_then(Value::as_array).cloned().unwrap_or_default(),
            };
            let refs = request.get("refs").cloned().unwrap_or(Value::Null);
            match convert::dispatch(parks, &call, &refs) {
                Ok(answer) => reply(answer),
                Err(Failure::Unsupported) => json!({"ok": false, "found": true, "error": "unsupported"}),
                Err(Failure::Raised(e)) => json!({"ok": false, "found": true, "error": e}),
            }
        }
        _ => json!({"ok": false, "found": true, "error": "unsupported"}),
    }
}

fn reply(answer: Answer) -> Value {
    let mut m = Map::new();
    m.insert("ok".into(), Value::Bool(true));
    m.insert("found".into(), Value::Bool(true));
    m.insert("result".into(), answer.result);
    if let Some(args) = answer.args {
        m.insert("args".into(), Value::Array(args));
    }
    if !answer.stdout.is_empty() {
        m.insert("stdout".into(), Value::String(answer.stdout));
    }
    Value::Object(m)
}

fn main() -> io::Result<()> {
    let mut out = io::stdout().lock();
    let mut parks = parks::Parks::default();
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json_parse(&line) {
            Ok(request) => run(&mut parks, &request),
            Err(e) => json!({"ok": false, "found": true, "error": format!("bad request: {e}")}),
        };
        writeln!(out, "{answer}")?;
        out.flush()?;
    }
    Ok(())
}

fn serde_json_parse(line: &str) -> Result<Value, rctcall::serde_json::Error> {
    rctcall::serde_json::from_str(line)
}
