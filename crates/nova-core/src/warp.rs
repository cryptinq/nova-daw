//! Warp: which frame of the file sounds at which musical time (`docs/architecture.md`,
//! « Lecture audio et warp »).

use serde::{Deserialize, Serialize};

use crate::notes::Window;
use crate::project::TickRange;
use crate::time::{PPQ, Ticks};

pub const MIN_CLIP_BPM: f64 = 5.0;
pub const MAX_CLIP_BPM: f64 = 999.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpMarker {
    pub frame: i64,
    /// Clip time: where the frame falls in the clip's own beats.
    pub at: Ticks,
}

/// Markers are not moved closer than this.
const MIN_APART: Ticks = Ticks(PPQ / 64);
const MIN_FRAMES: i64 = 16;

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
    pub fn time(&self, frame: f64) -> f64 {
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

    /// With a marker on a frame, which keeps its time. `None` when there is one there already.
    pub fn with_marker(&self, frame: i64) -> Option<WarpMap> {
        let at = self.time_at(frame as f64);
        let i = self.markers.partition_point(|m| m.frame < frame);
        let mut markers = self.markers.clone();
        markers.insert(i, WarpMarker { frame, at });
        WarpMap::new(markers)
    }

    /// Without the markers on these frames. `None` when fewer than two would stay.
    pub fn without(&self, frames: &[i64]) -> Option<WarpMap> {
        WarpMap::new(self.markers.iter().copied().filter(|m| !frames.contains(&m.frame)).collect())
    }

    /// Bounds of a move of some markers together, `room` away from those that stay.
    fn bounds(&self, frames: &[i64], place: impl Fn(&WarpMarker) -> i64, room: i64) -> (i64, i64) {
        let (mut lo, mut hi) = (i64::MIN / 4, i64::MAX / 4);
        for w in self.markers.windows(2) {
            let gap = (place(&w[1]) - place(&w[0]) - room).max(0);
            match (frames.contains(&w[0].frame), frames.contains(&w[1].frame)) {
                (false, true) => lo = lo.max(-gap),
                (true, false) => hi = hi.min(gap),
                _ => {}
            }
        }
        (lo, hi)
    }

    /// The markers on these frames played `by` later, as far as their neighbours let them.
    pub fn moved(&self, frames: &[i64], by: Ticks) -> WarpMap {
        let (lo, hi) = self.bounds(frames, |m| m.at.0, MIN_APART.0);
        let by = Ticks(by.0.clamp(lo, hi));
        let one = |m: &WarpMarker| if frames.contains(&m.frame) { WarpMarker { at: m.at + by, ..*m } } else { *m };
        WarpMap { markers: self.markers.iter().map(one).collect() }
    }

    /// The markers on these frames hold what is `by` frames later in the file instead.
    pub fn slid(&self, frames: &[i64], by: i64) -> WarpMap {
        let (lo, hi) = self.bounds(frames, |m| m.frame, MIN_FRAMES);
        let by = by.clamp(lo, hi);
        let one =
            |m: &WarpMarker| if frames.contains(&m.frame) { WarpMarker { frame: m.frame + by, ..*m } } else { *m };
        WarpMap { markers: self.markers.iter().map(one).collect() }
    }

    /// The same map with every time `by` later.
    pub fn shifted(&self, by: Ticks) -> WarpMap {
        WarpMap { markers: self.markers.iter().map(|m| WarpMarker { at: m.at + by, ..*m }).collect() }
    }

    /// Brings what starts at the frames `sounds` towards where `grid` sends it, by a share of the
    /// way. Of two sounds that go to one place, the nearest does.
    pub fn quantized(&self, sounds: &[i64], grid: impl Fn(Ticks) -> Ticks, amount: f64) -> WarpMap {
        let mut moved: Vec<(WarpMarker, Ticks, Ticks)> = Vec::new();
        for &frame in sounds {
            let at = self.time_at(frame as f64);
            let to = grid(at);
            let off = Ticks((to - at).0.abs());
            if let Some(last) = moved.last().filter(|l| l.1 == to) {
                if last.2 <= off {
                    continue;
                }
                moved.pop();
            }
            let by = Ticks(((to - at).0 as f64 * amount).round() as i64);
            moved.push((WarpMarker { frame, at: at + by }, to, off));
        }
        let (Some(first), Some(last)) = (moved.first(), moved.last()) else { return self.clone() };
        let (first, last) = (first.0, last.0);
        // What is around keeps its place.
        let before = self.markers.iter().filter(|m| m.frame < first.frame && m.at < first.at - MIN_APART);
        let after = self.markers.iter().filter(|m| m.frame > last.frame && m.at > last.at + MIN_APART);
        let mut all: Vec<WarpMarker> = before.copied().collect();
        for m in moved.into_iter().map(|m| m.0).chain(after.copied()) {
            if all.last().is_none_or(|l| m.frame > l.frame && m.at > l.at) {
                all.push(m);
            }
        }
        WarpMap::new(all).unwrap_or_else(|| self.clone())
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
    /// Cut where sounds start; the pieces keep their speed.
    Beats,
    /// Grains in phase with the pitch.
    Tones,
    /// Grains of one size.
    Texture,
    /// Pitch follows speed, like a turntable.
    RePitch,
    Complex,
    ComplexPro,
}

impl WarpMode {
    pub const ALL: [WarpMode; 6] = [
        WarpMode::Beats,
        WarpMode::Tones,
        WarpMode::Texture,
        WarpMode::RePitch,
        WarpMode::Complex,
        WarpMode::ComplexPro,
    ];
}

/// Where Beats cuts the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preserve {
    Transients,
    /// Every nth of a whole note, on the clip's own grid.
    Division(u8),
}

