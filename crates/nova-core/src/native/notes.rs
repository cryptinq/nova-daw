//! Parameters of the MIDI effects. The order of a table is that of the file format: new ones
//! go at the end.

use super::{DIVISIONS, Scale as Range, Spec, Unit, choice, linear, log, switch};
use crate::scale::{SCALES, Scale};

ids! {
    arpeggiator: STYLE SYNC RATE DIVISION GATE HOLD OFFSET DISTANCE STEPS SCALE_ON ROOT SCALE USE_SCALE RETRIGGER INTERVAL
        REPEATS VELOCITY DECAY TARGET VEL_RETRIGGER GROOVE;
    chord: SHIFT_1 SHIFT_2 SHIFT_3 SHIFT_4 SHIFT_5 SHIFT_6 VEL_1 VEL_2 VEL_3 VEL_4 VEL_5 VEL_6 CHANCE_1 CHANCE_2
        CHANCE_3 CHANCE_4 CHANCE_5 CHANCE_6 STRUM TENSION CRESCENDO DUPLICATES USE_SCALE;
    note_length: TRIGGER LATCH SYNC LENGTH DIVISION GATE RELEASE DECAY KEY_SCALE;
    pitch: PITCH WIDTH LOWEST RANGE MODE USE_SCALE;
    random: CHANCE CHOICES INTERVAL MODE SIGN USE_SCALE;
    scale: BASE SCALE TRANSPOSE FOLD LOWEST RANGE USE_SCALE MAP_0 MAP_1 MAP_2 MAP_3 MAP_4 MAP_5 MAP_6 MAP_7 MAP_8 MAP_9
        MAP_10 MAP_11;
    velocity: OPERATION MODE LOWEST RANGE OUT_LOW OUT_HI RANDOM DRIVE COMPAND;
}

const fn whole(name: &'static str, min: f64, max: f64, unit: Unit, default: f64) -> Spec {
    Spec::new(name, Range::Whole { min, max }, unit, default)
}

const ROOTS: &[&str] = &crate::midi::PITCHES;

const fn names<const N: usize>(first: Option<&'static str>) -> [&'static str; N] {
    let mut all = [""; N];
    let mut n = 0;
    if let Some(f) = first {
        all[0] = f;
        n = 1;
    }
    let mut i = 0;
    while i < SCALES.len() {
        all[n + i] = SCALES[i].0;
        i += 1;
    }
    all
}

const SCALE_NAMES: &[&str] = &names::<{ SCALES.len() }>(None);
/// The same after the user's own.
const MAPS: &[&str] = &names::<{ SCALES.len() + 1 }>(Some("User"));

/// The order the arpeggiator knows them by.
pub const STYLES: &[&str] = &[
    "Up",
    "Down",
    "UpDown",
    "DownUp",
    "Up & Down",
    "Down & Up",
    "Converge",
    "Diverge",
    "Con & Diverge",
    "Pinky Up",
    "Pinky UpDown",
    "Thumb Up",
    "Thumb UpDown",
    "Play Order",
    "Chord Trigger",
    "Random",
    "Random Other",
    "Random Once",
];

const REPEATS: &[&str] =
    &["inf", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];

pub const ARPEGGIATOR: &[Spec] = &[
    choice("Style", STYLES, 0),
    switch("Sync", true),
    log("Rate", 10.0, 1_000.0, Unit::Ms, 125.0),
    choice("Division", DIVISIONS, 12),
    linear("Gate", 1.0, 200.0, Unit::Percent, 50.0),
    switch("Hold", false),
    whole("Offset", 0.0, 32.0, Unit::None, 0.0),
    whole("Distance", -24.0, 24.0, Unit::Semitones, 12.0),
    whole("Steps", 0.0, 8.0, Unit::None, 0.0),
    switch("In Scale", false),
    choice("Root", ROOTS, 0),
    choice("Scale", SCALE_NAMES, 0),
    switch("Use Current Scale", false),
    choice("Retrigger", &["Off", "Note", "Beat"], 0),
    choice("Interval", DIVISIONS, 3),
    choice("Repeats", REPEATS, 0),
    switch("Velocity", false),
    log("Decay", 10.0, 60_000.0, Unit::Ms, 1_000.0),
    whole("Target", 0.0, 127.0, Unit::None, 64.0),
    switch("Velocity Retrigger", false),
    choice("Groove", &["Straight", "Swing 8", "Swing 16", "Swing 32"], 0),
];

