//! JSON text as Python's `json.dump(..., indent=1, ensure_ascii=False)` writes it.

use serde::Serialize;
use serde_json::ser::{PrettyFormatter, Serializer};

pub fn json_indent1(value: &impl Serialize) -> String {
    let mut buf = Vec::new();
    let mut ser = Serializer::with_formatter(&mut buf, PrettyFormatter::with_indent(b" "));
    if value.serialize(&mut ser).is_err() {
        return String::new();
    }
    String::from_utf8(buf).unwrap_or_default()
}
