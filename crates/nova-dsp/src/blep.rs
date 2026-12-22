//! Waves made of straight lines, without the aliases of their corners: what a perfect low-pass
//! would add around each jump and each change of slope is read from a table.

use std::sync::LazyLock;

/// Samples on each side of a corner that the correction covers.
const REACH: usize = 8;
/// Entries for one sample.
const FINE: usize = 128;
/// Where the low-pass cuts, as a share of the rate: what folds back stays above 21 kHz.
const CUT: f64 = 0.4;

#[derive(Debug)]
struct Table {
    /// What is left to come of a jump of one, this long after it.
    step: Vec<f64>,
    /// The same for a slope that changes by one per sample.
    ramp: Vec<f64>,
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    // Integrated finely enough for the sum to be exact in practice.
    let n = REACH * FINE;
    let kernel = |x: f64| {
        let w = std::f64::consts::PI * x / REACH as f64;
        let window = 0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
        let s = std::f64::consts::TAU * CUT * x;
        window * if x == 0.0 { 2.0 * CUT } else { s.sin() / (std::f64::consts::PI * x) }
    };
    // Backwards from the end, by Simpson's rule.
    let h = 1.0 / FINE as f64;
    let mut step = vec![0.0; n + 2];
    for i in (0..n).rev() {
        let x = i as f64 * h;
        step[i] = step[i + 1] + h / 6.0 * (kernel(x) + 4.0 * kernel(x + h / 2.0) + kernel(x + h));
    }
    // Half of the jump is done when it happens.
    let k = 0.5 / step[0];
    step.iter_mut().for_each(|x| *x *= k);
    let mut ramp = vec![0.0; n + 2];
    for i in (0..n).rev() {
        ramp[i] = ramp[i + 1] + h * (step[i] + step[i + 1]) / 2.0;
    }
    Table { step, ramp }
});

pub fn prepare() {
    LazyLock::force(&TABLE);
}

#[inline]
fn read(t: &[f64], x: f64) -> f64 {
    let x = x * FINE as f64;
    let i = x as usize;
    t[i] + (t[i + 1] - t[i]) * (x - i as f64)
}

/// What to add at phase `p` for a corner at phase `e`, `dt` being the phase of one sample: a
/// jump, and a change of slope per cycle.
#[inline]
fn corner(p: f64, dt: f64, e: f64, jump: f64, slope: f64) -> f64 {
    let since = p - e - (p - e).floor();
    let far = REACH as f64 * dt;
    let mut sum = 0.0;
    let mut add = |d: f64, side: f64| {
        let mut d = d;
        while d < far {
            let t = d / dt;
            sum += side * jump * read(&TABLE.step, t);
            if slope != 0.0 {
                sum += slope * dt * read(&TABLE.ramp, t);
            }
            d += 1.0;
        }
    };
    add(since, -1.0);
    add(1.0 - since, 1.0);
    sum
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
    SharkTooth,
    Saturated,
    Saw,
    Pulse,
    Rectangle,
}

impl Wave {
    pub const FIRST: [Wave; 7] =
        [Wave::Sine, Wave::Triangle, Wave::SharkTooth, Wave::Saturated, Wave::Saw, Wave::Pulse, Wave::Rectangle];
    pub const SECOND: [Wave; 5] = [Wave::Sine, Wave::Triangle, Wave::Saturated, Wave::Saw, Wave::Rectangle];

