//! Reads a sound at any speed for the voices of a sampler: shorter kernels than those of
//! [`crate::sinc`], and one set for each speed, so that a chord played high up stays cheap.

use std::sync::LazyLock;

/// Weights at the original speed; more above it, to filter what would alias.
const TAPS: usize = 24;
/// Steps between two frames, interpolated.
const PHASES: usize = 128;
/// Kernels for each octave of speed, and octaves.
const PER_OCTAVE: usize = 8;
const OCTAVES: usize = 4;
pub const MAX_TAPS: usize = TAPS << OCTAVES;
/// Where the low-pass cuts, as a share of the rate.
const CUT: f64 = 0.46;

#[derive(Debug)]
struct Level {
    taps: usize,
    /// `taps` weights for each step, and one step more.
    weights: Vec<f32>,
}

static LEVELS: LazyLock<Vec<Level>> = LazyLock::new(|| (0..=PER_OCTAVE * OCTAVES).map(level).collect());

pub fn prepare() {
    LazyLock::force(&LEVELS);
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..64 {
        term *= (x / 2.0 / k as f64).powi(2);
        sum += term;
    }
    sum
}

fn level(k: usize) -> Level {
    let speed = (k as f64 / PER_OCTAVE as f64).exp2();
    let taps = (TAPS as f64 * speed / 8.0).ceil() as usize * 8;
    let half = taps as f64 / 2.0;
    let cut = CUT / speed;
    let mut weights = Vec::with_capacity(taps * (PHASES + 1));
    for p in 0..=PHASES {
        let row: Vec<f64> = (0..taps)
            .map(|t| {
                let x = t as f64 + 1.0 - half - p as f64 / PHASES as f64;
                let w = 1.0 - (x / half).powi(2);
                let window = if w <= 0.0 { 0.0 } else { bessel_i0(8.0 * w.sqrt()) };
                let s = std::f64::consts::TAU * cut * x;
                window * if x == 0.0 { 1.0 } else { s.sin() / s }
            })
            .collect();
        // A constant stays what it is.
        let sum: f64 = row.iter().sum();
        weights.extend(row.iter().map(|w| (w / sum) as f32));
    }
    Level { taps, weights }
}

/// The two rows of weights around a place, and how far it is between them.
#[derive(Debug, Clone, Copy)]
struct Place<'a> {
    lo: &'a [f32],
    hi: &'a [f32],
    w: f32,
    first: i64,
}

fn place(pos: f64, speed: f64) -> Place<'static> {
    let k = (speed.abs().max(1.0).log2() * PER_OCTAVE as f64 - 1e-6).ceil() as usize;
    let l = &LEVELS[k.min(LEVELS.len() - 1)];
    let whole = pos.floor();
    let at = (pos - whole) * PHASES as f64;
    let p = (at as usize).min(PHASES - 1);
    let row = |p: usize| &l.weights[p * l.taps..(p + 1) * l.taps];
    Place { lo: row(p), hi: row(p + 1), w: (at - p as f64) as f32, first: whole as i64 + 1 - l.taps as i64 / 2 }
}

/// Exactly on a frame, at the speed of the recording: the frame itself.
fn exact(pos: f64, speed: f64) -> Option<i64> {
    ((speed - 1.0).abs() < 1e-9 && (pos - pos.round()).abs() < 1e-6).then_some(pos.round() as i64)
}

#[inline]
fn sum(p: &Place<'_>, frames: [&[f32]; 2]) -> [f64; 2] {
    let mut acc = [[0.0f32; 8]; 2];
    let rows = p.lo.as_chunks::<8>().0.iter().zip(p.hi.as_chunks::<8>().0);
    let frames = frames[0].as_chunks::<8>().0.iter().zip(frames[1].as_chunks::<8>().0);
    for ((lo, hi), (l, r)) in rows.zip(frames) {
        for i in 0..8 {
            let k = lo[i] + (hi[i] - lo[i]) * p.w;
            acc[0][i] += l[i] * k;
            acc[1][i] += r[i] * k;
        }
    }
    acc.map(|a| f64::from(a.iter().sum::<f32>()))
}

/// Both channels at `pos`, read at `speed` frames per sample; silence outside.
#[inline]
pub fn read(src: [&[f32]; 2], pos: f64, speed: f64) -> [f64; 2] {
    if let Some(i) = exact(pos, speed) {
        let get = |c: &[f32]| usize::try_from(i).ok().and_then(|i| c.get(i)).copied().unwrap_or(0.0);
        return src.map(|c| f64::from(get(c)));
    }
    let p = place(pos, speed);
    let inside = usize::try_from(p.first).ok().map(|f| f..f + p.lo.len());
    if let Some((l, r)) = inside.and_then(|i| Some((src[0].get(i.clone())?, src[1].get(i)?))) {
        return sum(&p, [l, r]);
    }
    gather(&p, src, |i| i)
}

/// The same in a sound whose frames are in another order: `frame` tells which one is there.
pub fn read_by(src: [&[f32]; 2], pos: f64, speed: f64, frame: impl Fn(i64) -> i64) -> [f64; 2] {
    if let Some(i) = exact(pos, speed) {
        return read(src, frame(i) as f64, 1.0);
    }
    gather(&place(pos, speed), src, frame)
}

fn gather(p: &Place<'_>, src: [&[f32]; 2], frame: impl Fn(i64) -> i64) -> [f64; 2] {
    let mut buf = [[0.0f32; MAX_TAPS]; 2];
    let n = p.lo.len();
    for t in 0..n {
        let i = usize::try_from(frame(p.first + t as i64)).unwrap_or(usize::MAX);
        for (b, c) in buf.iter_mut().zip(src) {
            b[t] = c.get(i).copied().unwrap_or(0.0);
        }
    }
    sum(p, [&buf[0][..n], &buf[1][..n]])
}

/// Frames that a reading place looks at on each side.
pub fn reach(speed: f64) -> f64 {
    TAPS as f64 / 2.0 * speed.abs().clamp(1.0, (1 << OCTAVES) as f64) * 1.1 + 8.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (std::f64::consts::TAU * freq * i as f64).sin() as f32).collect()
    }

    #[test]
    fn it_reads_clean_and_does_not_alias() {
        // 8 kHz at 48 kHz, at several speeds that keep it in the band.
        for speed in [0.5, 0.7315, 1.3, 1.9] {
            let f = 8_000.0 / 48_000.0;
            let d = tone(f, 8_000);
            let worst = (0..2_000).map(|i| {
                let pos = 500.0 + f64::from(i) * speed;
                (read([&d, &d], pos, speed)[0] - (std::f64::consts::TAU * f * pos).sin()).abs()
            });
            let db = 20.0 * worst.fold(0.0, f64::max).log10();
            assert!(db < -65.0, "{speed}: {db:.1} dB");
        }
        // 20 kHz twice as fast would fold to 8 kHz.
        let d = tone(20_000.0 / 48_000.0, 8_000);
        let worst = (0..2_000).map(|i| read([&d, &d], 500.0 + f64::from(i) * 2.0, 2.0)[0].abs()).fold(0.0, f64::max);
        assert!(20.0 * worst.log10() < -70.0, "{:.1} dB", 20.0 * worst.log10());
        // At its own speed, the file itself.
        assert_eq!(read([&d, &d], 77.0, 1.0)[0] as f32, d[77]);
    }
}
