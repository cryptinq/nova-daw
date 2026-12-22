//! Runs what bends the sound at twice the rate, so that the harmonics it makes above half the
//! rate are taken away instead of folding back.

use std::sync::LazyLock;

/// Pairs of weights on each side of the middle of the filter.
const PAIRS: usize = 16;
/// Samples that going up and down takes.
pub const LATENCY: usize = 2 * PAIRS - 1;

/// Half-band low-pass: every other weight is zero. Those at 1, 3, 5... from the middle.
static WEIGHTS: LazyLock<[f64; PAIRS]> = LazyLock::new(|| {
    use std::f64::consts::PI;
    // A Kaiser window for 80 dB.
    let beta = 7.857;
    let bessel = |x: f64| {
        let mut term = 1.0;
        (1..40).fold(1.0, |sum, k| {
            term *= (x / 2.0 / k as f64).powi(2);
            sum + term
        })
    };
    let mut w = [0.0; PAIRS];
    for (j, w) in w.iter_mut().enumerate() {
        let n = (2 * j + 1) as f64;
        let edge = n / (2 * PAIRS) as f64;
        *w = (PI * n / 2.0).sin() / (PI * n) * bessel(beta * (1.0 - edge * edge).sqrt()) / bessel(beta);
    }
    // Nothing of a constant is lost.
    let sum: f64 = w.iter().sum::<f64>() * 4.0;
    w.map(|x| x / sum)
});

const N: usize = 2 * PAIRS;

/// The last values, twice over, so that they are always in one piece.
#[derive(Debug, Clone)]
struct Last {
    buf: [f64; 2 * N],
    at: usize,
}

impl Default for Last {
    fn default() -> Last {
        Last { buf: [0.0; 2 * N], at: 0 }
    }
}

impl Last {
    /// Adds a value; the last is the newest.
    #[inline]
    fn push(&mut self, x: f64) -> &[f64] {
        (self.buf[self.at], self.buf[self.at + N]) = (x, x);
        self.at = (self.at + 1) % N;
        &self.buf[self.at..self.at + N]
    }
}

#[inline]
fn fold(x: &[f64]) -> f64 {
    let w = &*WEIGHTS;
    // The newest is x[31]: values 15 - j and 16 + j places back go with weight j.
    (0..PAIRS).map(|j| w[j] * (x[PAIRS + j] + x[PAIRS - 1 - j])).sum()
}

/// One channel.
#[derive(Debug, Clone, Default)]
pub struct Double {
    up: Last,
    even: Last,
    odd: Last,
}

/// Prepares the weights, outside the audio thread.
pub fn prepare() {
    LazyLock::force(&WEIGHTS);
}

impl Double {
    /// Two values for one.
    #[inline]
    pub fn up(&mut self, x: f64) -> [f64; 2] {
        let past = self.up.push(x);
        [2.0 * fold(past), past[N - PAIRS]]
    }

    #[inline]
    pub fn down(&mut self, [a, b]: [f64; 2]) -> f64 {
        let even = fold(self.even.push(a));
        even + 0.5 * self.odd.push(b)[N - 1 - PAIRS]
    }

    #[inline]
    pub fn run(&mut self, x: f64, f: impl FnMut(f64) -> f64) -> f64 {
        let up = self.up(x);
        self.down(up.map(f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubling_only_delays() {
        let mut d = Double::default();
        for f in [100.0, 5_000.0, 19_000.0] {
            let x = |i: i64| (std::f64::consts::TAU * f * i as f64 / 48_000.0).sin();
            for i in 0..2_000 {
                let y = d.run(x(i), |v| v);
                if i > 200 {
                    assert!((y - x(i - LATENCY as i64)).abs() < 2e-3, "{f} at {i}: {y}");
                }
            }
        }
    }
}