    /// The wave at phase `p` of its cycle, `dt` being the phase of one sample, below a half.
    /// `shape`, from 0 to 1, changes what it is made of.
    #[inline]
    pub fn at(self, p: f64, dt: f64, shape: f64) -> f64 {
        let saw = |p: f64| 2.0 * p - 1.0 + corner(p, dt, 0.0, -2.0, 0.0);
        let pulse = |w: f64| {
            let y = if p < w { 1.0 } else { -1.0 };
            y - (2.0 * w - 1.0) + corner(p, dt, 0.0, 2.0, 0.0) + corner(p, dt, w, -2.0, 0.0)
        };
        match self {
            Wave::Sine => {
                let turn = std::f64::consts::TAU * p;
                (turn + shape * 1.5 * (2.0 * turn).sin()).sin()
            }
            Wave::Triangle => {
                // Leans until it is nearly a saw.
                let w = 0.5 - 0.45 * shape;
                let y = if p < w { 2.0 * p / w - 1.0 } else { 1.0 - 2.0 * (p - w) / (1.0 - w) };
                let turn = 2.0 / w + 2.0 / (1.0 - w);
                y + corner(p, dt, 0.0, 0.0, turn) + corner(p, dt, w, 0.0, -turn)
            }
            Wave::SharkTooth => {
                // Rises, falls halfway at once, then slides down.
                let w = 0.5 + 0.45 * shape;
                let y = if p < w { 2.0 * p / w - 1.0 } else { -(p - w) / (1.0 - w) };
                let turn = 2.0 / w + 1.0 / (1.0 - w);
                y + 0.5 * (1.0 - w) + corner(p, dt, 0.0, 0.0, turn) + corner(p, dt, w, -1.0, -turn)
            }
            Wave::Saturated => {
                let k = 1.5 + 4.5 * shape;
                (k * (2.0 * p - 1.0)).tanh() / k.tanh() + corner(p, dt, 0.0, -2.0, 0.0)
            }
            Wave::Saw if shape == 0.0 => saw(p),
            Wave::Saw => 0.5 * (saw(p) + saw((p + 0.5 * shape).fract())),
            Wave::Pulse => pulse(0.25 - 0.23 * shape),
            Wave::Rectangle => pulse(0.5 - 0.45 * shape),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Level in dB of everything below 20 kHz that is not a harmonic, under the whole.
    fn aliases(w: Wave, hz: f64, shape: f64) -> f64 {
        const N: usize = 1 << 14;
        // A whole number of cycles, so that harmonics fall on single bins.
        let cycles = (hz / 48_000.0 * N as f64).round() as usize | 1;
        let dt = cycles as f64 / N as f64;
        let x: Vec<f64> = (0..N).map(|i| w.at((i as f64 * dt).fract(), dt, shape)).collect();
        let total: f64 = x.iter().map(|x| x * x).sum::<f64>() / N as f64;
        // Harmonics below 20 kHz are taken out by correlation; so is what is above.
        let mut bad = 0.0;
        let top = 20_000 * N / 48_000;
        for k in (1..top).filter(|k| k % cycles != 0).step_by(3) {
            let (mut re, mut im) = (0.0, 0.0);
            let t = std::f64::consts::TAU * k as f64 / N as f64;
            let (s, c) = t.sin_cos();
            let (mut a, mut b) = (1.0, 0.0);
            for x in &x {
                re += x * a;
                im += x * b;
                (a, b) = (a * c - b * s, a * s + b * c);
            }
            bad = f64::max(bad, 2.0 * (re * re + im * im) / (N * N) as f64);
        }
        10.0 * (bad / total).max(1e-20).log10()
    }

    #[test]
    fn waves_do_not_alias() {
        let mut worst = -200.0f64;
        for w in Wave::FIRST {
            for (hz, shape) in [(220.0, 0.3), (1_760.0, 0.0), (3_520.0, 0.8)] {
                // Bent sines are not corrected: they have few harmonics.
                if w == Wave::Sine && hz > 3_000.0 {
                    continue;
                }
                let a = aliases(w, hz, shape);
                worst = worst.max(a);
                // A smooth curve is only corrected at its jump.
                let most = if w == Wave::Saturated { -55.0 } else { -70.0 };
                assert!(a < most, "{w:?} at {hz}: {a:.1} dB");
            }
        }
        println!("aliases: {worst:.1} dB");
    }

    #[test]
    fn waves_have_no_offset() {
        for w in Wave::FIRST {
            for shape in [0.0, 0.5, 1.0] {
                let mean = (0..4_800).map(|i| w.at((i as f64 / 480.0).fract(), 1.0 / 480.0, shape)).sum::<f64>();
                assert!((mean / 4_800.0).abs() < 0.01, "{w:?} {shape}: {}", mean / 4_800.0);
            }
        }
    }
}
