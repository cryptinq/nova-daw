//! The document: song-wide settings, tracks and the files they use.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::arrangement::{Asset, AssetId, Track, TrackId, TrackKind};
use crate::time::{Meter, TempoMap, Ticks};

/// A half-open musical range `[start, start + len)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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

/// Global quantization: when a jump takes effect, and the slice the scrub area repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Quantization {
    None,
    Bars(u8),
    /// A `1/n` note, or two thirds of it.
    Note {
        n: u8,
        triplet: bool,
    },
}

impl Quantization {
    pub const ALL: [Quantization; 14] = [
        Quantization::None,
        Quantization::Bars(8),
        Quantization::Bars(4),
        Quantization::Bars(2),
        Quantization::Bars(1),
        Quantization::Note { n: 2, triplet: false },
        Quantization::Note { n: 2, triplet: true },
        Quantization::Note { n: 4, triplet: false },
        Quantization::Note { n: 4, triplet: true },
        Quantization::Note { n: 8, triplet: false },
        Quantization::Note { n: 8, triplet: true },
        Quantization::Note { n: 16, triplet: false },
        Quantization::Note { n: 16, triplet: true },
        Quantization::Note { n: 32, triplet: false },
    ];

    /// Boundaries around `t`: the last one at or before it and the first one after it.
    /// `None` without quantization. Notes count from the start of their bar.
    pub fn around(self, meter: &Meter, t: Ticks) -> Option<(Ticks, Ticks)> {
        let t = t.max(Ticks::ZERO);
        let bar = meter.to_bar_beat(t).bar;
        match self {
            Quantization::None => None,
            Quantization::Bars(n) => {
                let n = i64::from(n.max(1));
                let k = (bar - 1).div_euclid(n) * n + 1;
                Some((meter.from_bar_beat(k, 1, 1), meter.from_bar_beat(k + n, 1, 1)))
            }
            Quantization::Note { n, triplet } => {
                let whole = Ticks::quarters(4).0 / i64::from(n.max(1));
                let step = if triplet { whole * 2 / 3 } else { whole };
                let start = meter.from_bar_beat(bar, 1, 1);
                let end = meter.from_bar_beat(bar + 1, 1, 1);
                let a = start.0 + (t - start).0 / step * step;
                Some((Ticks(a), Ticks((a + step).min(end.0))))
            }
        }
    }
}

/// "Record Quantization": a grid, straight, with triplets, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RecordQuantization {
    #[default]
    None,
    Straight(u8),
    Triplet(u8),
    Both(u8),
}

impl RecordQuantization {
    pub const ALL: [RecordQuantization; 9] = {
        use RecordQuantization::*;
        [None, Straight(4), Straight(8), Triplet(8), Both(8), Straight(16), Triplet(16), Both(16), Straight(32)]
    };
}

/// A named position in the song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locator {
    pub id: u64,
    pub at: Ticks,
    pub name: String,
    #[serde(default)]
    pub note: String,
}

/// The Main track; ids given out by [`Project::alloc_id`] start at 1.
pub const MAIN: TrackId = TrackId(0);

fn default_main() -> Arc<Track> {
    Arc::new(Track::new(MAIN, TrackKind::Main, "Main".into(), 0))
}

fn default_tempo_range() -> (f64, f64) {
    (60.0, 200.0)
}

fn default_quantization() -> Quantization {
    Quantization::Bars(1)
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
    /// Twelve at most.
    #[serde(default)]
    pub returns: Vec<Arc<Track>>,
    #[serde(default = "default_main")]
    pub main: Arc<Track>,
    #[serde(default)]
    pub assets: BTreeMap<AssetId, Asset>,
    /// Sorted by position.
    #[serde(default)]
    pub locators: Vec<Locator>,
    /// Where "back to start" goes.
    #[serde(default)]
    pub song_start: Ticks,
    #[serde(default = "default_quantization")]
    pub quantization: Quantization,
    /// Taken by new MIDI clips.
    #[serde(default)]
    pub scale: crate::scale::Scale,
    /// "MIDI Arrangement Overdub": recording adds to the clips instead of replacing them.
    #[serde(default)]
    pub overdub: bool,
    /// Applied to what was just recorded.
    #[serde(default)]
    pub record_quantization: RecordQuantization,
    /// "Lock Envelopes": automation stays in place when clips move.
    #[serde(default)]
    pub lock_envelopes: bool,
    /// Lowest and highest tempo shown in the lane of the tempo.
    #[serde(default = "default_tempo_range")]
    pub tempo_range: (f64, f64),
    /// Controls moved by MIDI and by keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote: Vec<crate::remote::Mapping>,
    /// The groove pool.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grooves: Vec<crate::groove::Groove>,
    /// Scales what grooves do, in percent, up to 130.
    #[serde(default = "full_amount")]
    pub groove_amount: u8,
    /// Next free id for tracks, placements and assets.
    #[serde(default)]
    pub next_id: u64,
}

