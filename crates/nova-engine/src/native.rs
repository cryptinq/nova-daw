//! Runs the devices of Nova: their DSP is in `nova-dsp`, and takes its controls in their own
//! units every few samples. Here they glide there without a click.

use nova_core::native::{Model, Role, Spec};
use nova_dsp::effect::{Context, Effect, STEP};

use crate::graph::{Block, Processor};

/// Time that each half of the glide of a continuous control takes to get most of the way.
const GLIDE_SECONDS: f64 = 0.003;
/// Half of the fade that hides the jump of a choice.
const DUCK_SECONDS: f64 = 0.003;

/// Controls in their own units.
fn plain(m: Model, values: &[f64]) -> Vec<f64> {
    m.specs().iter().zip(values).map(|(s, v)| s.plain(*v)).collect()
}

/// Steps for the controls to reach their places, and the filters to forget the others.
const SETTLE_STEPS: usize = 4;

/// What the device adds to the latency of its track.
pub fn latency(m: Model, values: &[f64], rate: u32) -> usize {
    let (v, rate) = (plain(m, values), f64::from(rate));
    match m {
        Model::Eq => nova_dsp::eq::latency(&v),
        Model::Compressor => nova_dsp::compressor::latency(&v, rate),
        Model::Saturator => nova_dsp::saturator::latency(&v),
        Model::Limiter => nova_dsp::limiter::latency(&v, rate),
        _ => 0,
    }
}

fn effect(m: Model, v: &[f64], rate: f64) -> Box<dyn Effect> {
    nova_dsp::oversample::prepare();
    match m {
        Model::Utility => Box::<nova_dsp::utility::Utility>::default(),
        Model::Eq => Box::new(nova_dsp::eq::Eq::new(v)),
        Model::Compressor => Box::new(nova_dsp::compressor::Compressor::new(v, rate)),
        Model::Filter => Box::new(nova_dsp::auto_filter::AutoFilter::new(v)),
        Model::Delay => Box::new(nova_dsp::delay::Delay::new(v, rate)),
        Model::Reverb => Box::new(nova_dsp::reverb::Reverb::new(v, rate)),
        Model::Saturator => Box::new(nova_dsp::saturator::Saturator::new(v)),
        Model::Limiter => Box::new(nova_dsp::limiter::Limiter::new(v, rate)),
        _ => unreachable!("not an audio effect"),
    }
}

/// Allocates.
pub fn build(m: Model, values: &[f64], rate: u32) -> Box<dyn Processor> {
    match m.role() {
        Role::Audio => {
            Box::new(Audio::new(m, effect(m, &plain(m, values), f64::from(rate)), values, latency(m, values, rate)))
        }
        Role::Midi => crate::note_effects::build(m, plain(m, values), m.specs()),
        Role::Instrument => unreachable!("no such device yet"),
    }
}

/// The controls of a device, on their way from what they were to what is asked.
#[derive(Debug)]
pub(crate) struct Controls {
    specs: &'static [Spec],
    /// Places, from 0 to 1.
    to: Vec<f64>,
    now: Vec<f64>,
    /// Half of the way: the start is as gentle as the end.
    half: Vec<f64>,
    /// In the unit of each.
    pub plain: Vec<f64>,
    started: bool,
}

impl Controls {
    pub fn new(m: Model, values: &[f64]) -> Controls {
        let specs = m.specs();
        Controls {
            specs,
            to: values.to_vec(),
            now: values.to_vec(),
            half: values.to_vec(),
            plain: plain(m, values),
            started: false,
        }
    }

    /// Takes what is asked for the coming step, and at the start of a block what the document
    /// says.
    fn ask(&mut self, block: &Block<'_>, from: usize) {
        if from == 0 {
            for (k, v) in block.values.iter().enumerate().take(self.to.len()) {
                if !block.moving.iter().any(|p| p.0 as usize == k) {
                    self.to[k] = *v;
                }
            }
        }
        for p in block.params.iter().filter(|p| (from..from + STEP).contains(&p.offset)) {
            if let Some(t) = self.to.get_mut(p.id as usize) {
                *t = p.value;
            }
        }
    }

