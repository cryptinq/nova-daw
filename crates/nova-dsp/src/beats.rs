//! Tempo and beats of a file, from how its spectrum rises. Slow: not for the audio thread.

use crate::analysis::Rises;

/// Tempos given to a file, in BPM.
pub const SLOWEST: f64 = 60.0;
pub const FASTEST: f64 = 200.0;
/// Bars that a loop may last.
pub const LOOP_BARS: [u32; 5] = [1, 2, 4, 8, 16];
/// Tempo where people tap most. This and the weights below are those that found the most tempos
/// of 800 synthetic loops, and as many (97 %) of 800 others.
const USUAL_LOOP: f64 = 90.0;
/// The same for longer files, whose beats are not known to start with them. Of 128
/// synthetic songs, 84 % get their tempo and most others its double or its half.
const USUAL_SONG: f64 = 100.0;

/// How much starts at each hop: the low end and the whole spectrum count the same.
#[derive(Debug, Clone)]
pub struct Accents {
    v: Vec<f32>,
    low: Vec<f32>,
    /// Hops per second.
    per_second: f64,
    hop: f64,
}

impl Accents {
    pub fn new(r: &Rises, rate: u32) -> Accents {
        let scaled = |x: &[f32]| {
            let mean = x.iter().sum::<f32>() / x.len().max(1) as f32;
            x.iter().map(|v| v / mean.max(1e-6)).collect::<Vec<_>>()
        };
        let low = scaled(&r.low);
        let v = scaled(&r.all).iter().zip(&low).map(|(a, b)| a + b).collect();
        let hop = r.hop.max(1) as f64;
        Accents { v, low, per_second: f64::from(rate) / hop, hop }
    }

    /// Strongest accent within 25 ms of a time in hops.
    fn near(&self, at: f64) -> f32 {
        let reach = 0.025 * self.per_second;
        highest(&self.v, at, reach)
    }

    /// Mean accent every `step` hops from `from`.
    fn mean(&self, from: f64, step: f64) -> f64 {
        let n = ((self.v.len() as f64 - 1.0 - from) / step).ceil().max(1.0) as usize;
        (0..n).map(|i| f64::from(self.near(from + i as f64 * step))).sum::<f64>() / n as f64
    }

    /// How much the accents look like those `later` hops after, from 0 to 1.
    fn again(&self, later: f64) -> f64 {
        let mean = self.v.iter().sum::<f32>() / self.v.len().max(1) as f32;
        let all: f32 = self.v.iter().map(|a| (a - mean) * (a - mean)).sum();
        let lag = later.round() as usize;
        let same = (lag.saturating_sub(1)..=lag + 1).map(|lag| {
            let after = self.v.get(lag..).unwrap_or_default();
            let sum: f32 = self.v.iter().zip(after).map(|(a, b)| (a - mean) * (b - mean)).sum();
            // Fewer hops are compared when the lag is long.
            sum * self.v.len() as f32 / after.len().max(1) as f32
        });
        f64::from(same.fold(0.0, f32::max) / all.max(1e-6)).min(1.0)
    }

    /// How much a grid of beats every `step` hops from `from` explains: strong beats, weaker
    /// halves.
    fn fits(&self, from: f64, step: f64) -> f64 {
        let on = self.mean(from, step);
        let half = self.mean(from + step * 0.5, step);
        on - 0.8 * half
    }
}

fn highest(v: &[f32], at: f64, reach: f64) -> f32 {
    let (a, b) = ((at - reach).round().max(0.0) as usize, (at + reach).round().max(0.0) as usize + 1);
    v.get(a.min(v.len())..b.min(v.len())).unwrap_or_default().iter().copied().fold(0.0, f32::max)
}

/// How likely people are to tap this tempo when `usual` is the most common, from 0 to 1.
fn likely(bpm: f64, usual: f64) -> f64 {
    let octaves = (bpm / usual).log2();
    (-octaves * octaves * 2.0f64.ln() / (0.75 * 0.75)).exp()
}

