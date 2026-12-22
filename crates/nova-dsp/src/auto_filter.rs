//! A filter that an oscillator and the level of the sound can move.

use nova_core::native::QUARTERS;
use nova_core::native::filter::*;

use crate::effect::{Context, Effect, Glide, follow, gain, pole, soft_clip};
use crate::filter::{Shape, Svf};
use crate::lfo::{Clock, wave};

/// Octaves that the oscillator and the follower cover at most.
const LFO_OCTAVES: f64 = 4.0;
const ENV_OCTAVES: f64 = 8.0;

/// One stage of a kind: low, high, band, notch, or what lies between them (`morph`, in percent).
pub fn shape(kind: usize, freq: f64, q: f64, morph: f64, rate: f64) -> Shape {
    match kind {
        0 => Shape::low_pass(freq, q, rate),
        1 => Shape::high_pass(freq, q, rate),
        2 => Shape::band_pass(freq, q, rate),
        3 => Shape::notch(freq, q, rate),
        _ => {
            // Low, band, high, notch, and low again.
            let all = [Shape::low_pass, Shape::band_pass, Shape::high_pass, Shape::notch, Shape::low_pass];
            let at = morph / 100.0 * 4.0;
            let k = (at as usize).min(3);
            let (a, b, t) = (all[k](freq, q, rate), all[k + 1](freq, q, rate), at - k as f64);
            Shape { m: [0, 1, 2].map(|i| a.m[i] + (b.m[i] - a.m[i]) * t), ..a }
        }
    }
}

/// Resonances of both stages, from one in percent.
pub fn resonances(res: f64, two: bool) -> [f64; 2] {
    let more = 24f64.powf(res / 100.0);
    if two { [0.541_2, 1.306_6 * more] } else { [0.5f64.sqrt() * more, 1.0] }
}

/// The filter at a frequency, one stage or two.
pub fn shapes(v: &[f64], freq: f64, morph: f64, rate: f64) -> ([Shape; 2], usize) {
    let n = if v[SLOPE] > 0.5 { 2 } else { 1 };
    let make = |q: f64| shape(v[KIND] as usize, freq, q, morph, rate);
    let q = resonances(v[RES], v[SLOPE] > 0.5);
    ([make(q[0]), make(q[1])], n)
}

pub fn response(v: &[f64], freq: f64, rate: f64) -> f64 {
    let (s, n) = shapes(v, v[FREQ], v[MORPH], rate);
    s[..n].iter().map(|s| 20.0 * s.response(freq, rate).max(1e-9).log10()).sum()
}

#[derive(Debug)]
pub struct AutoFilter {
    v: Vec<f64>,
    /// Left and right: the oscillator can move them apart.
    stages: [[Svf; 2]; 2],
    clocks: [Clock; 2],
    level: f64,
    drive: Glide,
    out: Glide,
    mix: Glide,
    octaves: [f64; 2],
    morph: f64,
}

impl AutoFilter {
    pub fn new(v: &[f64]) -> AutoFilter {
        AutoFilter {
            v: v.to_vec(),
            stages: Default::default(),
            clocks: Default::default(),
            level: 0.0,
            drive: Glide::default(),
            out: Glide::default(),
            mix: Glide::default(),
            octaves: [0.0; 2],
            morph: v[MORPH],
        }
    }
}

impl Effect for AutoFilter {
    fn set(&mut self, v: &[f64], _: &Context<'_>) {
        self.v.copy_from_slice(v);
        self.drive.aim(gain(v[DRIVE]));
        self.out.aim(gain(v[OUTPUT]));
        self.mix.aim(v[MIX] / 100.0);
    }

    fn run(&mut self, io: [&mut [f32]; 2], cx: &Context<'_>) {
        let n = io[0].len();
        // It crosses every kind on its way: slowly enough.
        self.morph += (self.v[MORPH] - self.morph) * pole(0.01, cx.rate / n as f64);
        let v = &self.v;
        // Where the oscillators are, a little apart when they spin.
        let synced = v[LFO_SYNC] > 0.5;
        let quarters = synced.then(|| QUARTERS[v[LFO_DIVISION] as usize]);
        let spin = v[LFO_STEREO] > 0.5;
        let apart = if spin { v[LFO_SPIN] / 200.0 } else { 0.0 };
        let offset = if synced { v[LFO_OFFSET] / 360.0 } else { 0.0 };
        let (up, down) = (pole(v[ENV_ATTACK] / 1_000.0, cx.rate), pole(v[ENV_RELEASE] / 1_000.0, cx.rate));
        for i in 0..n {
            let key = cx.side.map_or([io[0][i], io[1][i]], |s| [s[0][i], s[1][i]]);
            follow(&mut self.level, f64::from(key[0].abs().max(key[1].abs())), up, down);
        }
        let env = v[ENV_AMOUNT] / 100.0 * self.level.min(1.0) * ENV_OCTAVES;
        for c in 0..2 {
            let sign = [-1.0, 1.0][c];
            let quarters = quarters.map(|q| q / (1.0 + sign * apart));
            let at = self.clocks[c].run(n, v[LFO_RATE] * (1.0 + sign * apart), quarters, cx);
            let phase = if spin { 0.0 } else { v[LFO_PHASE] / 360.0 * c as f64 };
            let lfo = wave(v[LFO_SHAPE] as usize, at + phase + offset) * v[LFO_AMOUNT] / 100.0 * LFO_OCTAVES;
            // A square wave slides over a few milliseconds.
            let part = pole(0.002, cx.rate / n as f64);
            self.octaves[c] += (lfo + env - self.octaves[c]) * part;
            let freq = (v[FREQ] * self.octaves[c].exp2()).clamp(10.0, 22_000.0);
            let (shapes, _) = shapes(v, freq, self.morph, cx.rate);
            self.stages[c].iter_mut().zip(shapes).for_each(|(f, s)| f.set(s));
        }
        let (two, saturated, clips) = (v[SLOPE] > 0.5, v[CIRCUIT] > 0.5, v[SOFT_CLIP] > 0.5);
        let [l, r] = io;
        for (l, r) in l.iter_mut().zip(r) {
            let (drive, out, mix) = (self.drive.step(), self.out.step(), self.mix.step());
            for (c, x) in [l, r].into_iter().enumerate() {
                let dry = f64::from(*x);
                let mut y = [dry * drive; 2];
                if saturated {
                    y = [y[0].tanh(); 2];
                }
                let [a, b] = &mut self.stages[c];
                let next = if saturated { Svf::next_saturated } else { Svf::next };
                y = next(a, y);
                let y2 = next(b, y);
                let mut y = if two { y2[0] } else { y[0] };
                if clips {
                    y = soft_clip(y);
                }
                *x = (dry + (y * out - dry) * mix) as f32;
            }
        }
    }
}
