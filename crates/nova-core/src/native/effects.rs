//! Parameters of the audio effects. The order of a table is that of the file format: new ones
//! go at the end.

use super::{Scale, Spec, Unit, choice, linear, log, switch};

ids! {
    utility: GAIN BALANCE MODE WIDTH MONO BASS_MONO BASS_FREQ BASS_LISTEN PHASE_L PHASE_R MUTE DC MID_SIDE BY_MID_SIDE;
    compressor: THRESHOLD RATIO ATTACK RELEASE AUTO KNEE OUTPUT MAKEUP MIX LOOKAHEAD MODE ENVELOPE LISTEN
        SIDE_EQ SIDE_TYPE SIDE_FREQ SIDE_Q SIDE_GAIN;
    filter: KIND SLOPE CIRCUIT FREQ RES MORPH DRIVE LFO_AMOUNT LFO_SHAPE LFO_SYNC LFO_RATE LFO_DIVISION LFO_STEREO
        LFO_PHASE LFO_SPIN LFO_OFFSET ENV_AMOUNT ENV_ATTACK ENV_RELEASE SOFT_CLIP OUTPUT MIX;
    delay: LINK SYNC_L SYNC_R STEPS_L STEPS_R OFFSET_L OFFSET_R TIME_L TIME_R FEEDBACK FREEZE FILTER FREQ WIDTH
        LFO_RATE LFO_SHAPE LFO_TIME LFO_FILTER CHANGE PING_PONG MIX EQUAL_POWER;
    reverb: PREDELAY LOW_CUT LOW_CUT_FREQ HIGH_CUT HIGH_CUT_FREQ SPIN SPIN_AMOUNT SPIN_RATE SHAPE LOW_SHELF
        LOW_FREQ LOW_GAIN HIGH_SHELF HIGH_FREQ HIGH_GAIN DIFFUSION SCALE CHORUS CHORUS_AMOUNT CHORUS_RATE SIZE
        SMOOTH DECAY FREEZE FLAT CUT STEREO DENSITY REFLECT DIFFUSE MIX;
    saturator: DRIVE CURVE THRESHOLD POST_CLIP OUTPUT MIX COLOR LOW HIGH FREQ WIDTH DC OVERSAMPLE WS_DRIVE WS_CURVE
        WS_DEPTH WS_LINEAR WS_DAMP WS_PERIOD;
    limiter: GAIN CEILING MAXIMIZE LINK RELEASE AUTO LOOKAHEAD MODE ROUTING;
}

/// Eight bands for each of two channels, after what is common.
pub mod eq {
    pub const MODE: usize = 0;
    pub const ADAPTIVE: usize = 1;
    pub const SCALE: usize = 2;
    pub const OUTPUT: usize = 3;
    pub const OVERSAMPLE: usize = 4;
    const FIRST: usize = 5;
    /// Of a band.
    pub const ON: usize = 0;
    pub const KIND: usize = 1;
    pub const FREQ: usize = 2;
    pub const GAIN: usize = 3;
    pub const Q: usize = 4;
    pub const BANDS: usize = 8;

    /// The band that is heard alone while its handle is held: 0 for none, then those of A and
    /// of B.
    pub const LISTEN: usize = FIRST + 2 * BANDS * 5;

    /// Id of a parameter of a band; `side` is 1 for the right or the side channel.
    pub const fn band(side: usize, band: usize, what: usize) -> usize {
        FIRST + (side * BANDS + band) * 5 + what
    }

    /// Kinds of bands, in the order of the choice.
    pub const LOW_CUT_48: usize = 0;
    pub const LOW_CUT_12: usize = 1;
    pub const LOW_SHELF: usize = 2;
    pub const BELL: usize = 3;
    pub const NOTCH: usize = 4;
    pub const HIGH_SHELF: usize = 5;
    pub const HIGH_CUT_12: usize = 6;
    pub const HIGH_CUT_48: usize = 7;

    pub const fn has_gain(kind: usize) -> bool {
        matches!(kind, LOW_SHELF | BELL | HIGH_SHELF)
    }
}

