//! MIDI Tools (`docs/spec/05-midi.md`): what transforms the notes of a clip, and what makes new
//! ones. Each tool is a table of settings and a function: the interface draws them all alike.

use crate::arp::{style, style_len, style_place};
use crate::automation::Point;
use crate::clip_envelope::ClipParam;
use crate::native::notes::STYLES;
use crate::note_ops::{MIN_LEN, Rng, scaled, velocity};
use crate::notes::{Note, NoteId};
use crate::project::TickRange;
use crate::scale::Scale;
use crate::time::{PPQ, Ticks};

/// Lengths offered by the tools.
pub const RATES: [&str; 14] =
    ["1", "1/2", "1/2T", "1/4", "1/4T", "1/8", "1/8T", "1/16", "1/16T", "1/32", "1/32T", "1/64", "1/64T", "1/128"];
const RATE_TICKS: [i64; 14] = [
    PPQ * 4,
    PPQ * 2,
    PPQ * 4 / 3,
    PPQ,
    PPQ * 2 / 3,
    PPQ / 2,
    PPQ / 3,
    PPQ / 4,
    PPQ / 6,
    PPQ / 8,
    PPQ / 12,
    PPQ / 16,
    PPQ / 24,
    PPQ / 32,
];

/// How a setting is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unit {
    None,
    Percent,
    Times,
    /// Semitones, or degrees when the clip has a scale.
    Pitch,
    Key,
    Choice(&'static [&'static str]),
    Switch,
}

#[derive(Debug, Clone, Copy)]
pub struct Knob {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub unit: Unit,
}

const fn knob(name: &'static str, min: f64, max: f64, default: f64, unit: Unit) -> Knob {
    Knob { name, min, max, default, unit }
}

const fn choice(name: &'static str, list: &'static [&'static str], default: usize) -> Knob {
    knob(name, 0.0, (list.len() - 1) as f64, default as f64, Unit::Choice(list))
}

const fn switch(name: &'static str, on: bool) -> Knob {
    knob(name, 0.0, 1.0, if on { 1.0 } else { 0.0 }, Unit::Switch)
}

const fn percent(name: &'static str, min: f64, max: f64, default: f64) -> Knob {
    knob(name, min, max, default, Unit::Percent)
}

/// Bars drawn with the mouse, when a tool has some.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Levels {
    None,
    /// Parts of a note: [`GAP`], [`PART`], [`LONG`] and [`LONG_GAP`], clicked in turn.
    Parts,
    /// From 0 to 1.
    Curve,
}

pub const GAP: f64 = 0.0;
pub const PART: f64 = 1.0;
pub const LONG: f64 = 2.0;
pub const LONG_GAP: f64 = 3.0;
/// Bars of a drawing.
pub const LEVELS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Arpeggiate,
    Chop,
    Connect,
    Glissando,
    Lfo,
    Ornament,
    Recombine,
    Span,
    Strum,
    TimeWarp,
    VelocityShaper,
    Rhythm,
    Seed,
    Shape,
    Stacks,
    Euclidean,
}

impl Tool {
    pub const TRANSFORM: [Tool; 11] = [
        Tool::Arpeggiate,
        Tool::Chop,
        Tool::Connect,
        Tool::Glissando,
        Tool::Lfo,
        Tool::Ornament,
        Tool::Recombine,
        Tool::Span,
        Tool::Strum,
        Tool::TimeWarp,
        Tool::VelocityShaper,
    ];
    pub const GENERATE: [Tool; 5] = [Tool::Rhythm, Tool::Seed, Tool::Shape, Tool::Stacks, Tool::Euclidean];

    pub fn generates(self) -> bool {
        Tool::GENERATE.contains(&self)
    }

