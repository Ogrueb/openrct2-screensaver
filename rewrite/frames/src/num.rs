//! Python's numeric behaviours that differ from Rust's defaults.

/// `a % b` for floats: the result takes the divisor's sign.
pub fn pymod(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r != 0.0 && (r < 0.0) != (b < 0.0) {
        r + b
    } else {
        r
    }
}

/// `round(x)`: half to even.
pub fn round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

pub fn clamp_byte(v: i64) -> u8 {
    v.clamp(0, 255) as u8
}

/// `sum()` of floats as CPython 3.12 does it (Neumaier compensation).
pub fn fsum(items: impl IntoIterator<Item = f64>) -> f64 {
    let (mut sum, mut c) = (0.0f64, 0.0f64);
    for x in items {
        let t = sum + x;
        if sum.abs() >= x.abs() {
            c += (sum - t) + x;
        } else {
            c += (x - t) + sum;
        }
        sum = t;
    }
    if c != 0.0 && c.is_finite() {
        sum += c;
    }
    sum
}

/// `value[a:b]` bounds clamped to the length.
pub fn span(len: usize, a: usize, b: usize) -> std::ops::Range<usize> {
    let b = b.min(len);
    a.min(b)..b
}
