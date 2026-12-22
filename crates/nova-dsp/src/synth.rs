//! A subtractive synthesizer: two oscillators and noise, a low-pass and a high-pass, two
//! envelopes, a slow oscillator, and what moves what.

use nova_core::midi::Message;
use nova_core::native::QUARTERS;
use nova_core::native::synth::*;

use crate::blep::{self, Wave};
use crate::effect::{Context, Glide, gain};
use crate::envelope::{Envelope, Times};
use crate::filter::{Shape, Svf};
use crate::instrument::{
    Ask, Dice, Instrument, Key, Keys, Life, SLOTS, Slide, Sound, Voiced, begin, end_all, let_go, lift,
};
use crate::lfo::{Clock, wave};

const COUNTS: [usize; 6] = [4, 8, 12, 16, 24, 32];
/// Voices of one note at most.
const LAYERS: usize = 4;
/// Key that key tracking turns around: C3.
const CENTER: f64 = 60.0;
/// Reach of the modulations, at 100 %.
const FREQ_OCTAVES: f64 = 10.0;
const PITCH_SEMITONES: f64 = 24.0;
const DETUNE_SEMITONES: f64 = 12.0;
const RATE_OCTAVES: f64 = 4.0;
/// Reach of "Drift", at 100 %.
const DRIFT_SEMITONES: f64 = 0.5;
const DRIFT_OCTAVES: f64 = 0.3;
/// Of the unison, at 100 %.
const UNISON_SEMITONES: f64 = 0.6;
/// Below this, the high-pass is out of the way.
const HIGH_PASS_OFF: f64 = 10.5;

const MONO: usize = 1;
const STEREO: usize = 2;
const UNISON: usize = 3;

#[derive(Debug, Clone, Default)]
struct Voice {
    life: Life,
    /// Of both oscillators, for each layer.
    phase: [[f64; 2]; LAYERS],
    speed: [[Glide; 2]; LAYERS],
    /// How far each layer is from the pitch, and what that wanders by.
    drift: [f64; LAYERS],
    layers: usize,
    env: [Envelope; 2],
    /// Place in the cycle of the second envelope, when it goes around.
    cycle: f64,
    lfo: Clock,
    age: f64,
    pitch: Slide,
    noise: u64,
    gains: [Glide; 3],
    shape: Glide,
    level: Glide,
    /// Sides of each layer.
    sides: [[Glide; 2]; LAYERS],
    low: [Svf; 2],
    high: Svf,
    /// Values of the sources, as they were last.
    sources: [f64; 8],
}

impl Voiced for Voice {
    fn life(&self) -> &Life {
        &self.life
    }

    fn life_mut(&mut self) -> &mut Life {
        &mut self.life
    }

    fn release(&mut self) {
        self.env.iter_mut().for_each(Envelope::release);
    }
}

#[derive(Debug)]
pub struct Synth {
    v: Vec<f64>,
    voices: Vec<Voice>,
    keys: Keys,
    lfo: Clock,
}

impl Synth {
    /// Allocates.
    pub fn new(v: &[f64]) -> Synth {
        blep::prepare();
        Synth { v: v.to_vec(), voices: vec![Voice::default(); SLOTS], keys: Keys::default(), lfo: Clock::default() }
    }

    fn start(&mut self, k: Key) {
        let v = &self.v;
        let mode = v[VOICE_MODE] as usize;
        let layers = [1, LAYERS, 2, LAYERS][mode];
        let most = if mode == MONO { 1 } else { (COUNTS[v[VOICES] as usize] / layers).max(1) };
        let glide = v[GLIDE] / 1e3;
        if mode == MONO
            && let Some(x) = self.voices.iter_mut().find(|x| x.life.on && !x.life.choked && x.life.is_held())
        {
            x.life = Life { born: x.life.born, gain: x.life.gain, on: true, down: true, ..life(k) };
            x.pitch.go(f64::from(k.key), glide);
            if v[LEGATO] < 0.5 {
                x.again();
            }
            return;
        }
        let i = begin(&mut self.voices, k, most, self.keys.count);
        let count = self.keys.count;
        let x = &mut self.voices[i];
        let life = x.life;
        let mut dice = Dice::new(count);
        *x = Voice { life, layers, noise: dice.0, ..Voice::default() };
        for l in 0..LAYERS {
            x.drift[l] = dice.draw();
            if v[RETRIG] < 0.5 {
                x.phase[l] = [0, 1].map(|_| dice.draw() * 0.5 + 0.5);
            }
        }
        x.pitch.jump(f64::from(k.key));
        x.again();
    }
}