pub const UTILITY: &[Spec] = &[
    Spec::new("Gain", Scale::Level { max: 35.0 }, Unit::Db, 0.0),
    linear("Balance", -50.0, 50.0, Unit::Pan, 0.0),
    choice("Channels", &["Left", "Right", "Stereo", "Swap"], 2),
    linear("Width", 0.0, 400.0, Unit::Percent, 100.0),
    switch("Mono", false),
    switch("Bass Mono", false),
    log("Bass Frequency", 50.0, 500.0, Unit::Hz, 120.0),
    switch("Bass Audition", false),
    switch("Phase L", false),
    switch("Phase R", false),
    switch("Mute", false),
    switch("DC", false),
    linear("M/S Balance", -100.0, 100.0, Unit::None, 0.0),
    switch("M/S Mode", false),
];

const BAND_KINDS: &[&str] =
    &["Low Cut 48 dB", "Low Cut 12 dB", "Low Shelf", "Bell", "Notch", "High Shelf", "High Cut 12 dB", "High Cut 48 dB"];

macro_rules! bands {
    ($side:literal: $($n:literal $on:literal $kind:literal $freq:literal)*) => {[$(
        switch(concat!($n, " On ", $side), $on),
        choice(concat!($n, " Type ", $side), BAND_KINDS, $kind),
        log(concat!($n, " Frequency ", $side), 10.0, 22_000.0, Unit::Hz, $freq),
        linear(concat!($n, " Gain ", $side), -15.0, 15.0, Unit::Db, 0.0),
        log(concat!($n, " Q ", $side), 0.1, 18.0, Unit::None, 0.71),
    )*]};
}

const A: [Spec; 40] = bands!("A": 1 true 2 80.0 2 true 3 250.0 3 true 3 1_000.0 4 true 5 8_000.0
    5 false 3 400.0 6 false 3 2_500.0 7 false 3 5_000.0 8 false 3 12_000.0);
const B: [Spec; 40] = bands!("B": 1 true 2 80.0 2 true 3 250.0 3 true 3 1_000.0 4 true 5 8_000.0
    5 false 3 400.0 6 false 3 2_500.0 7 false 3 5_000.0 8 false 3 12_000.0);

const LISTENED: &[&str] = &[
    "Off", "1 A", "2 A", "3 A", "4 A", "5 A", "6 A", "7 A", "8 A", "1 B", "2 B", "3 B", "4 B", "5 B", "6 B", "7 B",
    "8 B",
];

const fn joined() -> [Spec; 86] {
    let mut out = [linear("Output", -12.0, 12.0, Unit::Db, 0.0); 86];
    out[eq::MODE] = choice("Mode", &["Stereo", "L/R", "M/S"], 0);
    out[eq::ADAPTIVE] = switch("Adaptive Q", false);
    out[eq::SCALE] = linear("Scale", -200.0, 200.0, Unit::Percent, 100.0);
    out[eq::OVERSAMPLE] = switch("Oversampling", false).fixed();
    out[eq::LISTEN] = choice("Band Audition", LISTENED, 0).fixed();
    let mut i = 0;
    while i < 40 {
        out[5 + i] = A[i];
        out[45 + i] = B[i];
        i += 1;
    }
    out
}

pub const EQ: &[Spec] = &joined();

pub const COMPRESSOR: &[Spec] = &[
    linear("Threshold", -70.0, 6.0, Unit::Db, -18.0),
    Spec::new("Ratio", Scale::Inverse, Unit::Ratio, 4.0),
    log("Attack", 0.01, 1_000.0, Unit::Ms, 2.0),
    log("Release", 1.0, 3_000.0, Unit::Ms, 50.0),
    switch("Auto Release", false),
    linear("Knee", 0.0, 18.0, Unit::Db, 6.0),
    linear("Output", -36.0, 36.0, Unit::Db, 0.0),
    switch("Makeup", false),
    linear("Dry/Wet", 0.0, 100.0, Unit::Percent, 100.0),
    choice("Lookahead", &["0 ms", "1 ms", "10 ms"], 1).fixed(),
    choice("Detector", &["Peak", "RMS", "Expand"], 0),
    choice("Envelope", &["Lin", "Log"], 1),
    switch("Side-Chain Listen", false),
    switch("Side-Chain EQ", false),
    choice("Side-Chain Filter", &["Low Shelf", "Bell", "High Shelf", "Low-Pass", "Band-Pass", "High-Pass", "Notch"], 5),
    log("Side-Chain Frequency", 20.0, 20_000.0, Unit::Hz, 80.0),
    log("Side-Chain Q", 0.1, 12.0, Unit::None, 0.71),
    linear("Side-Chain Boost", -15.0, 15.0, Unit::Db, 0.0),
];

/// Shapes of the slow oscillators of the effects.
pub const WAVES: &[&str] = &["Sine", "Triangle", "Saw Up", "Saw Down", "Square", "Random S&H", "Wander"];

