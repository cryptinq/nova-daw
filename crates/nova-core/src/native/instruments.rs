//! Parameters of the instruments, and the sound that a sampler plays. The order of a table is
//! that of the file format: new ones go at the end.

use serde::{Deserialize, Serialize};

use super::effects::DIVISIONS;
use super::{Scale, Spec, Unit, choice, linear, log, switch};
use crate::arrangement::AssetId;

ids! {
    sampler: MODE START LENGTH LOOP LOOP_LENGTH LOOP_FADE SNAP GAIN VOICES RETRIG TRIGGER FADE_IN FADE_OUT
        SLICE_BY SENSITIVITY DIVISION REGIONS PLAYBACK FILTER KIND SLOPE FREQ RES MORPH DRIVE FILTER_VEL FILTER_KEY
        FILTER_ENV FILTER_LFO ATTACK DECAY SUSTAIN RELEASE ENV_LOOP ENV_TIME ENV_DIVISION FILTER_ATTACK FILTER_DECAY
        FILTER_SUSTAIN FILTER_RELEASE PITCH_ENV PITCH_ATTACK PITCH_DECAY PITCH_SUSTAIN PITCH_RELEASE LFO LFO_SHAPE
        LFO_SYNC LFO_RATE LFO_DIVISION LFO_ATTACK LFO_RETRIG LFO_OFFSET LFO_KEY LFO_VOLUME LFO_PITCH LFO_PAN PAN SPREAD
        VOLUME VEL_VOLUME RANDOM_PAN TRANSPOSE DETUNE GLIDE GLIDE_TIME;
    synth: OSC1_ON OSC1_KIND OSC1_SHAPE SHAPE_SOURCE SHAPE_AMOUNT OSC1_OCTAVE OSC2_ON OSC2_KIND OSC2_DETUNE
        OSC2_OCTAVE NOISE_ON OSC1_GAIN OSC2_GAIN NOISE_GAIN OSC1_FILTER OSC2_FILTER NOISE_FILTER RETRIG SLOPE FREQ RES
        KEY FREQ_SOURCE1 FREQ_AMOUNT1 FREQ_SOURCE2 FREQ_AMOUNT2 HIGH_PASS ATTACK DECAY SUSTAIN RELEASE CYCLE ATTACK2
        DECAY2 SUSTAIN2 RELEASE2 TILT HOLD CYCLE_MODE CYCLE_RATE CYCLE_RATIO CYCLE_TIME CYCLE_DIVISION LFO_SHAPE LFO_MODE
        LFO_RATE LFO_RATIO LFO_TIME LFO_DIVISION LFO_RETRIG LFO_AMOUNT SOURCE1 TARGET1 AMOUNT1 SOURCE2 TARGET2 AMOUNT2
        SOURCE3 TARGET3 AMOUNT3 PITCH_SOURCE1 PITCH_AMOUNT1 PITCH_SOURCE2 PITCH_AMOUNT2 VOICE_MODE VOICES THICKNESS
        SPREAD STRENGTH DRIFT LEGATO GLIDE TRANSPOSE VEL_VOLUME BEND NOTE_BEND VOLUME;
}

/// Ways to play a sound.
pub const CLASSIC: usize = 0;
pub const ONE_SHOT: usize = 1;
pub const SLICING: usize = 2;

/// Ways to cut it.
pub const BY_TRANSIENT: usize = 0;
pub const BY_BEAT: usize = 1;
pub const BY_REGION: usize = 2;
pub const BY_HAND: usize = 3;

/// Key of the first slice: C1.
pub const FIRST_SLICE: u8 = 36;
/// Key that plays a sound as it was recorded: C3.
pub const ROOT: u8 = 60;
/// More than this and the keys run out.
pub const MAX_SLICES: usize = 128 - FIRST_SLICE as usize;
/// Of those found by themselves (manual).
pub const MAX_FOUND: usize = 64;

pub const VOICES: &[&str] = &["1", "2", "3", "4", "5", "6", "7", "8", "10", "12", "14", "16", "20", "24", "32"];
pub const SYNTH_VOICES: &[&str] = &["4", "8", "12", "16", "24", "32"];

/// The sound of a sampler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub asset: AssetId,
    /// The region it plays, in frames of the file.
    pub from: i64,
    pub to: i64,
    /// Cuts made by hand, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<i64>,
    /// Found cuts taken away.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<i64>,
}

impl Sample {
    pub fn new(asset: AssetId, frames: i64) -> Sample {
        Sample { asset, from: 0, to: frames, cuts: Vec::new(), dropped: Vec::new() }
    }
}

const fn time(name: &'static str, min: f64, max: f64, default: f64) -> Spec {
    Spec::new(name, Scale::Power { min, max, power: 4.0 }, Unit::Ms, default)
}

const fn percent(name: &'static str, default: f64) -> Spec {
    linear(name, 0.0, 100.0, Unit::Percent, default)
}

const fn both_ways(name: &'static str) -> Spec {
    linear(name, -100.0, 100.0, Unit::Percent, 0.0)
}

const fn semitones(name: &'static str, reach: f64) -> Spec {
    linear(name, -reach, reach, Unit::Semitones, 0.0)
}

