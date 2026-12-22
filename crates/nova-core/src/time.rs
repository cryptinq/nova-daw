//! Musical time: ticks, time signatures, bar/beat positions and the tempo map.
//!
//! Positions in the document are integer [`Ticks`]. Seconds only appear when the tempo map
//! converts a position for the engine.

use serde::{Deserialize, Serialize};

/// Ticks per quarter note: 2^16 x 15, so binary divisions, triplets and quintuplets are exact.
pub const PPQ: i64 = 983_040;

/// A musical position or duration, in ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Ticks(pub i64);

impl Ticks {
    pub const ZERO: Ticks = Ticks(0);

    pub const fn quarters(q: i64) -> Ticks {
        Ticks(q * PPQ)
    }

    /// Duration of one beat whose unit is `1/denominator` of a whole note.
    pub const fn beat(denominator: u8) -> Ticks {
        Ticks(PPQ * 4 / denominator as i64)
    }

    /// The nearest tick.
    pub fn from_quarters(q: f64) -> Ticks {
        Ticks((q * PPQ as f64).round() as i64)
    }

    pub fn as_quarters(self) -> f64 {
        self.0 as f64 / PPQ as f64
    }
}

impl std::ops::Add for Ticks {
    type Output = Ticks;
    fn add(self, o: Ticks) -> Ticks {
        Ticks(self.0 + o.0)
    }
}

impl std::ops::Sub for Ticks {
    type Output = Ticks;
    fn sub(self, o: Ticks) -> Ticks {
        Ticks(self.0 - o.0)
    }
}

/// A time signature. The denominator is 1, 2, 4, 8 or 16 (`docs/spec/02-transport.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub numerator: u8,
    pub denominator: u8,
}

impl Signature {
    pub const FOUR_FOUR: Signature = Signature { numerator: 4, denominator: 4 };

    pub fn new(numerator: u8, denominator: u8) -> Option<Signature> {
        let ok = (1..=99).contains(&numerator) && matches!(denominator, 1 | 2 | 4 | 8 | 16);
        ok.then_some(Signature { numerator, denominator })
    }

    pub fn bar_len(self) -> Ticks {
        Ticks(Ticks::beat(self.denominator).0 * self.numerator as i64)
    }
}

/// A signature change. Placed at any tick: a change in the middle of a bar leaves that bar
/// incomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureChange {
    pub at: Ticks,
    pub signature: Signature,
}

/// A position as shown in the control bar: bar, beat and sixteenth, all counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarBeat {
    pub bar: i64,
    pub beat: i64,
    pub sixteenth: i64,
    /// Ticks left inside the sixteenth.
    pub ticks: i64,
}

impl std::fmt::Display for BarBeat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.bar, self.beat, self.sixteenth)
    }
}

/// Signature changes sorted by position, with 4/4 before the first one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Meter {
    pub changes: Vec<SignatureChange>,
}

impl Meter {
    /// The signature in force at `t` and the tick where its bar grid starts.
    fn segment(&self, t: Ticks) -> (Ticks, Signature, i64) {
        // (segment start, signature, number of bars before the segment)
        let mut start = Ticks::ZERO;
        let mut sig = Signature::FOUR_FOUR;
        let mut bars_before = 0i64;
        for c in &self.changes {
            if c.at > t {
                break;
            }
            let len = c.at - start;
            let bar = sig.bar_len().0;
            // An incomplete bar still counts as one bar.
            bars_before += len.0.div_euclid(bar) + i64::from(len.0.rem_euclid(bar) != 0);
            start = c.at;
            sig = c.signature;
        }
        (start, sig, bars_before)
    }

    /// Start of the signature segment containing `t`, and its signature.
    pub fn segment_at(&self, t: Ticks) -> (Ticks, Signature) {
        let (start, sig, _) = self.segment(t);
        (start, sig)
    }

    /// First signature change strictly after `t`.
    pub fn next_change_after(&self, t: Ticks) -> Option<Ticks> {
        self.changes.iter().map(|c| c.at).find(|&at| at > t)
    }

