//! Tileable value noise: lattices, fractal noise, per-thread unevenness.

use crate::mt::Random;
use crate::num::pymod;
use std::cell::Cell;

fn smooth(f: f64) -> f64 {
    f * f * (3.0 - 2.0 * f)
}

fn blend(x: f64, y: f64, g: impl Fn(i64, i64) -> f64) -> f64 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (sx, sy) = (smooth(fx), smooth(fy));
    let (x0, y0) = (x0 as i64, y0 as i64);
    let top = g(x0, y0) + (g(x0 + 1, y0) - g(x0, y0)) * sx;
    let bottom = g(x0, y0 + 1) + (g(x0 + 1, y0 + 1) - g(x0, y0 + 1)) * sx;
    top + (bottom - top) * sy
}

/// A square grid of random values, row by row.
pub fn lattice(n: usize, seed: u64) -> Vec<Vec<f64>> {
    let mut rnd = Random::new(seed);
    (0..n).map(|_| (0..n).map(|_| rnd.random()).collect()).collect()
}

/// Periodic value noise on a grid, in lattice units; `None` where the grid cannot be indexed (empty or ragged).
pub fn noise(grid: &[Vec<f64>], x: f64, y: f64) -> Option<f64> {
    let n = grid.len() as i64;
    if n == 0 || !x.is_finite() || !y.is_finite() {
        return None;
    }
    let missing = Cell::new(false);
    let v = blend(x, y, |i, j| {
        grid[j.rem_euclid(n) as usize].get(i.rem_euclid(n) as usize).copied().unwrap_or_else(|| {
            missing.set(true);
            0.0
        })
    });
    (!missing.get()).then_some(v)
}

/// Fractal noise over the unit square: four octaves of lattices 4, 8, 16, 32 wide.
pub struct Fractal {
    octaves: Vec<(usize, Vec<Vec<f64>>)>,
}

impl Default for Fractal {
    fn default() -> Self {
        Fractal { octaves: [(4, 11), (8, 12), (16, 13), (32, 14)].iter().map(|&(n, s)| (n, lattice(n, s))).collect() }
    }
}

impl Fractal {
    pub fn at(&self, u: f64, v: f64) -> f64 {
        let (mut total, mut amp, mut norm) = (0.0, 1.0, 0.0);
        for (n, grid) in &self.octaves {
            let n = *n as f64;
            total += amp * noise(grid, u * n, v * n).unwrap_or(0.0);
            norm += amp;
            amp *= 0.5;
        }
        total / norm
    }
}

/// Value noise over the unit rectangle on an `nx` by `ny` wrapping lattice.
pub struct Periodic {
    nx: usize,
    ny: usize,
    cells: Vec<f64>,
}

impl Periodic {
    pub fn new(nx: usize, ny: usize, seed: u64) -> Self {
        let mut rnd = Random::new(seed);
        Periodic { nx, ny, cells: (0..nx * ny).map(|_| rnd.random()).collect() }
    }

    pub fn at(&self, u: f64, v: f64) -> f64 {
        let (nx, ny) = (self.nx as i64, self.ny as i64);
        blend(u * self.nx as f64, v * self.ny as f64, |i, j| {
            self.cells[(j.rem_euclid(ny) * nx + i.rem_euclid(nx)) as usize]
        })
    }
}

/// `n` normal deviates from a seeded generator.
pub fn slubs(n: usize, seed: u64) -> Vec<f64> {
    let mut rnd = Random::new(seed);
    (0..n).map(|_| rnd.gauss(0.0, 1.0)).collect()
}

/// `x % 1` as Python gives it.
pub fn frac(x: f64) -> f64 {
    pymod(x, 1.0)
}
