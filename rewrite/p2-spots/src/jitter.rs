//! The diagnostic jitter's random factor: Python's `random.Random(text).random()`.

use sha2::{Digest, Sha512};

const N: usize = 624;
const M: usize = 397;

/// CPython's Mersenne Twister.
pub struct Twister {
    state: [u32; N],
    index: usize,
}

impl Twister {
    /// A generator seeded as `random.seed` does with a key of 32-bit words, least significant first.
    pub fn seeded(key: &[u32]) -> Twister {
        let mut t = Twister { state: [0; N], index: N };
        t.state[0] = 19_650_218;
        for i in 1..N {
            let p = t.state[i - 1];
            t.state[i] = 1_812_433_253u32.wrapping_mul(p ^ (p >> 30)).wrapping_add(i as u32);
        }
        let (mut i, mut j) = (1usize, 0usize);
        for _ in 0..N.max(key.len()) {
            let p = t.state[i - 1];
            t.state[i] = (t.state[i] ^ (p ^ (p >> 30)).wrapping_mul(1_664_525)).wrapping_add(key[j]).wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                t.state[0] = t.state[N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..N - 1 {
            let p = t.state[i - 1];
            t.state[i] = (t.state[i] ^ (p ^ (p >> 30)).wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                t.state[0] = t.state[N - 1];
                i = 1;
            }
        }
        t.state[0] = 0x8000_0000;
        t
    }

    pub fn next_u32(&mut self) -> u32 {
        if self.index >= N {
            for k in 0..N {
                let y = (self.state[k] & 0x8000_0000) | (self.state[(k + 1) % N] & 0x7fff_ffff);
                let mut v = self.state[(k + M) % N] ^ (y >> 1);
                if y & 1 == 1 {
                    v ^= 0x9908_b0df;
                }
                self.state[k] = v;
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
}

/// The first `random()` of a generator seeded with a text: its bytes followed by their SHA-512, as one big
/// number read in 32-bit words from the low end.
pub fn random_of(text: &str) -> f64 {
    let mut bytes = text.as_bytes().to_vec();
    bytes.extend(Sha512::digest(text.as_bytes()));
    let mut key: Vec<u32> = bytes.rchunks(4).map(|w| w.iter().fold(0u32, |acc, &b| (acc << 8) | u32::from(b))).collect();
    while key.len() > 1 && key.last() == Some(&0) {
        key.pop();
    }
    let mut t = Twister::seeded(&key);
    let a = f64::from(t.next_u32() >> 5);
    let b = f64::from(t.next_u32() >> 6);
    (a * 67_108_864.0 + b) / 9_007_199_254_740_992.0
}

#[cfg(test)]
mod tests {
    use super::*;
    const ABC: f64 = 0.7720246314157545;

    #[test]
    fn a_text_seed_gives_a_unit_number_and_is_repeatable() {
        let a = random_of("1:0:12:34:5");
        assert!((0.0..1.0).contains(&a));
        assert_eq!(a, random_of("1:0:12:34:5"));
        assert_eq!(random_of("abc"), ABC);
        assert_ne!(a, random_of("2:0:12:34:5"));
    }
}