    /// Whether a choice waits to jump that `glides` does not hide.
    fn jumps(&self, glides: impl Fn(usize) -> bool) -> bool {
        (0..self.to.len())
            .any(|k| self.specs[k].is_discrete() && self.specs[k].plain(self.to[k]) != self.plain[k] && !glides(k))
    }

    /// One step closer. `jump`: choices that wait can go. Returns whether anything moved.
    fn step(&mut self, glide: f64, jump: bool, glides: impl Fn(usize) -> bool) -> bool {
        let mut moved = !self.started;
        for (k, s) in self.specs.iter().enumerate() {
            let (to, now) = (self.to[k], self.now[k]);
            if to == now || s.is_discrete() && !jump && !glides(k) && self.started {
                continue;
            }
            let half = self.half[k] + (to - self.half[k]) * glide;
            let near = (to - now).abs() < 1e-5 && (to - half).abs() < 1e-5;
            self.now[k] = if s.is_discrete() || near || !self.started { to } else { now + (half - now) * glide };
            self.half[k] = if self.now[k] == to { to } else { half };
            let plain = s.plain(self.now[k]);
            moved |= plain != self.plain[k];
            self.plain[k] = plain;
        }
        self.started = true;
        moved
    }
}

#[derive(Debug)]
struct Audio {
    effect: Box<dyn Effect>,
    controls: Controls,
    /// Samples into the current step.
    phase: usize,
    /// Level of the output, and where it goes.
    duck: f64,
    ducking: bool,
    /// Steps of silence left after a jump, and how many it takes for what comes out to be
    /// what the jump made.
    hold: usize,
    holds: usize,
}

impl Audio {
    fn new(model: Model, effect: Box<dyn Effect>, values: &[f64], latency: usize) -> Audio {
        let holds = latency.div_ceil(STEP) + SETTLE_STEPS;
        Audio { effect, controls: Controls::new(model, values), phase: 0, duck: 1.0, ducking: false, hold: 0, holds }
    }
}

