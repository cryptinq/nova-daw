//! A sampler: one sound on every key, whole or cut in slices, through a filter, three
//! envelopes and a slow oscillator.

use nova_core::arrangement::Asset;
use nova_core::midi::Message;
use nova_core::native::instruments::{
    BY_BEAT, BY_REGION, BY_TRANSIENT, CLASSIC, FIRST_SLICE, MAX_FOUND, MAX_SLICES, ROOT, SLICING,
};
use nova_core::native::sampler::*;
use nova_core::native::{QUARTERS, Sample};

use crate::analysis::Analysis;
use crate::auto_filter::{resonances, shape};
use crate::beats::{self, Accents};
use crate::effect::{Context, Glide, gain, pole};
use crate::envelope::{Envelope, Stage, Times};
use crate::filter::Svf;
use crate::instrument::{
    Ask, Dice, Instrument, Key, Keys, Life, SLOTS, Slide, Sound, Voiced, begin, end_all, let_go, lift,
};
use crate::kernel;
use crate::lfo::{Clock, wave};

/// Pitch wheel, in semitones (manual).
const BEND: f64 = 5.0;
/// The two voices of "Spread" are this far apart at most, in semitones.
const SPREAD_SEMITONES: f64 = 0.5;
/// Smallest fade at the end of what plays, and between two loops when they are moved.
const DECLICK_SECONDS: f64 = 0.002;
const MOVE_SECONDS: f64 = 0.010;
/// "Snap" looks this far for a zero crossing.
const SNAP_SECONDS: f64 = 0.02;

/// Where slices start, in frames of the file; the first is the start of the region. `bpm`: the
/// tempo of the song, for a sound that has none.
pub fn slices(v: &[f64], s: &Sample, file: &Asset, found: Option<&Analysis>, bpm: f64) -> Vec<i64> {
    let inside = |x: &i64| *x > s.from && *x < s.to;
    let rate = f64::from(file.rate.max(1));
    let mut out: Vec<i64> = match (v[SLICE_BY] as usize, found) {
        (BY_TRANSIENT, Some(a)) => {
            let strength = |t: i64| {
                let i = (t as f64 / a.rises.hop.max(1) as f64).round() as usize;
                let around = a.rises.all.iter().skip(i.saturating_sub(1)).take(3);
                around.copied().fold(0.0, f32::max)
            };
            let mut all: Vec<(f32, i64)> =
                a.transients.iter().filter(|t| inside(t)).map(|t| (strength(*t), *t)).collect();
            all.sort_by(|a, b| b.0.total_cmp(&a.0));
            // The region starts one by itself.
            let most = all.len().min(MAX_FOUND - 1);
            all.truncate((most as f64 * v[SENSITIVITY] / 100.0).round() as usize);
            all.into_iter().map(|t| t.1).collect()
        }
        (BY_BEAT, _) => {
            let seconds = file.frames as f64 / rate;
            let own = found.and_then(|a| {
                let long = (a.tempo > 0.0).then_some(a.tempo);
                long.or_else(|| Some(beats::loop_bars(&Accents::new(&a.rises, file.rate), seconds, 4.0, bpm)?.1))
            });
            let by = QUARTERS[v[DIVISION] as usize] * 60.0 / own.unwrap_or(bpm).max(1.0) * rate;
            let n = ((s.to - s.from) as f64 / by).ceil().min(MAX_SLICES as f64) as i64;
            (1..n).map(|i| s.from + (i as f64 * by).round() as i64).collect()
        }
        (BY_REGION, _) => {
            let n = v[REGIONS] as i64;
            (1..n).map(|i| s.from + (s.to - s.from) * i / n).collect()
        }
        _ => Vec::new(),
    };
    out.retain(|t| inside(t) && !s.dropped.contains(t));
    out.extend(s.cuts.iter().copied().filter(inside));
    out.push(s.from);
    out.sort_unstable();
    out.dedup();
    out.truncate(MAX_SLICES);
    out
}

/// What plays of a sound, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bounds {
    pub start: i64,
    pub end: i64,
    /// Length of the loop, that stops at the end; 0 for none.
    pub cycle: i64,
    /// How much of it fades into what precedes it.
    pub fade: i64,
}