impl Preserve {
    pub const DIVISIONS: [u8; 6] = [1, 2, 4, 8, 16, 32];
}

/// How Beats fills the time a piece is too short for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransientLoop {
    Off,
    Forward,
    BackAndForth,
}

/// Controls of the modes. Each keeps its value while another mode is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WarpParams {
    pub preserve: Preserve,
    pub transient_loop: TransientLoop,
    /// 0 to 100: no fade.
    pub envelope: u8,
    /// Milliseconds.
    pub tones_grain: f32,
    pub texture_grain: f32,
    /// 0 to 100.
    pub fluctuation: u8,
    /// 0 to 100: the formants stay in place.
    pub formants: u8,
    /// [`ORDER`]: how finely the formants are followed.
    pub order: u16,
}

impl Default for WarpParams {
    fn default() -> Self {
        WarpParams {
            preserve: Preserve::Transients,
            transient_loop: TransientLoop::Forward,
            envelope: 100,
            tones_grain: 30.0,
            texture_grain: 65.0,
            fluctuation: 25,
            formants: 100,
            order: 128,
        }
    }
}

/// Grain sizes offered, in milliseconds, and orders of the formant envelope.
pub const TONES_GRAIN: std::ops::RangeInclusive<f32> = 12.0..=100.0;
pub const TEXTURE_GRAIN: std::ops::RangeInclusive<f32> = 2.0..=263.0;
pub const ORDER: std::ops::RangeInclusive<u16> = 8..=256;

/// What the user changed in the transients that were found.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TransientEdits {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<i64>,
}

