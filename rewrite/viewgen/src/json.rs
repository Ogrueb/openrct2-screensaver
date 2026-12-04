//! JSON shapes shared by the binaries.

use serde_json::{json, Value};
use spots::bounds::Bounds;

/// The content box as the Python's dict.
pub fn bounds_value(b: &Bounds) -> Value {
    json!({"x0": b.x0, "y0": b.y0, "x1": b.x1, "y1": b.y1, "z0": b.z0, "z1": b.z1, "cx": b.cx, "cy": b.cy, "zm": b.zm})
}
