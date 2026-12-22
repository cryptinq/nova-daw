//! The document: song-wide settings, tracks and the files they use.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::arrangement::{Asset, AssetId, Track, TrackId};
use crate::time::{Meter, TempoMap, Ticks};

/// A half-open musical range `[start, start + len)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickRange {
    pub start: Ticks,
    pub len: Ticks,
}

impl TickRange {
    pub fn new(a: Ticks, b: Ticks) -> TickRange {
        TickRange { start: a.min(b), len: Ticks((b.0 - a.0).abs()) }
    }

    pub fn end(self) -> Ticks {
        self.start + self.len
    }

    pub fn is_empty(self) -> bool {
        self.len.0 <= 0
    }

    /// Overlap of two ranges, if not empty.
    pub fn intersect(self, o: TickRange) -> Option<TickRange> {
        let a = self.start.max(o.start);
        let b = self.end().min(o.end());
        (a < b).then(|| TickRange { start: a, len: b - a })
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
    /// Tracks in display order.
    #[serde(default)]
    pub tracks: Vec<Arc<Track>>,
    #[serde(default)]
    pub assets: BTreeMap<AssetId, Asset>,
    /// Next free id for tracks, placements and assets.
    #[serde(default)]
    pub next_id: u64,
}

impl Project {
    pub fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn track(&self, id: TrackId) -> Option<&Arc<Track>> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_index(&self, id: TrackId) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// End of the last clip: the song's length.
    pub fn content_end(&self) -> Ticks {
        self.tracks.iter().filter_map(|t| t.clips.last().map(|c| c.end())).max().unwrap_or(Ticks::ZERO)
    }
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
            tracks: Vec::new(),
            assets: BTreeMap::new(),
            next_id: 0,
        }
    }
}
