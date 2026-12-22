//! Curves that bend the sound.

use std::f64::consts::{FRAC_PI_2, TAU};

use nova_core::native::saturator::*;

use crate::effect::{Context, Effect, Glide, Ring, gain, soft_clip};
use crate::filter::{Shape, Svf};
use crate::oversample::{Double, LATENCY};

/// Gain in dB of "Color" at each end of its controls.
const COLOR_DB: f64 = 18.0;
/// Octaves between both shelves when "Width" is at its end.
const COLOR_OCTAVES: f64 = 6.0;

pub fn latency(v: &[f64]) -> usize {
    if v[OVERSAMPLE] > 0.5 { LATENCY } else { 0 }
}

/// What a value becomes, after "Drive".
pub fn curve(v: &[f64], x: f64) -> f64 {
    let a = x.abs();
    let y = match v[CURVE] as usize {
        0 => a.tanh(),
        1 => {
            if a < FRAC_PI_2 {
                a.sin()
            } else {
                1.0
            }
        }
        2 => {
            // As it is up to the threshold, then squeezed under 1.
            let t = gain(v[THRESHOLD]).min(0.999);
            if a < t { a } else { t + (1.0 - t) * ((a - t) / (1.0 - t)).tanh() }
        }
        3 => a / (1.0 + a.powf(2.5)).powf(1.0 / 2.5),
        4 => a / (1.0 + a.powi(8)).powf(1.0 / 8.0),
        5 => (a * FRAC_PI_2).sin(),
        6 => a.min(1.0),
        _ => {
            let part = |k: usize| v[k] / 100.0;
            // Nothing passes below the gate that "Damp" makes.
            let gate = part(WS_DAMP) * 0.3;
            let u = (a - gate).max(0.0) / (1.0 - gate);
            let c = 1.0 + 8.0 * part(WS_CURVE);
            let bent =
                (c * u).tanh() / c.tanh() + part(WS_DEPTH) * 0.5 * (TAU * u * (1.0 + 7.0 * part(WS_PERIOD))).sin();
            let shaped = bent + (u - bent) * part(WS_LINEAR);
            a + (shaped - a) * part(WS_DRIVE)
        }
    };
    y.copysign(x) * if y < 0.0 { -1.0 } else { 1.0 }
}

#[derive(Debug)]
pub struct Saturator {
    v: Vec<f64>,
    double: Option<[Double; 2]>,
    late: Ring,
    wait: usize,
    dc: Svf,
    before: [Svf; 2],
    after: [Svf; 2],
    drive: Glide,
    out: Glide,
    mix: Glide,
}

impl Saturator {
    pub fn new(v: &[f64]) -> Saturator {
        let wait = latency(v);
        Saturator {
            v: v.to_vec(),
            double: (wait > 0).then(Default::default),
            late: Ring::new(wait),
            wait,
            dc: Svf::default(),
            before: Default::default(),
            after: Default::default(),
            drive: Glide::default(),
            out: Glide::default(),
            mix: Glide::default(),
        }
    }
}

impl Effect for Saturator {
    fn set(&mut self, v: &[f64], cx: &Context<'_>) {
        self.v.copy_from_slice(v);
        self.drive.aim(gain(v[DRIVE]));
        self.out.aim(gain(v[OUTPUT]));
        self.mix.aim(v[MIX] / 100.0);
        self.dc.set(Shape::high_pass(5.0, 0.5f64.sqrt(), cx.rate));
        let apart = (v[WIDTH] / 100.0 * COLOR_OCTAVES / 2.0).exp2();
        let (low, high) = ((v[FREQ] / apart).max(20.0), (v[FREQ] * apart).min(20_000.0));
        let q = 0.5f64.sqrt();
        for (filters, sign) in [(&mut self.before, 1.0), (&mut self.after, -1.0)] {
            filters[0].set(Shape::low_shelf(low, q, sign * v[LOW] / 100.0 * COLOR_DB, cx.rate));
            filters[1].set(Shape::high_shelf(high, q, sign * v[HIGH] / 100.0 * COLOR_DB, cx.rate));
        }
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], _: &Context<'_>) {
        let v = &self.v;
        let post = v[POST_CLIP] as usize;
        let bend = |x: f64| {
            let y = curve(v, x);
            match post {
                0 => y,
                1 => soft_clip(y),
                _ => y.clamp(-1.0, 1.0),
            }
        };
        for (l, r) in l.iter_mut().zip(r) {
            let x = [f64::from(*l), f64::from(*r)];
            self.late.push(x);
            let dry = self.late.get(self.wait);
            let still = self.dc.next(x);
            let mut y = if v[DC] > 0.5 { still } else { x };
            let colored = v[COLOR] > 0.5;
            let pass = |f: &mut [Svf; 2], x: [f64; 2]| {
                let y = f[0].next(x);
                f[1].next(y)
            };
            let c = pass(&mut self.before, y);
            if colored {
                y = c;
            }
            let drive = self.drive.step();
            for (c, y) in y.iter_mut().enumerate() {
                *y = match &mut self.double {
                    Some(d) => d[c].run(*y * drive, bend),
                    None => bend(*y * drive),
                };
            }
            let c = pass(&mut self.after, y);
            if colored {
                y = c;
            }
            let (out, mix) = (self.out.step(), self.mix.step());
            *l = (dry[0] + (y[0] * out - dry[0]) * mix) as f32;
            *r = (dry[1] + (y[1] * out - dry[1]) * mix) as f32;
        }
    }
}