/// Bounds of the region that the controls ask for.
pub fn bounds(v: &[f64], s: &Sound<'_>, rate: f64) -> Bounds {
    let len = (s.to - s.from).max(1) as f64;
    let start = s.from as f64 + v[START] / 100.0 * len;
    let end = (start + (v[LENGTH] / 100.0 * len).max(1.0)).min(s.to as f64);
    let snap = |x: f64| {
        let x = x.round() as i64;
        if v[SNAP] > 0.5 { zero(s.source.left, x, (SNAP_SECONDS * rate) as i64) } else { x }
    };
    let (start, end) = (snap(start), snap(end));
    let end = end.max(start + 1);
    let whole = v[MODE] as usize == CLASSIC && v[LOOP] > 0.5;
    let cycle = if !whole {
        0
    } else {
        let from = snap(end as f64 - (end - start) as f64 * v[LOOP_LENGTH] / 100.0);
        (end - from.max(start)).max(1)
    };
    // The fade reads what comes before the loop.
    let fade = (cycle as f64 * v[LOOP_FADE] / 100.0) as i64;
    Bounds { start, end, cycle, fade: fade.min(end - cycle) }
}

/// The zero crossing nearest to a frame, or the frame itself when none is near, or at an end.
fn zero(x: &[f32], at: i64, reach: i64) -> i64 {
    if at <= 0 || at >= x.len() as i64 {
        return at;
    }
    let crosses = |i: i64| {
        let get = |i: i64| usize::try_from(i).ok().and_then(|i| x.get(i)).copied().unwrap_or(0.0);
        get(i - 1) < 0.0 && get(i) >= 0.0
    };
    (0..reach).find_map(|d| [at - d, at + d].into_iter().find(|i| crosses(*i))).unwrap_or(at)
}

/// A place in the sound that goes forward.
#[derive(Debug, Clone, Copy, Default)]
struct Reader {
    /// Of both voices when they are spread.
    pos: [f64; 2],
    b: Bounds,
    /// It has been around the loop.
    around: bool,
}

impl Reader {
    #[inline]
    fn read(&self, k: usize, speed: f64, src: [&[f32]; 2]) -> [f64; 2] {
        let (p, b) = (self.pos[k], &self.b);
        if b.cycle == 0 {
            return kernel::read(src, p, speed);
        }
        let (end, start) = (b.end as f64, (b.end - b.cycle) as f64);
        let into = p - (end - b.fade as f64);
        if b.fade > 0 {
            let here = kernel::read(src, p, speed);
            if into <= 0.0 {
                return here;
            }
            let (there, w) = (kernel::read(src, p - b.cycle as f64, speed), (into / b.fade as f64).min(1.0));
            return [0, 1].map(|c| here[c] + (there[c] - here[c]) * w);
        }
        // Near a seam, the frames are those that are heard before and after.
        let near = kernel::reach(speed);
        if p + near >= end || self.around && p - near <= start {
            return kernel::read_by(src, p, speed, |i| {
                if i >= b.end || self.around && i < b.end - b.cycle {
                    b.end - b.cycle + (i - b.end).rem_euclid(b.cycle)
                } else {
                    i
                }
            });
        }
        kernel::read(src, p, speed)
    }

    #[inline]
    fn go(&mut self, k: usize, by: f64) {
        self.pos[k] += by;
        if self.b.cycle > 0 && self.pos[k] >= self.b.end as f64 {
            self.pos[k] = self.wrapped(self.pos[k]);
            self.around = true;
        }
    }

    fn wrapped(&self, p: f64) -> f64 {
        let start = (self.b.end - self.b.cycle) as f64;
        if p < self.b.end as f64 { p } else { start + (p - start).rem_euclid(self.b.cycle as f64) }
    }
}

#[derive(Debug, Clone, Default)]
struct Voice {
    life: Life,
    reader: Reader,
    /// Where it read before its loop moved, and how much of it is left.
    before: Reader,
    moving: f64,
    /// It plays to its end whatever its key does.
    alone: bool,
    /// Plays once, with a fade at each end rather than an envelope.
    once: bool,
    /// The pitch does not follow the keys.
    fixed: bool,
    spread: bool,
    /// Samples since it started, and what is left of it once a gate closed.
    age: f64,
    gate: Option<f64>,
    env: [Envelope; 3],
    pitch: Slide,
    speed: [Glide; 2],
    gains: [Glide; 2],
    pan: f64,
    lfo: Clock,
    stages: [Svf; 2],
    drive: Glide,
    beat: i64,
}

