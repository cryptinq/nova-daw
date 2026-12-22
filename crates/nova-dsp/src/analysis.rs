//! What a file is made of: where its sounds start, and its pitch over time. Slow: not for the
//! audio thread.

use realfft::RealFftPlanner;

use crate::beats::{self, Accents};
use crate::grains::Pitch;

/// Everything known about a file, in its own frames.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Analysis {
    /// Where its sounds start, in order.
    pub transients: Vec<i64>,
    pub pitch: Pitch,
    pub rises: Rises,
    /// Tempo of a long file, in BPM; 0 when it has none.
    pub tempo: f64,
}

/// Files longer than this are not taken for loops, in seconds.
pub const LONG: f64 = 30.0;

/// Changes with what is computed: older files are computed again.
const VERSION: u64 = 2;

impl Analysis {
    pub fn build(channels: &[Vec<f32>], rate: u32) -> Analysis {
        let x = mono(channels);
        let rises = rises(&x, rate);
        let long = x.len() as f64 > LONG * f64::from(rate);
        let tempo = if long { beats::tempo(&Accents::new(&rises, rate), 0.0, f64::MAX) } else { None };
        let transients = pick(&x, rate, &rises);
        Analysis { transients, pitch: pitch(channels, rate), rises, tempo: tempo.unwrap_or(0.0) }
    }

    /// Form for the analysis cache, little-endian.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&(self.transients.len() as u64).to_le_bytes());
        self.transients.iter().for_each(|t| out.extend_from_slice(&t.to_le_bytes()));
        out.extend_from_slice(&self.pitch.hop.to_le_bytes());
        out.extend_from_slice(&(self.pitch.periods.len() as u64).to_le_bytes());
        self.pitch.periods.iter().for_each(|p| out.extend_from_slice(&p.to_le_bytes()));
        out.extend_from_slice(&self.tempo.to_le_bytes());
        out.extend_from_slice(&(self.rises.hop as u64).to_le_bytes());
        out.extend_from_slice(&(self.rises.all.len() as u64).to_le_bytes());
        for (a, b) in self.rises.all.iter().zip(&self.rises.low) {
            out.extend_from_slice(&a.to_le_bytes());
            out.extend_from_slice(&b.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(b: &[u8]) -> Option<Analysis> {
        let mut words = b.as_chunks::<8>().0.iter().copied();
        let mut next = || words.next();
        if u64::from_le_bytes(next()?) != VERSION {
            return None;
        }
        // A damaged length must not allocate more than the file holds.
        let most = b.len() as u64 / 8;
        let n = u64::from_le_bytes(next()?).min(most);
        let transients = (0..n).map(|_| next().map(i64::from_le_bytes)).collect::<Option<_>>()?;
        let hop = f64::from_le_bytes(next()?);
        let n = u64::from_le_bytes(next()?).min(most);
        let periods = (0..n).map(|_| next().map(f64::from_le_bytes)).collect::<Option<Vec<_>>>()?;
        let tempo = f64::from_le_bytes(next()?);
        let mut rises = Rises { hop: u64::from_le_bytes(next()?) as usize, ..Default::default() };
        for _ in 0..u64::from_le_bytes(next()?).min(most) {
            let [a, b, c, d, e, f, g, h] = next()?;
            rises.all.push(f32::from_le_bytes([a, b, c, d]));
            rises.low.push(f32::from_le_bytes([e, f, g, h]));
        }
        Some(Analysis { transients, pitch: Pitch { hop, periods: periods.into() }, rises, tempo })
    }
}

/// Two sounds that start closer than this are one.
const APART: f64 = 0.03;

pub fn mono(channels: &[Vec<f32>]) -> Vec<f32> {
    match channels {
        [] => Vec::new(),
        [one] => one.clone(),
        [l, r, ..] => l.iter().zip(r).map(|(a, b)| (a + b) * 0.5).collect(),
    }
}

/// How much the spectrum rises, and how often it is measured.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rises {
    /// Frames between two values.
    pub hop: usize,
    /// Over the whole spectrum, and under 120 Hz.
    pub all: Vec<f32>,
    pub low: Vec<f32>,
}

/// Window of the spectra.
fn window_len(rate: u32) -> usize {
    ((f64::from(rate) * 0.02) as usize).next_power_of_two().max(64)
}

/// Rise of the spectrum around each hop. The first value is centred on the first frame.
pub fn rises(x: &[f32], rate: u32) -> Rises {
    let size = window_len(rate);
    let hop = size / 4;
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
    let window: Vec<f32> =
        (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / size as f32).cos()).collect();
    let (mut buf, mut bins, mut scratch) = (fft.make_input_vec(), fft.make_output_vec(), fft.make_scratch_vec());
    let bands = bins.len();
    let low = (120.0 * size as f64 / f64::from(rate)).ceil() as usize + 1;
    // The last three spectra: a sound rises over two hops.
    let mut past = vec![vec![0.0f32; bands]; 3];
    let mut out = Rises { hop, ..Default::default() };
    for t in 0..x.len().div_ceil(hop) + 1 {
        let first = (t * hop) as i64 - (size / 2) as i64;
        for (i, (b, w)) in buf.iter_mut().zip(&window).enumerate() {
            *b = usize::try_from(first + i as i64).ok().and_then(|i| x.get(i)).copied().unwrap_or(0.0) * w;
        }
        if fft.process_with_scratch(&mut buf, &mut bins, &mut scratch).is_err() {
            break;
        }
        let scale = 4.0 / size as f32;
        past.rotate_right(1);
        for (m, b) in past[0].iter_mut().zip(&bins) {
            *m = (1.0 + 300.0 * b.norm() * scale).ln();
        }
        let (now, before) = (&past[0], &past[2]);
        // Against the neighbours too: a pitch that slides does not start.
        let rise = |k: usize| {
            let (a, b) = (k.saturating_sub(1), (k + 2).min(bands));
            (now[k] - before[a..b].iter().copied().fold(0.0, f32::max)).max(0.0)
        };
        let deep: f32 = (0..low.min(bands)).map(rise).sum();
        let rest: f32 = (low.min(bands)..bands).map(rise).sum();
        out.low.push(deep);
        out.all.push(deep + rest);
    }
    out
}