impl Processor for Audio {
    fn process(&mut self, [l, r]: [&mut [f32]; 2], block: Block<'_>) {
        let rate = block.transport.rate;
        let glide = 1.0 - (-(STEP as f64) / (rate * GLIDE_SECONDS)).exp();
        let slope = 1.0 / (rate * DUCK_SECONDS);
        let n = l.len();
        let mut at = 0;
        while at < n {
            let cx = Context {
                rate,
                side: block.side.map(|s| s.map(|b| &b[at..])),
                playing: block.transport.playing,
                position: block.transport.position + at as f64 / rate * block.transport.bpm / 60.0,
                bpm: block.transport.bpm,
            };
            let len = (STEP - self.phase).min(n - at);
            if self.phase == 0 || at == 0 {
                self.controls.ask(&block, at);
            }
            if self.phase == 0 {
                let effect = &self.effect;
                let silent = self.duck <= 0.0;
                let waits = self.controls.started && self.controls.jumps(|k| effect.glides(k));
                if waits && silent {
                    self.hold = self.holds;
                }
                self.hold = self.hold.saturating_sub(1);
                self.ducking = waits && !silent || self.hold > 0;
                if self.controls.step(glide, silent, |k| effect.glides(k)) {
                    self.effect.set(&self.controls.plain, &cx);
                }
            }
            let (a, b) = (&mut l[at..at + len], &mut r[at..at + len]);
            self.effect.run([a, b], &cx);
            if self.ducking || self.duck < 1.0 {
                let step = if self.ducking { -slope } else { slope };
                for (l, r) in a.iter_mut().zip(b) {
                    self.duck = (self.duck + step).clamp(0.0, 1.0);
                    *l *= self.duck as f32;
                    *r *= self.duck as f32;
                }
            }
            self.phase = (self.phase + len) % STEP;
            at += len;
        }
        block.meter.show(self.effect.shows());
        block.meter.record(l, r);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use nova_core::native::Native;

    use super::*;
    use crate::automation::ParamPoint;
    use crate::graph::Transport;

    /// Runs a device alone over a sound, `at` telling the places of what moves.
    pub fn run(
        n: &Native,
        input: impl Fn(usize) -> [f32; 2],
        side: Option<&dyn Fn(usize) -> f32>,
        frames: usize,
        at: impl Fn(usize) -> Vec<(usize, f64)>,
    ) -> [Vec<f32>; 2] {
        const N: usize = 480;
        let mut values: Vec<f64> = n.values().collect();
        at(0).into_iter().for_each(|(k, v)| values[k] = v);
        let mut p = build(n.model, &values, 48_000);
        let mut out = [Vec::new(), Vec::new()];
        for b in 0..frames.div_ceil(N) {
            let from = b * N;
            let (mut l, mut r): (Vec<f32>, Vec<f32>) = (from..from + N).map(|i| input(i).into()).unzip();
            let s: Option<Vec<f32>> = side.map(|f| (from..from + N).map(f).collect());
            let mut params = Vec::new();
            for o in (0..N).step_by(STEP) {
                let id = |(k, value): (usize, f64)| ParamPoint { offset: o, id: k as u32, value };
                params.extend(at(from + o).into_iter().map(id));
            }
            let transport = Transport {
                playing: true,
                rate: 48_000.0,
                sample: from as i64,
                position: from as f64 / 24_000.0,
                bar: 0.0,
                cycle: None,
                bpm: 120.0,
                signature: (4, 4),
            };
            let block = Block {
                scale: Default::default(),
                side: s.as_ref().map(|s| [&s[..], &s[..]]),
                transport,
                events: &[],
                fresh: false,
                params: &params,
                aux: &mut [],
                values: &values,
                moving: &[],
                out: &mut Vec::new(),
                meter: &Default::default(),
            };
            p.process([&mut l, &mut r], block);
            out[0].extend(l);
            out[1].extend(r);
        }
        out
    }

    pub fn sine(freq: f64) -> impl Fn(usize) -> [f32; 2] {
        move |i| [(0.5 * (std::f64::consts::TAU * freq * i as f64 / 48_000.0).sin()) as f32; 2]
    }

    /// The loudest click: what is above `from` Hz at its highest, in dB under the peak of the
    /// sound. A sine that is swept smoothly leaves nothing up there.
    pub fn click(x: &[f32], from: f64) -> f64 {
        use nova_dsp::filter::{Shape, Svf};
        let mut f: Vec<Svf> = (0..3).map(|_| Svf::default()).collect();
        f.iter_mut().for_each(|f| f.set(Shape::high_pass(from, 0.707, 48_000.0)));
        let mut worst = 0.0f64;
        for (i, x) in x.iter().enumerate() {
            let y = f.iter_mut().fold([f64::from(*x); 2], |x, f| f.next(x))[0];
            // The start is a click of its own.
            if i > 9_600 {
                worst = worst.max(y.abs());
            }
        }
        let peak = x.iter().fold(1e-3f32, |a, x| a.max(x.abs()));
        20.0 * (worst / f64::from(peak)).max(1e-12).log10()
    }

    #[test]
    fn no_control_clicks_when_it_moves() {
        use nova_core::native::{compressor, delay, filter, limiter, saturator};
        let setups: [(Model, &[(usize, f64)]); 13] = [
            (Model::Utility, &[]),
            (Model::Eq, &[]),
            (Model::Compressor, &[(compressor::SIDE_EQ, 1.0), (compressor::SIDE_TYPE, 1.0)]),
            (Model::Filter, &[(filter::FREQ, 300.0), (filter::RES, 40.0), (filter::ENV_AMOUNT, 20.0)]),
            (Model::Filter, &[(filter::KIND, 4.0), (filter::LFO_SYNC, 1.0), (filter::LFO_AMOUNT, 30.0)]),
            (Model::Delay, &[]),
            (Model::Delay, &[(delay::SYNC_L, 0.0), (delay::LFO_TIME, 20.0), (delay::LFO_FILTER, 50.0)]),
            (Model::Delay, &[(delay::SYNC_L, 0.0), (delay::CHANGE, 1.0)]),
            (Model::Delay, &[(delay::SYNC_L, 0.0), (delay::CHANGE, 2.0)]),
            (Model::Reverb, &[]),
            (Model::Saturator, &[(saturator::COLOR, 1.0), (saturator::LOW, 40.0), (saturator::HIGH, 40.0)]),
            (Model::Limiter, &[(limiter::GAIN, 12.0)]),
            (Model::Limiter, &[(limiter::MAXIMIZE, 1.0), (limiter::AUTO, 0.0)]),
        ];
        let mut bad = Vec::new();
        for (m, set) in setups {
            // What changes the latency is not automated.
            for (k, spec) in m.specs().iter().enumerate().filter(|s| !s.1.fixed) {
                let n = native(m, set);
                // It comes in gently: a start is a click too.
                let tone = |i: usize| sine(100.0)(i).map(|x| x * (i as f32 / 9_600.0).min(1.0).powi(2));
                // From one end to the other in a quarter of a second, and back in one jump.
                let sweep = |i: usize| vec![(k, ((i % 24_000) as f64 / 12_000.0).min(1.0))];
                let moved = click(&run(&n, tone, None, 72_000, sweep)[0], 6_000.0);
                // A hard cut of this sine is at -10 dB or so.
                // Harmonics that a setting makes on purpose are there when it stays too.
                let ends = [0.0, 0.5, 1.0].map(|v| click(&run(&n, tone, None, 72_000, |_| vec![(k, v)])[0], 6_000.0));
                if moved > ends.into_iter().fold(-50.0, f64::max) {
                    bad.push(format!("{} {}: {moved:.1} dB, still {ends:.1?}", m.name(), spec.name));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// Level of a sine in a sound, in dB, by correlation over the end of it.
    fn level(x: &[f32], freq: f64) -> f64 {
        let n = 48_000.min(x.len() / 2);
        let from = x.len() - n;
        let (mut a, mut b) = (0.0, 0.0);
        for (i, x) in x.iter().enumerate().skip(from) {
            let w = std::f64::consts::TAU * freq * i as f64 / 48_000.0;
            a += f64::from(*x) * w.sin();
            b += f64::from(*x) * w.cos();
        }
        20.0 * ((a * a + b * b).sqrt() * 2.0 / n as f64).max(1e-12).log10()
    }

    fn native(m: Model, set: &[(usize, f64)]) -> Native {
        let mut n = Native::new(m);
        set.iter().for_each(|(k, v)| n.set(*k, *v));
        n
    }

    const HALF: f64 = -6.020_6;

    #[test]
    fn the_eq_is_within_a_tenth_of_a_decibel_of_its_theory() {
        use nova_core::native::eq::*;
        // Transfer functions as the books give them, for the prototypes of each band.
        let theory = |kind: usize, w: f64, q: f64, db: f64| -> f64 {
            let a = 10f64.powf(db / 40.0);
            let size = |c: [f64; 3]| (c[0] - c[2] * w * w).hypot(c[1] * w);
            let (re, im) = (
                size(match kind {
                    LOW_CUT_12 => [0.0, 0.0, 1.0],
                    HIGH_CUT_12 => [1.0, 0.0, 0.0],
                    NOTCH => [1.0, 0.0, 1.0],
                    BELL => [1.0, a / q, 1.0],
                    LOW_SHELF => [a * a, a * a.sqrt() / q, a],
                    _ => [a, a * a.sqrt() / q, a * a],
                }),
                size(match kind {
                    BELL => [1.0, 1.0 / (a * q), 1.0],
                    LOW_SHELF => [1.0, a.sqrt() / q, a],
                    HIGH_SHELF => [a, a.sqrt() / q, 1.0],
                    _ => [1.0, 1.0 / q, 1.0],
                }),
            );
            20.0 * (re / im).max(1e-9).log10()
        };
        // The bilinear transform bends the frequencies near half the rate: the theory is read
        // where the filter reads it.
        let warp = |f: f64| (std::f64::consts::PI * f / 48_000.0).tan();
        let mut worst = 0.0f64;
        for (kind, freq, q, db) in [
            (LOW_CUT_12, 200.0, 0.71, 0.0),
            (LOW_SHELF, 150.0, 0.71, 9.0),
            (LOW_SHELF, 150.0, 1.5, -12.0),
            (BELL, 1_000.0, 0.71, 15.0),
            (BELL, 3_000.0, 6.0, -15.0),
            (BELL, 60.0, 18.0, 6.0),
            (NOTCH, 500.0, 2.0, 0.0),
            (HIGH_SHELF, 6_000.0, 0.71, 7.5),
            (HIGH_CUT_12, 4_000.0, 3.0, 0.0),
        ] {
            let mut n = Native::new(Model::Eq);
            (0..4).for_each(|b| n.set(band(0, b, ON), 0.0));
            [(ON, 1.0), (KIND, kind as f64), (FREQ, freq), (GAIN, db), (Q, q)]
                .into_iter()
                .for_each(|(k, v)| n.set(band(0, 2, k), v));
            for f in [31.0, 60.0, 200.0, 480.0, 1_000.0, 2_900.0, 6_000.0, 12_000.0, 18_000.0] {
                let got = level(&run(&n, sine(f), None, 96_000, |_| vec![])[0], f) - HALF;
                let want = theory(kind, warp(f) / warp(freq), q, db);
                // Far down, only the noise of the measure is left.
                if want > -60.0 {
                    worst = worst.max((got - want).abs());
                    assert!((got - want).abs() < 0.1, "kind {kind} at {f}: {got:.3} for {want:.3}");
                }
                let drawn = {
                    let v: Vec<f64> = n.model.specs().iter().zip(n.values()).map(|(s, v)| s.plain(v)).collect();
                    nova_dsp::eq::response(&v, 0, f, 48_000.0)
                };
                assert!((got - drawn).abs() < 0.1 || want < -60.0, "drawn {drawn:.3}, heard {got:.3}");
            }
        }
        println!("EQ: {worst:.4} dB away at most");
    }

    #[test]
    fn steep_cuts_and_sides_of_the_eq() {
        use nova_core::native::eq::*;
        let cut = |set: &[(usize, f64)]| {
            let mut n = native(Model::Eq, set);
            (0..4).for_each(|b| n.set(band(0, b, ON), 0.0));
            (0..4).for_each(|b| n.set(band(1, b, ON), 0.0));
            n
        };
        let mut n = cut(&[]);
        [(ON, 1.0), (KIND, LOW_CUT_48 as f64), (FREQ, 800.0), (Q, 0.5f64.sqrt())]
            .into_iter()
            .for_each(|(k, v)| n.set(band(0, 0, k), v));
        let at = |n: &Native, f: f64| level(&run(n, sine(f), None, 96_000, |_| vec![])[0], f) - HALF;
        // Butterworth: 3 dB down at the cut, 48 dB an octave below.
        assert!((at(&n, 800.0) + 3.01).abs() < 0.05, "{}", at(&n, 800.0));
        assert!((at(&n, 400.0) + 48.2).abs() < 0.3, "{}", at(&n, 400.0));
        // Twice as fast inside, the same outside.
        n.set(OVERSAMPLE, 1.0);
        assert!((at(&n, 800.0) + 3.01).abs() < 0.05);
        // On the side only, the middle does not move.
        let mut n = cut(&[(MODE, 2.0)]);
        n.set(band(1, 1, ON), 1.0);
        n.set(band(1, 1, GAIN), 12.0);
        n.set(band(1, 1, FREQ), 1_000.0);
        let mid = run(&n, sine(1_000.0), None, 96_000, |_| vec![]);
        assert!((level(&mid[0], 1_000.0) - HALF).abs() < 0.01);
        let s = sine(1_000.0);
        let side = run(&n, |i| [s(i)[0], -s(i)[1]], None, 96_000, |_| vec![]);
        assert!((level(&side[1], 1_000.0) - HALF - 12.0).abs() < 0.05);
    }

    #[test]
    fn the_compressor_follows_its_curve() {
        use nova_core::native::compressor::*;
        let mut worst = 0.0f64;
        for (ratio, knee, mode) in
            [(4.0, 0.0, 0.0), (2.0, 12.0, 0.0), (f64::INFINITY, 6.0, 0.0), (8.0, 6.0, 1.0), (1.5, 6.0, 2.0)]
        {
            let set = [(THRESHOLD, -30.0), (RATIO, ratio), (KNEE, knee), (MODE, mode), (RELEASE, 300.0), (ATTACK, 1.0)];
            let n = native(Model::Compressor, &set);
            for db in [-50.0, -36.0, -31.0, -29.0, -24.0, -12.0, -3.0] {
                let g = 10f64.powf(db / 20.0) as f32 * 2.0;
                let s = sine(1_000.0);
                let got = level(&run(&n, |i| s(i).map(|x| x * g), None, 144_000, |_| vec![])[0], 1_000.0) - db;
                // The power of a sine is 3 dB under its peak.
                let x = if mode == 1.0 { db - 3.010_3 } else { db };
                let slope = if mode == 2.0 { ratio - 1.0 } else { 1.0 / ratio - 1.0 };
                let over = x + 30.0;
                let want = match over {
                    o if o <= -knee / 2.0 => 0.0,
                    o if o < knee / 2.0 => slope * (o + knee / 2.0).powi(2) / (2.0 * knee),
                    o => slope * o,
                };
                worst = worst.max((got - want).abs());
                assert!((got - want).abs() < 0.2, "1:{ratio} knee {knee} mode {mode} at {db}: {got:.3} for {want:.3}");
            }
        }
        println!("Compressor: {worst:.3} dB away at most");
        // A side-chain makes room for itself.
        let n = native(Model::Compressor, &[(THRESHOLD, -30.0), (RATIO, 4.0), (KNEE, 0.0), (RELEASE, 300.0)]);
        let key = |i: usize| if i < 96_000 { 0.0 } else { sine(200.0)(i)[0] };
        let x = run(&n, sine(1_000.0), Some(&key), 240_000, |_| vec![]);
        assert!((level(&x[0][..90_000], 1_000.0) - HALF).abs() < 0.01);
        assert!((level(&x[0], 1_000.0) - HALF + 0.75 * (30.0 + HALF)).abs() < 0.3);
    }

    /// A sound that keeps a limiter busy.
    fn bursts(i: usize) -> [f32; 2] {
        let noise = |k: usize| ((k as u32).wrapping_mul(2_654_435_761) >> 8) as f32 / (1 << 23) as f32 - 1.0;
        let loud = if (i / 3_000).is_multiple_of(3) { 2.5 } else { 0.4 };
        [noise(i) * loud, noise(i * 7 + 3) * loud * 0.7]
    }

    #[test]
    fn nothing_goes_over_the_limit() {
        use nova_core::native::limiter::*;
        let top = 10f32.powf(-1.0 / 20.0);
        for routing in [0.0, 1.0] {
            for (link, auto) in [(100.0, 1.0), (0.0, 0.0)] {
                let set =
                    [(CEILING, -1.0), (GAIN, 6.0), (LINK, link), (AUTO, auto), (RELEASE, 20.0), (ROUTING, routing)];
                let x = run(&native(Model::Limiter, &set), bursts, None, 96_000, |_| vec![]);
                let peak = x.iter().flatten().fold(0.0f32, |a, x| a.max(x.abs()));
                assert!(
                    peak <= top * 1.000_01 && peak > top * if routing == 0.0 { 0.98 } else { 0.8 },
                    "{peak} for {top}, routing {routing}"
                );
            }
        }
        // Below the ceiling, nothing happens.
        let n = native(Model::Limiter, &[]);
        let x = run(&n, sine(440.0), None, 48_000, |_| vec![]);
        let late = latency(Model::Limiter, &n.values().collect::<Vec<_>>(), 48_000);
        assert_eq!(late, 144 + 12);
        assert!((late..48_000).all(|i| (x[0][i] - sine(440.0)(i - late)[0]).abs() < 1e-6));
        // A sine at a quarter of the rate, between its samples: 3 dB over what they say.
        let hidden = |i: usize| [((i as f32 + 0.5) * std::f32::consts::FRAC_PI_2).sin(); 2];
        let run_mode = |mode: f64| {
            let x = run(&native(Model::Limiter, &[(MODE, mode), (CEILING, -3.0)]), hidden, None, 48_000, |_| vec![]);
            level(&x[0], 12_000.0)
        };
        assert!((run_mode(0.0) + 0.0).abs() < 0.1, "{}", run_mode(0.0));
        assert!((run_mode(2.0) + 3.0).abs() < 0.1, "{}", run_mode(2.0));
    }

    fn impulse(i: usize) -> [f32; 2] {
        [if i == 0 { 1.0 } else { 0.0 }; 2]
    }

    #[test]
    fn echoes_come_on_time() {
        use nova_core::native::delay::*;
        // Three sixteenths at 120 BPM on the left, a fifth late on the right.
        let n = native(Model::Delay, &[(MIX, 100.0), (FILTER, 0.0), (FEEDBACK, 50.0), (OFFSET_R, 20.0)]);
        let x = run(&n, impulse, None, 60_000, |_| vec![]);
        let heard =
            |x: &[f32]| x.iter().enumerate().filter(|x| x.1.abs() > 0.1).map(|x| (x.0, *x.1)).collect::<Vec<_>>();
        assert_eq!(heard(&x[0]), [(18_000, 1.0), (36_000, 0.5), (54_000, 0.25)]);
        assert_eq!(heard(&x[1]), [(21_600, 1.0), (43_200, 0.5)]);
        // From side to side.
        let n = native(Model::Delay, &[(MIX, 100.0), (FILTER, 0.0), (FEEDBACK, 50.0), (PING_PONG, 1.0)]);
        let x = run(&n, impulse, None, 60_000, |_| vec![]);
        assert_eq!(heard(&x[0]), [(18_000, 1.0), (54_000, 0.25)]);
        assert_eq!(heard(&x[1]), [(36_000, 0.5)]);
        // Frozen, it repeats what it holds and takes nothing more.
        let n = native(Model::Delay, &[(MIX, 100.0), (FEEDBACK, 0.0), (SYNC_L, 0.0), (TIME_L, 100.0), (FILTER, 0.0)]);
        let s = sine(440.0);
        let x = run(
            &n,
            |i| if i < 9_600 { s(i) } else { [0.9; 2] },
            None,
            96_000,
            |i| vec![(FREEZE, if i >= 9_600 { 1.0 } else { 0.0 })],
        );
        for i in (20_000..90_000).step_by(37) {
            assert!((x[0][i] - x[0][i + 4_800]).abs() < 1e-3, "{i}");
        }
        assert!(level(&x[0][..60_000], 440.0) > -8.0);
    }

    #[test]
    fn the_reverb_dies_in_the_time_it_says() {
        use nova_core::native::reverb::*;
        for (seconds, size, density) in [(0.5, 20.0, 3.0), (1.5, 100.0, 3.0), (4.0, 300.0, 1.0)] {
            let set = [
                (DECAY, seconds * 1_000.0),
                (SIZE, size),
                (LOW_SHELF, 0.0),
                (HIGH_SHELF, 0.0),
                (MIX, 100.0),
                (REFLECT, -30.0),
                (DENSITY, density),
                (HIGH_CUT, 0.0),
                (LOW_CUT, 0.0),
            ];
            let n = native(Model::Reverb, &set);
            let x = run(&n, impulse, None, (seconds * 48_000.0 * 1.5) as usize, |_| vec![]);
            // What is left of the energy, and how long it takes from -5 to -35 dB.
            let mut left: Vec<f64> = x[0]
                .iter()
                .rev()
                .scan(0.0, |a, x| {
                    *a += f64::from(*x).powi(2);
                    Some(*a)
                })
                .collect();
            left.reverse();
            let when =
                |db: f64| left.iter().position(|e| *e < left[0] * 10f64.powf(db / 10.0)).unwrap() as f64 / 48_000.0;
            let took = 2.0 * (when(-35.0) - when(-5.0));
            println!("Reverb: {took:.2} s for {seconds} s");
            assert!((took / seconds - 1.0).abs() < 0.1, "{took} for {seconds}");
        }
        // Frozen, it does not die, and does not grow.
        let n = native(Model::Reverb, &[(MIX, 100.0)]);
        let x = run(
            &n,
            |i| if i < 48_000 { bursts(i) } else { [0.0; 2] },
            None,
            48_000 * 12,
            |i| vec![(FREEZE, if i > 40_000 { 1.0 } else { 0.0 })],
        );
        let power = |from: usize| x[0][from..from + 48_000].iter().map(|x| f64::from(*x).powi(2)).sum::<f64>();
        let kept = 10.0 * (power(48_000 * 11) / power(48_000 * 2)).log10();
        assert!(kept.abs() < 0.5, "{kept} dB after nine seconds");
    }

    #[test]
    fn curves_bend_and_do_not_fold_back() {
        use nova_core::native::saturator::*;
        for c in 0..8 {
            // Small sounds pass, or nearly.
            let v: Vec<f64> = native(Model::Saturator, &[(CURVE, c as f64)]).values().collect();
            let v = plain(Model::Saturator, &v);
            assert!((nova_dsp::saturator::curve(&v, 1e-3) / 1e-3 - 1.0).abs() < 0.6, "curve {c}");
            assert_eq!(nova_dsp::saturator::curve(&v, -0.7), -nova_dsp::saturator::curve(&v, 0.7));
        }
        // The seventh harmonic of 5 kHz is over half the rate: it comes back at 13 kHz.
        let fold = |over: f64| {
            let set = [(DRIVE, 24.0), (CURVE, 6.0), (OVERSAMPLE, over)];
            level(&run(&native(Model::Saturator, &set), sine(5_000.0), None, 96_000, |_| vec![])[0], 13_000.0)
        };
        println!("Saturator: alias at {:.0} dB, {:.0} dB oversampled", fold(0.0), fold(1.0));
        assert!(fold(1.0) < fold(0.0) - 25.0);
        // "Color" gives back what it took when nothing is bent.
        let set = [(DRIVE, -36.0), (CURVE, 6.0), (COLOR, 1.0), (LOW, 80.0), (HIGH, -60.0)];
        for f in [60.0, 1_000.0, 9_000.0] {
            let l = level(&run(&native(Model::Saturator, &set), sine(f), None, 96_000, |_| vec![])[0], f);
            assert!((l - HALF + 36.0).abs() < 0.05, "{f}: {l}");
        }
    }

    #[test]
    fn the_filter_goes_where_it_is_sent() {
        use nova_core::native::filter::*;
        let at = |set: &[(usize, f64)], f: f64| {
            level(&run(&native(Model::Filter, set), sine(f), None, 96_000, |_| vec![])[0], f) - HALF
        };
        assert!(at(&[(FREQ, 1_000.0)], 4_000.0) < -46.0);
        assert!(at(&[(FREQ, 1_000.0), (KIND, 1.0)], 250.0) < -46.0);
        assert!(at(&[(FREQ, 1_000.0), (SLOPE, 0.0)], 100.0).abs() < 0.05);
        assert!(at(&[(FREQ, 1_000.0), (SLOPE, 0.0), (RES, 50.0)], 1_000.0) > 8.0);
        // Morph passes through all the kinds.
        for (morph, kind) in [(0.0, 0.0), (25.0, 2.0), (50.0, 1.0), (75.0, 3.0), (100.0, 0.0)] {
            for f in [300.0, 3_000.0] {
                let a = at(&[(FREQ, 1_000.0), (KIND, 4.0), (MORPH, morph)], f);
                let b = at(&[(FREQ, 1_000.0), (KIND, kind)], f);
                assert!((a - b).abs() < 0.01, "{morph}: {a} {b}");
            }
        }
        // The level opens it: half of eight octaves for a sine at half the level.
        let open = at(&[(FREQ, 250.0), (ENV_AMOUNT, 100.0), (ENV_RELEASE, 1_000.0)], 1_000.0);
        assert!(open > -1.0, "{open}");
    }
}
