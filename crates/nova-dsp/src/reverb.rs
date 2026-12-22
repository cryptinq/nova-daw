//! A reverberation: early reflections, then a net of delay lines that feed each other.

use nova_core::native::reverb::*;

use crate::effect::{Change, Context, Effect, Glide, Ring, Tap, gain, pole};
use crate::filter::{Shape, Svf};
use crate::lfo::{Clock, wave};

const LINES: usize = 16;
/// Lengths of the lines when "Size" is 100, in milliseconds: no common measure.
const LENGTHS: [f64; LINES] =
    [29.71, 37.13, 41.09, 43.73, 47.93, 53.29, 59.87, 67.69, 31.37, 34.61, 39.43, 45.59, 50.51, 56.93, 62.71, 70.93];
/// Passes of the diffusion, in milliseconds, for each channel.
const SPREAD: [[f64; 4]; 2] = [[4.77, 6.93, 11.83, 17.09], [5.23, 7.61, 10.67, 18.31]];
/// Reflections: when they arrive, in milliseconds, and how loud, for each channel.
const EARLY: [[(f64, f64); 8]; 2] = [
    [(3.1, 0.84), (8.7, 0.71), (14.3, -0.63), (21.9, 0.52), (30.1, -0.46), (39.7, 0.38), (52.3, 0.31), (68.9, -0.24)],
    [(4.3, 0.81), (9.9, -0.69), (12.7, 0.61), (24.1, 0.50), (33.3, 0.44), (42.9, -0.36), (55.1, 0.29), (71.3, 0.23)],
];
/// Farthest that "Chorus" and "Spin" move a reading place, in milliseconds.
const CHORUS_MS: f64 = 2.0;
const SPIN_MS: f64 = 2.0;

/// Lines in use for each density.
const COUNTS: [usize; 4] = [4, 8, 12, 16];

fn scale(size: f64) -> f64 {
    (size / 100.0).sqrt()
}

/// A delay that lets all frequencies through and blurs what goes in.
#[derive(Debug)]
struct Blur {
    ring: Ring,
    len: [Glide; 2],
}

impl Blur {
    #[inline]
    fn next(&mut self, x: [f64; 2], g: f64) -> [f64; 2] {
        let y = [self.ring.read(0, self.len[0].step()), self.ring.read(1, self.len[1].step())];
        let v = [x[0] - g * y[0], x[1] - g * y[1]];
        self.ring.push(v);
        [y[0] + g * v[0], y[1] + g * v[1]]
    }
}

#[derive(Debug, Default)]
struct Line {
    tap: Tap,
    bend: Glide,
    /// Gains of the low end, the middle and the high end for one turn.
    gains: [Glide; 3],
    low: f64,
    high: f64,
}

#[derive(Debug)]
pub struct Reverb {
    v: Vec<f64>,
    before: Ring,
    predelay: Tap,
    cuts: [Svf; 2],
    early: Ring,
    spin: [[Glide; 8]; 2],
    early_gain: [[Glide; 8]; 2],
    blurs: Vec<Blur>,
    /// Two lines in each.
    rings: Vec<Ring>,
    lines: [Line; LINES],
    clock: Clock,
    turn: Clock,
    levels: [Glide; 5],
    input: Glide,
    /// How much each line takes part, from 0 to 1.
    parts: [f64; LINES],
    /// What slides slowly: the size of the early part, the diffusion and its scale.
    slow: Option<[[f64; 2]; 3]>,
}

impl Reverb {
    pub fn new(v: &[f64], rate: f64) -> Reverb {
        let ms = |ms: f64| (ms / 1_000.0 * rate) as usize + 8;
        let most = scale(500.0);
        Reverb {
            v: v.to_vec(),
            before: Ring::new(ms(250.0)),
            predelay: Tap::default(),
            cuts: Default::default(),
            early: Ring::new(ms(72.0 * most + SPIN_MS)),
            spin: Default::default(),
            early_gain: Default::default(),
            blurs: (0..4)
                .map(|k| Blur { ring: Ring::new(ms(SPREAD[0][k].max(SPREAD[1][k]))), len: Default::default() })
                .collect(),
            rings: (0..LINES / 2).map(|_| Ring::new(ms(71.0 * most + CHORUS_MS))).collect(),
            lines: Default::default(),
            clock: Clock::default(),
            turn: Clock::default(),
            levels: Default::default(),
            input: Glide::default(),
            parts: std::array::from_fn(|k| if k < COUNTS[v[DENSITY] as usize] { 1.0 } else { 0.0 }),
            slow: None,
        }
    }
}