/// Frames where sounds start, in order.
pub fn transients(channels: &[Vec<f32>], rate: u32) -> Vec<i64> {
    let x = mono(channels);
    let r = rises(&x, rate);
    pick(&x, rate, &r)
}

fn pick(x: &[f32], rate: u32, r: &Rises) -> Vec<i64> {
    let v = &r.all;
    let mut sorted = v.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let top = sorted.get(sorted.len() * 98 / 100).copied().unwrap_or(0.0);
    // Digital silence with a trace of noise has no sounds.
    let least = (top * 0.12).max(1.0);
    let near = (APART * f64::from(rate) / r.hop as f64).ceil() as usize;
    let wide = near * 4;
    let mut out: Vec<i64> = Vec::new();
    // Where the file is cut off, the spectrum rises too.
    let last = x.len().saturating_sub(window_len(rate) / 2) / r.hop;
    for t in 0..last.min(v.len()) {
        let around = &v[t.saturating_sub(near)..(t + near + 1).min(v.len())];
        if v[t] < around.iter().copied().fold(0.0, f32::max) || v[t] < least {
            continue;
        }
        let local = &v[t.saturating_sub(wide)..(t + wide + 1).min(v.len())];
        let mean = local.iter().sum::<f32>() / local.len() as f32;
        if v[t] < mean * 1.6 {
            continue;
        }
        let at = attack(x, rate, (t * r.hop) as i64);
        if out.last().is_none_or(|&l| (at - l) as f64 > APART * f64::from(rate)) {
            out.push(at);
        }
    }
    out
}

