//! Two delay lines, one for each channel.

use std::f64::consts::FRAC_PI_2;

use nova_core::native::delay::*;

use crate::effect::{Change, Context, Effect, Glide, Ring, Tap, pole};
use crate::filter::{Shape, Svf};
use crate::lfo::{Clock, wave};

/// Longest delay, with its offset and what the oscillator adds.
const SECONDS: f64 = 5.0 * 1.33 * 1.3;
/// Share of the delay that the oscillator covers at most, and octaves of the filter.
const BEND: f64 = 0.25;
const OCTAVES: f64 = 3.0;

/// Length of the delay of a channel, in seconds.
pub fn seconds(v: &[f64], c: usize, bpm: f64) -> f64 {
    // The right one follows the left one, except for its offset.
    let of = if v[LINK] > 0.5 { 0 } else { c };
    if v[SYNC_L + of] > 0.5 {
        (v[STEPS_L + of] * 15.0 / bpm * (1.0 + v[OFFSET_L + c] / 100.0)).min(5.0 * 1.33)
    } else {
        v[TIME_L + of] / 1_000.0
    }
}

#[derive(Debug)]
pub struct Delay {
    v: Vec<f64>,
    ring: Ring,
    taps: [Tap; 2],
    clock: Clock,
    lfo: f64,
    bend: f64,
    cuts: [Svf; 2],
    feedback: Glide,
    filtered: Glide,
    /// Slower than the others: what they change is heard at each turn.
    frozen: f64,
    crossed: f64,
    dry: Glide,
    wet: Glide,
}

impl Delay {
    pub fn new(v: &[f64], rate: f64) -> Delay {
        Delay {
            v: v.to_vec(),
            ring: Ring::new((SECONDS * rate) as usize),
            taps: Default::default(),
            clock: Clock::default(),
            lfo: 0.0,
            bend: 1.0,
            cuts: Default::default(),
            feedback: Glide::default(),
            filtered: Glide::default(),
            frozen: v[FREEZE],
            crossed: v[PING_PONG],
            dry: Glide::default(),
            wet: Glide::default(),
        }
    }
}

impl Effect for Delay {
    fn set(&mut self, v: &[f64], _: &Context<'_>) {
        self.v.copy_from_slice(v);
        self.feedback.aim(v[FEEDBACK] / 100.0);
        self.filtered.aim(v[FILTER]);
        let m = v[MIX] / 100.0;
        let (dry, wet) =
            if v[EQUAL_POWER] > 0.5 { ((m * FRAC_PI_2).cos(), (m * FRAC_PI_2).sin()) } else { (1.0 - m, m) };
        self.dry.aim(dry);
        self.wet.aim(wet);
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], cx: &Context<'_>) {
        let v = &self.v;
        let n = l.len();
        let at = self.clock.run(n, v[LFO_RATE], None, cx);
        self.lfo += (wave(v[LFO_SHAPE] as usize, at) - self.lfo) * pole(0.01, cx.rate / n as f64);
        let bend = 1.0 + BEND * self.lfo * v[LFO_TIME] / 100.0;
        let bending = pole(0.03, cx.rate);
        let freq = v[FREQ] * (OCTAVES * self.lfo * v[LFO_FILTER] / 100.0).exp2();
        let half = (v[WIDTH] / 2.0).exp2();
        let q = 0.5f64.sqrt();
        self.cuts[0].set(Shape::high_pass((freq / half).max(5.0), q, cx.rate));
        self.cuts[1].set(Shape::low_pass((freq * half).min(24_000.0), q, cx.rate));
        let how = match v[CHANGE] as usize {
            0 => Change::Slide(150),
            1 => Change::Fade(50),
            _ => Change::Fade(4),
        };
        let times = [0, 1].map(|c| seconds(v, c, cx.bpm) * cx.rate);
        let turning = pole(0.005, cx.rate);
        for (l, r) in l.iter_mut().zip(r) {
            let x = [f64::from(*l), f64::from(*r)];
            self.bend += (bend - self.bend) * bending;
            // Before the push, the last sample is one place back already.
            let mut echo = [0.0; 2];
            for c in 0..2 {
                echo[c] = self.taps[c].read(&self.ring, c, times[c] - 1.0, |x| x * self.bend, how, cx.rate);
            }
            let fb = self.feedback.step();
            self.frozen += (v[FREEZE] - self.frozen) * turning;
            let frozen = self.frozen;
            self.crossed += (v[PING_PONG] - self.crossed) * turning;
            let mix = |a: f64, b: f64| a + (b - a) * self.crossed;
            let fed =
                [mix(x[0] + echo[0] * fb, (x[0] + x[1]) / 2.0 + echo[1] * fb), mix(x[1] + echo[1] * fb, echo[0] * fb)];
            let still = [mix(echo[0], echo[1]), mix(echo[1], echo[0])];
            let cut = self.cuts[0].next(fed);
            let cut = self.cuts[1].next(cut);
            let f = self.filtered.step();
            self.ring.push([0, 1].map(|c| {
                let new = fed[c] + (cut[c] - fed[c]) * f;
                new + (still[c] - new) * frozen
            }));
            let (dry, wet) = (self.dry.step(), self.wet.step());
            (*l, *r) = ((x[0] * dry + echo[0] * wet) as f32, (x[1] * dry + echo[1] * wet) as f32);
        }
    }

    /// These only move gains, or have their own way to go.
    fn glides(&self, param: usize) -> bool {
        matches!(param, FREEZE | PING_PONG | FILTER | CHANGE | SYNC_L | SYNC_R | LINK | EQUAL_POWER)
    }
}
