#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};

use parkread::park::ParkFile;
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

fn rejected(error: impl std::fmt::Display) -> Value {
    json!({"ok": false, "found": true, "error": error.to_string()})
}

fn decompress(path: &str) -> Value {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) => return rejected(e),
    };
    match parkread::zstd::decompress(&data) {
        Ok(out) => {
            let digest: String = Sha256::digest(&out).iter().map(|b| format!("{b:02x}")).collect();
            json!({"ok": true, "found": true, "size": out.len(), "sha256": digest})
        }
        Err(e) => rejected(e),
    }
}

/// Wraps a payload as the answer: found with its members merged in, or not found.
fn found<T: Serialize>(payload: Option<T>, member: Option<&str>) -> Value {
    let mut answer = Map::new();
    answer.insert("ok".into(), true.into());
    answer.insert("found".into(), payload.is_some().into());
    if let Some(payload) = payload {
        match (serde_json::to_value(payload), member) {
            (Ok(value), Some(member)) => {
                answer.insert(member.into(), value);
            }
            (Ok(Value::Object(members)), None) => answer.extend(members),
            (Ok(_), None) => {}
            (Err(e), _) => return rejected(e),
        }
    }
    Value::Object(answer)
}

fn park_answer(op: &str, path: &str, name: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let park = ParkFile::parse(&std::fs::read(path)?)?;
    Ok(match op {
        "report" => found(Some(park.report(name)?), Some("report")),
        "tiles" => found(park.tiles()?, None),
        "tracks" => found(park.tracks()?, None),
        "vehicles" => found(park.vehicles()?, Some("vehicles")),
        "rides" => found(park.rides()?, Some("rides")),
        "objects" => found(park.objects()?, None),
        _ => found(park.interface()?, Some("interface")),
    })
}

fn answer(request: &Value) -> Value {
    let text = |key: &str| request.get(key).and_then(Value::as_str);
    let op = text("op").unwrap_or("");
    match (op, text("path")) {
        ("hello", _) => json!({"ok": true, "protocol": 1, "name": "parkread"}),
        ("decompress", Some(path)) => decompress(path),
        ("report" | "tiles" | "tracks" | "vehicles" | "rides" | "objects" | "interface", Some(path)) => {
            park_answer(op, path, text("name").unwrap_or("")).unwrap_or_else(rejected)
        }
        _ => rejected("bad request"),
    }
}

fn main() -> io::Result<()> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) => answer(&request),
            Err(e) => rejected(e),
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