    pub fn knobs(self) -> &'static [Knob] {
        match self {
            Tool::Arpeggiate => {
                const {
                    &[
                        choice("Style", STYLES, 0),
                        knob("Distance", -24.0, 24.0, 0.0, Unit::Pitch),
                        knob("Steps", 0.0, 8.0, 0.0, Unit::None),
                        choice("Rate", &RATES, 7),
                        percent("Gate", 1.0, 200.0, 100.0),
                    ]
                }
            }
            Tool::Chop => {
                const {
                    &[
                        knob("Parts", 2.0, 64.0, 4.0, Unit::None),
                        knob("Gaps", -15.0, 15.0, 0.0, Unit::None),
                        knob("Stretch Chunks", 2.0, 8.0, 2.0, Unit::Times),
                        percent("Variation", 0.0, 100.0, 0.0),
                    ]
                }
            }
            Tool::Connect => {
                const {
                    &[
                        knob("Spread", 0.0, 24.0, 2.0, Unit::Pitch),
                        percent("Density", 0.0, 100.0, 100.0),
                        choice("Rate", &RATES, 7),
                        percent("Tie", 0.0, 100.0, 0.0),
                    ]
                }
            }
            Tool::Glissando => {
                const {
                    &[
                        percent("Start", 0.0, 100.0, 50.0),
                        percent("Curve", -100.0, 100.0, 0.0),
                        knob("Bend Range", 1.0, 48.0, 2.0, Unit::None),
                    ]
                }
            }
            Tool::Lfo => {
                const {
                    &[
                        choice("Target", &["Pitch Bend", "Mod Wheel", "Pressure"], 0),
                        choice("Shape Type", &["Sine", "Square", "Triangle", "Random"], 0),
                        choice("Rate", &RATES, 3),
                        percent("Attack", 0.0, 100.0, 0.0),
                        percent("Decay", 0.0, 100.0, 0.0),
                        percent("Time Shift", -100.0, 100.0, 0.0),
                        percent("Amount", -100.0, 100.0, 50.0),
                        percent("Amplitude Base", -100.0, 100.0, 0.0),
                    ]
                }
            }
            Tool::Ornament => {
                const {
                    &[
                        choice("Type", &["Flam", "Grace Notes"], 0),
                        percent("Position", -100.0, 100.0, -25.0),
                        percent("Velocity", 1.0, 200.0, 70.0),
                        choice("Pitch", &["High", "Low", "Same"], 0),
                        percent("Chance", 0.0, 100.0, 100.0),
                        knob("Amount", 1.0, 8.0, 3.0, Unit::None),
                    ]
                }
            }
            Tool::Recombine => {
                const {
                    &[
                        choice("Dimension", &["Position", "Pitch", "Duration", "Velocity"], 1),
                        switch("Shuffle", false),
                        switch("Mirror", false),
                        knob("Rotation Steps", -64.0, 64.0, 1.0, Unit::None),
                        switch("Rotate on Grid", false),
                    ]
                }
            }
            Tool::Span => {
                const {
                    &[
                        choice("Articulation", &["Legato", "Tenuto", "Staccato"], 0),
                        percent("Offset", -100.0, 100.0, 0.0),
                        percent("Variation", -100.0, 100.0, 0.0),
                    ]
                }
            }
            Tool::Strum => {
                const {
                    &[
                        percent("Strum Low", -100.0, 100.0, 0.0),
                        percent("Strum High", -100.0, 100.0, 50.0),
                        percent("Tension", -100.0, 100.0, 0.0),
                    ]
                }
            }
            Tool::TimeWarp => {
                const {
                    &[
                        knob("Breakpoints", 1.0, 3.0, 2.0, Unit::None),
                        percent("Time 1", 0.0, 100.0, 0.0),
                        percent("Speed 1", 10.0, 400.0, 100.0),
                        percent("Time 2", 0.0, 100.0, 100.0),
                        percent("Speed 2", 10.0, 400.0, 200.0),
                        percent("Time 3", 0.0, 100.0, 100.0),
                        percent("Speed 3", 10.0, 400.0, 100.0),
                        switch("Quantize", false),
                        switch("Preserve Time Range", true),
                        switch("Include Note End", true),
                    ]
                }
            }
            Tool::VelocityShaper => {
                const {
                    &[
                        knob("Minimum Velocity", 1.0, 127.0, 1.0, Unit::None),
                        knob("Maximum Velocity", 1.0, 127.0, 127.0, Unit::None),
                        knob("Loop", 1.0, 32.0, 1.0, Unit::None),
                        knob("Rotate", -64.0, 64.0, 0.0, Unit::None),
                    ]
                }
            }
            Tool::Rhythm => {
                const {
                    &[
                        knob("Pitch", 0.0, 127.0, 60.0, Unit::Key),
                        knob("Steps", 1.0, 16.0, 8.0, Unit::None),
                        knob("Pattern", 1.0, 32.0, 1.0, Unit::None),
                        knob("Density", 1.0, 16.0, 3.0, Unit::None),
                        choice("Step Duration", &RATES, 7),
                        percent("Split", 0.0, 100.0, 0.0),
                        knob("Shift", -16.0, 16.0, 0.0, Unit::None),
                        knob("Velocity", 1.0, 127.0, 80.0, Unit::None),
                        knob("Accent", 1.0, 127.0, 120.0, Unit::None),
                        knob("Accent Frequency", 0.0, 16.0, 0.0, Unit::None),
                        knob("Accent Offset", 0.0, 15.0, 0.0, Unit::None),
                    ]
                }
            }
            Tool::Seed => {
                const {
                    &[
                        knob("Minimum Pitch", 0.0, 127.0, 48.0, Unit::Key),
                        knob("Maximum Pitch", 0.0, 127.0, 72.0, Unit::Key),
                        choice("Minimum Duration", &RATES, 7),
                        choice("Maximum Duration", &RATES, 3),
                        knob("Minimum Velocity", 1.0, 127.0, 60.0, Unit::None),
                        knob("Maximum Velocity", 1.0, 127.0, 110.0, Unit::None),
                        knob("Voices", 1.0, 16.0, 2.0, Unit::None),
                        percent("Density", 1.0, 100.0, 50.0),
                    ]
                }
            }
            Tool::Shape => {
                const {
                    &[
                        choice("Shape", &["Drawn", "Up", "Down", "Arch", "Valley", "Zigzag", "Wave"], 3),
                        knob("Minimum Pitch", 0.0, 127.0, 48.0, Unit::Key),
                        knob("Maximum Pitch", 0.0, 127.0, 72.0, Unit::Key),
                        choice("Rate", &RATES, 7),
                        percent("Tie", 0.0, 100.0, 0.0),
                        percent("Density", 1.0, 100.0, 100.0),
                        percent("Jitter", 0.0, 100.0, 0.0),
                    ]
                }
            }
            Tool::Stacks => const { &[knob("Velocity", 1.0, 127.0, 100.0, Unit::None)] },
            Tool::Euclidean => {
                const {
                    &[
                        knob("Steps", 1.0, 32.0, 16.0, Unit::None),
                        knob("Density", 1.0, 32.0, 5.0, Unit::None),
                        choice("Division", &RATES, 7),
                        switch("Voice 1", true),
                        knob("Pitch 1", 0.0, 127.0, 36.0, Unit::Key),
                        knob("Rotation 1", 0.0, 31.0, 0.0, Unit::None),
                        knob("Velocity 1", 1.0, 127.0, 100.0, Unit::None),
                        switch("Voice 2", true),
                        knob("Pitch 2", 0.0, 127.0, 37.0, Unit::Key),
                        knob("Rotation 2", 0.0, 31.0, 2.0, Unit::None),
                        knob("Velocity 2", 1.0, 127.0, 100.0, Unit::None),
                        switch("Voice 3", false),
                        knob("Pitch 3", 0.0, 127.0, 38.0, Unit::Key),
                        knob("Rotation 3", 0.0, 31.0, 4.0, Unit::None),
                        knob("Velocity 3", 1.0, 127.0, 100.0, Unit::None),
                        switch("Voice 4", false),
                        knob("Pitch 4", 0.0, 127.0, 39.0, Unit::Key),
                        knob("Rotation 4", 0.0, 31.0, 6.0, Unit::None),
                        knob("Velocity 4", 1.0, 127.0, 100.0, Unit::None),
                    ]
                }
            }
        }
    }

    pub fn levels(self) -> Levels {
        match self {
            Tool::Chop => Levels::Parts,
            Tool::VelocityShaper | Tool::Shape => Levels::Curve,
            _ => Levels::None,
        }
    }
}

/// Chords by name, in semitones above the root.
pub const CHORDS: [(&str, &[i32]); 14] = [
    ("Major", &[0, 4, 7]),
    ("Minor", &[0, 3, 7]),
    ("Diminished", &[0, 3, 6]),
    ("Augmented", &[0, 4, 8]),
    ("Sus 2", &[0, 2, 7]),
    ("Sus 4", &[0, 5, 7]),
    ("Fifth", &[0, 7]),
    ("Major 7", &[0, 4, 7, 11]),
    ("Minor 7", &[0, 3, 7, 10]),
    ("Dominant 7", &[0, 4, 7, 10]),
    ("Half-Diminished", &[0, 3, 6, 10]),
    ("Minor 6", &[0, 3, 7, 9]),
    ("Major 9", &[0, 4, 7, 11, 14]),
    ("Minor 9", &[0, 3, 7, 10, 14]),
];

