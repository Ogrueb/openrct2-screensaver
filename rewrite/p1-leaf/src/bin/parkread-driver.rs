#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const PARK_OPS: [&str; 7] = ["report", "tiles", "tracks", "vehicles", "rides", "objects", "interface"];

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

fn answer(request: &Value) -> Value {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    let path = request.get("path").and_then(Value::as_str);
    match (op, path) {
        ("hello", _) => json!({"ok": true, "protocol": 1, "name": "parkread"}),
        ("decompress", Some(path)) => decompress(path),
        (op, _) if PARK_OPS.contains(&op) => rejected("unsupported"),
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
