//! Compensated float summation, as Python's `sum` does since 3.12: a mean of equal numbers comes out as
//! that number, so a block boundary does not flip on rounding noise.

pub trait ExactSum: Iterator<Item = f64> + Sized {
    fn exact_sum(self) -> f64 {
        let (mut total, mut carry) = (0.0f64, 0.0f64);
        for x in self {
            let t = total + x;
            if !t.is_finite() {
                // the compensation is meaningless once a term overflows; plain addition decides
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
}

impl<I: Iterator<Item = f64>> ExactSum for I {}

#[cfg(test)]
mod tests {
    use super::ExactSum;

    #[test]
    fn compensates_lost_low_bits() {
        let sum = [1e16, 1.0, -1e16].into_iter().exact_sum();
        assert_eq!(sum, 1.0);
    }

    #[test]
    fn empty_sum_is_zero() {
        assert_eq!(std::iter::empty::<f64>().exact_sum(), 0.0);
    }
}
