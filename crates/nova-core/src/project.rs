//! The document. Phase 1 holds the song-wide settings; tracks arrive in phase 2.

use serde::{Deserialize, Serialize};

use crate::time::{Meter, TempoMap, Ticks};

/// A half-open musical range `[start, start + len)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickRange {
    pub start: Ticks,
    pub len: Ticks,
}

impl TickRange {
    pub fn end(self) -> Ticks {
        self.start + self.len
    }
}

/// Metronome beat division. `Auto` follows the signature denominator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClickDivision {
    Auto,
    /// One click every `1/n` note: 1, 2, 4, 8 or 16.
    Note(u8),
}

/// Count-in length in bars (`docs/spec/02-transport.md`: none, 1, 2 or 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CountIn {
    None,
    Bars(u8),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metronome {
    pub on: bool,
    pub division: ClickDivision,
    pub count_in: CountIn,
    pub only_while_recording: bool,
}

impl Default for Metronome {
    fn default() -> Self {
        Metronome { on: false, division: ClickDivision::Auto, count_in: CountIn::None, only_while_recording: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub tempo: TempoMap,
    pub meter: Meter,
    pub loop_brace: TickRange,
    pub loop_on: bool,
    pub punch_in: bool,
    pub punch_out: bool,
    pub metronome: Metronome,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            tempo: TempoMap::default(),
            meter: Meter::default(),
            loop_brace: TickRange { start: Ticks::ZERO, len: Ticks::quarters(16) },
            loop_on: false,
            punch_in: false,
            punch_out: false,
            metronome: Metronome::default(),
        }
    }
}