/// Lengths of a synchronized cycle, and the same in quarter notes.
pub const DIVISIONS: &[&str] = &[
    "8 Bars", "4 Bars", "2 Bars", "1 Bar", "3/4", "1/2", "3/8", "1/3", "5/16", "1/4", "3/16", "1/6", "1/8", "1/12",
    "1/16", "1/24", "1/32", "1/48", "1/64",
];
pub const QUARTERS: [f64; 19] = [
    32.0,
    16.0,
    8.0,
    4.0,
    3.0,
    2.0,
    1.5,
    4.0 / 3.0,
    1.25,
    1.0,
    0.75,
    2.0 / 3.0,
    0.5,
    1.0 / 3.0,
    0.25,
    1.0 / 6.0,
    0.125,
    1.0 / 12.0,
    0.0625,
];

pub const FILTER: &[Spec] = &[
    choice("Type", &["Low-Pass", "High-Pass", "Band-Pass", "Notch", "Morph"], 0),
    choice("Slope", &["12 dB", "24 dB"], 1),
    choice("Circuit", &["Clean", "Saturated"], 0),
    log("Frequency", 20.0, 20_000.0, Unit::Hz, 20_000.0),
    linear("Resonance", 0.0, 100.0, Unit::Percent, 0.0),
    linear("Morph", 0.0, 100.0, Unit::Percent, 0.0),
    linear("Drive", 0.0, 24.0, Unit::Db, 0.0),
    linear("LFO Amount", 0.0, 100.0, Unit::Percent, 0.0),
    choice("LFO Shape", WAVES, 0),
    switch("LFO Sync", false),
    log("LFO Rate", 0.01, 30.0, Unit::Hz, 1.0),
    choice("LFO Division", DIVISIONS, 9),
    choice("LFO Stereo", &["Phase", "Spin"], 0),
    linear("LFO Phase", 0.0, 180.0, Unit::Degrees, 0.0),
    linear("LFO Spin", 0.0, 50.0, Unit::Percent, 0.0),
    linear("LFO Offset", 0.0, 360.0, Unit::Degrees, 0.0),
    linear("Envelope Amount", -100.0, 100.0, Unit::Percent, 0.0),
    log("Envelope Attack", 0.1, 100.0, Unit::Ms, 6.0),
    log("Envelope Release", 1.0, 1_000.0, Unit::Ms, 200.0),
    switch("Soft Clip", false),
    linear("Output", -36.0, 36.0, Unit::Db, 0.0),
    linear("Dry/Wet", 0.0, 100.0, Unit::Percent, 100.0),
];

pub const DELAY: &[Spec] = &[
    switch("Stereo Link", true),
    switch("Sync L", true),
    switch("Sync R", true),
    Spec::new("16ths L", Scale::Whole { min: 1.0, max: 16.0 }, Unit::None, 3.0),
    Spec::new("16ths R", Scale::Whole { min: 1.0, max: 16.0 }, Unit::None, 4.0),
    linear("Offset L", -33.0, 33.0, Unit::Percent, 0.0),
    linear("Offset R", -33.0, 33.0, Unit::Percent, 0.0),
    log("Time L", 1.0, 5_000.0, Unit::Ms, 250.0),
    log("Time R", 1.0, 5_000.0, Unit::Ms, 250.0),
    linear("Feedback", 0.0, 95.0, Unit::Percent, 50.0),
    switch("Freeze", false),
    switch("Filter", true),
    log("Filter Frequency", 50.0, 18_000.0, Unit::Hz, 1_000.0),
    linear("Filter Width", 0.5, 9.0, Unit::Octaves, 8.0),
    log("LFO Rate", 0.01, 40.0, Unit::Hz, 0.5),
    choice("LFO Shape", WAVES, 0),
    linear("LFO to Time", 0.0, 100.0, Unit::Percent, 0.0),
    linear("LFO to Filter", 0.0, 100.0, Unit::Percent, 0.0),
    choice("Time Change", &["Repitch", "Fade", "Jump"], 0),
    switch("Ping Pong", false),
    linear("Dry/Wet", 0.0, 100.0, Unit::Percent, 35.0),
    switch("Equal Power", false),
];