const fn level(name: &'static str, max: f64, default: f64) -> Spec {
    Spec::new(name, Scale::Level { max }, Unit::Db, default)
}

pub const SAMPLER_WAVES: &[&str] = &["Sine", "Triangle", "Saw Up", "Saw Down", "Square", "Random S&H"];

pub const SAMPLER: &[Spec] = &[
    choice("Mode", &["Classic", "One-Shot", "Slicing"], 0),
    percent("Start", 0.0),
    percent("Length", 100.0),
    switch("Loop", false),
    percent("Loop Length", 100.0),
    percent("Loop Fade", 0.0),
    switch("Snap", true),
    level("Gain", 24.0, 0.0),
    choice("Voices", VOICES, 7),
    switch("Retrig", false),
    choice("Trigger Mode", &["Trigger", "Gate"], 0),
    time("Fade In", 0.0, 2_000.0, 0.0),
    time("Fade Out", 0.0, 2_000.0, 0.0),
    choice("Slice By", &["Transient", "Beat", "Region", "Manual"], 0).fixed(),
    percent("Sensitivity", 100.0).fixed(),
    choice("Division", DIVISIONS, 12).fixed(),
    Spec::new("Regions", Scale::Whole { min: 2.0, max: 64.0 }, Unit::None, 8.0).fixed(),
    choice("Playback", &["Mono", "Poly", "Thru"], 0),
    switch("Filter", false),
    choice("Filter Type", &["Low-Pass", "High-Pass", "Band-Pass", "Notch", "Morph"], 0),
    choice("Slope", &["12 dB", "24 dB"], 0),
    log("Frequency", 20.0, 20_000.0, Unit::Hz, 20_000.0),
    percent("Resonance", 0.0),
    percent("Morph", 0.0),
    linear("Drive", 0.0, 24.0, Unit::Db, 0.0),
    both_ways("Freq < Velocity"),
    percent("Freq < Key", 0.0),
    semitones("Freq < Envelope", 96.0),
    semitones("Freq < LFO", 48.0),
    time("Attack", 0.0, 20_000.0, 0.0),
    time("Decay", 1.0, 60_000.0, 600.0),
    level("Sustain", 0.0, 0.0),
    time("Release", 1.0, 60_000.0, 50.0),
    choice("Envelope Loop", &["None", "Loop", "Beat", "Sync", "Trigger"], 0),
    time("Envelope Time", 1.0, 60_000.0, 100.0),
    choice("Envelope Rate", DIVISIONS, 12),
    time("Filter Attack", 0.0, 20_000.0, 1.0),
    time("Filter Decay", 1.0, 60_000.0, 600.0),
    percent("Filter Sustain", 0.0),
    time("Filter Release", 1.0, 60_000.0, 50.0),
    semitones("Pitch Envelope", 48.0),
    time("Pitch Attack", 0.0, 20_000.0, 0.0),
    time("Pitch Decay", 1.0, 60_000.0, 600.0),
    percent("Pitch Sustain", 0.0),
    time("Pitch Release", 1.0, 60_000.0, 50.0),
    switch("LFO", false),
    choice("LFO Shape", SAMPLER_WAVES, 0),
    switch("LFO Sync", false),
    log("LFO Rate", 0.01, 30.0, Unit::Hz, 1.0),
    choice("LFO Division", DIVISIONS, 9),
    time("LFO Attack", 0.0, 20_000.0, 0.0),
    switch("LFO Retrig", true),
    linear("LFO Offset", 0.0, 360.0, Unit::Degrees, 0.0),
    percent("LFO < Key", 0.0),
    percent("Volume < LFO", 0.0),
    linear("Pitch < LFO", 0.0, 24.0, Unit::Semitones, 0.0),
    percent("Pan < LFO", 0.0),
    linear("Pan", -50.0, 50.0, Unit::Pan, 0.0),
    percent("Spread", 0.0),
    level("Volume", 24.0, 0.0),
    percent("Volume < Velocity", 35.0),
    percent("Pan < Random", 0.0),
    Spec::new("Transpose", Scale::Whole { min: -48.0, max: 48.0 }, Unit::Semitones, 0.0),
    linear("Detune", -50.0, 50.0, Unit::Cents, 0.0),
    choice("Glide Mode", &["Off", "Glide", "Portamento"], 0),
    time("Glide Time", 1.0, 10_000.0, 50.0),
];

/// Waves of the first oscillator; the second has those of [`SECOND`].
pub const FIRST: &[&str] = &["Sine", "Triangle", "Shark Tooth", "Saturated", "Saw", "Pulse", "Rectangle"];
pub const SECOND: &[&str] = &["Sine", "Triangle", "Saturated", "Saw", "Rectangle"];

pub const SOURCES: &[&str] = &["Env 1", "Env 2", "LFO", "Key", "Velocity", "Modwheel", "Pressure", "Slide"];
pub const TARGETS: &[&str] = &[
    "None",
    "Osc 1 Gain",
    "Osc 1 Shape",
    "Osc 2 Gain",
    "Osc 2 Detune",
    "Noise Gain",
    "LP Frequency",
    "LP Resonance",
    "HP Frequency",
    "LFO Rate",
    "Cycle Rate",
    "Volume",
];

