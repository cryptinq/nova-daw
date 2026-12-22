//! Envelopes as the audio thread reads them: along the samples of the song.

use std::sync::Arc;

use nova_core::arrangement::Track;
use nova_core::automation::{Envelope, ParamId, bend, value};
use nova_core::clip_envelope::Effect;
use nova_core::mixer::{MAX_SEND_DB, MAX_VOLUME_DB, Pan, db_gain, level_at};
use nova_core::time::{TempoMap, Ticks};

/// Controls are set every so many samples, and move straight in between.
pub const STEP: usize = 32;
/// Pieces a segment is cut in when the tempo changes under it.
const PIECES: i64 = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Knot {
    at: i64,
    value: f64,
    curve: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    knots: Arc<[Knot]>,
    stepped: bool,
}

impl Curve {
    pub fn compile(e: &Envelope, tempo: &TempoMap, rate: u32) -> Curve {
        let steady = |a: Ticks, b: Ticks| {
            tempo.active_points().is_none_or(|p| {
                let inside = p.iter().any(|q| a < q.at && q.at < b);
                !inside && (tempo.bpm_at(a) - tempo.bpm_at(b - Ticks(1))).abs() < 1e-9
            })
        };
        let mut knots = Vec::with_capacity(e.points.len());
        for (i, p) in e.points.iter().enumerate() {
            let at = tempo.sample_at(p.at, rate);
            let next = e.points.get(i + 1).filter(|n| n.at > p.at);
            match next.filter(|n| !e.stepped && !steady(p.at, n.at)) {
                Some(n) => {
                    let len = (n.at - p.at).0;
                    knots.push(Knot { at, value: p.value, curve: 0.0 });
                    for k in 1..PIECES {
                        let t = p.at + Ticks((len as i128 * k as i128 / PIECES as i128) as i64);
                        knots.push(Knot { at: tempo.sample_at(t, rate), value: e.value_at(t), curve: 0.0 });
                    }
                }
                None => knots.push(Knot { at, value: p.value, curve: p.curve }),
            }
        }
        Curve { knots: knots.into(), stepped: e.stepped }
    }

    fn between(&self, i: usize, s: i64) -> f64 {
        let k = &self.knots;
        match (i.checked_sub(1).map(|j| k[j]), k.get(i)) {
            (None, None) => 0.0,
            (None, Some(b)) => b.value,
            (Some(a), None) => a.value,
            (Some(a), Some(_)) if self.stepped => a.value,
            (Some(a), Some(b)) => {
                let x = (s - a.at) as f64 / (b.at - a.at) as f64;
                a.value + (b.value - a.value) * bend(x, a.curve)
            }
        }
    }

    pub fn value(&self, s: i64) -> f64 {
        self.between(self.knots.partition_point(|k| k.at <= s), s)
    }

    /// The points inside `(from, to)`, and the value just before each when it jumps there.
    pub(crate) fn turns(&self, from: i64, to: i64) -> impl Iterator<Item = (i64, Option<f64>, f64)> {
        let first = self.knots.partition_point(|k| k.at <= from);
        let last = self.knots.partition_point(|k| k.at < to);
        (first..last.max(first)).filter_map(move |i| {
            let at = self.knots[i].at;
            // Of points at one place, the first knows what comes before.
            (i == first || self.knots[i - 1].at < at).then(|| {
                let (before, after) = (self.between(i, at), self.value(at));
                (at, (before != after).then_some(before), after)
            })
        })
    }
}

/// A parameter that moves by itself, and where it rests otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Moving {
    pub base: f64,
    pub curve: Option<Curve>,
    /// What the clips do to it, on top.
    pub by: Option<(Effect, Curve)>,
}

impl Moving {
    pub fn at(&self, song: i64) -> f64 {
        let v = self.curve.as_ref().map_or(self.base, |c| c.value(song));
        self.by.as_ref().map_or(v, |(e, c)| e.apply(v, c.value(song)))
    }

    /// Share of its level that the clips leave.
    fn share(&self, song: i64) -> f32 {
        let by = self.by.as_ref().filter(|b| b.0 == Effect::Share);
        by.map_or(1.0, |(_, c)| c.value(song) as f32)
    }
}

/// The curves of one track.
#[derive(Debug, Clone, Default)]
pub struct Curves {
    pub automation: Arc<[(ParamId, Curve)]>,
    /// From the clips, with the value of the control when the document does not hold it.
    pub modulation: Vec<(ParamId, Curve, Option<f64>)>,
}

impl Curves {
    pub fn compile(t: &Track, tempo: &TempoMap, rate: u32) -> Curves {
        let all = t.active_envelopes().map(|(id, e)| (id, Curve::compile(e, tempo, rate)));
        Curves { automation: all.collect(), modulation: Vec::new() }
    }

    pub fn get(&self, t: &Track, id: ParamId) -> Option<Moving> {
        let curve = self.automation.iter().find(|(k, _)| *k == id).map(|(_, c)| c.clone());
        let by = self.modulation.iter().find(|(k, ..)| *k == id);
        let base = value(t, id).or(by.and_then(|b| b.2));
        // A share of nothing known is nothing known.
        let by = by.filter(|_| base.is_some() || curve.is_some());
        let by = by.and_then(|(_, c, _)| Some((id.modulation()?, c.clone())));
        (curve.is_some() || by.is_some()).then(|| Moving { base: base.unwrap_or(0.0), curve, by })
    }