fn life(k: Key) -> Life {
    Life { channel: k.channel, key: k.key, velocity: k.velocity, ..Life::default() }
}

impl Instrument for Synth {
    fn set(&mut self, v: &[f64], _: Option<&Sound<'_>>) {
        self.v.copy_from_slice(v);
    }

    fn hear(&mut self, channel: u8, m: Message, _: Option<&Sound<'_>>, _: &Context<'_>) {
        match self.keys.hear(channel, m) {
            Ask::Start(k) => self.start(k),
            Ask::Release(k) => {
                // Alone, it goes back to the key that is still down.
                if self.v[VOICE_MODE] as usize == MONO
                    && let Some(back) = self.keys.top()
                    && let Some(x) = self.voices.iter_mut().find(|x| x.life.on && x.life.down && x.life.key == k.key)
                {
                    (x.life.key, x.life.channel) = (back.key, back.channel);
                    x.pitch.go(f64::from(back.key), self.v[GLIDE] / 1e3);
                    return;
                }
                let_go(&mut self.voices, k, self.keys.pedal[usize::from(channel & 15)]);
            }
            Ask::Lift(c) => lift(&mut self.voices, c),
            Ask::Silence => end_all(&mut self.voices, true),
            Ask::ReleaseAll => end_all(&mut self.voices, false),
            Ask::Nothing => {}
        }
    }

    fn run(&mut self, io: [&mut [f32]; 2], _: Option<&Sound<'_>>, cx: &Context<'_>) {
        let v = &self.v;
        let n = io[0].len();
        // Without a note there is no ratio to follow.
        self.lfo.run(n, hertz(v, LFO_PLACES, 1.0, cx), synced(v, LFO_PLACES), cx);
        let [l, r] = io;
        for x in self.voices.iter_mut().filter(|x| x.life.on) {
            x.run([&mut *l, &mut *r], v, &self.keys, self.lfo, cx);
        }
    }

    fn glides(&self, k: usize) -> bool {
        matches!(k, OSC1_OCTAVE | OSC2_OCTAVE | RETRIG | LFO_RETRIG | VOICE_MODE | VOICES | LEGATO | BEND | NOTE_BEND)
    }

    fn is_silent(&self) -> bool {
        self.voices.iter().all(|x| !x.life.on)
    }
}

/// Places of the controls of a speed: how it is given, in hertz, as a ratio of the note, as a
/// time, in divisions of the song.
type Places = [usize; 5];
const LFO_PLACES: Places = [LFO_MODE, LFO_RATE, LFO_RATIO, LFO_TIME, LFO_DIVISION];
const CYCLE_PLACES: Places = [CYCLE_MODE, CYCLE_RATE, CYCLE_RATIO, CYCLE_TIME, CYCLE_DIVISION];

fn hertz(v: &[f64], p: Places, note: f64, cx: &Context<'_>) -> f64 {
    match v[p[0]] as usize {
        0 => v[p[1]],
        1 => v[p[2]] * note,
        2 => 1_000.0 / v[p[3]],
        _ => cx.bpm / 60.0 / QUARTERS[v[p[4]] as usize],
    }
}

fn synced(v: &[f64], p: Places) -> Option<f64> {
    (v[p[0]] as usize == 3).then(|| QUARTERS[v[p[4]] as usize])
}

/// The second envelope when it goes around, from 0 to 1: up, a pause at the top, down.
pub fn cycle(at: f64, tilt: f64, hold: f64) -> f64 {
    let hold = hold.min(0.98);
    let up = (1.0 - hold) * tilt.clamp(0.01, 0.99);
    let down = 1.0 - hold - up;
    match at {
        p if p < up => p / up,
        p if p < up + hold => 1.0,
        p => (1.0 - p) / down,
    }
}

impl Voice {
    fn again(&mut self) {
        self.env.iter_mut().for_each(Envelope::start);
        (self.cycle, self.age, self.lfo.at) = (0.0, 0.0, 0.0);
    }

