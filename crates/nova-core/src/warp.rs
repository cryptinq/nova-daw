//! Warp: which frame of the file sounds at which musical time (`docs/architecture.md`,
//! « Lecture audio et warp »).

use serde::{Deserialize, Serialize};

use crate::time::{PPQ, Ticks};

pub const MIN_CLIP_BPM: f64 = 5.0;
pub const MAX_CLIP_BPM: f64 = 999.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpMarker {
    pub frame: i64,
    /// Clip time: where the frame falls in the clip's own beats.
    pub at: Ticks,
}

/// At least two markers, strictly increasing in frame and time. Linear between markers; the
/// first and last segments go on beyond them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpMap {
    markers: Vec<WarpMarker>,
}

impl WarpMap {
    /// `None` unless there are two markers or more, strictly increasing.
    pub fn new(markers: Vec<WarpMarker>) -> Option<WarpMap> {
        let ok = markers.len() >= 2 && markers.windows(2).all(|w| w[0].frame < w[1].frame && w[0].at < w[1].at);
        ok.then_some(WarpMap { markers })
    }

    /// A file at one tempo, its first frame at clip time zero.
    pub fn constant(frames: i64, rate: u32, bpm: f64) -> WarpMap {
        let frames = frames.max(1);
        let quarters = frames as f64 / rate.max(1) as f64 * bpm.clamp(MIN_CLIP_BPM, MAX_CLIP_BPM) / 60.0;
        let end = Ticks(((quarters * PPQ as f64).round() as i64).max(1));
        WarpMap { markers: vec![WarpMarker { frame: 0, at: Ticks::ZERO }, WarpMarker { frame: frames, at: end }] }
    }

    pub fn markers(&self) -> &[WarpMarker] {
        &self.markers
    }

    /// The segment whose line is used for a value; `before(m)` tells whether a marker lies at
    /// or before it.
    fn segment(&self, before: impl Fn(&WarpMarker) -> bool) -> (WarpMarker, WarpMarker) {
        let i = self.markers.partition_point(before).clamp(1, self.markers.len() - 1);
        (self.markers[i - 1], self.markers[i])
    }

    pub fn frame_at(&self, t: Ticks) -> f64 {
        let (a, b) = self.segment(|m| m.at <= t);
        a.frame as f64 + (t - a.at).0 as f64 * (b.frame - a.frame) as f64 / (b.at - a.at).0 as f64
    }

    /// Clip time of a frame, in fractional ticks.
    fn time(&self, frame: f64) -> f64 {
        let (a, b) = self.segment(|m| m.frame as f64 <= frame);
        a.at.0 as f64 + (frame - a.frame as f64) * (b.at - a.at).0 as f64 / (b.frame - a.frame) as f64
    }

    /// Clip time of a frame, to the nearest tick.
    pub fn time_at(&self, frame: f64) -> Ticks {
        Ticks(self.time(frame).round() as i64)
    }

    /// First tick at or after the frame, and last tick at or before it.
    pub fn time_ceil(&self, frame: f64) -> Ticks {
        Ticks(self.time(frame).ceil() as i64)
    }

    pub fn time_floor(&self, frame: f64) -> Ticks {
        Ticks(self.time(frame).floor() as i64)
    }

    /// Average tempo between the first and last markers.
    pub fn bpm(&self, rate: u32) -> f64 {
        let (a, b) = (self.markers[0], self.markers[self.markers.len() - 1]);
        (b.at - a.at).as_quarters() * 60.0 * rate as f64 / (b.frame - a.frame) as f64
    }

    /// The same map played as if the file had another average tempo; the first marker stays.
    pub fn with_bpm(&self, rate: u32, bpm: f64) -> WarpMap {
        let k = bpm.clamp(MIN_CLIP_BPM, MAX_CLIP_BPM) / self.bpm(rate);
        let first = self.markers[0].at;
        let scale = |m: &WarpMarker| WarpMarker {
            frame: m.frame,
            at: first + Ticks(((m.at - first).0 as f64 * k).round() as i64),
        };
        WarpMap::new(self.markers.iter().map(scale).collect()).unwrap_or_else(|| self.clone())
    }

    /// The map for a file that starts `frames` later.
    pub fn cropped(&self, frames: i64) -> WarpMap {
        WarpMap { markers: self.markers.iter().map(|m| WarpMarker { frame: m.frame - frames, at: m.at }).collect() }
    }

    /// The map for the file played backwards: frame `f` becomes `frames - f`, time `t`
    /// becomes `sum - t`.
    pub fn reversed(&self, frames: i64, sum: Ticks) -> WarpMap {
        let flip = |m: &WarpMarker| WarpMarker { frame: frames - m.frame, at: sum - m.at };
        WarpMap { markers: self.markers.iter().rev().map(flip).collect() }
    }

    /// The map for the same audio at another sample rate.
    pub fn resampled(&self, from: u32, to: u32) -> Option<WarpMap> {
        let scale =
            |m: &WarpMarker| WarpMarker { frame: (m.frame as f64 * to as f64 / from as f64).round() as i64, at: m.at };
        WarpMap::new(self.markers.iter().map(scale).collect())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WarpMode {
    /// Pitch follows speed, like a turntable.
    RePitch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warp {
    pub map: WarpMap,
    pub mode: WarpMode,
    /// Clip time at the start of the placement.
    pub start: Ticks,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(frame: i64, q: i64) -> WarpMarker {
        WarpMarker { frame, at: Ticks::quarters(q) }
    }

    #[test]
    fn segments_are_linear_and_extended() {
        let w = WarpMap::new(vec![m(0, 0), m(24_000, 1), m(72_000, 2)]).unwrap();
        assert_eq!(w.frame_at(Ticks(PPQ / 2)), 12_000.0);
        assert_eq!(w.frame_at(Ticks::quarters(3)), 120_000.0);
        assert_eq!(w.frame_at(Ticks::quarters(-1)), -24_000.0);
        for f in [-10_000.0, 0.0, 11_111.0, 24_000.0, 50_000.0, 100_000.0] {
            assert!((w.frame_at(w.time_at(f)) - f).abs() < 0.05, "{f}");
        }
        assert!(WarpMap::new(vec![m(0, 0), m(0, 1)]).is_none());
        assert!(WarpMap::new(vec![m(0, 0)]).is_none());
    }

    #[test]
    fn tempo_scales_the_beats() {
        // Two seconds at 120 BPM: four beats.
        let w = WarpMap::constant(96_000, 48_000, 120.0);
        assert_eq!(w.markers()[1], m(96_000, 4));
        let half = w.with_bpm(48_000, 60.0);
        assert_eq!(half.markers()[1], m(96_000, 2));
        assert!((half.bpm(48_000) - 60.0).abs() < 1e-9);
    }
}