    /// Everything that moves, once.
    pub fn ids(&self) -> impl Iterator<Item = ParamId> {
        let there = |id: &ParamId| self.automation.iter().any(|(k, _)| k == id);
        let more = self.modulation.iter().map(|(id, ..)| *id).filter(move |id| !there(id));
        self.automation.iter().map(|(id, _)| *id).chain(more)
    }

    fn or_still(&self, t: &Track, id: ParamId) -> Moving {
        self.get(t, id).unwrap_or(Moving { base: value(t, id).unwrap_or(0.0), curve: None, by: None })
    }
}

/// Volume, pan and activator of a track where at least one moves.
#[derive(Debug, Clone, PartialEq)]
pub struct MixerMoves {
    volume: Moving,
    on: Moving,
    /// One knob, or the two of a split pan.
    pan: [Option<Moving>; 2],
    still: Pan,
}

impl MixerMoves {
    pub fn compile(t: &Track, curves: &Curves) -> Option<MixerMoves> {
        let (a, b) = match t.mixer.pan {
            Pan::Stereo(_) => (ParamId::Pan, None),
            Pan::Split { .. } => (ParamId::PanLeft, Some(ParamId::PanRight)),
        };
        let mine = [Some(ParamId::Volume), Some(ParamId::TrackOn), Some(a), b];
        if !curves.ids().any(|id| mine.contains(&Some(id))) {
            return None;
        }
        let mut on = curves.or_still(t, ParamId::TrackOn);
        if t.kind == nova_core::arrangement::TrackKind::Main {
            on.base = 1.0;
        }
        Some(MixerMoves {
            volume: curves.or_still(t, ParamId::Volume),
            on,
            pan: [Some(curves.or_still(t, a)), b.map(|b| curves.or_still(t, b))],
            still: t.mixer.pan,
        })
    }

    pub fn matrix(&self, song: i64) -> [f32; 4] {
        let knob = |m: &Option<Moving>| m.as_ref().map_or(0.0, |m| (m.at(song) * 2.0 - 1.0) as f32);
        let pan = match self.still {
            Pan::Stereo(_) => Pan::Stereo(knob(&self.pan[0])),
            Pan::Split { .. } => Pan::Split { left: knob(&self.pan[0]), right: knob(&self.pan[1]) },
        };
        let on = self.on.at(song) >= 0.5;
        let level = db_gain(level_at(self.volume.at(song), MAX_VOLUME_DB)) * self.volume.share(song);
        let volume = if on { level } else { 0.0 };
        pan.matrix().map(|g| g * volume)
    }
}

pub fn send_gain(m: &Moving, song: i64) -> f32 {
    db_gain(level_at(m.at(song), MAX_SEND_DB)) * m.share(song)
}

/// A value given to a device during a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamPoint {
    pub offset: usize,
    pub id: u32,
    pub value: f64,
}

/// Points a parameter can need in one chunk: the grid, and the turns between. More turns
/// than that are dropped.
pub const POINTS_PER_CHUNK: usize = 2 * crate::graph::CHUNK / STEP + 32;

/// Lists what a device must know of a parameter during a chunk of `n` samples: enough for
/// straight lines between the points to follow the curve, and nothing when it does not move.
/// `song` gives the position of a sample.
pub fn follow(id: u32, m: &Moving, n: usize, last: &mut f64, song: impl Fn(usize) -> i64, out: &mut Vec<ParamPoint>) {
    let room = (out.len() + POINTS_PER_CHUNK).min(out.capacity());
    let mut give = |offset: usize, value: f64| {
        // The first value of all is always given: `last` is then not a number.
        if *last != value && out.len() < room {
            out.push(ParamPoint { offset, id, value });
            *last = value;
        }
    };
    let mut from = 0;
    while from < n {
        let to = (from + STEP).min(n);
        let (a, b) = (song(from), song(to - 1));
        give(from, m.at(a));
        // In one piece: no jump of the song inside.
        if b - a == (to - 1 - from) as i64 {
            let curve = m.curve.iter().flat_map(|c| c.turns(a, b + 1));
            let by = m.by.iter().flat_map(|(_, c)| c.turns(a, b + 1));
            let (mut curve, mut by) = (curve.peekable(), by.peekable());
            // Both in order of time.
            while let Some(at) = [curve.peek(), by.peek()].into_iter().flatten().map(|t| t.0).min() {
                let turns = [curve.next_if(|t| t.0 == at), by.next_if(|t| t.0 == at)];
                let k = from + (at - a) as usize;
                if turns.iter().flatten().any(|t| t.1.is_some()) {
                    give(k - 1, m.at(at - 1));
                }
                give(k, m.at(at));
            }
        }
        from = to;
    }
    if n > 0 {
        give(n - 1, m.at(song(n - 1)));
    }
}