    pub fn signature_at(&self, t: Ticks) -> Signature {
        self.segment(t).1
    }

    pub fn to_bar_beat(&self, t: Ticks) -> BarBeat {
        let (start, sig, bars_before) = self.segment(t);
        let rel = (t - start).0;
        let bar_len = sig.bar_len().0;
        let beat_len = Ticks::beat(sig.denominator).0;
        let bar = rel.div_euclid(bar_len);
        let in_bar = rel.rem_euclid(bar_len);
        let sixteenth = PPQ / 4;
        let in_beat = in_bar % beat_len;
        BarBeat {
            bar: bars_before + bar + 1,
            beat: in_bar / beat_len + 1,
            sixteenth: in_beat / sixteenth + 1,
            ticks: in_beat % sixteenth,
        }
    }

    /// Position of `bar.beat.sixteenth`, counted from 1. Values past the end of a bar carry over.
    pub fn from_bar_beat(&self, bar: i64, beat: i64, sixteenth: i64) -> Ticks {
        // Walk segments until the requested bar.
        let mut start = Ticks::ZERO;
        let mut sig = Signature::FOUR_FOUR;
        let mut bars_before = 0i64;
        for c in &self.changes {
            let len = c.at - start;
            let bl = sig.bar_len().0;
            let bars_here = len.0.div_euclid(bl) + i64::from(len.0.rem_euclid(bl) != 0);
            if bars_before + bars_here >= bar {
                break;
            }
            bars_before += bars_here;
            start = c.at;
            sig = c.signature;
        }
        let beat_len = Ticks::beat(sig.denominator).0;
        Ticks(start.0 + (bar - 1 - bars_before) * sig.bar_len().0 + (beat - 1) * beat_len + (sixteenth - 1) * (PPQ / 4))
    }
}

/// A tempo automation point. Between two points the tempo varies linearly in musical time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TempoPoint {
    pub at: Ticks,
    pub bpm: f64,
}

pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 999.0;

/// Song tempo: a constant tempo, or automation points ("Song Tempo" in the Main lane).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TempoMap {
    /// Tempo when there are no points.
    pub bpm: f64,
    /// Sorted by `at`. Before the first point and after the last, the tempo is constant.
    pub points: Vec<TempoPoint>,
    /// The tempo was changed by hand: `bpm` holds until the automation is enabled again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suspended: bool,
    /// Made from the clips that lead the tempo (see [`crate::lead`]): while there are some, they
    /// replace the points, which are kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub led: Vec<TempoPoint>,
    /// Tempo of the clock that is followed: it replaces all the others. Not part of the song.
    #[serde(skip)]
    pub external: Option<f64>,
}

impl Default for TempoMap {
    fn default() -> Self {
        TempoMap::constant(120.0)
    }
}

/// Seconds to go `len` quarter notes while the tempo moves linearly from `b0` to `b1` over `span`
/// quarter notes.
fn ramp_seconds(b0: f64, b1: f64, span: f64, len: f64) -> f64 {
    if (b1 - b0).abs() < 1e-12 || span <= 0.0 {
        return 60.0 * len / b0;
    }
    let b = b0 + (b1 - b0) * len / span;
    60.0 * span / (b1 - b0) * (b / b0).ln()
}

/// Quarter notes covered in `secs` seconds on the same ramp.
fn ramp_quarters(b0: f64, b1: f64, span: f64, secs: f64) -> f64 {
    if (b1 - b0).abs() < 1e-12 || span <= 0.0 {
        return secs * b0 / 60.0;
    }
    let b = b0 * (secs * (b1 - b0) / (60.0 * span)).exp();
    (b - b0) * span / (b1 - b0)
}

type Segment = (Ticks, Option<Ticks>, f64, f64);