impl TransientEdits {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    /// Those of the file, with the changes; sorted.
    pub fn apply(&self, found: &[i64]) -> Vec<i64> {
        let kept = found.iter().filter(|f| !self.removed.contains(f));
        let mut all: Vec<i64> = kept.chain(&self.added).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    pub fn add(&mut self, frame: i64, found: &[i64]) {
        self.removed.retain(|f| *f != frame);
        if !found.contains(&frame) && !self.added.contains(&frame) {
            self.added.push(frame);
        }
    }

    pub fn remove(&mut self, frame: i64, found: &[i64]) {
        self.added.retain(|f| *f != frame);
        if found.contains(&frame) && !self.removed.contains(&frame) {
            self.removed.push(frame);
        }
    }

    fn map(&self, f: impl Fn(i64) -> i64) -> TransientEdits {
        TransientEdits {
            added: self.added.iter().map(|&x| f(x)).collect(),
            removed: self.removed.iter().map(|&x| f(x)).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    pub map: WarpMap,
    pub mode: WarpMode,
    /// Clip time at the start of the placement.
    pub start: Ticks,
    /// Loop, in clip time. Empty until it is first used.
    #[serde(default)]
    pub brace: TickRange,
    #[serde(default)]
    pub looped: bool,
    /// The song follows the tempo of this clip (see [`crate::lead`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lead: bool,
    #[serde(default)]
    pub params: WarpParams,
    #[serde(default, skip_serializing_if = "TransientEdits::is_empty")]
    pub transients: TransientEdits,
}

impl Warp {
    pub fn new(map: WarpMap, mode: WarpMode, start: Ticks) -> Warp {
        Warp {
            map,
            mode,
            start,
            brace: TickRange::default(),
            looped: false,
            lead: false,
            params: WarpParams::default(),
            transients: TransientEdits::default(),
        }
    }

    /// The part of the clip's time that is played.
    pub fn window(&self) -> Window {
        Window { start: self.start, brace: self.brace, looped: self.looped }
    }

    /// For the file played backwards, see [`WarpMap::reversed`].
    pub fn reversed(&self, frames: i64, sum: Ticks) -> Warp {
        let brace = TickRange { start: sum - self.brace.end(), len: self.brace.len };
        Warp {
            map: self.map.reversed(frames, sum),
            brace,
            // Sounds end where they started: what was found is found again.
            transients: TransientEdits::default(),
            ..self.clone()
        }
    }

    pub fn cropped(&self, frames: i64) -> Warp {
        Warp { map: self.map.cropped(frames), transients: self.transients.map(|f| f - frames), ..self.clone() }
    }

    pub fn resampled(&self, from: u32, to: u32) -> Option<Warp> {
        let k = |f: i64| (f as f64 * to as f64 / from as f64).round() as i64;
        Some(Warp { map: self.map.resampled(from, to)?, transients: self.transients.map(k), ..self.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(frame: i64, q: i64) -> WarpMarker {
        WarpMarker { frame, at: Ticks::quarters(q) }
    }

    #[test]
    fn markers_are_added_moved_and_removed() {
        let w = WarpMap::new(vec![m(0, 0), m(96_000, 4)]).unwrap();
        // A new one changes nothing, inside or beyond the others.
        let w = w.with_marker(48_000).unwrap().with_marker(120_000).unwrap();
        assert_eq!(w.markers(), [m(0, 0), m(48_000, 2), m(96_000, 4), m(120_000, 5)]);
        assert!(w.with_marker(48_000).is_none());
        // Between its neighbours, never past them.
        let late = w.moved(&[48_000], Ticks::quarters(1));
        assert_eq!((late.frame_at(Ticks::quarters(3)), late.frame_at(Ticks::quarters(4))), (48_000.0, 96_000.0));
        assert_eq!(w.moved(&[48_000], Ticks::quarters(9)).markers()[1].at, Ticks::quarters(4) - MIN_APART);
        // Together, the last one free.
        let both = w.moved(&[96_000, 120_000], Ticks::quarters(3));
        assert_eq!(both.markers()[2..], [m(96_000, 7), m(120_000, 8)]);
        assert_eq!(w.slid(&[48_000], -8_000).markers()[1], m(40_000, 2));
        assert_eq!(w.slid(&[48_000], -80_000).markers()[1], m(MIN_FRAMES, 2));
        assert_eq!(w.without(&[48_000, 120_000]).unwrap().markers(), [m(0, 0), m(96_000, 4)]);
        assert!(w.without(&[48_000, 120_000, 0]).is_none());
        assert_eq!(w.shifted(Ticks::quarters(2)).frame_at(Ticks::quarters(4)), 48_000.0);
    }

    #[test]
    fn sounds_go_to_the_grid() {
        let w = WarpMap::new(vec![m(0, 0), m(96_000, 4)]).unwrap();
        let grid = |t: Ticks| Ticks((t.0 + PPQ / 2).div_euclid(PPQ) * PPQ);
        // A quarter is 24 000 frames; two sounds near the third one.
        let sounds = [23_000, 50_000, 70_000, 71_500];
        let full = w.quantized(&sounds, grid, 1.0);
        assert_eq!(full.markers(), [m(0, 0), m(23_000, 1), m(50_000, 2), m(71_500, 3), m(96_000, 4)]);
        let half = w.quantized(&sounds, grid, 0.5);
        assert_eq!(half.frame_at(half.markers()[1].at), 23_000.0);
        assert_eq!(half.markers()[1].at, Ticks((w.time_at(23_000.0).0 + PPQ) / 2));
        assert_eq!(w.quantized(&[], grid, 1.0), w);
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
