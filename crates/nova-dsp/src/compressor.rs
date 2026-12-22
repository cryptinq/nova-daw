//! A compressor: how loud the key is, how much the curve takes away for that, and how fast.

use nova_core::native::compressor::*;

use crate::effect::{Context, Effect, Glide, Ring, decibels, follow, gain, pole};
use crate::filter::{Shape, Svf};

/// Time over which the power is averaged.
const RMS_SECONDS: f64 = 0.01;
/// In "Lin", what is taken away comes back at this many decibels per release time.
const LINEAR_DB: f64 = 10.0;
/// The two releases of "Auto", and how fast the slow one builds up.
const AUTO_FAST: f64 = 0.04;
const AUTO_SLOW: f64 = 0.8;
const AUTO_BUILD: f64 = 0.15;
/// Most that "Expand" adds.
const MAX_BOOST: f64 = 36.0;

pub fn latency(v: &[f64], rate: f64) -> usize {
    ([0.0, 0.001, 0.01][v[LOOKAHEAD] as usize] * rate).round() as usize
}

/// Decibels that a steady level gains: what the curve shows.
pub fn curve(v: &[f64], level: f64) -> f64 {
    let ratio = v[RATIO];
    let slope = if v[MODE] as usize == 2 { ratio.min(20.0) - 1.0 } else { 1.0 / ratio - 1.0 };
    let (over, knee) = (level - v[THRESHOLD], v[KNEE]);
    let db = if 2.0 * over <= -knee {
        0.0
    } else if 2.0 * over < knee {
        slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
    } else {
        slope * over
    };
    db.min(MAX_BOOST)
}

/// The filter of the side-chain.
pub fn side_shape(v: &[f64], rate: f64) -> Shape {
    let (f, q, db) = (v[SIDE_FREQ], v[SIDE_Q], v[SIDE_GAIN]);
    match v[SIDE_TYPE] as usize {
        0 => Shape::low_shelf(f, q, db, rate),
        1 => Shape::bell(f, q, db, rate),
        2 => Shape::high_shelf(f, q, db, rate),
        3 => Shape::low_pass(f, q, rate),
        4 => Shape::band_pass(f, q, rate),
        5 => Shape::high_pass(f, q, rate),
        _ => Shape::notch(f, q, rate),
    }
}

#[derive(Debug)]
pub struct Compressor {
    late: Ring,
    wait: usize,
    v: Vec<f64>,
    side: Svf,
    power: f64,
    /// Decibels that move away from 0, held then let go, and what is applied.
    held: f64,
    slow: f64,
    now: f64,
    out: Glide,
    mix: Glide,
    shows: [f32; 4],
}

impl Compressor {
    pub fn new(v: &[f64], rate: f64) -> Compressor {
        let wait = latency(v, rate);
        Compressor {
            late: Ring::new(wait),
            wait,
            v: v.to_vec(),
            side: Svf::default(),
            power: 0.0,
            held: 0.0,
            slow: 0.0,
            now: 0.0,
            out: Glide::default(),
            mix: Glide::default(),
            shows: [0.0; 4],
        }
    }
}

impl Effect for Compressor {
    fn set(&mut self, v: &[f64], cx: &Context<'_>) {
        self.v.copy_from_slice(v);
        self.side.set(side_shape(v, cx.rate));
        // With "Makeup", what is as loud as can be stays so.
        let makeup = if v[MAKEUP] > 0.5 && cx.side.is_none() { -curve(v, 0.0) } else { 0.0 };
        self.out.aim(gain(v[OUTPUT] + makeup));
        self.mix.aim(v[MIX] / 100.0);
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], cx: &Context<'_>) {
        let v = &self.v;
        let on = |k: usize| v[k] > 0.5;
        let attack = pole(v[ATTACK] / 1_000.0, cx.rate);
        let release = pole(v[RELEASE] / 1_000.0, cx.rate);
        let linear = LINEAR_DB / (v[RELEASE] / 1_000.0 * cx.rate);
        let (fast, slow, build) = (pole(AUTO_FAST, cx.rate), pole(AUTO_SLOW, cx.rate), pole(AUTO_BUILD, cx.rate));
        let rms = pole(RMS_SECONDS, cx.rate);
        let (auto, log, mode) = (on(AUTO), on(ENVELOPE), v[MODE] as usize);
        let (mut heard, mut moved, mut left) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..l.len() {
            let x = [f64::from(l[i]), f64::from(r[i])];
            let mut key = cx.side.map_or(x, |s| [f64::from(s[0][i]), f64::from(s[1][i])]);
            let filtered = self.side.next(key);
            if on(SIDE_EQ) {
                key = filtered;
            }
            self.power += ((key[0] * key[0] + key[1] * key[1]) / 2.0 - self.power) * rms;
            let level = if mode == 1 { self.power.sqrt() } else { key[0].abs().max(key[1].abs()) };
            heard = heard.max(level);
            // Taken away or added, never both.
            let db = curve(v, decibels(level));
            let want = db.abs();
            if auto {
                self.held = want.max(self.held - self.held * fast);
                follow(&mut self.slow, self.held, build, slow);
                self.held = self.held.max(self.slow);
            } else if log {
                self.held = want.max(self.held - (self.held - want) * release);
            } else {
                self.held = want.max(self.held - linear);
            }
            self.now += (self.held - self.now) * attack;
            let db = if mode == 2 { self.now } else { -self.now };
            if db.abs() > moved.abs() {
                moved = db;
            }
            self.late.push(x);
            let dry = self.late.get(self.wait);
            let g = gain(db) * self.out.step();
            let mix = self.mix.step();
            let g = 1.0 + (g - 1.0) * mix;
            let out = if on(LISTEN) { key } else { [dry[0] * g, dry[1] * g] };
            left = left.max(out[0].abs().max(out[1].abs()));
            (l[i], r[i]) = (out[0] as f32, out[1] as f32);
        }
        self.shows = [moved as f32, heard as f32, left as f32, 0.0];
    }

    fn shows(&self) -> [f32; 4] {
        self.shows
    }
}