impl Voiced for Voice {
    fn life(&self) -> &Life {
        &self.life
    }

    fn life_mut(&mut self) -> &mut Life {
        &mut self.life
    }

    fn release(&mut self) {
        if !self.alone {
            self.env.iter_mut().for_each(Envelope::release);
            self.gate.get_or_insert(1.0);
        }
    }
}

#[derive(Debug)]
pub struct Sampler {
    v: Vec<f64>,
    voices: Vec<Voice>,
    keys: Keys,
    /// The slow oscillator that notes share.
    lfo: Clock,
    bounds: Bounds,
    /// What they were found for.
    seen: (i64, i64),
    dice: Dice,
    /// Pitch of the last note.
    last: f64,
    /// Place of the last voice, as a share of the file; -1 when nothing sounds.
    shown: f32,
}

impl Sampler {
    /// Allocates.
    pub fn new(v: &[f64]) -> Sampler {
        kernel::prepare();
        Sampler {
            v: v.to_vec(),
            voices: vec![Voice::default(); SLOTS],
            keys: Keys::default(),
            lfo: Clock::default(),
            bounds: Bounds::default(),
            seen: (-1, -1),
            dice: Dice::new(1),
            last: f64::from(ROOT),
            shown: -1.0,
        }
    }

    fn mode(&self) -> usize {
        self.v[MODE] as usize
    }

    /// What a key plays.
    fn part(&self, k: Key, sound: &Sound<'_>) -> Option<Bounds> {
        if self.mode() != SLICING {
            return Some(self.bounds);
        }
        let i = usize::from(k.key.checked_sub(FIRST_SLICE)?);
        let start = *sound.slices.get(i)?;
        let through = self.v[PLAYBACK] as usize == 2;
        let end = if through { sound.to } else { sound.slices.get(i + 1).copied().unwrap_or(sound.to) };
        Some(Bounds { start, end, cycle: 0, fade: 0 })
    }

    fn start(&mut self, k: Key, sound: &Sound<'_>, cx: &Context<'_>) {
        let Some(part) = self.part(k, sound) else { return };
        let v = &self.v;
        let mode = v[MODE] as usize;
        let sings = mode == CLASSIC;
        let glide = if sings { v[GLIDE] as usize } else { 0 };
        let poly = sings && glide != 1 || mode == SLICING && v[PLAYBACK] as usize == 1;
        let most = if poly { VOICES_COUNT[v[VOICES] as usize] } else { 1 };
        let to = f64::from(k.key);
        let seconds = v[GLIDE_TIME] / 1e3;
        if glide == 1
            && let Some(x) = self.voices.iter_mut().find(|x| x.life.on && !x.life.choked && x.life.is_held())
        {
            // From one note to the next without a new start.
            (x.life.key, x.life.channel, x.life.down, x.life.pedal) = (k.key, k.channel, true, false);
            x.pitch.go(to, seconds);
            self.last = to;
            return;
        }
        if v[RETRIG] > 0.5 {
            for x in self.voices.iter_mut().filter(|x| x.life.on && x.life.key == k.key) {
                x.life.choked = true;
            }
        }
        let i = begin(&mut self.voices, k, most, self.keys.count);
        let x = &mut self.voices[i];
        let life = x.life;
        let gate = v[TRIGGER] > 0.5;
        *x = Voice {
            life,
            reader: Reader { pos: [part.start as f64; 2], b: part, around: false },
            once: !sings,
            alone: !sings && !gate || sings && v[ENV_LOOP] as usize == TRIGGERED,
            fixed: mode == SLICING,
            spread: v[SPREAD] > 0.0,
            pan: self.dice.draw(),
            ..Voice::default()
        };
        x.env.iter_mut().for_each(Envelope::start);
        x.pitch.jump(if glide == 2 { self.last } else { to });
        x.pitch.go(to, if glide == 2 { seconds } else { 0.0 });
        self.last = to;
        if v[LFO_SYNC] > 0.5 && v[LFO_RETRIG] < 0.5 {
            x.lfo.at = cx.position / QUARTERS[v[LFO_DIVISION] as usize];
        }
        x.beat = i64::MIN;
    }
}

