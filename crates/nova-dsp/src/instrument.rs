//! What the instruments have in common: keys, pedals, wheels, and who gives up its voice.

use nova_core::midi::{ALL_NOTES_OFF, ALL_SOUND_OFF, BEND_CENTER, Message, SUSTAIN};

use crate::effect::Context;
use crate::voice::Source;

/// Notes that can sound at once, those that are being silenced included.
pub const SLOTS: usize = 40;
/// Keys remembered under the one that plays, when only one can.
const STACK: usize = 32;
/// Controllers of expression.
const MOD_WHEEL: u8 = 1;
const SLIDE: u8 = 74;
/// How long a note that gives up its place takes to be silent.
const CHOKE_SECONDS: f64 = 0.004;

/// The recording of a sampler, in frames at the rate of the engine.
#[derive(Debug, Clone, Copy)]
pub struct Sound<'a> {
    pub source: Source<'a>,
    pub from: i64,
    pub to: i64,
    /// Where each slice starts, in order.
    pub slices: &'a [i64],
}

pub trait Instrument: Send + Sync + std::fmt::Debug {
    /// Sets the controls, in their own units. Called before the first sample, then every
    /// [`crate::effect::STEP`] samples if something moved.
    fn set(&mut self, v: &[f64], sound: Option<&Sound<'_>>);

    /// A message at the next sample.
    fn hear(&mut self, channel: u8, m: Message, sound: Option<&Sound<'_>>, cx: &Context<'_>);

    /// At most [`crate::effect::STEP`] samples, added to `io`. Allocates nothing.
    fn run(&mut self, io: [&mut [f32]; 2], sound: Option<&Sound<'_>>, cx: &Context<'_>);

    /// Whether this control can jump while notes sound.
    fn glides(&self, param: usize) -> bool;

    fn is_silent(&self) -> bool;

    fn shows(&self) -> [f32; 4] {
        [0.0; 4]
    }
}

/// The life of a note.
#[derive(Debug, Clone, Copy, Default)]
pub struct Life {
    pub on: bool,
    pub channel: u8,
    pub key: u8,
    /// From 0 to 1.
    pub velocity: f64,
    /// The key is down, or the pedal holds it.
    pub down: bool,
    pub pedal: bool,
    /// Larger for later notes.
    pub born: u64,
    /// It gives up its place: a gain that falls to nothing.
    pub choked: bool,
    pub gain: f64,
}

impl Life {
    pub fn is_held(&self) -> bool {
        self.down || self.pedal
    }

    /// Gain for the next sample; the note ends when it is choked to silence.
    #[inline]
    pub fn step(&mut self, rate: f64) -> f64 {
        if self.choked {
            self.gain = (self.gain - 1.0 / (CHOKE_SECONDS * rate)).max(0.0);
        }
        self.gain
    }
}

pub trait Voiced {
    fn life(&self) -> &Life;
    fn life_mut(&mut self) -> &mut Life;
    /// The key was let go of, and no pedal holds the note.
    fn release(&mut self);
}

#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub channel: u8,
    pub key: u8,
    pub velocity: f64,
}

/// State of the keyboard.
#[derive(Debug, Clone)]
pub struct Keys {
    /// From -1 to 1, by channel; the others from 0 to 1.
    pub bend: [f64; 16],
    pub pressure: [f64; 16],
    pub slide: [f64; 16],
    pub wheel: [f64; 16],
    pub pedal: [bool; 16],
    /// Keys that are down, in the order they were pressed.
    stack: [Key; STACK],
    pressed: usize,
    pub count: u64,
}

impl Default for Keys {
    fn default() -> Keys {
        Keys {
            bend: [0.0; 16],
            pressure: [0.0; 16],
            slide: [0.0; 16],
            wheel: [0.0; 16],
            pedal: [false; 16],
            stack: [Key { channel: 0, key: 0, velocity: 0.0 }; STACK],
            pressed: 0,
            count: 0,
        }
    }
}

/// What a message asks of the voices.
#[derive(Debug, Clone, Copy)]
pub enum Ask {
    Start(Key),
    Release(Key),
    /// The pedal of a channel came up.
    Lift(u8),
    /// Everything ends, at once or as if released.
    Silence,
    ReleaseAll,
    Nothing,
}

