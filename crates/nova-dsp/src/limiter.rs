//! A limiter that never lets a peak through: it sees them come, and is where it must be when
//! they arrive.

use std::sync::LazyLock;

use nova_core::native::limiter::*;

use crate::effect::{Context, Effect, Glide, Ring, decibels, follow, gain, pole, soft_clip};

/// Samples on each side of a place between two, to know what is heard there.
const HALF: usize = 12;
/// Places between two samples.
const BETWEEN: usize = 3;

static PEAKS: LazyLock<[[f64; 2 * HALF]; BETWEEN]> = LazyLock::new(|| {
    use std::f64::consts::PI;
    let mut w = [[0.0; 2 * HALF]; BETWEEN];
    for (k, w) in w.iter_mut().enumerate() {
        let t = (k + 1) as f64 / (BETWEEN + 1) as f64;
        for (i, w) in w.iter_mut().enumerate() {
            let x = i as f64 - (HALF - 1) as f64 - t;
            let window = (PI * x / (2.0 * HALF as f64)).cos().powi(2);
            *w = (PI * x).sin() / (PI * x) * window;
        }
        let sum: f64 = w.iter().sum();
        w.iter_mut().for_each(|w| *w /= sum);
    }
    w
});

fn lookahead(v: &[f64], rate: f64) -> usize {
    ([0.001_5, 0.003, 0.006][v[LOOKAHEAD] as usize] * rate).round() as usize
}

pub fn latency(v: &[f64], rate: f64) -> usize {
    lookahead(v, rate) + HALF
}

/// The smallest of the last values, then their average: the gain reaches what a peak needs in
/// a straight line.
#[derive(Debug)]
struct Gain {
    /// Values that can still be the smallest, with their time, growing.
    low: Vec<(u64, f64)>,
    head: usize,
    count: usize,
    fast: f64,
    slow: f64,
    /// Two averages in a row, half as long as the lookahead each: no corner on the way.
    past: [Average; 2],
    /// Samples that a peak is seen ahead.
    len: usize,
}

#[derive(Debug)]
struct Average {
    past: Vec<f64>,
    at: usize,
    sum: f64,
}

impl Average {
    #[inline]
    fn next(&mut self, x: f64) -> f64 {
        self.sum += x - self.past[self.at];
        self.past[self.at] = x;
        self.at = (self.at + 1) % self.past.len();
        self.sum / self.past.len() as f64
    }
}

impl Gain {
    fn new(len: usize) -> Gain {
        Gain {
            low: vec![(0, 1.0); len + 2],
            head: 0,
            count: 0,
            fast: 1.0,
            slow: 1.0,
            past: [len / 2, len - len / 2].map(|n| Average { past: vec![1.0; n], at: 0, sum: n as f64 }),
            len,
        }
    }

    #[inline]
    fn next(&mut self, clock: u64, want: f64, release: f64, auto: Option<[f64; 2]>) -> f64 {
        let n = self.low.len();
        while self.count > 0 && self.low[(self.head + self.count - 1) % n].1 >= want {
            self.count -= 1;
        }
        self.low[(self.head + self.count) % n] = (clock, want);
        self.count += 1;
        while self.low[self.head].0 + (self.len as u64) < clock {
            self.head = (self.head + 1) % n;
            self.count -= 1;
        }
        let low = self.low[self.head].1;
        self.fast = if low < self.fast { low } else { self.fast + (low - self.fast) * release };
        let mut g = self.fast;
        if let Some([build, slow]) = auto {
            // What lasts comes back slowly; a short peak does not hold the rest down.
            follow(&mut self.slow, self.fast, slow, build);
            g = g.min(self.slow);
        }
        let g = self.past[0].next(g);
        self.past[1].next(g)
    }
}

#[derive(Debug)]
pub struct Limiter {
    v: Vec<f64>,
    late: Ring,
    wait: usize,
    gains: [Gain; 2],
    clock: u64,
    input: Option<f64>,
    output: Glide,
    shows: [f32; 4],
}