/// Bars and tempo of a file that is a whole number of bars, each of `quarters` quarter notes.
pub fn loop_bars(a: &Accents, seconds: f64, quarters: f64, song: f64) -> Option<(u32, f64)> {
    let all = LOOP_BARS.iter().filter_map(|&bars| {
        let bpm = f64::from(bars) * quarters * 60.0 / seconds;
        if !(SLOWEST..=FASTEST).contains(&bpm) {
            return None;
        }
        let near = (-(bpm / song).log2().abs() * 0.1).exp();
        Some((bars, bpm, a.fits(0.0, 60.0 / bpm * a.per_second) * likely(bpm, USUAL_LOOP) * near))
    });
    all.max_by(|x, y| x.2.total_cmp(&y.2)).map(|(bars, bpm, _)| (bars, bpm))
}

/// Whether a short file sounds like a loop: enough of it, on the sixteenths or the triplets of
/// this tempo. `starts` are where its sounds start, in seconds.
pub fn is_loop(starts: &[f64], bpm: f64) -> bool {
    let beat = 60.0 / bpm;
    let on = |t: f64, parts: f64| {
        let x = t / beat * parts;
        (x - x.round()).abs() * beat / parts < 0.02
    };
    let share = |parts: f64| starts.iter().filter(|t| on(**t, parts)).count() as f64 / starts.len().max(1) as f64;
    starts.len() >= 4 && share(4.0).max(share(3.0)) >= 0.7
}

/// Seconds of a file looked at in one go to find its tempo.
const LOOK: f64 = 12.0;

/// Tempo of a part of a file, in hops. When it changes, the most common one.
pub fn tempo(a: &Accents, from: f64, to: f64) -> Option<f64> {
    let to = to.min(a.v.len() as f64);
    let look = LOOK * a.per_second;
    let steps = ((FASTEST / SLOWEST).ln() / 0.004) as usize;
    let bpm = |i: usize| SLOWEST * (i as f64 * 0.004).exp();
    let mut scores = vec![0.0f64; steps];
    // A long file is looked at in some thirty places.
    let stride = (look / 2.0).max((to - from) / 30.0);
    let mut at = from;
    while at + 2.0 * a.per_second < to {
        let cut = |v: &[f32]| v[at.max(0.0) as usize..(at + look).min(to) as usize].to_vec();
        let part = Accents { v: cut(&a.v), low: Vec::new(), ..*a };
        for (i, s) in scores.iter_mut().enumerate() {
            let step = 60.0 / bpm(i) * a.per_second;
            let phases = 24;
            let best = (0..phases).map(|k| {
                let from = step * f64::from(k) / f64::from(phases);
                // Strong thirds: the beat is really two thirds of this one.
                let thirds = part.mean(from + step / 3.0, step) + part.mean(from + step * 2.0 / 3.0, step);
                part.fits(from, step) - 0.3 * thirds
            });
            // What is played comes back after four beats, or two bars of three.
            let again = part.again(step * 4.0).max(part.again(step * 6.0));
            *s += best.fold(0.0, f64::max) * likely(bpm(i), USUAL_SONG) * (0.02 + again.powi(4));
        }
        at += stride;
    }
    // Neighbours share what a tempo that moves a little gives.
    let around = |i: usize| scores[i.saturating_sub(2)..(i + 3).min(steps)].iter().sum::<f64>();
    let best = (0..steps).max_by(|&i, &j| around(i).total_cmp(&around(j)))?;
    (scores[best] > 0.0).then(|| bpm(best))
}

