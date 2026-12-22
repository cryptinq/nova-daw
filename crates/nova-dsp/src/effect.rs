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

/// Share of the way made in one sample to be nearly there after `seconds`.
pub fn pole(seconds: f64, rate: f64) -> f64 {
    1.0 - (-1.0 / (seconds * rate).max(1e-9)).exp()
}

/// A line that remembers the last samples of both channels.
#[derive(Debug)]
pub struct Ring {
    buf: [Vec<f32>; 2],
    at: usize,
}

impl Ring {
    /// Can give back what came in up to `len` samples ago. Allocates.
    pub fn new(len: usize) -> Ring {
        // Room for the interpolation.
        let n = (len + 4).next_power_of_two();
        Ring { buf: [vec![0.0; n], vec![0.0; n]], at: 0 }
    }

    #[inline]
    pub fn push(&mut self, x: [f64; 2]) {
        self.at = (self.at + 1) & (self.buf[0].len() - 1);
        self.buf[0][self.at] = x[0] as f32;
        self.buf[1][self.at] = x[1] as f32;
    }

    /// What was pushed `back` samples before the last.
    #[inline]
    pub fn get(&self, back: usize) -> [f64; 2] {
        let i = self.at.wrapping_sub(back) & (self.buf[0].len() - 1);
        [f64::from(self.buf[0][i]), f64::from(self.buf[1][i])]
    }

    /// The same between samples, from 1 up, for one channel: a cubic through four points.
    #[inline]
    pub fn read(&self, c: usize, back: f64) -> f64 {
        let whole = back as usize;
        let t = back - whole as f64;
        let mask = self.buf[c].len() - 1;
        let p = |k: usize| f64::from(self.buf[c][self.at.wrapping_sub(k) & mask]);
        let (a, b, d, e) = (p(whole.wrapping_sub(1)), p(whole), p(whole + 1), p(whole + 2));
        let c1 = 0.5 * (d - a);
        let c2 = a - 2.5 * b + 2.0 * d - 0.5 * e;
        let c3 = 0.5 * (e - a) + 1.5 * (b - d);
        ((c3 * t + c2) * t + c1) * t + b
    }
}

/// What to do when the length of a delay changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Slides, which bends the pitch, and is nearly there after these milliseconds.
    Slide(u32),
    /// Goes from one length to the other through a fade of these milliseconds.
    Fade(u32),
}

/// A reading place in a line whose length can change without a click.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tap {
    now: f64,
    from: f64,
    /// Share of the new place, 1 once there.
    fade: f64,
    /// Samples that a slide covers in one.
    speed: f64,
}

impl Tap {
    /// `place` moves the reading place around the length.
    #[inline]
    pub fn read(
        &mut self,
        ring: &Ring,
        c: usize,
        target: f64,
        place: impl Fn(f64) -> f64,
        how: Change,
        rate: f64,
    ) -> f64 {
        if self.now == 0.0 {
            *self = Tap { now: target, from: target, fade: 1.0, speed: 0.0 };
        }
        let place = |x: f64| place(x).max(2.0);
        match how {
            Change::Slide(ms) => {
                // Never backwards, nor more than two octaves up.
                let want = ((target - self.now) * pole(f64::from(ms) / 1_000.0, rate)).clamp(-3.0, 0.9);
                self.speed += (want - self.speed) * pole(0.005, rate);
                self.now += self.speed;
                if (self.now - target).abs() < 1e-3 && self.speed.abs() < 1e-3 {
                    (self.now, self.speed) = (target, 0.0);
                }
                self.fade = 1.0;
            }
            Change::Fade(ms) => {
                if self.fade >= 1.0 && self.now != target {
                    *self = Tap { now: target, from: self.now, fade: 0.0, speed: 0.0 };
                }
                if self.fade < 1.0 {
                    self.fade = (self.fade + 1_000.0 / (f64::from(ms) * rate)).min(1.0);
                    // Rounded at both ends.
                    let w = self.fade * self.fade * (3.0 - 2.0 * self.fade);
                    let (a, b) = (ring.read(c, place(self.from)), ring.read(c, place(self.now)));
                    return a + (b - a) * w;
                }
            }
        }
        ring.read(c, place(self.now))
    }
}

/// Follows a level: quick to rise or not, slow to fall.
#[inline]
pub fn follow(now: &mut f64, x: f64, up: f64, down: f64) -> f64 {
    *now += (x - *now) * if x > *now { up } else { down };
    *now
}

/// Untouched up to half, then rounded towards 1.
#[inline]
pub fn soft_clip(x: f64) -> f64 {
    let a = x.abs();
    if a <= 0.5 { x } else { (0.5 + 0.5 * ((a - 0.5) * 2.0).tanh()).copysign(x) }
}