    /// What the sources say now.
    fn listen(&mut self, v: &[f64], keys: &Keys, lfo: Clock, cx: &Context<'_>, seconds: f64) {
        let c = usize::from(self.life.channel & 15);
        let note = 440.0 * ((self.pitch.now - 69.0) / 12.0).exp2();
        let moved = |s: &[f64; 8], target: usize| targeted(v, s, target);
        let faster = |x: f64| (x * RATE_OCTAVES).exp2();
        let second = if v[CYCLE] > 0.5 {
            let hz = hertz(v, CYCLE_PLACES, note, cx) * faster(moved(&self.sources, 10));
            self.cycle = (self.cycle + hz * seconds).fract();
            // It ends with the note.
            cycle(self.cycle, v[TILT] / 100.0, v[HOLD] / 100.0)
        } else {
            let t = Times::new([v[ATTACK2], v[DECAY2], v[RELEASE2]], v[SUSTAIN2] / 100.0);
            self.env[1].step(seconds * cx.rate, &t, 0.0, cx.rate)
        };
        let shape = v[LFO_SHAPE] as usize;
        let hz = hertz(v, LFO_PLACES, note, cx) * faster(moved(&self.sources, 9));
        self.lfo.at += hz * seconds;
        let once = self.lfo.at.min(1.0);
        let slow = match shape {
            // Those start with each note and go once.
            7 => 1.0 - once,
            8 => (1.0 - once).powi(4),
            // Moved, or tied to the note, it is that of the note.
            _ if v[LFO_RETRIG] > 0.5 || v[LFO_MODE] as usize == 1 => wave(shape, self.lfo.at),
            _ => wave(shape, lfo.at),
        };
        self.sources = [
            self.env[0].value,
            second,
            slow * v[LFO_AMOUNT] / 100.0,
            (self.pitch.now - CENTER) / 60.0,
            self.life.velocity,
            keys.wheel[c],
            keys.pressure[c],
            keys.slide[c],
        ];
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], v: &[f64], keys: &Keys, lfo: Clock, cx: &Context<'_>) {
        let n = l.len();
        let (rate, seconds) = (cx.rate, n as f64 / cx.rate);
        self.listen(v, keys, lfo, cx, seconds);
        let s = self.sources;
        let to = |target: usize| targeted(v, &s, target);
        let from = |source: usize, amount: usize| s[v[source] as usize] * v[amount] / 100.0;
        self.age += seconds;

        let drift = v[DRIFT] / 100.0;
        let mode = v[VOICE_MODE] as usize;
        let bend = if v[NOTE_BEND] > 0.5 || self.life.channel == 0 {
            keys.bend[usize::from(self.life.channel & 15)] * v[BEND]
        } else {
            0.0
        };
        let base = self.pitch.step(seconds)
            + v[TRANSPOSE]
            + bend
            + (from(PITCH_SOURCE1, PITCH_AMOUNT1) + from(PITCH_SOURCE2, PITCH_AMOUNT2)) * PITCH_SEMITONES;
        let detune = v[OSC2_DETUNE] + to(4) * DETUNE_SEMITONES;
        for k in 0..self.layers {
            // Each voice wanders slowly around its own place.
            let sway = (self.age * (0.3 + 0.13 * k as f64) + self.drift[k] * 7.0).sin();
            let apart = match mode {
                UNISON => (k as f64 / 1.5 - 1.0) * UNISON_SEMITONES * v[STRENGTH] / 100.0,
                _ => 0.0,
            };
            let off = |i: f64| (self.drift[k] * 0.7 + sway * 0.3) * DRIFT_SEMITONES * drift * (1.0 - 0.6 * i) + apart;
            let hz = |p: f64| 440.0 * ((p - 69.0) / 12.0).exp2() / rate;
            self.speed[k][0].aim(hz(base + off(0.0) + 12.0 * v[OSC1_OCTAVE]).min(0.45));
            self.speed[k][1].aim(hz(base + off(1.0) + 12.0 * v[OSC2_OCTAVE] + detune).min(0.45));
            // Where it stands, and how loud it is among the others.
            let (place, loud) = match mode {
                MONO => (0.0, if k == 0 { 1.0 } else { v[THICKNESS] / 100.0 * 0.6 }),
                STEREO => ((k as f64 * 2.0 - 1.0) * v[SPREAD] / 100.0, 0.5f64.sqrt()),
                UNISON => ((k as f64 / 1.5 - 1.0) * 0.7, 0.5),
                _ => (0.0, 1.0),
            };
            self.sides[k][0].aim(loud * (1.0 - place).min(1.0));
            self.sides[k][1].aim(loud * (1.0 + place).min(1.0));
        }

        let on = [OSC1_ON, OSC2_ON, NOISE_ON].map(|k| v[k] > 0.5);
        let louder = |x: f64| (1.0 + x).clamp(0.0, 2.0);
        for (k, (own, target)) in [(OSC1_GAIN, 1), (OSC2_GAIN, 3), (NOISE_GAIN, 5)].into_iter().enumerate() {
            self.gains[k].aim(if on[k] { gain(v[own]) * louder(to(target)) } else { 0.0 });
        }
        self.shape.aim((v[OSC1_SHAPE] / 100.0 + from(SHAPE_SOURCE, SHAPE_AMOUNT) + to(2)).clamp(0.0, 1.0));
        let velocity = 1.0 - v[VEL_VOLUME] / 100.0 * (1.0 - self.life.velocity * self.life.velocity);
        self.level.aim(gain(v[VOLUME]) * velocity * louder(to(11)));