impl Keys {
    pub fn hear(&mut self, channel: u8, m: Message) -> Ask {
        let c = usize::from(channel & 15);
        let part = |v: u8| f64::from(v) / 127.0;
        match m {
            Message::On { key, velocity } => {
                let k = Key { channel, key, velocity: part(velocity) };
                self.forget(channel, key);
                if self.pressed == STACK {
                    self.stack.copy_within(1.., 0);
                    self.pressed -= 1;
                }
                self.stack[self.pressed] = k;
                self.pressed += 1;
                self.count += 1;
                return Ask::Start(k);
            }
            Message::Off { key, .. } => {
                self.forget(channel, key);
                return Ask::Release(Key { channel, key, velocity: 0.0 });
            }
            Message::Bend(v) => self.bend[c] = (f64::from(v) - f64::from(BEND_CENTER)) / f64::from(BEND_CENTER),
            Message::Pressure(v) => self.pressure[c] = part(v),
            // Without a voice of its own, it is the pressure of its channel.
            Message::KeyPressure { value, .. } => self.pressure[c] = part(value),
            Message::Control { controller: SUSTAIN, value } => {
                let was = std::mem::replace(&mut self.pedal[c], value >= 64);
                if was && !self.pedal[c] {
                    return Ask::Lift(channel);
                }
            }
            Message::Control { controller: MOD_WHEEL, value } => self.wheel[c] = part(value),
            Message::Control { controller: SLIDE, value } => self.slide[c] = part(value),
            Message::Control { controller: ALL_SOUND_OFF, .. } => {
                self.pressed = 0;
                return Ask::Silence;
            }
            Message::Control { controller: ALL_NOTES_OFF, .. } => {
                self.pressed = 0;
                return Ask::ReleaseAll;
            }
            Message::Control { .. } => {}
        }
        Ask::Nothing
    }

    fn forget(&mut self, channel: u8, key: u8) {
        if let Some(i) = self.stack[..self.pressed].iter().position(|k| (k.channel, k.key) == (channel, key)) {
            self.stack.copy_within(i + 1..self.pressed, i);
            self.pressed -= 1;
        }
    }

    /// The last key that is still down.
    pub fn top(&self) -> Option<Key> {
        self.pressed.checked_sub(1).map(|i| self.stack[i])
    }
}

/// Finds a place for a note, `most` being able to sound: the oldest gives up when there is one
/// too many. The place holds the life of the new note.
pub fn begin<V: Voiced>(voices: &mut [V], k: Key, most: usize, count: u64) -> usize {
    while voices.iter().filter(|v| v.life().on && !v.life().choked).count() >= most.max(1) {
        let oldest = voices.iter_mut().filter(|v| v.life().on && !v.life().choked);
        // Those already let go of first.
        let Some(v) = oldest.min_by_key(|v| (v.life().is_held(), v.life().born)) else { break };
        v.life_mut().choked = true;
    }
    let free = voices.iter().position(|v| !v.life().on);
    let quietest = |v: &V| (!v.life().choked, (v.life().gain * 1e6) as u64);
    let i = free.or_else(|| (0..voices.len()).min_by_key(|i| quietest(&voices[*i]))).unwrap_or(0);
    *voices[i].life_mut() = Life {
        on: true,
        channel: k.channel,
        key: k.key,
        velocity: k.velocity,
        down: true,
        pedal: false,
        born: count,
        choked: false,
        gain: 1.0,
    };
    i
}

/// Lets go of a key: the oldest note that it holds.
pub fn let_go<V: Voiced>(voices: &mut [V], k: Key, pedal: bool) {
    let same = |l: &Life| l.on && l.down && !l.choked && (l.channel, l.key) == (k.channel, k.key);
    if let Some(v) = voices.iter_mut().filter(|v| same(v.life())).min_by_key(|v| v.life().born) {
        v.life_mut().down = false;
        v.life_mut().pedal = pedal;
        if !pedal {
            v.release();
        }
    }
}

/// The pedal of a channel comes up.
pub fn lift<V: Voiced>(voices: &mut [V], channel: u8) {
    for v in voices.iter_mut().filter(|v| v.life().on && v.life().pedal && v.life().channel == channel) {
        v.life_mut().pedal = false;
        if !v.life().down {
            v.release();
        }
    }
}

pub fn end_all<V: Voiced>(voices: &mut [V], at_once: bool) {
    for v in voices.iter_mut().filter(|v| v.life().on) {
        (v.life_mut().down, v.life_mut().pedal) = (false, false);
        if at_once {
            v.life_mut().choked = true;
        } else {
            v.release();
        }
    }
}

/// A pitch in semitones that slides to the next in a given time.
#[derive(Debug, Clone, Copy, Default)]
pub struct Slide {
    pub now: f64,
    to: f64,
    /// Per second.
    speed: f64,
}

impl Slide {
    pub fn jump(&mut self, to: f64) {
        *self = Slide { now: to, to, speed: 0.0 };
    }

    pub fn go(&mut self, to: f64, seconds: f64) {
        if seconds <= 0.0 {
            return self.jump(to);
        }
        (self.to, self.speed) = (to, (to - self.now) / seconds);
    }

    pub fn step(&mut self, seconds: f64) -> f64 {
        let by = self.speed * seconds;
        if (self.to - self.now).abs() <= by.abs() || by == 0.0 {
            self.now = self.to
        } else {
            self.now += by
        }
        self.now
    }
}

/// Numbers that look random, and are the same in every render.
#[derive(Debug, Clone, Copy)]
pub struct Dice(pub u64);

impl Dice {
    /// From -1 to 1.
    #[inline]
    pub fn draw(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    pub fn new(seed: u64) -> Dice {
        let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Dice((x ^ (x >> 31)) | 1)
    }
}
