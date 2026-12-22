//! Envelopes of the instruments. Every stage lasts a finite time, and starts from wherever the
//! value is: nothing jumps.

/// Times in seconds, the level from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Times {
    pub attack: f64,
    pub decay: f64,
    pub sustain: f64,
    pub release: f64,
}

impl Times {
    /// From milliseconds.
    pub fn new([attack, decay, release]: [f64; 3], sustain: f64) -> Times {
        Times { attack: attack / 1e3, decay: decay / 1e3, sustain, release: release / 1e3 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Off,
    Attack,
    Decay,
    Sustain,
    /// On its way back to the start, to begin again.
    Return,
    Release,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Envelope {
    pub stage: Stage,
    /// Share of the stage that is done, and the value at its start.
    at: f64,
    from: f64,
    pub value: f64,
    /// The level to hold, on its way to what is asked: half of the way, then the other half.
    level: Option<[f64; 2]>,
}

/// Rate at which a held level follows its control, per sample.
const FOLLOW: f64 = 0.005;

impl Envelope {
    fn enter(&mut self, stage: Stage) {
        *self = Envelope { stage, at: 0.0, from: self.value, value: self.value, level: self.level };
    }

    /// From where it is.
    pub fn start(&mut self) {
        self.enter(Stage::Attack);
    }

    pub fn release(&mut self) {
        if !matches!(self.stage, Stage::Off | Stage::Release) {
            self.enter(Stage::Release);
        }
    }

    pub fn back(&mut self) {
        self.enter(Stage::Return);
    }

    pub fn is_off(&self) -> bool {
        self.stage == Stage::Off
    }

    /// The value after `n` more samples. `back`: how long a return takes.
    #[inline]
    pub fn step(&mut self, n: f64, t: &Times, back: f64, rate: f64) -> f64 {
        let [mut half, mut level] = self.level.unwrap_or([t.sustain; 2]);
        half += (t.sustain - half) * (FOLLOW * n).min(1.0);
        level += (half - level) * (FOLLOW * n).min(1.0);
        self.level = Some([half, level]);
        let seconds = match self.stage {
            Stage::Off => return self.value,
            Stage::Sustain => {
                self.value = level;
                return self.value;
            }
            Stage::Attack => t.attack,
            Stage::Decay => t.decay,
            Stage::Return => back,
            Stage::Release => t.release,
        };
        self.at += n / (seconds * rate).max(1.0);
        let over = self.at >= 1.0;
        let left = (1.0 - self.at).max(0.0);
        // Quick at first, then slower and slower.
        let bent = (left * left) * (left * left);
        let (to, left, next) = match self.stage {
            Stage::Attack => (1.0, left, Stage::Decay),
            Stage::Decay => (level, bent, Stage::Sustain),
            Stage::Return => (0.0, bent, Stage::Attack),
            _ => (0.0, bent, Stage::Off),
        };
        self.value = to + (self.from - to) * left;
        if over {
            self.value = to;
            self.enter(next);
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_last_what_they_say() {
        let t = Times { attack: 0.01, decay: 0.1, sustain: 0.5, release: 0.05 };
        let mut e = Envelope::default();
        e.start();
        let run = |e: &mut Envelope, n: usize| (0..n).map(|_| e.step(1.0, &t, 0.1, 48_000.0)).last().unwrap();
        assert!((run(&mut e, 240) - 0.5).abs() < 0.01);
        assert!(run(&mut e, 241) > 0.99 && e.stage != Stage::Attack);
        assert!((run(&mut e, 4_801) - 0.5).abs() < 1e-3 && e.stage == Stage::Sustain);
        e.release();
        assert!(run(&mut e, 2_399) > 0.0);
        assert!(run(&mut e, 2) == 0.0 && e.is_off());
    }
}