/// Times of the beats, in hops, near this tempo: those that together fall on the most accents
/// while staying even.
fn beats(a: &Accents, from: f64, bpm: f64) -> Vec<f64> {
    let start = from.max(0.0) as usize;
    let v = a.v.get(start..).unwrap_or_default();
    let step = 60.0 / bpm * a.per_second;
    let (near, far) = ((step * 0.6) as usize, (step * 1.6).ceil() as usize);
    let cost: Vec<f32> = (0..=far)
        .map(|d| {
            let off = (d.max(1) as f64 / step).ln();
            (off * off * 300.0) as f32
        })
        .collect();
    // Loud parts must not weigh more than how even the beats are.
    let accent = |t: usize| v[t].sqrt() * 3.0;
    let mut best = vec![0.0f32; v.len()];
    let mut from = vec![usize::MAX; v.len()];
    for t in 0..v.len() {
        let past = (near..=far).filter(|d| *d <= t).map(|d| (best[t - d] - cost[d], t - d));
        let (score, at) = past.max_by(|x, y| x.0.total_cmp(&y.0)).unwrap_or((0.0, usize::MAX));
        best[t] = accent(t) + score.max(0.0);
        if score > 0.0 {
            from[t] = at;
        }
    }
    let tail = v.len().saturating_sub(step as usize + 1);
    let Some(mut t) = (tail..v.len()).max_by(|&i, &j| best[i].total_cmp(&best[j])) else { return Vec::new() };
    let mut out = Vec::new();
    while t != usize::MAX {
        out.push((t + start) as f64);
        t = from[t];
    }
    out.reverse();
    out
}

/// Where the bars of a file start.
#[derive(Debug, Clone, PartialEq)]
pub struct Bars {
    /// Frames where a bar starts.
    pub at: Vec<f64>,
    /// Beats heard before the first one.
    pub lead: usize,
    /// The tempo, when it does not change.
    pub steady: Option<f64>,
}

/// A steady file has its sounds this close to its beats, in seconds.
const STEADY: f64 = 0.012;