/// One chord of a progression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// Index in [`CHORDS`].
    pub kind: usize,
    pub root: u8,
    /// Down an octave when negative.
    pub inversion: i32,
    /// Eighths of its place in the progression.
    pub len: u8,
    pub offset: u8,
}

impl Default for Chord {
    fn default() -> Self {
        Chord { kind: 0, root: 60, inversion: 0, len: 8, offset: 0 }
    }
}

impl Chord {
    pub fn keys(&self) -> Vec<i32> {
        let mut keys: Vec<i32> = CHORDS[self.kind % CHORDS.len()].1.iter().map(|k| i32::from(self.root) + k).collect();
        let n = keys.len() as i32;
        for _ in 0..self.inversion.rem_euclid(n) {
            let low = keys.remove(0);
            keys.push(low + 12);
        }
        let octaves = self.inversion.div_euclid(n) * 12;
        keys.iter().map(|k| k + octaves).collect()
    }
}

/// What a tool is set to.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub values: Vec<f64>,
    pub levels: Vec<f64>,
    pub chords: Vec<Chord>,
}

impl Settings {
    pub fn new(tool: Tool) -> Settings {
        let levels = match tool {
            Tool::Chop => vec![PART; LEVELS],
            Tool::Shape => shape_levels(3),
            _ => (0..LEVELS).map(|i| (i + 1) as f64 / LEVELS as f64).collect(),
        };
        Settings {
            values: tool.knobs().iter().map(|k| k.default).collect(),
            levels: if tool.levels() == Levels::None { Vec::new() } else { levels },
            chords: if tool == Tool::Stacks { vec![Chord::default()] } else { Vec::new() },
        }
    }

    /// Changes a setting, and the drawing that follows from it.
    pub fn set(&mut self, tool: Tool, k: usize, v: f64) {
        self.values[k] = v;
        match (tool, k) {
            (Tool::Chop, 0 | 1) => self.levels = gaps(self.values[0] as usize, self.values[1] as i64),
            (Tool::Shape, 0) if v > 0.0 => self.levels = shape_levels(v as usize),
            _ => {}
        }
    }
}

/// Every `n` notes a gap, or `n` gaps after each note.
fn gaps(parts: usize, n: i64) -> Vec<f64> {
    let gap = |i: i64| match n {
        0 => false,
        1.. => (i + 1) % (n + 1) == 0,
        _ => i % (1 - n) != 0,
    };
    (0..LEVELS.max(parts.min(LEVELS)) as i64).map(|i| if gap(i) { GAP } else { PART }).collect()
}

fn shape_levels(kind: usize) -> Vec<f64> {
    let last = (LEVELS - 1) as f64;
    let at = |i: usize| {
        let x = i as f64 / last;
        match kind {
            1 => x,
            2 => 1.0 - x,
            3 => 1.0 - (2.0 * x - 1.0).abs(),
            4 => (2.0 * x - 1.0).abs(),
            5 => (i % 4) as f64 / 3.0,
            _ => 0.5 - 0.5 * (x * std::f64::consts::TAU).cos(),
        }
    };
    (0..LEVELS).map(at).collect()
}

