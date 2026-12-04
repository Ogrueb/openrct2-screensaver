//! The iteration order of a CPython `set` of small non-negative integers, which decides ties in the watershed.

const MIN_SIZE: usize = 8;
const LINEAR_PROBES: usize = 9;
const PERTURB_SHIFT: u32 = 5;

/// An open-addressed table laid out as CPython's set lays it out (an integer hashes to itself).
#[derive(Debug)]
pub struct IntSet {
    table: Vec<Option<usize>>,
    fill: usize,
}

impl Default for IntSet {
    fn default() -> Self {
        IntSet { table: vec![None; MIN_SIZE], fill: 0 }
    }
}

/// The slot a key lands in, or the slot already holding it.
fn probe(table: &[Option<usize>], key: usize) -> usize {
    let mask = table.len() - 1;
    let mut i = key & mask;
    let mut perturb = key;
    loop {
        let probes = if i + LINEAR_PROBES <= mask { LINEAR_PROBES } else { 0 };
        for slot in i..=i + probes {
            if table[slot].is_none() || table[slot] == Some(key) {
                return slot;
            }
        }
        perturb >>= PERTURB_SHIFT;
        i = (i.wrapping_mul(5).wrapping_add(1).wrapping_add(perturb)) & mask;
    }
}

impl IntSet {
    pub fn add(&mut self, key: usize) {
        let slot = probe(&self.table, key);
        if self.table[slot].is_some() {
            return;
        }
        self.table[slot] = Some(key);
        self.fill += 1;
        let mask = self.table.len() - 1;
        if self.fill * 5 >= mask * 3 {
            let wanted = self.fill * 4;
            let mut size = MIN_SIZE;
            while size <= wanted {
                size <<= 1;
            }
            let old = std::mem::replace(&mut self.table, vec![None; size]);
            for key in old.into_iter().flatten() {
                let slot = probe(&self.table, key);
                self.table[slot] = Some(key);
            }
        }
    }

    /// The members in the set's iteration order.
    pub fn members(&self) -> Vec<usize> {
        self.table.iter().flatten().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_integers_come_out_ascending() {
        let mut s = IntSet::default();
        for k in [3, 1, 2, 1] {
            s.add(k);
        }
        assert_eq!(s.members(), vec![1, 2, 3]);
    }

    #[test]
    fn collisions_follow_the_probe_order() {
        let mut s = IntSet::default();
        s.add(9);
        s.add(1);
        // 9 lands in slot 1, so 1 follows the probe sequence to slot 6
        assert_eq!(s.members(), vec![9, 1]);
    }
}