fn full_amount() -> u8 {
    100
}

impl Project {
    /// Where recording starts and ends, when punched.
    pub fn punch_range(&self) -> (Option<Ticks>, Option<Ticks>) {
        let b = self.loop_brace;
        (self.punch_in.then_some(b.start), self.punch_out.then_some(b.end()))
    }

    /// Files that it plays.
    pub fn used_assets(&self) -> std::collections::BTreeSet<AssetId> {
        let clips = self.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1);
        let sampled = self.all_tracks().flat_map(|t| t.devices()).filter_map(|d| d.native()?.sample.as_ref());
        let frozen = self.tracks.iter().filter_map(|t| Some(t.frozen.as_ref()?.asset));
        clips.filter_map(|c| c.clip.audio()).map(|a| a.0).chain(sampled.map(|s| s.asset)).chain(frozen).collect()
    }

    pub fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn track(&self, id: TrackId) -> Option<&Arc<Track>> {
        self.all_tracks().find(|t| t.id == id)
    }

    /// The track that has this lane, main or not, and the clips of the lane.
    pub fn lane(&self, id: TrackId) -> Option<(&Arc<Track>, &Vec<crate::arrangement::Placement>)> {
        self.tracks.iter().find_map(|t| t.lane(id).map(|c| (t, c)))
    }

    /// Every lane of the tracks, from top to bottom.
    pub fn lane_ids(&self) -> Vec<TrackId> {
        self.tracks.iter().flat_map(|t| t.all_lanes().map(|l| l.0)).collect()
    }

    /// Tracks, then returns, then Main.
    pub fn all_tracks(&self) -> impl Iterator<Item = &Arc<Track>> {
        self.tracks.iter().chain(&self.returns).chain([&self.main])
    }

    pub fn all_tracks_mut(&mut self) -> impl Iterator<Item = &mut Arc<Track>> {
        self.tracks.iter_mut().chain(&mut self.returns).chain([&mut self.main])
    }

    /// Index just past the last track inside the group at `i` (`i + 1` for other tracks).
    pub fn subtree_end(&self, i: usize) -> usize {
        let mut inside = vec![self.tracks[i].id];
        let mut end = i + 1;
        while let Some(t) = self.tracks.get(end).filter(|t| t.parent.is_some_and(|p| inside.contains(&p))) {
            inside.push(t.id);
            end += 1;
        }
        end
    }

    /// Number of groups a track is in.
    pub fn depth(&self, id: TrackId) -> usize {
        let mut n = 0;
        let mut t = self.track(id);
        while let Some(parent) = t.and_then(|t| t.parent) {
            n += 1;
            t = self.track(parent);
        }
        n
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
            returns: Vec::new(),
            main: default_main(),
            assets: BTreeMap::new(),
            locators: Vec::new(),
            song_start: Ticks::ZERO,
            quantization: default_quantization(),
            scale: Default::default(),
            overdub: false,
            record_quantization: RecordQuantization::None,
            lock_envelopes: false,
            remote: Vec::new(),
            grooves: Vec::new(),
            groove_amount: full_amount(),
            tempo_range: default_tempo_range(),
            next_id: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{Signature, SignatureChange};

    #[test]
    fn quantization_boundaries_follow_the_meter() {
        // 4/4, then 3/4 from an incomplete second bar (two beats long).
        let m = Meter {
            changes: vec![SignatureChange { at: Ticks::quarters(6), signature: Signature::new(3, 4).unwrap() }],
        };
        let q = Ticks::quarters;
        let bar = Quantization::Bars(1);
        assert_eq!(bar.around(&m, q(5)), Some((q(4), q(6))));
        assert_eq!(bar.around(&m, q(6)), Some((q(6), q(9))));
        assert_eq!(Quantization::Bars(2).around(&m, q(5)), Some((q(0), q(6))));
        let half = Quantization::Note { n: 2, triplet: false };
        // The last half note of a 3/4 bar is cut by the bar line.
        assert_eq!(half.around(&m, q(8)), Some((q(8), q(9))));
        assert_eq!(Quantization::None.around(&m, q(5)), None);
    }
}