pub const REVERB: &[Spec] = &[
    log("Predelay", 0.5, 250.0, Unit::Ms, 2.5),
    switch("Low Cut", true),
    log("Low Cut Frequency", 20.0, 2_000.0, Unit::Hz, 90.0),
    switch("High Cut", true),
    log("High Cut Frequency", 500.0, 20_000.0, Unit::Hz, 9_000.0),
    switch("Spin", true),
    linear("Spin Amount", 0.0, 100.0, Unit::Percent, 25.0),
    log("Spin Rate", 0.05, 5.0, Unit::Hz, 0.3),
    linear("Shape", 0.0, 100.0, Unit::Percent, 50.0),
    switch("Low Shelf", true),
    log("Low Shelf Frequency", 20.0, 2_000.0, Unit::Hz, 100.0),
    linear("Low Shelf Decay", 20.0, 100.0, Unit::Percent, 75.0),
    switch("High Shelf", true),
    log("High Shelf Frequency", 500.0, 16_000.0, Unit::Hz, 4_500.0),
    linear("High Shelf Decay", 20.0, 100.0, Unit::Percent, 60.0),
    linear("Diffusion", 0.0, 100.0, Unit::Percent, 60.0),
    linear("Diffusion Scale", 5.0, 100.0, Unit::Percent, 40.0),
    switch("Chorus", true),
    linear("Chorus Amount", 0.0, 100.0, Unit::Percent, 10.0),
    log("Chorus Rate", 0.05, 8.0, Unit::Hz, 0.5),
    log("Size", 0.22, 500.0, Unit::None, 100.0),
    choice("Size Smoothing", &["None", "Slow", "Fast"], 2),
    log("Decay", 200.0, 60_000.0, Unit::Ms, 1_200.0),
    switch("Freeze", false),
    switch("Flat", true),
    switch("Cut", true),
    linear("Stereo", 0.0, 120.0, Unit::Degrees, 100.0),
    choice("Density", &["Sparse", "Low", "Mid", "High"], 3),
    linear("Reflect", -30.0, 6.0, Unit::Db, 0.0),
    linear("Diffuse", -30.0, 6.0, Unit::Db, 0.0),
    linear("Dry/Wet", 0.0, 100.0, Unit::Percent, 40.0),
];

pub const SATURATOR: &[Spec] = &[
    linear("Drive", -36.0, 36.0, Unit::Db, 0.0),
    choice(
        "Curve",
        &[
            "Analog Clip",
            "Soft Sine",
            "Bass Shaper",
            "Medium Curve",
            "Hard Curve",
            "Sinoid Fold",
            "Digital Clip",
            "Waveshaper",
        ],
        0,
    ),
    linear("Threshold", -50.0, 0.0, Unit::Db, -10.0),
    choice("Post Clip", &["Off", "Soft Clip", "Hard Clip"], 0),
    linear("Output", -36.0, 0.0, Unit::Db, 0.0),
    linear("Dry/Wet", 0.0, 100.0, Unit::Percent, 100.0),
    switch("Color", false),
    linear("Color Low", -100.0, 100.0, Unit::Percent, 0.0),
    linear("Color High", -100.0, 100.0, Unit::Percent, 0.0),
    log("Color Frequency", 30.0, 18_500.0, Unit::Hz, 1_000.0),
    linear("Color Width", 0.0, 100.0, Unit::Percent, 30.0),
    switch("DC", false),
    switch("Oversampling", true).fixed(),
    linear("Shaper Drive", 0.0, 100.0, Unit::Percent, 100.0),
    linear("Shaper Curve", 0.0, 100.0, Unit::Percent, 5.0),
    linear("Shaper Depth", 0.0, 100.0, Unit::Percent, 0.0),
    linear("Shaper Linear", 0.0, 100.0, Unit::Percent, 50.0),
    linear("Shaper Damp", 0.0, 100.0, Unit::Percent, 0.0),
    linear("Shaper Period", 0.0, 100.0, Unit::Percent, 0.0),
];

pub const LIMITER: &[Spec] = &[
    linear("Input Gain", -36.0, 36.0, Unit::Db, 0.0),
    linear("Ceiling", -24.0, 0.0, Unit::Db, -0.3),
    switch("Maximize", false),
    linear("Link", 0.0, 100.0, Unit::Percent, 100.0),
    log("Release", 0.01, 3_000.0, Unit::Ms, 300.0),
    switch("Auto Release", true),
    choice("Lookahead", &["1.5 ms", "3 ms", "6 ms"], 1).fixed(),
    choice("Mode", &["Standard", "Soft Clip", "True Peak"], 0),
    choice("Routing", &["L/R", "M/S"], 0),
];
