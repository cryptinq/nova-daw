//! Band-limited reading of audio at any position and speed: a windowed sinc read from a table.

/// Zero crossings on each side.
const ZEROS: usize = 24;
/// Table entries between two zero crossings, linearly interpolated.
const PHASES: usize = 512;
/// Above this speed the filter stops widening: the cost stays bounded, some aliasing appears.
const MAX_WIDEN: f64 = 16.0;

#[derive(Debug, Clone)]
pub struct Sinc {
    /// Half of the symmetric kernel, with one guard entry.
    table: Vec<f32>,
    /// The kernel cut by fractional position: `TAPS` weights for each of `PHASES + 1` steps.
    phases: Vec<[f32; TAPS]>,
}

const TAPS: usize = 2 * ZEROS;

/// Dot product in eight lanes, which the compiler turns into vector instructions.
#[inline]
fn dot(a: &[f32; TAPS], b: &[f32; TAPS]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    acc.iter().sum()
}

/// Modified Bessel function of order zero, for the Kaiser window.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..64 {
        term *= (x / 2.0 / k as f64).powi(2);
        sum += term;
        if term < 1e-15 * sum {
            break;
        }
    }
    sum
}

impl Default for Sinc {
    fn default() -> Self {
        Sinc::new()
    }
}

impl Sinc {
    /// Builds the table. Allocates: not for the audio thread.
    pub fn new() -> Sinc {
        let beta = 10.0;
        let n = ZEROS * PHASES;
        let mut table: Vec<f32> = (0..=n)
            .map(|i| {
                let x = i as f64 / PHASES as f64;
                // Exact at the zero crossings: reading at a whole frame returns that frame.
                if i % PHASES == 0 {
                    return if i == 0 { 1.0 } else { 0.0 };
                }
                let s = (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x);
                let w = bessel_i0(beta * (1.0 - (x / ZEROS as f64).powi(2)).sqrt()) / bessel_i0(beta);
                (s * w) as f32
            })
            .collect();
        table.push(0.0);
        // Frame `first + t` of the source lies at `t + 1 - ZEROS - fraction` from the position.
        let weight = |phase: usize, t: usize| {
            let x = (t as i64 + 1 - ZEROS as i64) * PHASES as i64 - phase as i64;
            table[x.unsigned_abs() as usize]
        };
        let phases = (0..=PHASES).map(|p| std::array::from_fn(|t| weight(p, t))).collect();
        Sinc { table, phases }
    }

    /// Both channels at `pos`; see [`Sinc::read`].
    #[inline]
    pub fn read_stereo(&self, left: &[f32], right: &[f32], pos: f64, speed: f64) -> (f32, f32) {
        let mono = std::ptr::eq(left, right);
        if speed.abs() > 1.0 {
            let l = self.read(left, pos, speed) as f32;
            return (l, if mono { l } else { self.read(right, pos, speed) as f32 });
        }
        let whole = pos.floor();
        let at = (pos - whole) * PHASES as f64;
        let phase = (at as usize).min(PHASES - 1);
        let w = (at - phase as f64) as f32;
        let first = whole as i64 + 1 - ZEROS as i64;
        let (lo, hi) = (&self.phases[phase], &self.phases[phase + 1]);
        let mut kernel = [0.0f32; TAPS];
        for i in 0..TAPS {
            kernel[i] = lo[i] + (hi[i] - lo[i]) * w;
        }
        let one = |data: &[f32]| -> f32 {
            let inside = usize::try_from(first).ok().and_then(|f| data.get(f..f + TAPS));
            if let Some(Ok(frames)) = inside.map(<&[f32; TAPS]>::try_from) {
                return dot(frames, &kernel);
            }
            // Over an end of the file: silence outside.
            let sample = |i: usize| usize::try_from(first + i as i64).ok().and_then(|k| data.get(k));
            let frames = std::array::from_fn(|i| sample(i).copied().unwrap_or(0.0));
            dot(&frames, &kernel)
        };
        let l = one(left);
        (l, if mono { l } else { one(right) })
    }

    /// The signal at `pos` (in frames), read at `speed` frames per output frame. Silence
    /// outside `data`. Above speed 1 the kernel widens, to filter what would alias.
    pub fn read(&self, data: &[f32], pos: f64, speed: f64) -> f64 {
        let step = 1.0 / speed.abs().clamp(1.0, MAX_WIDEN);
        let half = ZEROS as f64 / step;
        let first = (pos - half).ceil().max(0.0) as usize;
        let last = (pos + half).floor().min(data.len() as f64 - 1.0);
        if last < first as f64 {
            return 0.0;
        }
        let mut sum = 0.0f64;
        for (i, &v) in data[first..=last as usize].iter().enumerate() {
            let x = ((first + i) as f64 - pos).abs() * step * PHASES as f64;
            let k = x as usize;
            // `x` can round up to the very end of the kernel, hence the guard entry.
            let (a, b) = (self.table[k.min(ZEROS * PHASES)], self.table[(k + 1).min(ZEROS * PHASES + 1)]);
            sum += v as f64 * (a as f64 + (b - a) as f64 * (x - k as f64));
        }
        sum * step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (std::f64::consts::TAU * freq * i as f64).sin() as f32).collect()
    }

    #[test]
    fn whole_positions_return_the_source() {
        let s = Sinc::new();
        let d = tone(0.0123, 1_000);
        for i in [0, 1, 500, 999] {
            assert_eq!(s.read(&d, i as f64, 1.0) as f32, d[i]);
        }
    }

    #[test]
    fn fractional_positions_are_clean() {
        // 10 kHz at 48 kHz, read between frames: error below -100 dB.
        let s = Sinc::new();
        let f = 10_000.0 / 48_000.0;
        let d = tone(f, 4_000);
        let worst = (0..2_000)
            .map(|i| {
                let pos = 1_000.0 + i as f64 * 0.7315;
                (s.read(&d, pos, 0.7315) - (std::f64::consts::TAU * f * pos).sin()).abs()
            })
            .fold(0.0, f64::max);
        let db = 20.0 * worst.log10();
        assert!(db < -100.0, "{db}");
    }

    #[test]
    fn both_readers_agree() {
        let s = Sinc::new();
        let d = tone(0.21, 500);
        for i in 0..5_400 {
            // Past both ends of the file too.
            let pos = i as f64 * 0.1 - 20.0;
            let (l, r) = s.read_stereo(&d, &d.clone(), pos, 0.9);
            assert!((l as f64 - s.read(&d, pos, 0.9)).abs() < 2e-6 && l == r, "{pos}");
        }
        assert_eq!(s.read_stereo(&d, &d, 77.0, 1.0).0, d[77]);
    }

    #[test]
    fn what_would_alias_is_filtered() {
        // 20 kHz read twice as fast would fold to 8 kHz.
        let s = Sinc::new();
        let d = tone(20_000.0 / 48_000.0, 8_000);
        let worst = (0..2_000).map(|i| s.read(&d, 1_000.0 + i as f64 * 2.0, 2.0).abs()).fold(0.0, f64::max);
        let db = 20.0 * worst.log10();
        assert!(db < -80.0, "{db}");
    }
}