pub const SYNTH_WAVES: &[&str] =
    &["Sine", "Triangle", "Saw Up", "Saw Down", "Square", "Random S&H", "Wander", "Linear Env", "Exponential Env"];

const RATES: &[&str] = &["Rate", "Ratio", "Time", "Sync"];

const fn octave(name: &'static str, default: f64) -> Spec {
    Spec::new(name, Scale::Whole { min: -3.0, max: 3.0 }, Unit::None, default)
}

pub const SYNTH: &[Spec] = &[
    switch("Osc 1", true),
    choice("Osc 1 Wave", FIRST, 4),
    percent("Osc 1 Shape", 0.0),
    choice("Shape Source", SOURCES, 2),
    both_ways("Shape Amount"),
    octave("Osc 1 Octave", 0.0),
    switch("Osc 2", true),
    choice("Osc 2 Wave", SECOND, 3),
    linear("Osc 2 Detune", -12.0, 12.0, Unit::Semitones, 0.0),
    octave("Osc 2 Octave", -1.0),
    switch("Noise", false),
    level("Osc 1 Gain", 6.0, -6.0),
    level("Osc 2 Gain", 6.0, -6.0),
    level("Noise Gain", 6.0, -6.0),
    switch("Osc 1 to Filter", true),
    switch("Osc 2 to Filter", true),
    switch("Noise to Filter", true),
    switch("Osc Retrig", false),
    choice("Low-Pass Type", &["I", "II"], 0),
    log("LP Frequency", 20.0, 20_000.0, Unit::Hz, 20_000.0),
    percent("LP Resonance", 0.0),
    linear("LP < Key", 0.0, 1.0, Unit::None, 0.0),
    choice("LP Source 1", SOURCES, 1),
    both_ways("LP Amount 1"),
    choice("LP Source 2", SOURCES, 2),
    both_ways("LP Amount 2"),
    log("HP Frequency", 10.0, 20_000.0, Unit::Hz, 10.0),
    time("Attack", 0.0, 60_000.0, 1.0),
    time("Decay", 1.0, 60_000.0, 600.0),
    percent("Sustain", 70.0),
    time("Release", 1.0, 60_000.0, 600.0),
    switch("Cycling", false),
    time("Env 2 Attack", 0.0, 60_000.0, 1.0),
    time("Env 2 Decay", 1.0, 60_000.0, 600.0),
    percent("Env 2 Sustain", 20.0),
    time("Env 2 Release", 1.0, 60_000.0, 600.0),
    percent("Cycle Tilt", 50.0),
    percent("Cycle Hold", 0.0),
    choice("Cycle Mode", RATES, 0),
    log("Cycle Rate", 0.05, 200.0, Unit::Hz, 1.0),
    log("Cycle Ratio", 0.25, 16.0, Unit::None, 1.0),
    log("Cycle Time", 5.0, 20_000.0, Unit::Ms, 1_000.0),
    choice("Cycle Division", DIVISIONS, 9),
    choice("LFO Shape", SYNTH_WAVES, 0),
    choice("LFO Mode", RATES, 0),
    log("LFO Rate", 0.05, 200.0, Unit::Hz, 1.0),
    log("LFO Ratio", 0.25, 16.0, Unit::None, 1.0),
    log("LFO Time", 5.0, 20_000.0, Unit::Ms, 1_000.0),
    choice("LFO Division", DIVISIONS, 9),
    switch("LFO Retrig", false),
    percent("LFO Amount", 100.0),
    choice("Mod 1 Source", SOURCES, 4),
    choice("Mod 1 Target", TARGETS, 0),
    both_ways("Mod 1 Amount"),
    choice("Mod 2 Source", SOURCES, 5),
    choice("Mod 2 Target", TARGETS, 0),
    both_ways("Mod 2 Amount"),
    choice("Mod 3 Source", SOURCES, 6),
    choice("Mod 3 Target", TARGETS, 0),
    both_ways("Mod 3 Amount"),
    choice("Pitch Source 1", SOURCES, 1),
    both_ways("Pitch Amount 1"),
    choice("Pitch Source 2", SOURCES, 2),
    both_ways("Pitch Amount 2"),
    choice("Voice Mode", &["Poly", "Mono", "Stereo", "Unison"], 0),
    choice("Voices", SYNTH_VOICES, 1),
    percent("Mono Thickness", 0.0),
    percent("Stereo Spread", 50.0),
    percent("Unison Strength", 25.0),
    percent("Drift", 7.0),
    switch("Legato", false),
    time("Glide", 0.0, 10_000.0, 0.0),
    Spec::new("Transpose", Scale::Whole { min: -48.0, max: 48.0 }, Unit::Semitones, 0.0),
    percent("Volume < Velocity", 50.0),
    Spec::new("Bend Range", Scale::Whole { min: 0.0, max: 12.0 }, Unit::Semitones, 2.0),
    switch("Note Bend", true),
    level("Volume", 6.0, -6.0),
];