/// What a tool works on, in the time of the clip.
#[derive(Debug, Clone)]
pub struct Input {
    /// Sorted by start then key.
    pub notes: Vec<Note>,
    pub range: TickRange,
    /// Step of the grid.
    pub grid: Ticks,
    pub scale: Scale,
    pub seed: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Output {
    /// In the place of the notes given; added to them for a generator.
    pub notes: Vec<Note>,
    /// An envelope of the clip, written over the range.
    pub envelope: Option<(ClipParam, Vec<Point>)>,
}

/// Runs a tool.
pub fn run(tool: Tool, s: &Settings, i: &Input) -> Output {
    let v = &s.values[..];
    let mut rng = Rng(i.seed);
    let notes = match tool {
        Tool::Arpeggiate => arpeggiate(v, i, &mut rng),
        Tool::Chop => chop(v, &s.levels, i, &mut rng),
        Tool::Connect => connect(v, i, &mut rng),
        Tool::Glissando => return Output { notes: i.notes.clone(), envelope: Some(glissando(v, i)) },
        Tool::Lfo => return Output { notes: i.notes.clone(), envelope: Some(lfo(v, i, &mut rng)) },
        Tool::Ornament => ornament(v, i),
        Tool::Recombine => recombine(v, i, &mut rng),
        Tool::Span => span(v, i, &mut rng),
        Tool::Strum => strum(v, i),
        Tool::TimeWarp => time_warp(v, i),
        Tool::VelocityShaper => shape_velocities(v, &s.levels, i),
        Tool::Rhythm => rhythm(v, i, &mut rng),
        Tool::Seed => scatter(v, i, &mut rng),
        Tool::Shape => melody(v, &s.levels, i, &mut rng),
        Tool::Stacks => stacks(v, &s.chords, i),
        Tool::Euclidean => euclidean(v, i),
    };
    let inside = |n: &Note| n.len > Ticks::ZERO;
    Output { notes: notes.into_iter().filter(inside).collect(), envelope: None }
}

fn rate(v: f64) -> Ticks {
    Ticks(RATE_TICKS[(v as usize).min(RATE_TICKS.len() - 1)])
}

/// Steps that start in a length.
fn steps_in(len: Ticks, step: Ticks) -> i64 {
    (len.0 + step.0 - 1) / step.0
}

/// From 0 to 1.
fn draw(rng: &mut Rng) -> f64 {
    (rng.next() + 1.0) / 2.0
}

fn shuffle<T>(list: &mut [T], rng: &mut Rng) {
    for k in (1..list.len()).rev() {
        list.swap(k, (draw(rng) * (k + 1) as f64).min(k as f64) as usize);
    }
}

/// `key` moved by degrees or semitones, when it stays a key.
fn moved(scale: Scale, key: u8, by: i32) -> Option<u8> {
    let to = if scale.on { scale.moved(key, by) } else { i32::from(key) + by };
    u8::try_from(to).ok().filter(|k| *k < 128)
}

fn in_scale(scale: Scale, key: f64) -> u8 {
    let key = key.round().clamp(0.0, 127.0) as u8;
    if scale.on { scale.nearest(key) } else { key }
}

/// A new note with everything else as in `of`.
fn like(of: &Note, key: u8, start: Ticks, len: Ticks) -> Note {
    Note { id: NoteId(0), key, start, len, group: None, ..*of }
}

fn arpeggiate(v: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let (kind, distance, steps) = (v[0] as usize, v[1] as i32, v[2] as usize);
    let (rate, gate) = (rate(v[3]), v[4] / 100.0);
    let mut out = Vec::new();
    let mut place = 0;
    let mut order: Vec<usize> = Vec::new();
    let mut last: Vec<NoteId> = Vec::new();
    let Some(mut t) = i.notes.first().map(|n| n.start) else { return out };
    let end = i.notes.iter().map(Note::end).max().unwrap_or(t);
    while t < end {
        // Notes in the order played, then by height.
        let mut held: Vec<&Note> = i.notes.iter().filter(|n| n.start <= t && n.end() > t).collect();
        if held.is_empty() {
            let next = i.notes.iter().map(|n| n.start).filter(|s| *s > t).min();
            (t, place) = (next.unwrap_or(end), 0);
            continue;
        }
        if kind != style::PLAYED {
            held.sort_by_key(|n| n.key);
        }
        let ids: Vec<NoteId> = held.iter().map(|n| n.id).collect();
        if ids != last {
            (place, last) = (0, ids);
            order = (0..held.len()).collect();
            shuffle(&mut order, rng);
        }
        let n = held.len();
        let len = style_len(kind, n);
        let turn = place / len % (steps + 1);
        let at = place % len;
        if kind == style::RANDOM + 1 && at == 0 {
            shuffle(&mut order, rng);
        }
        let picked: Vec<usize> = match kind {
            style::CHORD => (0..n).collect(),
            style::RANDOM => vec![((draw(rng) * n as f64) as usize).min(n - 1)],
            k if k > style::RANDOM => vec![order[at % n]],
            _ => vec![style_place(kind, n, at)],
        };
        for k in picked {
            if let Some(key) = moved(i.scale, held[k].key, distance * turn as i32) {
                out.push(like(held[k], key, t, scaled(rate, gate)));
            }
        }
        place += 1;
        t = t + rate;
    }
    out
}

fn chop(v: &[f64], levels: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let (parts, stretch, variation) = (v[0] as usize, v[2], v[3] / 100.0);
    let part = |k: usize| levels.get(k % parts.clamp(1, LEVELS)).copied().unwrap_or(PART);
    let weight = |k: usize| if part(k) >= LONG { stretch } else { 1.0 };
    let total: f64 = (0..parts).map(weight).sum();
    let mut out = Vec::new();
    for n in &i.notes {
        let mut at = 0.0;
        for k in 0..parts {
            let w = weight(k) / total;
            let (a, b) = (n.start + scaled(n.len, at), n.start + scaled(n.len, at + w));
            at += w;
            if part(k) == GAP || part(k) == LONG_GAP {
                continue;
            }
            // Each end moves by a half of the part at most: they never cross.
            let mut off = |t: Ticks| t + scaled(b - a, variation * rng.next() * 0.45);
            let (x, y) = if variation > 0.0 { (off(a).max(n.start), off(b).min(n.end())) } else { (a, b) };
            out.push(like(n, n.key, x, y - x));
        }
    }
    out
}

fn connect(v: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let (spread, density, step, tie) = (v[0], v[1] / 100.0, rate(v[2]), v[3] / 100.0);
    let mut out = i.notes.clone();
    let mut last: Option<Note> = None;
    for n in &i.notes {
        if let Some(l) = last.filter(|l| n.start > l.end()) {
            let gap = n.start - l.end();
            let count = (gap.0 / step.0).max(1);
            for k in 0..count {
                if draw(rng) >= density {
                    continue;
                }
                let start = l.end() + Ticks(step.0 * k);
                let next = if k + 1 == count { n.start } else { start + step };
                let x = (k + 1) as f64 / (count + 1) as f64;
                let line = f64::from(l.key) + (f64::from(n.key) - f64::from(l.key)) * x;
                let by = (rng.next() * spread).round() as i32;
                let Some(key) = moved(i.scale, in_scale(i.scale, line), by) else { continue };
                // Tied: up to the middle of what follows.
                let more = if draw(rng) < tie { Ticks(step.0 / 2) } else { Ticks::ZERO };
                let level = (f64::from(l.velocity) + f64::from(n.velocity)) / 2.0;
                out.push(Note { velocity: velocity(level), ..like(&l, key, start, next - start + more) });
            }
        }
        if last.is_none_or(|l| n.end() >= l.end()) {
            last = Some(*n);
        }
    }
    out
}

fn bend(semitones: f64, range: f64) -> f64 {
    let rest = ClipParam::Bend.neutral();
    let x = (semitones / range).clamp(-1.0, 1.0);
    if x < 0.0 { rest + x * rest } else { rest + x * (1.0 - rest) }
}

/// Each note slides to the next one, then the bend comes back at once.
fn glissando(v: &[f64], i: &Input) -> (ClipParam, Vec<Point>) {
    let (start, curve, range) = (v[0] / 100.0, v[1] / 100.0, v[2]);
    let rest = bend(0.0, range);
    let mut points = vec![Point::new(i.range.start, rest)];
    for w in i.notes.windows(2) {
        let (a, b) = (w[0], w[1]);
        let end = a.end().min(b.start);
        if end <= a.start {
            continue;
        }
        let from = a.start + scaled(end - a.start, start.min(0.99));
        let to = bend(f64::from(b.key) - f64::from(a.key), range);
        points.push(Point { curve, ..Point::new(from, rest) });
        points.extend([Point::new(end, to), Point::new(end, rest)]);
    }
    points.push(Point::new(i.range.end(), rest));
    (ClipParam::Bend, points)
}

/// Most points in one turn of the LFO, and the least time between two.
const FINE: i64 = 32;
const LEAST: i64 = PPQ / 256;

fn lfo(v: &[f64], i: &Input, rng: &mut Rng) -> (ClipParam, Vec<Point>) {
    let target = [ClipParam::Bend, ClipParam::Control(1), ClipParam::Pressure][(v[0] as usize).min(2)];
    let (kind, period) = (v[1] as usize, rate(v[2]));
    let (attack, decay, shift) = (v[3] / 100.0, v[4] / 100.0, v[5] / 100.0);
    let (amount, base) = (v[6] / 100.0, v[7] / 100.0);
    // They share the length of the wave.
    let decay = decay.min(1.0 - attack);
    let place = |x: f64| match target {
        ClipParam::Bend => bend(x, 1.0),
        _ => x.clamp(0.0, 1.0),
    };
    let steps: Vec<f64> = (0..i.range.len.0 / period.0 + 3).map(|_| rng.next()).collect();
    let fine = (period.0 / LEAST).min(FINE);
    let step = Ticks(period.0 / fine);
    let count = i.range.len.0 / step.0;
    let wave = |k: i64| {
        let x = k as f64 / fine as f64 - shift;
        // Delayed: at rest until it starts.
        if x < 0.0 && shift > 0.0 {
            return base;
        }
        let (turn, phase) = (x.floor(), x - x.floor());
        let y = match kind {
            0 => (phase * std::f64::consts::TAU).sin(),
            1 => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => 1.0 - 4.0 * ((phase + 0.25) % 1.0 - 0.5).abs(),
            _ => steps[(turn.max(0.0) as usize).min(steps.len() - 1)],
        };
        let up = if phase < attack { phase / attack } else { 1.0 };
        let down = if phase > 1.0 - decay { (1.0 - phase) / decay } else { 1.0 };
        base + amount * y * up * down
    };
    let mut points: Vec<Point> = Vec::new();
    for k in 0..=count {
        let new = Point::new(i.range.start + Ticks(step.0 * k), place(wave(k)));
        // Three points in line say no more than two.
        if let [.., a, b] = &points[..]
            && ((new.value - b.value) - (b.value - a.value) * (new.at - b.at).0 as f64 / (b.at - a.at).0 as f64).abs()
                < 1e-6
        {
            points.pop();
        }
        points.push(new);
    }
    points.push(Point::new(i.range.end(), target.neutral()));
    (target, points)
}

fn ornament(v: &[f64], i: &Input) -> Vec<Note> {
    let grace = v[0] > 0.5;
    let room = scaled(i.grid, v[1].abs() / 100.0);
    let count = if grace { v[5] as i64 } else { 1 };
    let mut out = Vec::new();
    for n in &i.notes {
        let room = if v[1] > 0.0 { room.min(Ticks(n.len.0 / 2)) } else { room };
        let len = Ticks(room.0 / count);
        if len < Ticks(1) {
            out.push(*n);
            continue;
        }
        // In the start of the note, or before it.
        let from = if v[1] > 0.0 { n.start } else { n.start - Ticks(len.0 * count) };
        let after = if v[1] > 0.0 { Ticks(len.0 * count) } else { Ticks::ZERO };
        out.push(Note { start: n.start + after, len: n.len - after, ..*n });
        for k in 0..count {
            let by = match v[3] as usize {
                _ if !grace || k % 2 == 1 => 0,
                0 => 1,
                1 => -1,
                _ => 0,
            };
            let Some(key) = moved(i.scale, n.key, by) else { continue };
            let chance = if grace { (f64::from(n.probability) * v[4] / 100.0).round() as u8 } else { n.probability };
            let level = velocity(f64::from(n.velocity) * v[2] / 100.0);
            out.push(Note { velocity: level, probability: chance, ..like(n, key, from + Ticks(len.0 * k), len) });
        }
    }
    out
}

fn recombine(v: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let (what, turn) = (v[0] as usize, v[3] as i64);
    let mut out = i.notes.clone();
    let n = out.len();
    if n < 2 {
        return out;
    }
    let mut order: Vec<usize> = (0..n).collect();
    if v[1] > 0.5 {
        shuffle(&mut order, rng);
    }
    if v[2] > 0.5 {
        order.reverse();
    }
    let on_grid = what == 0 && v[4] > 0.5;
    if !on_grid {
        order.rotate_right(turn.rem_euclid(n as i64) as usize);
    }
    for (to, from) in out.iter_mut().zip(&order) {
        let from = &i.notes[*from];
        match what {
            0 => to.start = from.start,
            1 => to.key = from.key,
            2 => to.len = from.len,
            _ => (to.velocity, to.deviation) = (from.velocity, from.deviation),
        }
    }
    if on_grid {
        let r = i.range;
        for o in &mut out {
            let at = (o.start - r.start).0 + turn * i.grid.0;
            o.start = r.start + Ticks(at.rem_euclid(r.len.0.max(1)));
        }
    }
    out
}

fn span(v: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let mut starts: Vec<Ticks> = i.notes.iter().map(|n| n.start).collect();
    starts.dedup();
    let least = starts.windows(2).map(|w| w[1] - w[0]).min();
    let vary = v[2] / 100.0;
    let mut out = i.notes.clone();
    for n in &mut out {
        let len = match v[0] as usize {
            0 => starts.iter().find(|s| **s > n.start).copied().unwrap_or(i.range.end().max(n.end())) - n.start,
            1 => n.len,
            _ => Ticks(least.unwrap_or(n.len).0 / 2),
        };
        // A positive variation takes from the length.
        let by = v[1] / 100.0 - vary * draw(rng);
        n.len = (len + scaled(i.grid, by)).max(MIN_LEN);
    }
    out
}

fn strum(v: &[f64], i: &Input) -> Vec<Note> {
    let (low, high, tension) = (v[0] / 100.0, v[1] / 100.0, v[2] / 100.0);
    let mut out = Vec::new();
    let mut rest = &i.notes[..];
    while let Some(first) = rest.first() {
        // A chord: what starts together.
        let n = rest.iter().take_while(|x| x.start == first.start).count();
        let (chord, after) = rest.split_at(n);
        rest = after;
        let last = (n - 1).max(1) as f64;
        for (k, note) in chord.iter().enumerate() {
            let x = k as f64 / last;
            // Wider at the start with a positive tension.
            let bent = |x: f64| x.powf(2f64.powf(-2.0 * tension));
            let by = if n == 1 { 0.0 } else { low * (1.0 - bent(x)) + high * bent(x) };
            let off = scaled(i.grid, by).min(note.len - MIN_LEN.min(note.len));
            out.push(Note { start: note.start + off, len: note.len - off, ..*note });
        }
    }
    out
}

fn time_warp(v: &[f64], i: &Input) -> Vec<Note> {
    let mut points: Vec<(f64, f64)> =
        (0..v[0] as usize).map(|k| (v[1 + 2 * k] / 100.0, v[2 + 2 * k] / 100.0)).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let speed = |x: f64| match points.iter().position(|p| p.0 > x) {
        Some(0) => points[0].1,
        None => points.last().map_or(1.0, |p| p.1),
        Some(k) => {
            let (a, b) = (points[k - 1], points[k]);
            a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
        }
    };
    // Time taken to go up to each hundredth of the range.
    const N: usize = 1_024;
    let mut taken = vec![0.0; N + 1];
    for k in 0..N {
        taken[k + 1] = taken[k] + 1.0 / (N as f64 * speed((k as f64 + 0.5) / N as f64));
    }
    let whole = if v[8] > 0.5 { taken[N] } else { 1.0 };
    let r = i.range;
    let to = |t: Ticks| {
        let x = (t - r.start).0 as f64 / r.len.0.max(1) as f64;
        // Past the range, at the speed of its end.
        let k = (x.clamp(0.0, 1.0) * N as f64).min(N as f64 - 1e-9);
        let f = k.fract();
        let y = taken[k as usize] * (1.0 - f) + taken[k as usize + 1] * f + (x - x.clamp(0.0, 1.0));
        let t = r.start + scaled(r.len, y / whole);
        if v[7] > 0.5 { Ticks((t.0 + i.grid.0 / 2).div_euclid(i.grid.0) * i.grid.0) } else { t }
    };
    let warp = |n: &Note| {
        let start = to(n.start);
        let len = if v[9] > 0.5 { (to(n.end()) - start).max(MIN_LEN) } else { n.len };
        Note { start, len, ..*n }
    };
    i.notes.iter().map(warp).collect()
}

fn shape_velocities(v: &[f64], levels: &[f64], i: &Input) -> Vec<Note> {
    let (lo, hi, turns, rotate) = (v[0], v[1], v[2], v[3] as i64);
    let count = levels.len() as f64;
    let level = |t: Ticks| {
        let grid = Ticks(rotate * i.grid.0);
        let x = (t - i.range.start - grid).0 as f64 / i.range.len.0.max(1) as f64 * turns;
        let at = x.rem_euclid(1.0) * count - 0.5;
        let k = at.floor();
        let get = |k: f64| levels[(k.clamp(0.0, count - 1.0)) as usize];
        get(k) + (get(k + 1.0) - get(k)) * (at - k)
    };
    let shaped = |n: &Note| Note { velocity: velocity(lo + (hi - lo) * level(n.start)), ..*n };
    i.notes.iter().map(shaped).collect()
}

/// `hits` spread as evenly as can be over `steps`.
fn even(steps: usize, hits: usize) -> Vec<bool> {
    let hits = hits.min(steps);
    (0..steps).map(|k| (k * hits) % steps < hits).collect()
}

fn rhythm(v: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let (key, steps, pattern) = (v[0] as u8, v[1] as usize, v[2] as u64);
    let (hits, step) = ((v[3] as usize).min(v[1] as usize), rate(v[4]));
    let mut on = even(steps, hits);
    if pattern > 1 {
        shuffle(&mut on, &mut Rng(pattern));
    }
    let mut out = Vec::new();
    let mut count = 0;
    for k in 0..steps_in(i.range.len, step) {
        let at = (k - v[6] as i64).rem_euclid(steps as i64) as usize;
        if at == 0 {
            count = 0;
        }
        if !on[at] {
            continue;
        }
        let every = v[9] as usize;
        let accent = every > 0 && (count + v[10] as usize).is_multiple_of(every);
        count += 1;
        let level = velocity(if accent { v[8] } else { v[7] });
        let start = i.range.start + Ticks(step.0 * k);
        let parts = if draw(rng) < v[5] / 100.0 { 2 } else { 1 };
        for p in 0..parts {
            let len = Ticks(step.0 / parts);
            let start = start + Ticks(len.0 * p);
            out.push(Note::new(key, start, len.min(i.range.end() - start), level));
        }
    }
    out
}

/// Keys from the lowest to the highest that the scale has.
fn keys(scale: Scale, a: f64, b: f64) -> Vec<u8> {
    let (lo, hi) = (a.min(b) as u8, a.max(b) as u8);
    let all: Vec<u8> = (lo..=hi).filter(|k| !scale.on || scale.contains(*k)).collect();
    if all.is_empty() { vec![in_scale(scale, f64::from(lo))] } else { all }
}

fn scatter(v: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let keys = keys(i.scale, v[0], v[1]);
    let (shortest, longest) = (v[2].max(v[3]) as usize, v[2].min(v[3]) as usize);
    let (quiet, loud) = (v[4].min(v[5]), v[4].max(v[5]));
    let step = i.grid.min(rate(shortest as f64));
    let mut out: Vec<Note> = Vec::new();
    for _ in 0..v[6] as usize {
        let mut t = i.range.start;
        while t < i.range.end() {
            let kind =
                longest + (draw(rng) * (shortest - longest + 1) as f64).min((shortest - longest) as f64) as usize;
            let len = rate(kind as f64).min(i.range.end() - t);
            if draw(rng) < v[7] / 100.0 {
                let key = keys[((draw(rng) * keys.len() as f64) as usize).min(keys.len() - 1)];
                // Never twice the same key at once.
                if !out.iter().any(|n| n.key == key && n.start < t + len && n.end() > t) {
                    out.push(Note::new(key, t, len, velocity(quiet + draw(rng) * (loud - quiet))));
                }
                t = t + len;
            } else {
                t = t + step.max(MIN_LEN);
            }
        }
    }
    out
}

fn melody(v: &[f64], levels: &[f64], i: &Input, rng: &mut Rng) -> Vec<Note> {
    let keys = keys(i.scale, v[1], v[2]);
    let (step, top) = (rate(v[3]), (keys.len() - 1) as f64);
    let count = (steps_in(i.range.len, step)).max(1);
    let mut out: Vec<Note> = Vec::new();
    for k in 0..count {
        let start = i.range.start + Ticks(step.0 * k);
        let len = step.min(i.range.end() - start);
        if draw(rng) < v[4] / 100.0
            && let Some(last) = out.last_mut().filter(|l| l.end() == start)
        {
            last.len = last.len + len;
            continue;
        }
        if draw(rng) >= v[5] / 100.0 {
            continue;
        }
        let x = k as f64 / (count - 1).max(1) as f64 * (levels.len() - 1) as f64;
        let (a, f) = (x as usize, x.fract());
        let level = levels[a] + (levels[(a + 1).min(levels.len() - 1)] - levels[a]) * f;
        let at = (level + rng.next() * v[6] / 100.0).clamp(0.0, 1.0) * top;
        out.push(Note::new(keys[at.round() as usize], start, len, 100));
    }
    out
}

fn stacks(v: &[f64], chords: &[Chord], i: &Input) -> Vec<Note> {
    let each = Ticks(i.range.len.0 / chords.len().max(1) as i64);
    let mut out = Vec::new();
    for (k, c) in chords.iter().enumerate() {
        let start = i.range.start + Ticks(each.0 * k as i64 + each.0 * i64::from(c.offset) / 8);
        let end = (start + Ticks(each.0 * i64::from(c.len) / 8)).min(i.range.end());
        let root = in_scale(i.scale, f64::from(c.root));
        for key in (Chord { root, ..*c }).keys() {
            if let Ok(key) = u8::try_from(key)
                && key < 128
            {
                out.push(Note::new(in_scale(i.scale, f64::from(key)), start, end - start, velocity(v[0])));
            }
        }
    }
    out
}

fn euclidean(v: &[f64], i: &Input) -> Vec<Note> {
    let (steps, step) = (v[0] as usize, rate(v[2]));
    let on = even(steps, v[1] as usize);
    let mut out = Vec::new();
    for voice in v[3..].as_chunks::<4>().0.iter().filter(|c| c[0] > 0.5) {
        for k in 0..steps_in(i.range.len, step) {
            if on[(k - voice[2] as i64).rem_euclid(steps as i64) as usize] {
                let start = i.range.start + Ticks(step.0 * k);
                let len = step.min(i.range.end() - start);
                out.push(Note::new(voice[1] as u8, start, len, velocity(voice[3])));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::Envelope;

    const S: Ticks = Ticks(PPQ / 4);

    fn six(n: i64) -> Ticks {
        Ticks(S.0 * n)
    }

    fn input(notes: &[(u8, i64, i64)]) -> Input {
        let notes = notes.iter().enumerate().map(|(k, (key, start, len))| Note {
            id: NoteId(k as u32 + 1),
            ..Note::new(*key, six(*start), six(*len), 100)
        });
        let range = TickRange { start: Ticks::ZERO, len: six(16) };
        Input { notes: notes.collect(), range, grid: S, scale: Scale::default(), seed: 1 }
    }

    fn with(tool: Tool, set: &[(&str, f64)]) -> Settings {
        let mut s = Settings::new(tool);
        for (name, v) in set {
            let k = tool.knobs().iter().position(|k| k.name == *name).unwrap();
            s.set(tool, k, *v);
        }
        s
    }

    /// Key, start and length in sixteenths.
    fn heard(o: &Output) -> Vec<(u8, f64, f64)> {
        let x = |t: Ticks| (t.0 as f64 / S.0 as f64 * 1e3).round() / 1e3;
        let mut v: Vec<_> = o.notes.iter().map(|n| (n.key, x(n.start), x(n.len))).collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        v
    }

    #[test]
    fn chords_become_arpeggios() {
        let i = input(&[(60, 0, 4), (64, 0, 4), (67, 0, 4)]);
        let o = run(Tool::Arpeggiate, &with(Tool::Arpeggiate, &[("Gate", 50.0)]), &i);
        assert_eq!(heard(&o), [(60, 0.0, 0.5), (64, 1.0, 0.5), (67, 2.0, 0.5), (60, 3.0, 0.5)]);
        let mut i = input(&[(60, 0, 4)]);
        i.scale = Scale { on: true, root: 0, kind: 0 };
        let o = run(Tool::Arpeggiate, &with(Tool::Arpeggiate, &[("Distance", 2.0), ("Steps", 2.0)]), &i);
        assert_eq!(heard(&o).iter().map(|n| n.0).collect::<Vec<_>>(), [60, 64, 67, 60], "thirds of the scale");
    }

    #[test]
    fn notes_are_chopped() {
        let i = input(&[(60, 0, 4)]);
        let o = run(Tool::Chop, &with(Tool::Chop, &[("Gaps", 1.0)]), &i);
        assert_eq!(heard(&o), [(60, 0.0, 1.0), (60, 2.0, 1.0)]);
        let o = run(Tool::Chop, &with(Tool::Chop, &[("Gaps", -3.0)]), &i);
        assert_eq!(heard(&o), [(60, 0.0, 1.0)]);
        let mut s = with(Tool::Chop, &[("Parts", 2.0), ("Stretch Chunks", 3.0)]);
        s.levels[0] = LONG;
        assert_eq!(heard(&run(Tool::Chop, &s, &i)), [(60, 0.0, 3.0), (60, 3.0, 1.0)]);
    }

    #[test]
    fn notes_are_connected_and_ornamented() {
        let i = input(&[(60, 0, 2), (68, 5, 2)]);
        let o = run(Tool::Connect, &with(Tool::Connect, &[("Spread", 0.0)]), &i);
        assert_eq!(heard(&o)[1..4], [(62, 2.0, 1.0), (64, 3.0, 1.0), (66, 4.0, 1.0)]);
        let i = input(&[(60, 4, 4)]);
        let o = run(Tool::Ornament, &with(Tool::Ornament, &[("Position", -50.0)]), &i);
        assert_eq!(heard(&o), [(60, 3.5, 0.5), (60, 4.0, 4.0)]);
        let set = [("Type", 1.0), ("Position", 100.0), ("Amount", 2.0), ("Chance", 50.0)];
        let o = run(Tool::Ornament, &with(Tool::Ornament, &set), &i);
        assert_eq!(heard(&o), [(61, 4.0, 0.5), (60, 4.5, 0.5), (60, 5.0, 3.0)]);
        assert_eq!(o.notes.iter().map(|n| n.probability).collect::<Vec<_>>(), [100, 50, 50]);
    }

    #[test]
    fn notes_trade_places() {
        let i = input(&[(60, 0, 1), (62, 1, 1), (64, 2, 1), (65, 3, 1)]);
        let keys = |set: &[(&str, f64)]| {
            let o = run(Tool::Recombine, &with(Tool::Recombine, set), &i);
            heard(&o).iter().map(|n| n.0).collect::<Vec<_>>()
        };
        assert_eq!(keys(&[]), [65, 60, 62, 64]);
        assert_eq!(keys(&[("Rotation Steps", 0.0), ("Mirror", 1.0)]), [65, 64, 62, 60]);
        let mut mixed = keys(&[("Rotation Steps", 0.0), ("Shuffle", 1.0)]);
        mixed.sort_unstable();
        assert_eq!(mixed, [60, 62, 64, 65]);
        let set = [("Dimension", 0.0), ("Rotate on Grid", 1.0), ("Rotation Steps", -1.0)];
        assert_eq!(heard(&run(Tool::Recombine, &with(Tool::Recombine, &set), &i))[3], (60, 15.0, 1.0));
    }

    #[test]
    fn lengths_strums_and_warps() {
        let i = input(&[(60, 0, 1), (62, 4, 1), (64, 6, 1)]);
        let o = run(Tool::Span, &Settings::new(Tool::Span), &i);
        assert_eq!(heard(&o).iter().map(|n| n.2).collect::<Vec<_>>(), [4.0, 2.0, 10.0]);
        let o = run(Tool::Span, &with(Tool::Span, &[("Articulation", 2.0)]), &i);
        assert!(heard(&o).iter().all(|n| n.2 == 1.0));
        let i = input(&[(60, 0, 4), (64, 0, 4), (67, 0, 4)]);
        let o = run(Tool::Strum, &with(Tool::Strum, &[("Strum High", 100.0)]), &i);
        assert_eq!(heard(&o), [(60, 0.0, 4.0), (64, 0.5, 3.5), (67, 1.0, 3.0)]);
        let i = input(&[(60, 0, 1), (60, 8, 1), (60, 15, 1)]);
        let o = run(Tool::TimeWarp, &Settings::new(Tool::TimeWarp), &i);
        let v = heard(&o);
        // From one to twice the speed: ln(1.5) / ln(2) of the time at the middle.
        assert!((v[1].1 - 16.0 * 1.5f64.ln() / 2f64.ln()).abs() < 0.01, "{v:?}");
        assert!((v[2].1 + v[2].2 - 16.0).abs() < 0.01 && v[2].2 < 1.0, "{v:?}");
        let o = run(Tool::VelocityShaper, &Settings::new(Tool::VelocityShaper), &i);
        assert!(o.notes[0].velocity < 20 && o.notes[2].velocity > 110);
    }

    #[test]
    fn bends_go_to_the_next_note() {
        let i = input(&[(60, 0, 4), (62, 4, 4)]);
        let (param, points) = run(Tool::Glissando, &Settings::new(Tool::Glissando), &i).envelope.unwrap();
        let e = Envelope::new(points, false);
        assert_eq!(param, ClipParam::Bend);
        let rest = ClipParam::Bend.neutral();
        assert_eq!((e.value_at(six(1)), e.value_before(six(4)), e.value_at(six(4))), (rest, 1.0, rest));
        let (param, points) = run(Tool::Lfo, &with(Tool::Lfo, &[("Target", 1.0)]), &i).envelope.unwrap();
        let e = Envelope::new(points, false);
        assert_eq!(param, ClipParam::Control(1));
        assert!((e.value_at(six(1)) - 0.5).abs() < 0.01 && e.value_at(six(3)) < 1e-9);
    }

    #[test]
    fn notes_are_made() {
        let i = input(&[]);
        let o = run(Tool::Rhythm, &with(Tool::Rhythm, &[("Accent Frequency", 3.0)]), &i);
        let starts: Vec<f64> = heard(&o).iter().map(|n| n.1).collect();
        assert_eq!(starts, [0.0, 3.0, 6.0, 8.0, 11.0, 14.0]);
        assert_eq!(o.notes.iter().map(|n| n.velocity).collect::<Vec<_>>(), [120, 80, 80, 120, 80, 80]);
        let o = run(Tool::Euclidean, &with(Tool::Euclidean, &[("Steps", 8.0), ("Density", 3.0), ("Voice 2", 0.0)]), &i);
        assert_eq!(heard(&o).len(), 6);
        let mut s = Settings::new(Tool::Stacks);
        s.chords.push(Chord { kind: 1, root: 57, inversion: 1, len: 4, offset: 4 });
        let o = run(Tool::Stacks, &s, &i);
        let v = heard(&o);
        assert_eq!(v[..3], [(60, 0.0, 8.0), (64, 0.0, 8.0), (67, 0.0, 8.0)]);
        assert_eq!(v[3..], [(60, 12.0, 4.0), (64, 12.0, 4.0), (69, 12.0, 4.0)]);
        assert_eq!(Chord { inversion: -3, ..Chord::default() }.keys(), [48, 52, 55]);
        let mut i = input(&[]);
        i.scale = Scale { on: true, root: 2, kind: 1 };
        for tool in [Tool::Seed, Tool::Shape] {
            let o = run(tool, &Settings::new(tool), &i);
            assert!(o.notes.len() > 5, "{tool:?}");
            assert!(o.notes.iter().all(|n| i.scale.contains(n.key) && n.end() <= i.range.end()), "{tool:?}");
        }
    }

    #[test]
    fn every_tool_stands_every_setting() {
        let mut rng = Rng(3);
        for tool in Tool::TRANSFORM.into_iter().chain(Tool::GENERATE) {
            for _ in 0..200 {
                let mut s = Settings::new(tool);
                for (k, knob) in tool.knobs().iter().enumerate() {
                    let x = match (draw(&mut rng) * 4.0) as usize {
                        0 => knob.min,
                        1 => knob.max,
                        _ => (knob.min + draw(&mut rng) * (knob.max - knob.min)).round(),
                    };
                    s.set(tool, k, x);
                }
                for notes in [&[][..], &[(0, 0, 1)], &[(127, 0, 4), (64, 0, 9), (0, 3, 1), (60, 15, 1)]] {
                    let mut m = crate::notes::Midi::new(six(16));
                    let o = run(tool, &s, &Input { seed: rng.0, ..input(notes) });
                    m.put(o.notes);
                    assert!(m.is_valid(), "{tool:?} {s:?}");
                    if let Some((_, points)) = o.envelope {
                        assert!(Envelope::new(points, false).points.iter().all(|p| (0.0..=1.0).contains(&p.value)));
                    }
                }
            }
        }
    }
}