/// First frame of the sound that starts around `at`.
fn attack(x: &[f32], rate: u32, at: i64) -> i64 {
    let ms = f64::from(rate) / 1_000.0;
    // Low notes go on under what starts: only quick changes count.
    let edge = |i: i64| {
        let get = |i: i64| usize::try_from(i).ok().and_then(|i| x.get(i)).copied().unwrap_or(0.0);
        (get(i) - 0.95 * get(i - 1)).abs()
    };
    let (before, after) = ((4.0 * ms) as i64, (2.0 * ms) as i64);
    let reach = window_len(rate) as i64 * 3 / 4;
    let (a, b) = ((at - reach).max(0), (at + reach).min(x.len() as i64));
    if a >= b {
        return at.clamp(0, x.len() as i64);
    }
    // Energies up to each frame, for windows of any place.
    let base = a - before - 1;
    let mut sums = vec![0.0f64];
    for i in base + 1..b + after + 1 {
        let e = edge(i);
        sums.push(sums[sums.len() - 1] + f64::from(e * e));
    }
    let energy = |from: i64, to: i64| sums[(to - base - 1) as usize] - sums[(from - base - 1) as usize];
    let loud = (a..b).map(|i| energy(i, i + after)).fold(0.0, f64::max) / after as f64;
    let rise = |i: i64| {
        let (old, new) = (energy(i - before, i) / before as f64, energy(i, i + after) / after as f64);
        // A big rise out of silence into almost nothing does not count.
        (new + loud * 1e-4) / (old + loud * 1e-3) * (new / loud).min(1.0).sqrt()
    };
    if loud <= 0.0 {
        return at;
    }
    let best = (a..b).max_by(|&i, &j| rise(i).total_cmp(&rise(j))).unwrap_or(at);
    // From there, the first frame that stands out of what precedes.
    let old = (best - before..best).map(edge).fold(0.0, f32::max);
    let peak = (best..best + after).map(edge).fold(0.0, f32::max);
    let limit = (old * 1.5).max(peak * 0.1);
    (best..best + after).find(|&i| edge(i) > limit).unwrap_or(best)
}

/// Pitches followed, in hertz.
const LOWEST: f64 = 50.0;
const HIGHEST: f64 = 1_000.0;
/// Period taken where nothing has a pitch.
const NO_PITCH: f64 = 200.0;

