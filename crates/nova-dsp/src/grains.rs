//! Warp modes Tones and Texture: overlapping grains of the file, each at its own speed. In
//! Tones, a grain is moved by less than half a period to go on in phase with the one before.
//!
//! What a sample gets only depends on its place: nothing is kept between blocks.

use std::sync::Arc;

use crate::line::{Line, Turn};
use crate::sinc::Sinc;
use crate::voice::Source;

/// Pitch of a file: how many periods went by since its start.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pitch {
    /// Frames between two entries.
    pub hop: f64,
    pub periods: Arc<[f64]>,
}

impl Pitch {
    /// Periods up to a frame, and periods per frame there.
    #[inline]
    pub fn at(&self, frame: f64) -> (f64, f64) {
        if self.periods.len() < 2 {
            return (0.0, 0.0);
        }
        let x = frame / self.hop;
        let k = (x.floor().max(0.0) as usize).min(self.periods.len() - 2);
        let (a, b) = (self.periods[k], self.periods[k + 1]);
        (a + (b - a) * (x - k as f64), (b - a) / self.hop)
    }

    /// For the same audio with `k` times as many frames.
    pub fn resampled(&self, k: f64) -> Pitch {
        Pitch { hop: self.hop * k, periods: self.periods.clone() }
    }
}

/// Phase the output must have: straight in the periods of the file between two points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Anchor {
    at: i64,
    phase: f64,
    periods: f64,
    /// Output periods for one period of the file.
    slope: f64,
}

#[derive(Debug, Clone)]
pub struct Tones {
    pitch: Pitch,
    anchors: Arc<[Anchor]>,
}

impl Tones {
    /// `path`: the frame due at each sample.
    pub fn new(pitch: Pitch, path: &Line, turn: &Turn) -> Tones {
        let mut cuts: Vec<i64> = path.points().iter().map(|p| p.0).collect();
        if let Turn::Moving(l) = turn {
            let (a, b) = (cuts[0], cuts[cuts.len() - 1]);
            cuts.extend(l.points().iter().map(|p| p.0).filter(|&i| i > a && i < b));
            cuts.sort_unstable();
        }
        cuts.dedup();
        let mut anchors = Vec::with_capacity(cuts.len());
        let (mut near, mut turned) = (1, 1);
        let mut phase = None;
        for w in cuts.windows(2) {
            let (frame, speed) = path.at(w[0] as f64, &mut near);
            let ratio = turn.at((w[0] + w[1]) as f64 / 2.0, &mut turned).1;
            let periods = pitch.at(frame).0;
            // At first, the grains are where they are due.
            let start = *phase.get_or_insert(periods);
            let slope = ratio / speed.max(1e-9);
            anchors.push(Anchor { at: w[0], phase: start, periods, slope });
            let end = frame + speed * (w[1] - w[0]) as f64;
            phase = Some(start + slope * (pitch.at(end).0 - periods));
        }
        Tones { pitch, anchors: anchors.into() }
    }

    /// How far to move a grain due at sample `i` and frame `frame`.
    fn shift(&self, i: f64, frame: f64) -> f64 {
        let (periods, rate) = self.pitch.at(frame);
        if rate <= 0.0 {
            return 0.0;
        }
        let k = self.anchors.partition_point(|a| a.at as f64 <= i).max(1) - 1;
        let Some(a) = self.anchors.get(k) else { return 0.0 };
        let off = a.phase + a.slope * (periods - a.periods) - periods;
        (off - off.round()) / rate
    }
}

#[derive(Debug, Clone)]
pub enum Grain {
    Tones(Tones),
    /// Each grain moves at random by up to this share of its size.
    Texture(f64),
}

#[derive(Debug, Clone)]
pub struct Grains {
    pub path: Line,
    pub turn: Turn,
    /// Samples from one grain to the next: half a grain.
    pub hop: i64,
    /// Sample of the song where the clip starts: grains keep their place when a clip is split.
    pub origin: i64,
    pub kind: Grain,
}

/// From −1 to 1, always the same for one grain.
fn random(n: i64) -> f64 {
    let mut x = (n as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// One grain, ready to be read around the sample it is due.
#[derive(Clone, Copy)]
struct Placed {
    /// Frame read at sample 0 of the clip, had the grain been that long.
    zero: f64,
    ratio: f64,
}

impl Grains {
    fn place(&self, n: i64, near: &mut [usize; 2]) -> Placed {
        let i = (n * self.hop - self.origin) as f64;
        let due = self.path.at(i, &mut near[0]).0;
        let (turned, ratio) = self.turn.at(i, &mut near[1]);
        let moved = match &self.kind {
            Grain::Tones(t) => t.shift(i, due),
            Grain::Texture(flux) => random(n) * flux * self.hop as f64,
        };
        Placed { zero: due + moved - turned, ratio }
    }

    pub fn render(&self, sinc: &Sinc, src: &Source, from: i64, out: [&mut [f32]; 2]) {
        let [l, r] = out;
        let mut near = [1usize; 2];
        let mut turned = 1;
        let mut n = (from + self.origin).div_euclid(self.hop);
        let mut pair = [self.place(n, &mut near), self.place(n + 1, &mut near)];
        // Grains that play different parts of the file add in power, the same part in level.
        let apart = |p: &[Placed; 2]| ((p[1].zero - p[0].zero).abs() / 480.0).min(1.0);
        let spread = matches!(self.kind, Grain::Texture(_));
        let mut far = apart(&pair);
        for (j, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let song = from + j as i64 + self.origin;
            if song >= (n + 1) * self.hop {
                n += 1;
                pair = [pair[1], self.place(n + 1, &mut near)];
                far = apart(&pair);
            }
            let t = (song - n * self.hop) as f64 / self.hop as f64;
            let b = 0.5 - 0.5 * (std::f64::consts::PI * t).cos();
            let mut w = [1.0 - b, b];
            if spread && far > 0.0 {
                w = w.map(|w| w + (w.sqrt() - w) * far);
            }
            let x = self.turn.at((from + j as i64) as f64, &mut turned).0;
            let mut sum = (0.0f32, 0.0f32);
            for (g, w) in pair.iter().zip(w) {
                if w > 0.0 {
                    let v = sinc.read_stereo(src.left, src.right, g.zero + x, g.ratio);
                    sum = (sum.0 + v.0 * w as f32, sum.1 + v.1 * w as f32);
                }
            }
            (*l, *r) = sum;
        }
    }
}