/// Follows the beats of a file from the frame `from`, and gathers them in bars of `count`.
/// `transients`: where its sounds start. `bpm`: about what tempo to expect. With `first`, a bar
/// starts at `from`.
pub fn bars(a: &Accents, transients: &[i64], count: usize, from: f64, bpm: f64, first: bool) -> Option<Bars> {
    let rate = a.per_second * a.hop;
    let near = 0.035 * rate;
    // The hops only tell the beats within a few milliseconds: the sounds tell the rest.
    let mut found: Vec<(f64, bool)> = beats(a, from / a.hop, bpm)
        .into_iter()
        .map(|b| {
            let at = b * a.hop;
            let i = transients.partition_point(|t| (*t as f64) < at);
            let close = [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|i| transients.get(i));
            let close = close.map(|t| *t as f64).min_by(|x, y| (x - at).abs().total_cmp(&(y - at).abs()));
            close.filter(|t| (t - at).abs() < near).map_or((at, false), |t| (t, true))
        })
        .collect();
    // Before the first sound and after the last one, beats are only guessed.
    // And where the file is cut off, the spectrum rises as when a sound starts.
    let end = a.v.len() as f64 * a.hop - 0.06 * rate;
    found.truncate(found.iter().rposition(|b| b.1 && b.0 < end).map_or(0, |i| i + 1));
    if !first {
        found.drain(..found.iter().position(|b| b.1).unwrap_or(0));
    }
    // With nothing after it to tell, the last beat may have caught a stray sound.
    if let Some((last, rest)) = found.split_last().filter(|(_, rest)| rest.len() >= 8) {
        let some: Vec<(f64, f64)> = rest[rest.len() - 8..].iter().zip(0..).map(|(b, i)| (f64::from(i), b.0)).collect();
        if line(&some, 0.03 * rate).is_some_and(|l| (l.0 + l.1 * 8.0 - last.0).abs() > 2.0 * STEADY * rate) {
            found.pop();
        }
    }
    let (count, n) = (count.max(1), found.len());
    if n < count + 1 {
        return None;
    }
    let sure: Vec<(f64, f64)> = found.iter().enumerate().filter(|(_, b)| b.1).map(|(i, b)| (i as f64, b.0)).collect();
    let whole = line(&sure, STEADY * rate).filter(|l| {
        let ok = sure.iter().filter(|(i, t)| (l.0 + l.1 * i - t).abs() < STEADY * rate).count();
        sure.len() >= n / 3 && ok * 10 >= sure.len() * 8
    });
    let steady = whole.map(|(_, step)| {
        let bpm = 60.0 * rate / step;
        // Music made on a grid has a whole tempo: over the file, the difference is not heard.
        let round = bpm.round();
        if (60.0 * rate / round - step).abs() * n as f64 <= 0.008 * rate { round } else { bpm }
    });
    let place = |i: f64| -> f64 {
        if let (Some(l), Some(bpm)) = (whole, steady) {
            let middle = (n / 2) as f64;
            return l.0 + l.1 * middle + (i - middle) * 60.0 * rate / bpm;
        }
        // The line through the nearest beats.
        let (lo, hi) = ((i - 4.0).max(0.0) as usize, ((i + 5.0).max(0.0) as usize).min(n));
        let lo = lo.min(hi.saturating_sub(5));
        let some: Vec<(f64, f64)> = (lo..hi).map(|k| (k as f64, found[k].0)).collect();
        line(&some, 0.03 * rate).map_or(found[(i.max(0.0) as usize).min(n - 1)].0, |l| l.0 + l.1 * i)
    };
    let phase = if first {
        0
    } else {
        // The first beat of a bar has the most low end, and most files start on one.
        let weight = |k: usize| {
            let all: Vec<f64> = (k..n)
                .step_by(count)
                .map(|i| {
                    let at = place(i as f64) / a.hop;
                    f64::from(highest(&a.low, at, 0.025 * a.per_second)) - 0.3 * f64::from(a.near(at))
                })
                .collect();
            all.iter().sum::<f64>() / all.len().max(1) as f64 * if k == 0 { 1.25 } else { 1.0 }
        };
        (0..count).max_by(|&i, &j| weight(i).total_cmp(&weight(j)).then(j.cmp(&i))).unwrap_or(0)
    };
    let mut at: Vec<f64> = (phase..n).step_by(count).map(|i| place(i as f64)).collect();
    if first && let Some(b) = at.first_mut() {
        *b = from;
    }
    at.dedup_by(|b, a| *b <= *a + 1.0);
    (at.len() >= 2).then_some(Bars { at, lead: phase, steady })
}

/// Line (at 0, slope) through points, leaving out those further than `far` from the others.
fn line(points: &[(f64, f64)], far: f64) -> Option<(f64, f64)> {
    let fit = |points: &[(f64, f64)]| {
        let n = points.len() as f64;
        let (mx, my) = (points.iter().map(|p| p.0).sum::<f64>() / n, points.iter().map(|p| p.1).sum::<f64>() / n);
        let (mut up, mut down) = (0.0, 0.0);
        for (x, y) in points {
            up += (x - mx) * (y - my);
            down += (x - mx) * (x - mx);
        }
        (down > 0.0).then(|| (my - up / down * mx, up / down))
    };
    let mut kept = points.to_vec();
    let mut l = fit(&kept)?;
    for _ in 0..8 {
        let mut off: Vec<f64> = points.iter().map(|(x, y)| (l.0 + l.1 * x - y).abs()).collect();
        let all = off.clone();
        off.sort_unstable_by(f64::total_cmp);
        let limit = (off[off.len() / 2] * 2.5).max(far * 0.5);
        let next: Vec<(f64, f64)> = points.iter().zip(&all).filter(|(_, o)| **o <= limit).map(|(p, _)| *p).collect();
        if next.len() == kept.len() || next.len() < 2 {
            break;
        }
        kept = next;
        l = fit(&kept)?;
    }
    Some(l)
}
