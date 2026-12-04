//! Python's number behaviour where the stages depend on it.

use crate::error::{Result, RouteError};

/// `sum()` of floats as CPython 3.12 computes it (Neumaier compensation).
pub fn exact_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let (mut total, mut carry) = (0.0f64, 0.0f64);
    for x in values {
        let t = total + x;
        if !t.is_finite() {
            total = t;
            continue;
        }
        carry += if total.abs() >= x.abs() { (total - t) + x } else { (x - t) + total };
        total = t;
    }
    if carry.is_finite() {
        total + carry
    } else {
        total
    }
}

/// `round(x, digits)`: the correctly rounded decimal, ties to even.
pub fn round_to(x: f64, digits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.digits$}").parse().unwrap_or(x)
}

/// `round(x)` to an integer, ties to even; infinities and NaN raise.
pub fn round_int(x: f64) -> Result<i64> {
    if !x.is_finite() {
        return Err(RouteError::value("cannot round a non-finite number"));
    }
    Ok(x.round_ties_even() as i64)
}

/// `math.hypot` / `math.dist`: for whole numbers the root of the exact sum of squares, as CPython's
/// extended-precision norm gives; otherwise the platform's.
pub fn hypot(dx: f64, dy: f64) -> f64 {
    let (a, b) = (dx * dx, dy * dy);
    if dx.fract() == 0.0 && dy.fract() == 0.0 && a + b < 9.0e15 {
        (a + b).sqrt()
    } else {
        dx.hypot(dy)
    }
}

pub fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let s = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    if d.iter().all(|v| v.fract() == 0.0) && s < 9.0e15 {
        s.sqrt()
    } else {
        d[0].hypot(d[1]).hypot(d[2])
    }
}

/// Python's float `%` with a positive modulus: the result takes the divisor's sign.
pub fn float_mod(x: f64, m: f64) -> f64 {
    let r = x % m;
    if r != 0.0 && (r < 0.0) != (m < 0.0) {
        r + m
    } else {
        r
    }
}

/// `a / b`, raising where Python does on a zero divisor.
pub fn div(a: f64, b: f64) -> Result<f64> {
    if b == 0.0 {
        Err(RouteError::value("float division by zero"))
    } else {
        Ok(a / b)
    }
}

/// `2 ** n` for an integer exponent.
pub fn pow2(n: i64) -> f64 {
    2f64.powi(n.clamp(-2000, 2000) as i32)
}

/// `int(x)` of a float (truncation).
pub fn trunc(x: f64) -> i64 {
    x as i64
}

/// Python's `%` on integers (floors).
pub fn modulo(a: i64, m: i64) -> i64 {
    a.rem_euclid(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_ties_to_even_in_decimals() {
        assert_eq!(round_to(0.125, 2), 0.12);
        assert_eq!(round_to(0.375, 2), 0.38);
        assert_eq!(round_int(2.5).ok(), Some(2));
        assert_eq!(round_int(-1.5).ok(), Some(-2));
    }

    #[test]
    fn sums_with_compensation() {
        assert_eq!(exact_sum([0.1; 10]), 1.0);
        assert_eq!(exact_sum([1e100, 1.0, -1e100]), 1.0);
    }

    #[test]
    fn float_mod_takes_the_divisors_sign() {
        assert_eq!(float_mod(-1.0, 3.0), 2.0);
        assert_eq!(modulo(-1, 4), 3);
    }
}