const VOICES_COUNT: [usize; 15] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 32];
/// Places of the loops of the envelope.
const LOOPED: usize = 1;
const BEATS: usize = 2;
const SYNCED: usize = 3;
const TRIGGERED: usize = 4;

impl Instrument for Sampler {
    fn set(&mut self, v: &[f64], _: Option<&Sound<'_>>) {
        self.v.copy_from_slice(v);
        // Found again before the next note.
        self.seen = (-1, -1);
    }

    fn hear(&mut self, channel: u8, m: Message, sound: Option<&Sound<'_>>, cx: &Context<'_>) {
        if let Some(s) = sound {
            self.look(s, cx.rate);
        }
        match self.keys.hear(channel, m) {
            Ask::Start(k) => {
                if let Some(s) = sound {
                    self.start(k, s, cx);
                }
            }
            Ask::Release(k) => {
                // Gliding, it goes back to the key that is still down.
                if self.mode() == CLASSIC
                    && self.v[GLIDE] as usize == 1
                    && let Some(back) = self.keys.top()
                    && let Some(x) = self.voices.iter_mut().find(|x| x.life.on && x.life.down && x.life.key == k.key)
                {
                    (x.life.key, x.life.channel) = (back.key, back.channel);
                    x.pitch.go(f64::from(back.key), self.v[GLIDE_TIME] / 1e3);
                    self.last = f64::from(back.key);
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

    fn run(&mut self, io: [&mut [f32]; 2], sound: Option<&Sound<'_>>, cx: &Context<'_>) {
        self.shown = -1.0;
        let Some(sound) = sound else {
            self.voices.iter_mut().for_each(|x| x.life.on = false);
            return;
        };
        self.look(sound, cx.rate);
        let n = io[0].len();
        let v = &self.v;
        let quarters = (v[LFO_SYNC] > 0.5).then(|| QUARTERS[v[LFO_DIVISION] as usize]);
        self.lfo.run(n, v[LFO_RATE], quarters, cx);
        let step = Step { v, n, cx, keys: &self.keys, lfo: self.lfo, bounds: self.bounds, sound };
        let [l, r] = io;
        let mut youngest = 0;
        for x in self.voices.iter_mut().filter(|x| x.life.on) {
            x.run([&mut *l, &mut *r], &step);
            if x.life.on && x.life.born >= youngest {
                youngest = x.life.born;
                self.shown = (x.reader.pos[0] / sound.source.left.len().max(1) as f64) as f32;
            }
        }
    }

    fn glides(&self, k: usize) -> bool {
        // They count for the notes to come, or the voices take them by a fade of their own.
        matches!(
            k,
            MODE | LOOP
                | SNAP
                | VOICES
                | RETRIG
                | TRIGGER
                | SLICE_BY
                | DIVISION
                | REGIONS
                | PLAYBACK
                | ENV_LOOP
                | ENV_DIVISION
                | LFO_RETRIG
                | GLIDE
        )
    }

    fn is_silent(&self) -> bool {
        self.voices.iter().all(|x| !x.life.on)
    }

    fn shows(&self) -> [f32; 4] {
        [self.shown, 0.0, 0.0, 0.0]
    }
}

impl Sampler {
    /// Finds the bounds again when the sound or a control changed.
    fn look(&mut self, s: &Sound<'_>, rate: f64) {
        if self.seen != (s.from, s.to) {
            self.bounds = bounds(&self.v, s, rate);
            self.seen = (s.from, s.to);
        }
    }
}

/// What the voices share for a few samples.
struct Step<'a> {
    v: &'a [f64],
    n: usize,
    cx: &'a Context<'a>,
    keys: &'a Keys,
    lfo: Clock,
    bounds: Bounds,
    sound: &'a Sound<'a>,
}

impl Voice {
    fn run(&mut self, [l, r]: [&mut [f32]; 2], s: &Step<'_>) {
        let (v, rate, n) = (s.v, s.cx.rate, s.n as f64);
        let seconds = n / rate;
        let channel = usize::from(self.life.channel & 15);
        let key = f64::from(self.life.key) - f64::from(ROOT);

        // The slow oscillator: its own, or the one that all share.
        let lfo = if v[LFO] > 0.5 {
            let quarters = (v[LFO_SYNC] > 0.5).then(|| QUARTERS[v[LFO_DIVISION] as usize]);
            let hz = v[LFO_RATE] * (key / 12.0 * v[LFO_KEY] / 100.0).exp2();
            let own = v[LFO_RETRIG] > 0.5;
            if own {
                // Not where the song is: where the note is.
                let hz = quarters.map_or(hz, |q| s.cx.bpm / 60.0 / q);
                self.lfo.at += seconds * hz;
            }
            let at = if own { self.lfo.at } else { s.lfo.at };
            let grown = if v[LFO_ATTACK] > 0.0 { (self.age / rate * 1e3 / v[LFO_ATTACK]).min(1.0) } else { 1.0 };
            wave(v[LFO_SHAPE] as usize, at + v[LFO_OFFSET] / 360.0) * grown
        } else {
            0.0
        };

        let amp = Times::new([v[ATTACK], v[DECAY], v[RELEASE]], gain(v[SUSTAIN]));
        let back = v[ENV_TIME] / 1e3;
        let how = v[ENV_LOOP] as usize;
        if !self.once {
            self.again(how, s);
        }
        let times = |k: [usize; 3], sustain: usize| Times::new(k.map(|k| v[k]), v[sustain] / 100.0);
        let filter = times([FILTER_ATTACK, FILTER_DECAY, FILTER_RELEASE], FILTER_SUSTAIN);
        let pitch = times([PITCH_ATTACK, PITCH_DECAY, PITCH_RELEASE], PITCH_SUSTAIN);
        let filter = self.env[1].step(n, &filter, back, rate);
        let bent = self.env[2].step(n, &pitch, back, rate);

        let from_key = self.pitch.step(seconds) - f64::from(ROOT);
        let semitones = if self.fixed { 0.0 } else { from_key }
            + v[TRANSPOSE]
            + v[DETUNE] / 100.0
            + s.keys.bend[channel] * BEND
            + v[PITCH_ENV] * bent
            + v[LFO_PITCH] * lfo;
        let apart = if self.spread { v[SPREAD] / 100.0 * SPREAD_SEMITONES / 2.0 } else { 0.0 };
        for (g, side) in self.speed.iter_mut().zip([-1.0, 1.0]) {
            g.aim(((semitones + side * apart) / 12.0).exp2());
        }

        // A loop that moved is joined by a short fade.
        if !self.once && self.moving <= 0.0 && s.bounds != self.reader.b {
            if s.bounds.cycle > 0 || self.reader.b.cycle > 0 || s.bounds.end != self.reader.b.end {
                (self.before, self.moving) = (self.reader, 1.0);
            }
            self.reader.b = s.bounds;
            for p in 0..2 {
                self.reader.pos[p] =
                    if s.bounds.cycle > 0 { self.reader.wrapped(self.reader.pos[p]) } else { self.reader.pos[p] };
            }
        }

        let velocity = 1.0 - v[VEL_VOLUME] / 100.0 * (1.0 - self.life.velocity * self.life.velocity);
        let tremolo = 1.0 - v[LFO_VOLUME] / 100.0 * (0.5 - 0.5 * lfo);
        let tremolo = if v[LFO] > 0.5 { tremolo } else { 1.0 };
        let level = gain(v[GAIN]) * gain(v[VOLUME]) * velocity * tremolo;
        let place = v[PAN] / 50.0 + self.pan * v[RANDOM_PAN] / 100.0 + lfo * v[LFO_PAN] / 100.0;
        let place = place.clamp(-1.0, 1.0);
        self.gains[0].aim(level * (1.0 - place).min(1.0));
        self.gains[1].aim(level * (1.0 + place).min(1.0));

        let filters = v[FILTER] > 0.5;
        let two = v[SLOPE] > 0.5;
        if filters {
            let octaves = (v[FILTER_VEL] / 100.0 * 48.0 * (self.life.velocity - 0.5)
                + v[FILTER_KEY] / 100.0 * from_key
                + v[FILTER_ENV] * filter
                + v[FILTER_LFO] * lfo)
                / 12.0;
            let freq = (v[FREQ] * octaves.exp2()).clamp(10.0, 22_000.0);
            for (f, q) in self.stages.iter_mut().zip(resonances(v[RES], two)) {
                f.set(shape(v[KIND] as usize, freq, q, v[MORPH], rate));
            }
            self.drive.aim(gain(v[DRIVE]));
        }

        let src = [s.sound.source.left, s.sound.source.right];
        let least = DECLICK_SECONDS * rate;
        let (fade_in, fade_out) = (v[FADE_IN] / 1e3 * rate, (v[FADE_OUT] / 1e3 * rate).max(least));
        let layers = if self.spread { 2 } else { 1 };
        let part = pole(MOVE_SECONDS / 4.0, rate);
        for (l, r) in l.iter_mut().zip(r) {
            let speeds = [self.speed[0].step(), self.speed[1].step()];
            let mut x = [0.0; 2];
            for k in 0..layers {
                let speed = speeds[k];
                let mut y = self.reader.read(k, speed, src);
                if self.moving > 0.0 {
                    let old = self.before.read(k, speed, src);
                    y = [0, 1].map(|c| y[c] + (old[c] - y[c]) * self.moving);
                    self.before.go(k, speed);
                }
                self.reader.go(k, speed);
                if layers == 2 {
                    // One on each side.
                    x[k] += (y[0] + y[1]) * 0.5;
                } else {
                    x = y;
                }
            }
            if self.moving > 0.0 {
                self.moving -= (self.moving + 0.05) * part;
            }
            let mut g = self.life.step(rate);
            let left = if self.reader.b.cycle > 0 {
                f64::INFINITY
            } else {
                (self.reader.b.end as f64 - self.reader.pos[0]) / speeds[0]
            };
            if self.once {
                if self.age < fade_in {
                    g *= self.age / fade_in;
                }
                g *= (left / fade_out).clamp(0.0, 1.0);
                if let Some(open) = &mut self.gate {
                    *open -= 1.0 / fade_out;
                    g *= open.max(0.0);
                }
            } else {
                g *= self.env[0].step(1.0, &amp, back, rate) * (left / least).clamp(0.0, 1.0);
            }
            self.age += 1.0;
            let gone = if self.once { self.gate.is_some_and(|g| g <= 0.0) } else { self.env[0].is_off() };
            if left <= 0.0 && self.moving <= 0.0 || gone || self.life.choked && self.life.gain <= 0.0 {
                self.life.on = false;
            }
            if filters {
                let drive = self.drive.step();
                let mut y = x.map(|x| x * drive);
                y = self.stages[0].next(y);
                let z = self.stages[1].next(y);
                x = if two { z } else { y };
            }
            *l += (x[0] * g * self.gains[0].step()) as f32;
            *r += (x[1] * g * self.gains[1].step()) as f32;
            if !self.life.on {
                break;
            }
        }
    }

    /// Starts the envelope of the volume again, when it goes around.
    fn again(&mut self, how: usize, s: &Step<'_>) {
        let (v, cx) = (s.v, s.cx);
        let env = &mut self.env[0];
        match how {
            LOOPED if env.stage == Stage::Sustain => env.back(),
            // Whole cycles while the key is down, one at least.
            TRIGGERED if env.stage == Stage::Sustain => {
                if self.life.is_held() {
                    env.back();
                } else {
                    env.release();
                }
            }
            BEATS | SYNCED if !matches!(env.stage, Stage::Off | Stage::Release) => {
                let by = QUARTERS[v[ENV_DIVISION] as usize];
                // On the beats of the song, or on those of the note.
                let own = self.age / cx.rate * cx.bpm / 60.0;
                let at = if how == SYNCED && cx.playing { cx.position } else { own };
                let beat = (at / by).floor() as i64;
                if self.beat != i64::MIN && beat != self.beat {
                    env.start();
                }
                self.beat = beat;
            }
            _ => {}
        }
    }
}