const fn shift(name: &'static str) -> Spec {
    whole(name, -36.0, 36.0, Unit::Semitones, 0.0)
}

const fn share(name: &'static str, min: f64, max: f64) -> Spec {
    linear(name, min, max, Unit::Percent, 100.0)
}

pub const CHORD: &[Spec] = &[
    shift("Shift 1"),
    shift("Shift 2"),
    shift("Shift 3"),
    shift("Shift 4"),
    shift("Shift 5"),
    shift("Shift 6"),
    share("Velocity 1", 1.0, 200.0),
    share("Velocity 2", 1.0, 200.0),
    share("Velocity 3", 1.0, 200.0),
    share("Velocity 4", 1.0, 200.0),
    share("Velocity 5", 1.0, 200.0),
    share("Velocity 6", 1.0, 200.0),
    share("Chance 1", 0.0, 100.0),
    share("Chance 2", 0.0, 100.0),
    share("Chance 3", 0.0, 100.0),
    share("Chance 4", 0.0, 100.0),
    share("Chance 5", 0.0, 100.0),
    share("Chance 6", 0.0, 100.0),
    linear("Strum", -400.0, 400.0, Unit::Ms, 0.0),
    linear("Tension", -100.0, 100.0, Unit::Percent, 0.0),
    linear("Crescendo", -100.0, 100.0, Unit::Percent, 0.0),
    switch("Strum Duplicates", false),
    switch("Use Current Scale", false),
];

pub const NOTE_LENGTH: &[Spec] = &[
    choice("Trigger", &["Note On", "Note Off"], 0),
    switch("Latch", false),
    switch("Sync", false),
    log("Length", 10.0, 60_000.0, Unit::Ms, 250.0),
    choice("Division", DIVISIONS, 12),
    linear("Gate", 1.0, 200.0, Unit::Percent, 100.0),
    linear("Release Velocity", 0.0, 100.0, Unit::Percent, 0.0),
    log("Decay Time", 10.0, 60_000.0, Unit::Ms, 60_000.0),
    linear("Key Scale", -100.0, 100.0, Unit::Percent, 0.0),
];

pub const PITCH: &[Spec] = &[
    whole("Pitch", -128.0, 128.0, Unit::Semitones, 0.0),
    whole("Step Width", 1.0, 48.0, Unit::Semitones, 12.0),
    whole("Lowest", 0.0, 127.0, Unit::Key, 0.0),
    whole("Range", 0.0, 127.0, Unit::Semitones, 127.0),
    choice("Mode", &["Block", "Fold", "Limit"], 0),
    switch("Use Current Scale", false),
];

pub const RANDOM: &[Spec] = &[
    linear("Chance", 0.0, 100.0, Unit::Percent, 0.0),
    whole("Choices", 1.0, 24.0, Unit::None, 1.0),
    whole("Interval", 1.0, 24.0, Unit::Semitones, 1.0),
    choice("Mode", &["Random", "Alt"], 0),
    choice("Sign", &["Add", "Sub", "Bi"], 0),
    switch("Use Current Scale", false),
];

