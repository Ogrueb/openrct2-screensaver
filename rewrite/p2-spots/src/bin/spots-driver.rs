#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};

use parkread::park::ParkFile;
use serde_json::{json, Value};
use spots::SpotsError;

fn rejected(error: impl std::fmt::Display) -> Value {
    json!({"ok": false, "found": true, "error": error.to_string()})
}

fn spots(request: &Value) -> Result<Value, Box<dyn std::error::Error>> {
    let path = request.get("path").and_then(Value::as_str).ok_or(SpotsError::BadOption("path"))?;
    let options = request.get("options").ok_or(SpotsError::BadOption("options"))?;
    let park = ParkFile::parse(&std::fs::read(path)?)?;
    Ok(match spots::analyze(&park, options)? {
        None => json!({"ok": true, "found": false}),
        Some(report) => {
            let mut answer = serde_json::to_value(report)?;
            if let Value::Object(members) = &mut answer {
                members.insert("ok".into(), true.into());
                members.insert("found".into(), true.into());
            }
            answer
        }
    })
}

fn answer(request: &Value) -> Value {
    match request.get("op").and_then(Value::as_str) {
        Some("hello") => json!({"ok": true, "protocol": 1, "name": "spots"}),
        Some("spots") => spots(request).unwrap_or_else(rejected),
        _ => rejected("bad request"),
    }
}

fn main() -> io::Result<()> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in io::stdin().lock().lines() {
        let reply = match serde_json::from_str::<Value>(&line?) {
            Ok(request) => answer(&request),
            Err(e) => rejected(e),
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