/// Seconds from `a` to `b` that fall in a segment.
fn segment_seconds((s, e, b0, b1): Segment, a: Ticks, b: Ticks) -> f64 {
    let (lo, hi) = (a.max(s), b.min(e.unwrap_or(Ticks(i64::MAX / 4))));
    if hi <= lo {
        return 0.0;
    }
    match e {
        Some(e) if s.0 > i64::MIN / 4 => {
            let span = (e - s).as_quarters();
            ramp_seconds(b0, b1, span, (hi - s).as_quarters()) - ramp_seconds(b0, b1, span, (lo - s).as_quarters())
        }
        _ => 60.0 * (hi - lo).as_quarters() / b0,
    }
}

impl TempoMap {
    pub fn constant(bpm: f64) -> TempoMap {
        TempoMap { bpm, points: Vec::new(), suspended: false, led: Vec::new(), external: None }
    }

    /// Tempo where there are no points.
    fn base(&self) -> f64 {
        self.external.unwrap_or(self.bpm)
    }

    /// The automation, when it drives the tempo.
    pub fn active_points(&self) -> Option<&[TempoPoint]> {
        if self.external.is_some() {
            return None;
        }
        if !self.led.is_empty() {
            return Some(&self.led);
        }
        (!self.points.is_empty() && !self.suspended).then_some(&self.points[..])
    }

    /// The automation to show, even suspended.
    pub fn shown_points(&self) -> &[TempoPoint] {
        if self.led.is_empty() { &self.points } else { &self.led }
    }

    /// Tempo at `t`.
    pub fn bpm_at(&self, t: Ticks) -> f64 {
        let p = self.active_points().unwrap_or_default();
        match p.iter().position(|q| q.at > t) {
            None => p.last().map_or(self.base(), |q| q.bpm),
            Some(0) => p[0].bpm,
            Some(i) => {
                let (a, b) = (p[i - 1], p[i]);
                let f = (t - a.at).0 as f64 / (b.at - a.at).0 as f64;
                a.bpm + (b.bpm - a.bpm) * f
            }
        }
    }