        let two = v[SLOPE] > 0.5;
        let octaves = v[KEY] * (self.pitch.now - CENTER) / 12.0
            + (from(FREQ_SOURCE1, FREQ_AMOUNT1) + from(FREQ_SOURCE2, FREQ_AMOUNT2) + to(6)) * FREQ_OCTAVES
            + self.drift[0] * drift * DRIFT_OCTAVES;
        let freq = (v[FREQ] * octaves.exp2()).clamp(10.0, 22_000.0);
        let more = 30f64.powf((v[RES] / 100.0 + to(7)).clamp(0.0, 1.0));
        let q = if two { [0.541_2, 1.306_6 * more] } else { [0.5f64.sqrt() * more, 1.0] };
        self.low.iter_mut().zip(q).for_each(|(f, q)| f.set(Shape::low_pass(freq, q, rate)));
        let high = (v[HIGH_PASS] * (to(8) * FREQ_OCTAVES).exp2()).clamp(1.0, 20_000.0);
        // Out of the way, it lets the lowest notes through whole.
        let high = if high < HIGH_PASS_OFF { 1.0 } else { high };
        self.high.set(Shape::high_pass(high, 0.5f64.sqrt(), rate));

        let waves = (Wave::FIRST[v[OSC1_KIND] as usize], Wave::SECOND[v[OSC2_KIND] as usize]);
        let through = [OSC1_FILTER, OSC2_FILTER, NOISE_FILTER].map(|k| v[k] > 0.5);
        let amp = Times::new([v[ATTACK].max(0.5), v[DECAY], v[RELEASE]], v[SUSTAIN] / 100.0);
        let mut noise = Dice(self.noise);
        for (l, r) in l.iter_mut().zip(r) {
            let gains = [self.gains[0].step(), self.gains[1].step(), self.gains[2].step()];
            let shape = self.shape.step();
            // What goes through the low-pass, and what goes around it.
            let mut wet = [0.0; 2];
            let mut dry = [0.0; 2];
            let mut add = |k: usize, x: [f64; 2]| {
                let to = if through[k] { &mut wet } else { &mut dry };
                to[0] += x[0] * gains[k];
                to[1] += x[1] * gains[k];
            };
            for k in 0..self.layers {
                let sides = [self.sides[k][0].step(), self.sides[k][1].step()];
                let (a, b) = (self.speed[k][0].step(), self.speed[k][1].step());
                if gains[0] > 0.0 && sides[0] + sides[1] > 0.0 {
                    let x = waves.0.at(self.phase[k][0], a, shape);
                    add(0, sides.map(|s| s * x));
                }
                if gains[1] > 0.0 && sides[0] + sides[1] > 0.0 {
                    let x = waves.1.at(self.phase[k][1], b, 0.0);
                    add(1, sides.map(|s| s * x));
                }
                self.phase[k] = [(self.phase[k][0] + a).fract(), (self.phase[k][1] + b).fract()];
            }
            if gains[2] > 0.0 {
                add(2, [noise.draw(), noise.draw()]);
            }
            let mut y = self.low[0].next(wet);
            let z = self.low[1].next_saturated(y);
            if two {
                y = z;
            }
            let y = self.high.next([y[0] + dry[0], y[1] + dry[1]]);
            let g = self.env[0].step(1.0, &amp, 0.0, rate) * self.life.step(rate) * self.level.step();
            *l += (y[0] * g) as f32;
            *r += (y[1] * g) as f32;
        }
        self.noise = noise.0;
        if self.env[0].is_off() || self.life.choked && self.life.gain <= 0.0 {
            self.life.on = false;
        }
    }
}

/// Sum of what the three free routes send to a target.
fn targeted(v: &[f64], s: &[f64; 8], target: usize) -> f64 {
    let routes = [(SOURCE1, TARGET1, AMOUNT1), (SOURCE2, TARGET2, AMOUNT2), (SOURCE3, TARGET3, AMOUNT3)];
    let sent = routes.iter().filter(|r| v[r.1] as usize == target);
    sent.map(|r| s[v[r.0] as usize] * v[r.2] / 100.0).sum()
}