/// Where each key of the octave goes, above the root: nowhere, or that many semitones.
const fn cell(name: &'static str, to: f64) -> Spec {
    choice(name, &["Off", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"], to as usize + 1)
}

pub const SCALE: &[Spec] = &[
    choice("Base", ROOTS, 0),
    choice("Scale Name", MAPS, 0),
    whole("Transpose", -36.0, 36.0, Unit::Semitones, 0.0),
    switch("Fold", false),
    whole("Lowest", 0.0, 127.0, Unit::Key, 0.0),
    whole("Range", 0.0, 127.0, Unit::Semitones, 127.0),
    switch("Use Current Scale", false),
    cell("Map 1", 0.0),
    cell("Map 2", 1.0),
    cell("Map 3", 2.0),
    cell("Map 4", 3.0),
    cell("Map 5", 4.0),
    cell("Map 6", 5.0),
    cell("Map 7", 6.0),
    cell("Map 8", 7.0),
    cell("Map 9", 8.0),
    cell("Map 10", 9.0),
    cell("Map 11", 10.0),
    cell("Map 12", 11.0),
];

pub const VELOCITY: &[Spec] = &[
    choice("Operation", &["Velocity", "Rel. Vel.", "Both"], 0),
    choice("Mode", &["Clip", "Gate", "Fixed"], 0),
    whole("Lowest", 0.0, 127.0, Unit::None, 0.0),
    whole("Range", 0.0, 127.0, Unit::None, 127.0),
    whole("Out Low", 0.0, 127.0, Unit::None, 0.0),
    whole("Out Hi", 0.0, 127.0, Unit::None, 127.0),
    whole("Random", 0.0, 64.0, Unit::None, 0.0),
    linear("Drive", -50.0, 50.0, Unit::None, 0.0),
    linear("Compand", -50.0, 50.0, Unit::None, 0.0),
];

/// The scale a device follows: that of the clip when it is asked to and there is one.
pub fn current(use_it: f64, clip: Scale) -> Option<Scale> {
    (use_it > 0.5 && clip.on).then_some(clip)
}

/// `key` moved by semitones, or by degrees of a scale.
pub fn moved(key: i32, n: i32, scale: Option<Scale>) -> i32 {
    match scale {
        Some(s) if (0..128).contains(&key) => s.moved(key as u8, n),
        _ => key + n,
    }
}

/// Shifts of a chord that sound. The same pitch is given once, unless `Strum Duplicates` lets
/// them follow each other.
pub fn shifts(v: &[f64]) -> [Option<i32>; 6] {
    use chord::*;
    let again = v[DUPLICATES] > 0.5 && v[STRUM] != 0.0;
    std::array::from_fn(|i| {
        let s = v[SHIFT_1 + i] as i32;
        (s != 0 && (again || !(0..i).any(|j| v[SHIFT_1 + j] as i32 == s))).then_some(s)
    })
}

/// The root and the grid of the Scale device: for each key of the octave above the root, how
/// far above it goes.
pub fn grid(v: &[f64], clip: Scale) -> (i32, [Option<i32>; 12]) {
    use scale::*;
    let named = current(v[USE_SCALE], clip)
        .or_else(|| (v[SCALE] > 0.5).then(|| Scale { on: true, root: v[BASE] as u8, kind: v[SCALE] as u8 - 1 }));
    match named {
        // From the middle of the keyboard: the nearest key exists on both sides.
        Some(s) => {
            let root = 60 + s.root;
            (i32::from(s.root), std::array::from_fn(|i| Some(i32::from(s.nearest(root + i as u8)) - i32::from(root))))
        }
        None => (v[BASE] as i32, std::array::from_fn(|i| Some(v[MAP_0 + i] as i32 - 1).filter(|x| *x >= 0))),
    }
}

/// What the Scale device makes of a key.
pub fn mapped(v: &[f64], clip: Scale, key: i32) -> Option<i32> {
    use scale::*;
    let low = v[LOWEST] as i32;
    if !(low..=low + v[RANGE] as i32).contains(&key) {
        return Some(key);
    }
    let (root, grid) = grid(v, clip);
    let from = (key - root).rem_euclid(12);
    let mut by = grid[from as usize]? - from;
    if v[FOLD] > 0.5 && v[SCALE] < 0.5 {
        by -= if by > 6 { 12 } else { 0 };
        by += if by < -6 { 12 } else { 0 };
    }
    Some(key + by + v[TRANSPOSE] as i32)
}

/// What the Velocity device makes of a velocity, before chance. `None`: it does not pass.
pub fn curved(v: &[f64], x: f64) -> Option<f64> {
    use velocity::*;
    let (low, range) = (v[LOWEST], v[RANGE]);
    if v[MODE] as usize == 2 {
        return Some(v[OUT_HI]);
    }
    if v[MODE] as usize == 1 && !(low..=low + range).contains(&x) {
        return None;
    }
    let x = if range > 0.0 { ((x - low) / range).clamp(0.0, 1.0) } else { f64::from(x >= low) };
    let x = x.powf((-v[DRIVE] / 20.0).exp2());
    // Away from the middle, or towards it, on each side of it.
    let away = (2.0 * x - 1.0).abs().powf((-v[COMPAND] / 20.0).exp2());
    let x = 0.5 + 0.5 * (2.0 * x - 1.0).signum() * away;
    Some(v[OUT_LOW] + (v[OUT_HI] - v[OUT_LOW]) * x)
}
