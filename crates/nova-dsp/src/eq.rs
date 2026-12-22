//! Eight bands of equalization, on both channels together or on each one.

use nova_core::native::eq::*;

use crate::effect::{Context, Effect, Glide, gain};
use crate::filter::{Shape, Svf};
use crate::oversample::{Double, LATENCY};

/// Resonances of the four stages of a steep cut, flat together.
const STEEP: [f64; 4] = [0.509_8, 0.601_3, 0.900_0, 2.562_9];

/// The filters of a band, as many as it needs.
pub fn shapes(v: &[f64], side: usize, b: usize, rate: f64) -> ([Shape; 4], usize) {
    let get = |what: usize| v[band(side, b, what)];
    let (kind, freq, q) = (get(KIND) as usize, get(FREQ), get(Q));
    let db = get(GAIN) * v[SCALE] / 100.0;
    let q = if v[ADAPTIVE] > 0.5 && has_gain(kind) { q * (1.0 + db.abs() / 15.0) } else { q };
    let mut out = [Shape::FLAT; 4];
    let steep = |k: usize| if k == 3 { STEEP[3] * q / 0.5f64.sqrt() } else { STEEP[k] };
    let n = match kind {
        LOW_CUT_48 | HIGH_CUT_48 => {
            for (k, s) in out.iter_mut().enumerate() {
                let make = if kind == LOW_CUT_48 { Shape::high_pass } else { Shape::low_pass };
                *s = make(freq, steep(k), rate);
            }
            4
        }
        _ => {
            out[0] = match kind {
                LOW_CUT_12 => Shape::high_pass(freq, q, rate),
                LOW_SHELF => Shape::low_shelf(freq, q, db, rate),
                BELL => Shape::bell(freq, q, db, rate),
                NOTCH => Shape::notch(freq, q, rate),
                HIGH_SHELF => Shape::high_shelf(freq, q, db, rate),
                _ => Shape::low_pass(freq, q, rate),
            };
            1
        }
    };
    (out, n)
}

/// Gain in dB of the bands of a side at a frequency, output included.
pub fn response(v: &[f64], side: usize, freq: f64, rate: f64) -> f64 {
    let rate = if v[OVERSAMPLE] > 0.5 { 2.0 * rate } else { rate };
    let on = (0..BANDS).filter(|b| v[band(side, *b, ON)] > 0.5);
    let gains = on.map(|b| {
        let (s, n) = shapes(v, side, b, rate);
        s[..n].iter().map(|s| 20.0 * s.response(freq, rate).max(1e-9).log10()).sum::<f64>()
    });
    gains.sum::<f64>() + v[OUTPUT]
}

pub fn latency(v: &[f64]) -> usize {
    if v[OVERSAMPLE] > 0.5 { LATENCY } else { 0 }
}

#[derive(Debug, Default)]
struct Side {
    filters: [[Svf; 4]; BANDS],
    /// Stages in use.
    used: [usize; BANDS],
}

impl Side {
    fn set(&mut self, v: &[f64], side: usize, rate: f64) {
        for b in 0..BANDS {
            let (shapes, n) = shapes(v, side, b, rate);
            let n = if v[band(side, b, ON)] > 0.5 { n } else { 0 };
            for (k, (f, s)) in self.filters[b].iter_mut().zip(shapes).enumerate().take(n) {
                if k >= self.used[b] {
                    // It starts from silence, at its place.
                    *f = Svf::default();
                }
                f.set(s);
            }
            self.used[b] = n;
        }
    }

    #[inline]
    fn next(&mut self, mut x: [f64; 2]) -> [f64; 2] {
        for (f, n) in self.filters.iter_mut().zip(self.used) {
            for f in &mut f[..n] {
                x = f.next(x);
            }
        }
        x
    }
}

#[derive(Debug)]
pub struct Eq {
    sides: [Side; 2],
    mode: usize,
    out: Glide,
    double: Option<[Double; 2]>,
    /// The band that is heard alone.
    listen: Option<(usize, Svf)>,
}

impl Eq {
    pub fn new(v: &[f64]) -> Eq {
        let double = (v[OVERSAMPLE] > 0.5).then(Default::default);
        Eq { sides: Default::default(), mode: 0, out: Glide::default(), double, listen: None }
    }
}

#[inline]
fn through(sides: &mut [Side; 2], mode: usize, [l, r]: [f64; 2]) -> [f64; 2] {
    match mode {
        0 => sides[0].next([l, r]),
        1 => [sides[0].next([l; 2])[0], sides[1].next([r; 2])[0]],
        _ => {
            let (m, s) = ((l + r) / 2.0, (l - r) / 2.0);
            let (m, s) = (sides[0].next([m; 2])[0], sides[1].next([s; 2])[0]);
            [m + s, m - s]
        }
    }
}

impl Effect for Eq {
    fn set(&mut self, v: &[f64], cx: &Context<'_>) {
        let rate = if self.double.is_some() { 2.0 * cx.rate } else { cx.rate };
        self.mode = v[MODE] as usize;
        self.sides[0].set(v, 0, rate);
        if self.mode > 0 {
            self.sides[1].set(v, 1, rate);
        }
        self.out.aim(gain(v[OUTPUT]));
        // One band alone: what is around its frequency.
        let heard = v[LISTEN] as usize;
        if heard == 0 {
            self.listen = None;
        } else {
            let (side, b) = ((heard - 1) / BANDS, (heard - 1) % BANDS);
            let q = v[band(side, b, Q)].max(0.5);
            let shape = Shape::band_pass(v[band(side, b, FREQ)], q, cx.rate);
            let same = self.listen.as_ref().is_some_and(|l| l.0 == heard);
            if !same {
                self.listen = Some((heard, Svf::default()));
            }
            self.listen.iter_mut().for_each(|l| l.1.set(shape));
        }
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], _: &Context<'_>) {
        for (l, r) in l.iter_mut().zip(r) {
            let mut x = [f64::from(*l), f64::from(*r)];
            if let Some((_, f)) = &mut self.listen {
                x = f.next(x);
            } else if let Some(d) = &mut self.double {
                // Both channels go up, through the bands together, and down.
                let (a, b) = (d[0].up(x[0]), d[1].up(x[1]));
                let (mode, sides) = (self.mode, &mut self.sides);
                let [p, q] = [0, 1].map(|k: usize| through(sides, mode, [a[k], b[k]]));
                x = [d[0].down([p[0], q[0]]), d[1].down([p[1], q[1]])];
            } else {
                x = through(&mut self.sides, self.mode, x);
            }
            let g = self.out.step();
            (*l, *r) = ((x[0] * g) as f32, (x[1] * g) as f32);
        }
    }
}