impl Effect for Reverb {
    fn set(&mut self, v: &[f64], cx: &Context<'_>) {
        self.v.copy_from_slice(v);
        let on = |k: usize| v[k] > 0.5;
        let q = 0.5f64.sqrt();
        self.cuts[0].set(Shape::high_pass(if on(LOW_CUT) { v[LOW_CUT_FREQ] } else { 5.0 }, q, cx.rate));
        self.cuts[1].set(Shape::low_pass(if on(HIGH_CUT) { v[HIGH_CUT_FREQ] } else { 24_000.0 }, q, cx.rate));
        let (frozen, size) = (on(FREEZE), scale(v[SIZE]));
        // Silent after its decay: a thousandth of the level.
        let turn = |ms: f64, seconds: f64| 0.001f64.powf(ms / 1_000.0 * size / seconds);
        for (k, line) in self.lines.iter_mut().enumerate() {
            let t = v[DECAY] / 1_000.0;
            let part = |shelf: usize, share: usize| if on(shelf) { v[share] / 100.0 } else { 1.0 };
            let (low, high) = (part(LOW_SHELF, LOW_GAIN), part(HIGH_SHELF, HIGH_GAIN));
            let mut gains = [turn(LENGTHS[k], t * low), turn(LENGTHS[k], t), turn(LENGTHS[k], t * high)];
            if frozen {
                gains = if on(FLAT) { [1.0; 3] } else { gains.map(|g| (g / gains[1]).min(1.0)) };
            }
            line.gains.iter_mut().zip(gains).for_each(|(g, t)| g.aim(t));
        }
        // From even reflections to ones that fade fast.
        let steep = v[SHAPE] / 100.0 * 4.0;
        for (c, g) in self.early_gain.iter_mut().enumerate() {
            for (k, g) in g.iter_mut().enumerate() {
                let (ms, level) = EARLY[c][k];
                g.aim(level.signum() * level.abs() * (-steep * ms / 72.0).exp());
            }
        }
        let m = v[MIX] / 100.0;
        let to = [1.0 - m, m * gain(v[REFLECT]) * 0.6, m * gain(v[DIFFUSE]), v[STEREO] / 100.0, 0.0];
        self.levels.iter_mut().zip(to).for_each(|(g, t)| g.aim(t));
        self.input.aim(if frozen && on(CUT) { 0.0 } else { 1.0 });
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], cx: &Context<'_>) {
        let v = &self.v;
        let on = |k: usize| v[k] > 0.5;
        let samples = |ms: f64| ms / 1_000.0 * cx.rate;
        let len = l.len();
        let n = COUNTS[v[DENSITY] as usize];
        let size = scale(v[SIZE]);
        let to = [size, 0.75 * v[DIFFUSION] / 100.0, v[SCALE] / 100.0];
        let slow = self.slow.get_or_insert(to.map(|t| [t; 2]));
        let part = pole(0.05, cx.rate / len as f64);
        for (s, t) in slow.iter_mut().zip(to) {
            // Twice, to leave gently as well as to arrive.
            s[0] += (t - s[0]) * part;
            s[1] += (s[0] - s[1]) * part;
        }
        let [early_size, blur, spread_scale] = slow.map(|s| s[1]);
        let how = match v[SMOOTH] as usize {
            // A slide would bend the pitch again at each turn.
            0 => Change::Fade(5),
            1 => Change::Fade(400),
            _ => Change::Fade(80),
        };
        let at = self.clock.run(len, v[CHORUS_RATE], None, cx);
        // Lines that move do not hold a sound for ever.
        let depth =
            if on(CHORUS) && !on(FREEZE) { samples(CHORUS_MS) * size.min(1.0) * v[CHORUS_AMOUNT] / 100.0 } else { 0.0 };
        for (k, line) in self.lines.iter_mut().enumerate() {
            line.bend.aim(depth * wave(0, at + k as f64 / LINES as f64));
        }
        let at = self.turn.run(len, v[SPIN_RATE], None, cx);
        let depth = if on(SPIN) { samples(SPIN_MS) * v[SPIN_AMOUNT] / 100.0 } else { 0.0 };
        for (c, s) in self.spin.iter_mut().enumerate() {
            for (k, s) in s.iter_mut().enumerate() {
                let phase = (c * 8 + k) as f64 * 0.137;
                s.aim(samples(EARLY[c][k].0) * early_size.max(0.1) + depth * (1.0 + wave(0, at + phase)));
            }
        }
        // Straight from one place to the next, or each step would be heard.
        let spread = |c: usize, k: usize| samples(SPREAD[c][k]) * spread_scale + 2.0;
        for (k, b) in self.blurs.iter_mut().enumerate() {
            b.len[0].aim(spread(0, k));
            b.len[1].aim(spread(1, k));
        }
        let (low, high) = (one_pole(v[LOW_FREQ], cx.rate), one_pole(v[HIGH_FREQ], cx.rate));
        let sharing = pole(0.03, cx.rate);
        for (l, r) in l.iter_mut().zip(r) {
            let x = [f64::from(*l), f64::from(*r)];
            let input = self.input.step();
            self.before.push(x);
            let late = samples(v[PREDELAY]).max(2.0);
            let mut tap = self.predelay;
            let a = self.predelay.read(&self.before, 0, late, |x| x, Change::Slide(50), cx.rate);
            let b = tap.read(&self.before, 1, late, |x| x, Change::Slide(50), cx.rate);
            let y = self.cuts[0].next([a * input, b * input]);
            let y = self.cuts[1].next(y);

            self.early.push(y);
            let mut early = [0.0; 2];
            for c in 0..2 {
                for (place, g) in self.spin[c].iter_mut().zip(&mut self.early_gain[c]) {
                    early[c] += self.early.read(c, place.step().max(2.0)) * g.step();
                }
            }
            let mut fed = y;
            for b in &mut self.blurs {
                fed = b.next(fed, blur);
            }

            // Out of the lines, less at each turn, mixed, and in again.
            let mut out = [0.0; LINES];
            // The lines are mixed by a reflection across the direction of those that take
            // part: no energy is made or lost, even while they come and go.
            let (mut sum, mut power) = (0.0, 0.0);
            let mut wet = [0.0; 2];
            for k in 0..LINES {
                let to = if k < n { 1.0 } else { 0.0 };
                self.parts[k] += (to - self.parts[k]) * sharing;
                let part = self.parts[k];
                let line = &mut self.lines[k];
                let bend = line.bend.step();
                // Whole samples: nothing is lost in reading.
                let target = (samples(LENGTHS[k]) * size + samples(CHORUS_MS) * size.min(1.0)).round();
                let ring = &self.rings[k / 2];
                let y = line.tap.read(ring, k % 2, target, |x| x + bend, how, cx.rate);
                line.low += (y - line.low) * low;
                line.high += (y - line.high) * high;
                let [a, b, c] = [0, 1, 2].map(|i: usize| line.gains[i].step());
                let y = line.low * a + (line.high - line.low) * b + (y - line.high) * c;
                out[k] = y;
                sum += y * part;
                power += part * part;
                // Signs that make both channels of their own.
                wet[k % 2] += if k % 4 < 2 { y * part } else { -y * part };
            }
            let share = 2.0 * sum / power;
            for (k, ring) in self.rings.iter_mut().enumerate() {
                let to = |k: usize| {
                    let fed = if k % 8 < 4 { fed[k % 2] } else { -fed[k % 2] };
                    out[k] + (fed - share) * self.parts[k]
                };
                ring.push([to(2 * k), to(2 * k + 1)]);
            }
            let [dry, reflect, diffuse, width] = [0, 1, 2, 3].map(|i: usize| self.levels[i].step());
            let diffuse = diffuse / power.sqrt();
            let w = [0, 1].map(|c| early[c] * reflect + wet[c] * diffuse);
            let (mid, side) = ((w[0] + w[1]) / 2.0, (w[0] - w[1]) / 2.0 * width);
            (*l, *r) = ((x[0] * dry + mid + side) as f32, (x[1] * dry + mid - side) as f32);
        }
    }

    /// The switches that only move gains of the tail.
    fn glides(&self, param: usize) -> bool {
        matches!(param, FREEZE | FLAT | CUT | LOW_SHELF | HIGH_SHELF | SMOOTH | DENSITY)
    }
}

fn one_pole(freq: f64, rate: f64) -> f64 {
    pole(1.0 / (std::f64::consts::TAU * freq), rate)
}