/// Pitch of a single voice, over the whole file.
pub fn pitch(channels: &[Vec<f32>], rate: u32) -> Pitch {
    let x = mono(channels);
    let by = (f64::from(rate) / 8_000.0).floor().max(1.0) as usize;
    let low: Vec<f32> = x.chunks(by).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let rate = f64::from(rate) / by as f64;
    let hop = (rate * 0.01) as usize;
    let (short, long) = ((rate / HIGHEST) as usize, (rate / LOWEST) as usize);
    let size = long * 2;
    let mut found: Vec<Option<f64>> = Vec::with_capacity(low.len() / hop + 1);
    let mut clear = vec![0.0f32; long + 2];
    for t in 0..low.len().div_ceil(hop) {
        let first = (t * hop).saturating_sub(size);
        let w = &low[first..(first + 2 * size).min(low.len())];
        let loud = w.iter().map(|v| v * v).sum::<f32>() / w.len().max(1) as f32;
        if w.len() < size || loud < 1e-7 {
            found.push(None);
            continue;
        }
        for (lag, c) in clear.iter_mut().enumerate().skip(short.max(2) - 1) {
            let (a, b) = (&w[..w.len() - lag], &w[lag..]);
            let (mut same, mut both) = (0.0f32, 1e-12f32);
            for (a, b) in a.iter().zip(b) {
                same += a * b;
                both += a * a + b * b;
            }
            *c = 2.0 * same / both;
        }
        let lags = short.max(2)..=long;
        let peak = |l: usize| clear[l] > clear[l - 1] && clear[l] >= clear[l + 1];
        let best = lags.clone().filter(|&l| peak(l)).map(|l| clear[l]).fold(0.0, f32::max);
        let lag = lags.into_iter().find(|&l| peak(l) && clear[l] >= best * 0.92).filter(|_| best > 0.6);
        found.push(lag.map(|l| {
            let (a, b, c) = (f64::from(clear[l - 1]), f64::from(clear[l]), f64::from(clear[l + 1]));
            let bend = a - 2.0 * b + c;
            l as f64 + if bend < 0.0 { 0.5 * (a - c) / bend } else { 0.0 }
        }));
    }
    // Between two pitched parts, the pitch of the first one goes on.
    let mut last = found.iter().flatten().copied().next().unwrap_or(rate / NO_PITCH);
    let mut sum = 0.0;
    let mut periods = vec![0.0];
    for f in found {
        last = f.unwrap_or(last);
        sum += hop as f64 / last;
        periods.push(sum);
    }
    Pitch { hop: (hop * by) as f64, periods: periods.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drum loop: decaying noise and tones at known frames.
    fn drums(rate: u32, starts: &[i64]) -> Vec<f32> {
        let mut x = vec![0.0f32; (starts[starts.len() - 1] + i64::from(rate) / 2) as usize];
        let mut seed = 1u32;
        for (k, &s) in starts.iter().enumerate() {
            for i in 0..(rate as usize / 5) {
                let t = i as f32 / rate as f32;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
                let v = match k % 3 {
                    0 => {
                        (std::f32::consts::TAU * (60.0 * t + 4.0 * (1.0 - (-t * 40.0).exp()))).cos() * (-t * 20.0).exp()
                    }
                    1 => noise * 0.6 * (-t * 25.0).exp(),
                    _ => noise * 0.25 * (-t * 60.0).exp(),
                };
                x[s as usize + i] += v * 0.7;
            }
        }
        x
    }

    #[test]
    fn transients_are_found_to_the_millisecond() {
        for rate in [44_100, 48_000, 96_000] {
            let step = f64::from(rate) * 0.125;
            let starts: Vec<i64> = (0..32).map(|i| (i as f64 * step).round() as i64 + 777).collect();
            let found = transients(&[drums(rate, &starts)], rate);
            assert_eq!(found.len(), starts.len(), "{rate}: {found:?}");
            for (f, s) in found.iter().zip(&starts) {
                assert!((f - s).abs() as f64 <= f64::from(rate) * 0.0005, "{rate}: {f} for {s}");
            }
        }
    }

    #[test]
    fn an_analysis_survives_its_file() {
        let a = Analysis::build(&[drums(48_000, &[100, 20_000, 40_000])], 48_000);
        let bytes = a.to_bytes();
        assert_eq!(Analysis::from_bytes(&bytes), Some(a));
        for n in [0, 7, 16, 30, bytes.len() - 8] {
            assert_eq!(Analysis::from_bytes(&bytes[..n]), None, "{n} bytes");
        }
    }

    #[test]
    fn a_steady_note_starts_once_and_silence_never() {
        let note: Vec<f32> =
            (0..96_000).map(|i| if i < 4_800 { 0.0 } else { (i as f32 * 0.0288).sin() * 0.5 }).collect();
        assert_eq!(transients(&[note], 48_000).len(), 1);
        assert!(transients(&[vec![0.0; 48_000]], 48_000).is_empty());
        assert!(transients(&[vec![]], 48_000).is_empty());
    }

    #[test]
    fn the_pitch_of_a_voice_is_followed() {
        // Six harmonics that glide from 110 to 220 Hz in two seconds.
        let rate = 48_000.0f64;
        let mut phase = 0.0f64;
        let x: Vec<f32> = (0..96_000)
            .map(|i| {
                phase += 110.0 * 2f64.powf(i as f64 / 96_000.0) / rate;
                (1..=6).map(|h| ((std::f64::consts::TAU * phase * h as f64).sin() / h as f64) as f32).sum::<f32>() * 0.3
            })
            .collect();
        let p = pitch(&[x.clone(), x], 48_000);
        for s in [0.25, 1.0, 1.75f64] {
            let hz = p.at(s * rate).1 * rate;
            let due = 110.0 * 2f64.powf(s / 2.0);
            assert!((hz / due - 1.0).abs() < 0.01, "{hz} for {due}");
        }
    }
}
