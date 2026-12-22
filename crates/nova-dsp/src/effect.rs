//! What the audio effects of Nova have in common: controls set at a slow rate, and values that
//! glide from one to the next.

/// Samples between two settings of the controls.
pub const STEP: usize = 32;

/// Where the song is, for the first sample that is processed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Context<'a> {
    pub rate: f64,
    /// What another track sends to the effect.
    pub side: Option<[&'a [f32]; 2]>,
    pub playing: bool,
    /// In quarter notes.
    pub position: f64,
    pub bpm: f64,
}

pub trait Effect: Send + Sync + std::fmt::Debug {
    /// Sets the controls, in their own units: those of `nova_core::native`. Called before the
    /// first sample, then every [`STEP`] samples if something moved.
    fn set(&mut self, v: &[f64], cx: &Context<'_>);

    /// At most [`STEP`] samples; a step may come in several parts. Allocates nothing.
    fn run(&mut self, io: [&mut [f32]; 2], cx: &Context<'_>);

    /// Whether the effect takes this jump of a control without a click by itself. The others
    /// are hidden by a very short fade.
    fn glides(&self, _param: usize) -> bool {
        false
    }

    /// What the interface shows of it: gain reductions in dB, for example.
    fn shows(&self) -> [f32; 4] {
        [0.0; 4]
    }
}

/// A value that goes to its target in a straight line over a step.
#[derive(Debug, Clone, Copy, Default)]
pub struct Glide {
    now: f64,
    target: f64,
    by: f64,
    left: u32,
    set: bool,
}

impl Glide {
    pub fn aim(&mut self, v: f64) {
        if !self.set {
            *self = Glide { now: v, target: v, set: true, ..*self };
        } else if v != self.target {
            self.target = v;
            self.left = STEP as u32;
            self.by = (v - self.now) / STEP as f64;
        }
    }

    #[inline]
    pub fn step(&mut self) -> f64 {
        if self.left > 0 {
            self.left -= 1;
            self.now = if self.left == 0 { self.target } else { self.now + self.by };
        }
        self.now
    }

    pub fn value(&self) -> f64 {
        self.target
    }
}

/// Gain of a level in dB; silence below any that is shown.
pub fn gain(db: f64) -> f64 {
    if db == f64::NEG_INFINITY { 0.0 } else { 10f64.powf(db / 20.0) }
}

pub fn decibels(gain: f64) -> f64 {
    20.0 * gain.max(1e-12).log10()
}
