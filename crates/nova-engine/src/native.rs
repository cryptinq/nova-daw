//! Runs the devices of Nova: their DSP is in `nova-dsp`, and takes its controls in their own
//! units every few samples. Here they glide there without a click.

use nova_core::native::{Model, Role, Spec};
use nova_dsp::effect::{Context, Effect, STEP};

use crate::graph::{Block, Processor};

/// Time that a continuous control takes to get most of the way.
const GLIDE_SECONDS: f64 = 0.004;
/// Half of the fade that hides the jump of a choice.
const DUCK_SECONDS: f64 = 0.003;

/// What the device adds to the latency of its track.
pub fn latency(_model: Model, _values: &[f64], _rate: u32) -> usize {
    0
}

fn effect(m: Model) -> Box<dyn Effect> {
    match m {
        Model::Utility => Box::<nova_dsp::utility::Utility>::default(),
    }
}

/// Allocates.
pub fn build(m: Model, values: &[f64]) -> Box<dyn Processor> {
    match m.role() {
        Role::Audio => Box::new(Audio::new(m, effect(m), values)),
        Role::Midi | Role::Instrument => unreachable!("no such device yet"),
    }
}

/// The controls of a device, on their way from what they were to what is asked.
#[derive(Debug)]
pub(crate) struct Controls {
    specs: &'static [Spec],
    /// Places, from 0 to 1.
    to: Vec<f64>,
    now: Vec<f64>,
    /// In the unit of each.
    pub plain: Vec<f64>,
    started: bool,
}

impl Controls {
    pub fn new(m: Model, values: &[f64]) -> Controls {
        let specs = m.specs();
        let plain = specs.iter().zip(values).map(|(s, v)| s.plain(*v)).collect();
        Controls { specs, to: values.to_vec(), now: values.to_vec(), plain, started: false }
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
            let near = (to - now).abs() < 1e-5;
            self.now[k] = if s.is_discrete() || near || !self.started { to } else { now + (to - now) * glide };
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
}

impl Audio {
    fn new(model: Model, effect: Box<dyn Effect>, values: &[f64]) -> Audio {
        Audio { effect, controls: Controls::new(model, values), phase: 0, duck: 1.0, ducking: false }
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
                self.ducking = self.controls.started && self.controls.jumps(|k| effect.glides(k)) && !silent;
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
        let mut p = build(n.model, &values);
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
        for m in Model::ALL.into_iter().filter(|m| m.role() == Role::Audio) {
            for (k, spec) in m.specs().iter().enumerate() {
                let n = Native::new(m);
                // From one end to the other in a quarter of a second, and back in one jump.
                let sweep = |i: usize| vec![(k, ((i % 24_000) as f64 / 12_000.0).min(1.0))];
                let still = click(&run(&n, sine(100.0), None, 72_000, |_| vec![])[0], 6_000.0);
                let moved = click(&run(&n, sine(100.0), None, 72_000, sweep)[0], 6_000.0);
                // A hard cut of this sine is at -10 dB or so.
                println!("{:?} {}: {still:.0} dB still, {moved:.0} dB moving", m, spec.name);
                assert!(moved < -50.0, "{} {}: {moved:.1} dB", m.name(), spec.name);
            }
        }
    }
}