    /// Segments as (start, end or None, bpm at start, bpm at end). The audio thread reads them:
    /// nothing is allocated.
    fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        let p = self.active_points().unwrap_or_default();
        let start = Ticks(i64::MIN / 4);
        let first = p.first().map_or(self.base(), |q| q.bpm);
        let lead = (start, p.first().map(|q| q.at), first, first);
        let ramps = p.windows(2).map(|w| (w[0].at, Some(w[1].at), w[0].bpm, w[1].bpm));
        let last = p.last().map(|q| (q.at, None, q.bpm, q.bpm));
        std::iter::once(lead).chain(ramps).chain(last)
    }

    /// Seconds from tick 0 to `t` (negative before 0).
    pub fn seconds_at(&self, t: Ticks) -> f64 {
        self.seconds_between(Ticks::ZERO, t)
    }

    /// Seconds from `a` to `b` (negative if `b < a`).
    pub fn seconds_between(&self, a: Ticks, b: Ticks) -> f64 {
        if b < a {
            return -self.seconds_between(b, a);
        }
        self.segments().take_while(|s| s.0 < b).map(|s| segment_seconds(s, a, b)).sum()
    }

    /// Position reached `secs` seconds after tick 0, as fractional quarter notes from tick 0.
    pub fn quarters_at_seconds(&self, secs: f64) -> f64 {
        if secs < 0.0 {
            // Before tick 0 the first segment's tempo holds.
            return secs * self.segments().next().map_or(self.base(), |s| s.2) / 60.0;
        }
        let mut left = secs;
        for segment @ (s, e, b0, b1) in self.segments() {
            let leading = s.0 <= i64::MIN / 4;
            let from = s.max(Ticks::ZERO);
            let Some(end) = e else {
                return from.as_quarters() + left * b0 / 60.0;
            };
            if end <= Ticks::ZERO {
                continue;
            }
            let seg_secs = segment_seconds(segment, from, end);
            if left <= seg_secs {
                if leading {
                    return from.as_quarters() + left * b0 / 60.0;
                }
                let span = (end - s).as_quarters();
                let offset = ramp_seconds(b0, b1, span, (from - s).as_quarters());
                return s.as_quarters() + ramp_quarters(b0, b1, span, offset + left);
            }
            left -= seg_secs;
        }
        unreachable!("the last tempo segment is open-ended")
    }

    /// Position reached `secs` seconds after tick 0, rounded down to a tick.
    pub fn ticks_at_seconds(&self, secs: f64) -> Ticks {
        Ticks((self.quarters_at_seconds(secs) * PPQ as f64).floor() as i64)
    }

    /// Sample index (from tick 0) at which an event placed at `t` sounds.
    pub fn sample_at(&self, t: Ticks, rate: u32) -> i64 {
        (self.seconds_at(t) * rate as f64).round() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_5_at_120_bpm_is_sample_384000() {
        let meter = Meter::default();
        let t = meter.from_bar_beat(5, 1, 1);
        assert_eq!(t, Ticks::quarters(16));
        assert_eq!(TempoMap::constant(120.0).sample_at(t, 48_000), 384_000);
    }

    #[test]
    fn linear_ramp_120_to_60_over_four_bars() {
        let meter = Meter::default();
        let end = meter.from_bar_beat(5, 1, 1);
        let map = TempoMap {
            led: Vec::new(),
            external: None,
            bpm: 120.0,
            suspended: false,
            points: vec![TempoPoint { at: Ticks::ZERO, bpm: 120.0 }, TempoPoint { at: end, bpm: 60.0 }],
        };
        let secs = map.seconds_at(end);
        assert!((secs - 11.0904).abs() < 1e-4, "{secs}");
        let s = map.sample_at(end, 48_000);
        assert!((s - 532_337).abs() <= 1, "{s}");
        assert_eq!(map.bpm_at(Ticks::quarters(8)), 90.0);
    }

    #[test]
    fn seconds_and_ticks_round_trip_on_a_ramp() {
        let map = TempoMap {
            led: Vec::new(),
            external: None,
            bpm: 120.0,
            suspended: false,
            points: vec![
                TempoPoint { at: Ticks::quarters(4), bpm: 100.0 },
                TempoPoint { at: Ticks::quarters(20), bpm: 170.0 },
            ],
        };
        for q in [0i64, 1, 3, 4, 7, 12, 19, 20, 33] {
            let t = Ticks::quarters(q);
            let back = map.quarters_at_seconds(map.seconds_at(t));
            assert!((back - q as f64).abs() < 1e-9, "{q} -> {back}");
        }
    }

    #[test]
    fn bar_beat_display_and_incomplete_bar() {
        // 4/4, then 3/4 placed in the middle of bar 2 (after two beats).
        let meter = Meter {
            changes: vec![SignatureChange { at: Ticks::quarters(6), signature: Signature::new(3, 4).unwrap() }],
        };
        assert_eq!(meter.to_bar_beat(Ticks::ZERO).to_string(), "1.1.1");
        assert_eq!(meter.to_bar_beat(Ticks::quarters(5)).to_string(), "2.2.1");
        // Bar 2 is incomplete; the 3/4 bars start at bar 3.
        assert_eq!(meter.to_bar_beat(Ticks::quarters(6)).to_string(), "3.1.1");
        assert_eq!(meter.to_bar_beat(Ticks::quarters(9)).to_string(), "4.1.1");
        assert_eq!(meter.from_bar_beat(4, 1, 1), Ticks::quarters(9));
        assert_eq!(meter.to_bar_beat(Ticks(PPQ / 4 * 3)).to_string(), "1.1.4");
    }

    #[test]
    fn eighth_note_denominator() {
        let meter =
            Meter { changes: vec![SignatureChange { at: Ticks::ZERO, signature: Signature::new(7, 8).unwrap() }] };
        assert_eq!(meter.to_bar_beat(Ticks(PPQ * 7 / 2)).to_string(), "2.1.1");
        assert_eq!(meter.to_bar_beat(Ticks(PPQ / 2 * 3)).to_string(), "1.4.1");
        assert!(Signature::new(4, 3).is_none());
    }
}