impl Limiter {
    pub fn new(v: &[f64], rate: f64) -> Limiter {
        LazyLock::force(&PEAKS);
        let len = lookahead(v, rate);
        Limiter {
            v: v.to_vec(),
            late: Ring::new(len + 2 * HALF),
            wait: len + HALF,
            gains: [Gain::new(len), Gain::new(len)],
            clock: 0,
            input: None,
            output: Glide::default(),
            shows: [0.0; 4],
        }
    }
}

impl Effect for Limiter {
    fn set(&mut self, v: &[f64], _: &Context<'_>) {
        self.v.copy_from_slice(v);
        // "Maximize": what the ceiling takes is given back, and the first control is the level
        // that comes out.
        self.output.aim(if v[MAXIMIZE] > 0.5 { gain(v[GAIN] - v[CEILING]) } else { 1.0 });
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], cx: &Context<'_>) {
        let v = &self.v;
        let input = if v[MAXIMIZE] > 0.5 { 1.0 } else { gain(v[GAIN]) };
        let pushing = pole(0.015, cx.rate);
        let top = gain(v[CEILING]);
        let release = pole(v[RELEASE] / 1_000.0, cx.rate);
        let auto = (v[AUTO] > 0.5).then(|| [pole(0.1, cx.rate), pole(1.0, cx.rate)]);
        let release = if auto.is_some() { pole(0.05, cx.rate) } else { release };
        let (mode, sides, link) = (v[MODE] as usize, v[ROUTING] > 0.5, v[LINK] / 100.0);
        let mut most = [1.0f64; 2];
        for (l, r) in l.iter_mut().zip(r) {
            // Slow enough for the gain that answers it.
            let g = self.input.get_or_insert(input);
            *g += (input - *g) * pushing;
            let g = *g;
            let mut x = [f64::from(*l) * g, f64::from(*r) * g];
            if mode == 1 {
                x = x.map(|x| soft_clip(x / top) * top);
            }
            self.late.push(x);
            // Peaks around the sample that is HALF back.
            let mid = self.late.get(HALF);
            let mut peak = mid.map(f64::abs);
            if mode == 2 {
                for w in PEAKS.iter() {
                    let mut y = [0.0; 2];
                    for (i, w) in w.iter().enumerate() {
                        let x = self.late.get(2 * HALF - 1 - i);
                        y[0] += x[0] * w;
                        y[1] += x[1] * w;
                    }
                    peak[0] = peak[0].max(y[0].abs());
                    peak[1] = peak[1].max(y[1].abs());
                }
            }
            let mut want = peak.map(|p| if p > top { top / p } else { 1.0 });
            let mut both = None;
            if sides {
                // Both parts add up in the louder channel: the bigger one makes room first.
                let half = [(mid[0] + mid[1]) / 2.0, (mid[0] - mid[1]) / 2.0].map(f64::abs);
                // Between samples they can be a little higher.
                let over = (peak[0].max(peak[1]) / (half[0] + half[1]).max(1e-12)).max(1.0);
                let (m, s) = (half[0] * over, half[1] * over);
                both = Some(m + s);
                want = if m + s <= top {
                    [1.0, 1.0]
                } else if s <= top / 2.0 {
                    [(top - s) / m, 1.0]
                } else if m <= top / 2.0 {
                    [1.0, (top - m) / s]
                } else {
                    [top / 2.0 / m, top / 2.0 / s]
                };
            }
            let mut low = want[0].min(want[1]);
            if let Some(sum) = both.filter(|s| *s > top) {
                low = top / sum;
            }
            self.clock += 1;
            let clock = self.clock;
            let g = [0, 1].map(|c| {
                let to = want[c] + (low - want[c]) * link;
                self.gains[c].next(clock, to, release, auto)
            });
            let x = self.late.get(self.wait);
            let x = if sides {
                let (m, s) = ((x[0] + x[1]) / 2.0 * g[0], (x[0] - x[1]) / 2.0 * g[1]);
                [m + s, m - s]
            } else {
                [x[0] * g[0], x[1] * g[1]]
            };
            let out = self.output.step();
            (*l, *r) = ((x[0] * out) as f32, (x[1] * out) as f32);
            most = [most[0].min(g[0]), most[1].min(g[1])];
        }
        self.shows = [decibels(most[0]) as f32, decibels(most[1]) as f32, 0.0, 0.0];
    }

    fn shows(&self) -> [f32; 4] {
        self.shows
    }
}
