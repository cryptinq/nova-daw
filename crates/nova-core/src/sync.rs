//! MIDI clock: what it says, and how to follow it.

use std::collections::VecDeque;

use crate::time::{PPQ, Ticks};

/// Clocks in a quarter note.
pub const CLOCKS: i64 = 24;
/// Clocks the tempo is measured over: two beats.
const WINDOW: usize = 48;
/// Fewer say too little.
const ENOUGH: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sync {
    Clock,
    Start,
    Continue,
    Stop,
    /// Song position, in sixteenths.
    Position(u16),
}

impl Sync {
    pub fn parse(bytes: &[u8]) -> Option<Sync> {
        Some(match *bytes {
            [0xF8] => Sync::Clock,
            [0xFA] => Sync::Start,
            [0xFB] => Sync::Continue,
            [0xFC] => Sync::Stop,
            [0xF2, low, high] => Sync::Position(u16::from(high & 0x7F) << 7 | u16::from(low & 0x7F)),
            _ => return None,
        })
    }

    /// The bytes to send, and how many.
    pub fn bytes(self) -> ([u8; 3], usize) {
        match self {
            Sync::Clock => ([0xF8, 0, 0], 1),
            Sync::Start => ([0xFA, 0, 0], 1),
            Sync::Continue => ([0xFB, 0, 0], 1),
            Sync::Stop => ([0xFC, 0, 0], 1),
            Sync::Position(p) => ([0xF2, (p & 0x7F) as u8, (p >> 7 & 0x7F) as u8], 3),
        }
    }
}

/// What the transport has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Play(Ticks),
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Stopped,
    /// The next clock is the first of the song.
    Waiting,
    /// Clocks since the start.
    Running(i64),
}

/// Follows a clock: its tempo, and the place it is at. Times are in seconds.
#[derive(Debug, Clone, Default)]
pub struct Follower {
    times: VecDeque<f64>,
    from: Ticks,
    state: State,
}

impl Follower {
    pub fn take(&mut self, at: f64, s: Sync) -> Option<Move> {
        match s {
            Sync::Start => (self.from, self.state) = (Ticks::ZERO, State::Waiting),
            Sync::Continue => {
                if let State::Running(n) = self.state {
                    self.from = self.from + Ticks((n + 1) * PPQ / CLOCKS);
                }
                self.state = State::Waiting;
            }
            Sync::Position(p) => {
                self.from = Ticks(i64::from(p) * PPQ / 4);
                if self.state != State::Stopped {
                    self.state = State::Waiting;
                }
            }
            Sync::Stop => {
                if let State::Running(n) = self.state {
                    self.from = self.from + Ticks((n + 1) * PPQ / CLOCKS);
                }
                let was = std::mem::take(&mut self.state);
                return (was != State::Stopped).then_some(Move::Stop);
            }
            Sync::Clock => {
                self.time(at);
                match &mut self.state {
                    State::Stopped => {}
                    State::Running(n) => *n += 1,
                    State::Waiting => {
                        self.state = State::Running(0);
                        return Some(Move::Play(self.from));
                    }
                }
            }
        }
        None
    }

    fn time(&mut self, at: f64) {
        if let Some((_, period)) = self.fit() {
            let next = self.predict(self.times.len() as f64);
            // Another tempo, or clocks that are missing.
            if (at - next).abs() > 0.25 * period {
                let gap = self.times.back().is_some_and(|l| at - l > 2.5 * period);
                let keep = if gap { 0 } else { 2 };
                self.times.drain(..self.times.len() - keep);
            }
        }
        if self.times.len() == WINDOW {
            self.times.pop_front();
        }
        self.times.push_back(at);
    }

    /// The line through the times: that of the first clock kept, and the time between two.
    fn fit(&self) -> Option<(f64, f64)> {
        let n = self.times.len();
        if n < ENOUGH {
            return None;
        }
        let first = self.times[0];
        let middle = (n - 1) as f64 / 2.0;
        let mean = self.times.iter().map(|t| t - first).sum::<f64>() / n as f64;
        let top: f64 = self.times.iter().enumerate().map(|(i, t)| (i as f64 - middle) * (t - first - mean)).sum();
        let bottom: f64 = (0..n).map(|i| (i as f64 - middle).powi(2)).sum();
        let period = top / bottom;
        (period > 0.0).then_some((first + mean - middle * period, period))
    }

    fn predict(&self, k: f64) -> f64 {
        self.fit().map_or(0.0, |(first, period)| first + k * period)
    }

    pub fn bpm(&self) -> Option<f64> {
        self.fit().map(|(_, period)| 60.0 / (period * CLOCKS as f64))
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    /// Where the song is at this time.
    pub fn position(&self, at: f64) -> Option<Ticks> {
        let State::Running(n) = self.state else { return None };
        let (first, period) = self.fit()?;
        let k = n as f64 + (at - first) / period - (self.times.len() - 1) as f64;
        Some(self.from + Ticks((k * PPQ as f64 / CLOCKS as f64).round() as i64))
    }

    /// Time of the last clock.
    pub fn last(&self) -> Option<f64> {
        self.times.back().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_with_jitter_is_followed() {
        let mut f = Follower::default();
        let mut seed = 7u32;
        let mut jitter = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            f64::from(seed >> 16 & 0x7FFF) / 32_768.0 * 0.002 - 0.001
        };
        assert_eq!(f.take(0.0, Sync::Position(8)), None);
        assert_eq!(f.take(0.0, Sync::Continue), None);
        let step = |bpm: f64| 60.0 / bpm / 24.0;
        assert_eq!(f.take(1.0 + jitter(), Sync::Clock), Some(Move::Play(Ticks::quarters(2))));
        for k in 1..240 {
            assert_eq!(f.take(1.0 + f64::from(k) * step(128.0) + jitter(), Sync::Clock), None);
        }
        let end = 1.0 + 239.0 * step(128.0);
        assert!((f.bpm().unwrap() - 128.0).abs() < 0.1, "{:?}", f.bpm());
        let place = f.position(end).unwrap().as_quarters();
        assert!((place - 2.0 - 239.0 / 24.0).abs() < 0.002, "{place}");
        // Another tempo.
        for k in 1..60 {
            f.take(end + f64::from(k) * step(90.0) + jitter(), Sync::Clock);
        }
        assert!((f.bpm().unwrap() - 90.0).abs() < 0.1, "{:?}", f.bpm());
        assert_eq!(f.take(99.0, Sync::Stop), Some(Move::Stop));
        assert_eq!((f.take(99.0, Sync::Stop), f.position(99.0)), (None, None));
        // It goes on where it stopped.
        f.take(99.1, Sync::Continue);
        assert_eq!(f.take(99.2, Sync::Clock), Some(Move::Play(Ticks::quarters(2) + Ticks(299 * PPQ / 24))));
    }

    #[test]
    fn messages_are_read_as_they_are_written() {
        for s in [Sync::Clock, Sync::Start, Sync::Continue, Sync::Stop, Sync::Position(300)] {
            let (bytes, n) = s.bytes();
            assert_eq!(Sync::parse(&bytes[..n]), Some(s));
        }
        assert_eq!(Sync::parse(&[0x90, 60, 1]), None);
    }
}
