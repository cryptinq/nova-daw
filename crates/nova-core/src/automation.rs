//! Automation (`docs/spec/06-automation.md`): the parameters that can move, their envelopes,
//! and what is done to these.
//!
//! Values are normalized: 0 is the bottom of the control and 1 its top, in the units of what
//! is drawn, so that a straight line on screen is a straight move of the control.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::arrangement::{DeviceId, DeviceKind, Track, TrackId, TrackKind};
use crate::mixer::{MAX_SEND_DB, MAX_VOLUME_DB, Pan, level_at, level_pos};
use crate::project::{Project, TickRange};
use crate::rack::{self, Item};
use crate::time::{TempoPoint, Ticks};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ParamId {
    Volume,
    Pan,
    /// The two knobs of a split pan.
    PanLeft,
    PanRight,
    Send(TrackId),
    /// Track activator.
    TrackOn,
    DeviceOn(DeviceId),
    Device(DeviceId, u32),
    /// Main only; its envelope is the tempo map of the song.
    Tempo,
}

impl ParamId {
    /// The same parameter of the copy of a device.
    pub fn renamed(self, copies: &BTreeMap<DeviceId, DeviceId>) -> ParamId {
        let new = |d: DeviceId| copies.get(&d).copied().unwrap_or(d);
        match self {
            ParamId::Device(d, k) => ParamId::Device(new(d), k),
            ParamId::DeviceOn(d) => ParamId::DeviceOn(new(d)),
            id => id,
        }
    }

    pub fn device(self) -> Option<DeviceId> {
        match self {
            ParamId::DeviceOn(d) | ParamId::Device(d, _) => Some(d),
            _ => None,
        }
    }

    /// A switch, whose envelope only has steps.
    pub fn is_switch(self) -> bool {
        matches!(self, ParamId::TrackOn | ParamId::DeviceOn(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub at: Ticks,
    pub value: f64,
    /// Bend of the segment that follows: 0 is straight, positive starts slowly.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub curve: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Strongest bend.
pub const MAX_CURVE: f64 = 12.0;

impl Point {
    pub fn new(at: Ticks, value: f64) -> Point {
        Point { at, value, curve: 0.0 }
    }
}

/// Course of a segment, from 0 to 1. Any part of an exponential is one: a segment can be cut
/// without changing its shape.
pub fn bend(x: f64, curve: f64) -> f64 {
    if curve.abs() < 1e-4 { x } else { (curve * x).exp_m1() / curve.exp_m1() }
}

/// Points in order; two at one place make a step.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Envelope {
    pub points: Arc<Vec<Point>>,
    /// Each value holds until the next.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stepped: bool,
}

impl Envelope {
    pub fn new(points: Vec<Point>, stepped: bool) -> Envelope {
        let mut e = Envelope { points: Arc::new(points), stepped };
        e.tidy();
        e
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// In order, values in range, at most two points at one place and none for nothing. Those
    /// of clips may be before zero.
    fn tidy(&mut self) {
        let p = Arc::make_mut(&mut self.points);
        p.iter_mut().for_each(|p| {
            p.value = p.value.clamp(0.0, 1.0);
        });
        p.sort_by_key(|p| p.at);
        let mut out: Vec<Point> = Vec::with_capacity(p.len());
        for q in p.iter() {
            let n = out.len();
            let same = out.iter().rev().take_while(|o| o.at == q.at).count();
            // Nothing comes before the start of the song, and a step has a single value.
            let single = q.at == Ticks::ZERO || self.stepped;
            if same >= 2 || same == 1 && (out[n - 1].value == q.value || single) {
                out.pop();
            }
            out.push(*q);
        }
        *p = out;
    }

    fn between(&self, i: usize, t: Ticks) -> f64 {
        let p = &self.points;
        match (i.checked_sub(1).map(|j| p[j]), p.get(i)) {
            (None, None) => 0.0,
            (None, Some(b)) => b.value,
            (Some(a), None) => a.value,
            (Some(a), Some(_)) if self.stepped => a.value,
            (Some(a), Some(b)) => {
                let x = (t - a.at).0 as f64 / (b.at - a.at).0 as f64;
                a.value + (b.value - a.value) * bend(x, a.curve)
            }
        }
    }

    /// Value from `t` on.
    pub fn value_at(&self, t: Ticks) -> f64 {
        self.between(self.points.partition_point(|p| p.at <= t), t)
    }

    /// Value just before `t`.
    pub fn value_before(&self, t: Ticks) -> f64 {
        self.between(self.points.partition_point(|p| p.at < t), t)
    }

    /// Puts a point at `t` where the envelope passes, unless there is one. Returns its index.
    pub fn split(&mut self, t: Ticks) -> usize {
        let i = self.points.partition_point(|p| p.at < t);
        if self.points.get(i).is_some_and(|p| p.at == t) {
            return i;
        }
        let mut new = Point::new(t, self.value_at(t));
        let p = Arc::make_mut(&mut self.points);
        if i > 0 && i < p.len() {
            let x = (t - p[i - 1].at).0 as f64 / (p[i].at - p[i - 1].at).0 as f64;
            new.curve = p[i - 1].curve * (1.0 - x);
            p[i - 1].curve *= x;
        }
        p.insert(i, new);
        i
    }

    /// The part in a range, from its start, with a point at each end.
    pub fn slice(&self, r: TickRange) -> Vec<Point> {
        let (first, last) = (self.value_at(r.start), self.value_before(r.end()));
        let mut e = self.clone();
        e.split(r.start);
        e.split(r.end());
        let at_start = e.points.iter().rev().find(|p| p.at == r.start).map_or(0.0, |p| p.curve);
        let inside = e.points.iter().filter(|p| p.at > r.start && p.at < r.end());
        let mut out = vec![Point { at: Ticks::ZERO, value: first, curve: at_start }];
        out.extend(inside.map(|p| Point { at: p.at - r.start, ..*p }));
        out.push(Point::new(r.len, last));
        out
    }

    /// Replaces a range by points counted from its start. What is outside does not move.
    pub fn write(&mut self, r: TickRange, new: &[Point]) {
        if self.is_empty() {
            *self = Envelope::new(new.iter().map(|p| Point { at: p.at + r.start, ..*p }).collect(), self.stepped);
            return;
        }
        let (left, right) = (self.value_before(r.start), self.value_at(r.end()));
        self.split(r.start);
        self.split(r.end());
        let after = self.points.iter().rev().find(|p| p.at == r.end()).map_or(0.0, |p| p.curve);
        let mut out: Vec<Point> = self.points.iter().filter(|p| p.at < r.start).copied().collect();
        if !self.stepped {
            out.push(Point::new(r.start, left));
        }
        out.extend(new.iter().map(|p| Point { at: p.at + r.start, ..*p }));
        out.push(Point { at: r.end(), value: right, curve: after });
        out.extend(self.points.iter().filter(|p| p.at > r.end()));
        self.points = Arc::new(out);
        self.tidy();
    }

    /// Takes out what is in a range: its ends are joined.
    pub fn clear(&mut self, r: TickRange) {
        self.write(r, &[]);
    }

    /// Takes out the points of a range; their neighbours are joined.
    pub fn delete_points(&mut self, r: TickRange) {
        Arc::make_mut(&mut self.points).retain(|p| !(r.start..=r.end()).contains(&p.at));
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.points.len() {
            Arc::make_mut(&mut self.points).remove(i);
        }
    }

    /// Adds a point. Returns its index.
    pub fn insert(&mut self, t: Ticks, value: f64) -> usize {
        let i = self.split(t);
        // Of a step, the part that lasts.
        let i = if self.points.get(i + 1).is_some_and(|p| p.at == t) { i + 1 } else { i };
        Arc::make_mut(&mut self.points)[i].value = value.clamp(0.0, 1.0);
        i
    }

    pub fn set_curve(&mut self, i: usize, curve: f64) {
        if let Some(p) = Arc::make_mut(&mut self.points).get_mut(i) {
            p.curve = curve.clamp(-MAX_CURVE, MAX_CURVE);
        }
    }

    /// Moves points together, by the same time and value. Those they pass over go.
    pub fn move_points(&mut self, ids: &[usize], dt: Ticks, dv: f64) {
        let p = &self.points;
        let moved = |i: &usize| ids.contains(i);
        let Some(first) = ids.iter().filter_map(|i| p.get(*i)).map(|p| p.at).min() else { return };
        let dt = if first < Ticks::ZERO { dt } else { dt.max(Ticks::ZERO - first) };
        let passed = |q: &Point| {
            ids.iter().filter_map(|i| p.get(*i)).any(|m| {
                let (a, b) = (m.at.min(m.at + dt), m.at.max(m.at + dt));
                // Not the other half of its own step.
                a < q.at && q.at < b
            })
        };
        let kept = p.iter().enumerate().filter(|(i, q)| moved(i) || !passed(q));
        let points =
            kept.map(
                |(i, q)| {
                    if moved(&i) { Point { at: q.at + dt, value: (q.value + dv).clamp(0.0, 1.0), ..*q } } else { *q }
                },
            );
        self.points = Arc::new(points.collect());
        self.tidy();
    }

    /// Applies `f` to the times (from the start of the range) and values of a range. `f` may
    /// take points out of the range: those there are replaced.
    pub fn transform(&mut self, r: TickRange, f: impl Fn(Ticks, f64) -> (Ticks, f64)) {
        let mut new: Vec<Point> = self.slice(r);
        for p in &mut new {
            let (at, value) = f(p.at, p.value);
            let at = if r.start < Ticks::ZERO { at } else { at.max(Ticks::ZERO - r.start) };
            (p.at, p.value) = (at, value.clamp(0.0, 1.0));
        }
        if new.first().map(|p| p.at) > new.last().map(|p| p.at) {
            // Turned around: each bend goes with the segment before.
            new.reverse();
            let n = new.len();
            for i in 0..n {
                new[i].curve = if i + 1 < n { -new[i + 1].curve } else { 0.0 };
            }
        }
        let (a, b) = (new[0].at, new[new.len() - 1].at);
        self.clear(r);
        let at = r.start + a;
        new.iter_mut().for_each(|p| p.at = p.at - a);
        self.write(TickRange { start: at, len: b - a }, &new);
    }

    /// Fewer points in a range, with an error of at most `tolerance`.
    pub fn simplify(&mut self, r: TickRange, tolerance: f64) {
        if self.stepped || r.is_empty() || self.is_empty() {
            return;
        }
        let points = self.slice(r);
        let mut out = Vec::new();
        let mut from = 0;
        for i in 1..points.len() {
            // Steps stay.
            if i + 1 == points.len() || points[i].at == points[i + 1].at {
                if i > from {
                    reduce(&points[from..=i], tolerance, &mut out);
                }
                out.push(Point { curve: 0.0, ..points[i] });
                from = i + 1;
            }
        }
        self.write(r, &out);
    }

    /// Makes room at `t`: what follows is later by `len`.
    pub fn insert_time(&mut self, t: Ticks, len: Ticks) {
        if self.is_empty() {
            return;
        }
        let (left, right) = (self.value_before(t), self.value_at(t));
        self.split(t);
        let bend = self.points.iter().rev().find(|p| p.at == t).map_or(0.0, |p| p.curve);
        let mut out: Vec<Point> = self.points.iter().filter(|p| p.at < t).copied().collect();
        out.push(Point::new(t, left));
        out.push(Point::new(t + len, left));
        out.push(Point { at: t + len, value: right, curve: bend });
        out.extend(self.points.iter().filter(|p| p.at > t).map(|p| Point { at: p.at + len, ..*p }));
        self.points = Arc::new(out);
        self.tidy();
    }

    /// Takes a range of time out: what follows comes earlier.
    pub fn delete_time(&mut self, r: TickRange) {
        if self.is_empty() {
            return;
        }
        self.clear(r);
        let points = self.points.iter().map(|p| if p.at >= r.end() { Point { at: p.at - r.len, ..*p } } else { *p });
        self.points = Arc::new(points.collect());
        self.tidy();
    }
}

/// Largest distance between points and one bent segment from the first to the last. The
/// middle of each piece is looked at as well.
fn misfit(p: &[Point], curve: f64) -> (f64, usize) {
    let (a, b) = (p[0], p[p.len() - 1]);
    let len = (b.at - a.at).0 as f64;
    let fit = |t: f64| a.value + (b.value - a.value) * bend(t / len, curve);
    let mut worst = (0.0, p.len() / 2);
    for (i, w) in p.windows(2).enumerate() {
        let (t0, t1) = ((w[0].at - a.at).0 as f64, (w[1].at - a.at).0 as f64);
        let middle = w[0].value + (w[1].value - w[0].value) * bend(0.5, w[0].curve);
        let off = [(t1, w[1].value, i + 1), ((t0 + t1) / 2.0, middle, i + 1)];
        for (t, v, k) in off {
            let e = (fit(t) - v).abs();
            if e > worst.0 {
                worst = (e, k);
            }
        }
    }
    worst
}

/// The bend that passes closest to the points.
fn best_bend(p: &[Point]) -> f64 {
    let (mut a, mut b) = (-MAX_CURVE, MAX_CURVE);
    for _ in 0..40 {
        let (x, y) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
        if misfit(p, x).0 < misfit(p, y).0 { b = y } else { a = x }
    }
    (a + b) / 2.0
}

/// Pushes the start of each segment that follows the points closely enough.
fn reduce(p: &[Point], tolerance: f64, out: &mut Vec<Point>) {
    if p[0].at == p[p.len() - 1].at {
        out.push(p[0]);
        return;
    }
    let bent = if misfit(p, 0.0).0 <= tolerance { 0.0 } else { best_bend(p) };
    let (error, at) = misfit(p, bent);
    if p.len() <= 2 {
        out.push(p[0]);
    } else if error <= tolerance {
        out.push(Point { curve: bent, ..p[0] });
    } else {
        let at = at.clamp(1, p.len() - 2);
        reduce(&p[..=at], tolerance, out);
        reduce(&p[at..], tolerance, out);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Sine,
    Triangle,
    Saw,
    InverseSaw,
    Square,
    /// From the value before to the top, or to the bottom.
    RampUp,
    RampDown,
    /// From the top, or from the bottom, to the value after.
    FromTop,
    FromBottom,
    Adsr,
}

impl Shape {
    pub const ALL: [Shape; 10] = [
        Shape::Sine,
        Shape::Triangle,
        Shape::Saw,
        Shape::InverseSaw,
        Shape::Square,
        Shape::RampUp,
        Shape::RampDown,
        Shape::FromTop,
        Shape::FromBottom,
        Shape::Adsr,
    ];

    /// The shape over `len`, between the values around it.
    fn points(self, len: Ticks, before: f64, after: f64) -> Vec<Point> {
        let p = |x: f64, value: f64| Point::new(Ticks((len.0 as f64 * x).round() as i64), value);
        let c = |x: f64, value: f64, curve: f64| Point { curve, ..p(x, value) };
        match self {
            Shape::Sine => {
                let at = |x: f64| 0.5 + 0.5 * (std::f64::consts::TAU * x).sin();
                const N: usize = 16;
                let sampled = |i: usize| {
                    let (a, b) = (i as f64 / N as f64, (i + 1) as f64 / N as f64);
                    let fine: Vec<Point> = (0..=8).map(|k| a + (b - a) * k as f64 / 8.0).map(|x| p(x, at(x))).collect();
                    let flat = (at(b) - at(a)).abs() < 1e-3 || len.0 < 1_024;
                    c(a, at(a), if flat { 0.0 } else { best_bend(&fine) })
                };
                (0..N).map(sampled).chain([p(1.0, 0.5)]).collect()
            }
            Shape::Triangle => vec![p(0.0, 0.0), p(0.5, 1.0), p(1.0, 0.0)],
            Shape::Saw => vec![p(0.0, 0.0), p(1.0, 1.0)],
            Shape::InverseSaw => vec![p(0.0, 1.0), p(1.0, 0.0)],
            Shape::Square => vec![p(0.0, 1.0), p(0.5, 1.0), p(0.5, 0.0), p(1.0, 0.0)],
            Shape::RampUp => vec![p(0.0, before), p(1.0, 1.0)],
            Shape::RampDown => vec![p(0.0, before), p(1.0, 0.0)],
            Shape::FromTop => vec![p(0.0, 1.0), p(1.0, after)],
            Shape::FromBottom => vec![p(0.0, 0.0), p(1.0, after)],
            Shape::Adsr => vec![c(0.0, 0.0, -3.0), c(0.15, 1.0, -3.0), p(0.4, 0.5), c(0.75, 0.5, -3.0), p(1.0, 0.0)],
        }
    }
}

impl Envelope {
    /// Draws a shape in a range. Switches only take the square one.
    pub fn insert_shape(&mut self, r: TickRange, shape: Shape) {
        if r.is_empty() || self.stepped && shape != Shape::Square {
            return;
        }
        let points = shape.points(r.len, self.value_before(r.start), self.value_at(r.end()));
        self.write(r, &points);
    }
}

/// Maps cannot have such keys in the file.
pub(crate) mod pairs {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(m: &BTreeMap<ParamId, Envelope>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(m)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<ParamId, Envelope>, D::Error> {
        Ok(Vec::deserialize(d)?.into_iter().collect())
    }
}

/// Where a parameter is, by hand. `None`: the track does not have it, or the document does not
/// know its value.
pub fn value(t: &Track, id: ParamId) -> Option<f64> {
    let pan = |x: f32| (x as f64 + 1.0) / 2.0;
    let switch = |on: bool| if on { 1.0 } else { 0.0 };
    match (id, t.mixer.pan) {
        (ParamId::Volume, _) => Some(level_pos(t.mixer.volume_db, MAX_VOLUME_DB)),
        (ParamId::Pan, Pan::Stereo(x)) => Some(pan(x)),
        (ParamId::PanLeft, Pan::Split { left, .. }) => Some(pan(left)),
        (ParamId::PanRight, Pan::Split { right, .. }) => Some(pan(right)),
        (ParamId::Send(r), _) => match t.mixer.sends.get(&r) {
            Some(db) => Some(level_pos(*db, MAX_SEND_DB)),
            // A return's send must be enabled first.
            None => matches!(t.kind, TrackKind::Audio | TrackKind::Midi | TrackKind::Group).then_some(0.0),
        },
        (ParamId::TrackOn, _) => (t.kind != TrackKind::Main).then(|| switch(t.active)),
        (ParamId::DeviceOn(d), _) => Some(switch(t.item(d)?.on())),
        (ParamId::Device(d, k), _) => t.item(d)?.value(k),
        _ => None,
    }
}

/// Puts a parameter somewhere, by hand. `None` takes back what the document knew.
pub fn set_value(t: &mut Track, id: ParamId, v: Option<f64>) {
    let pan = |v: f64| (v * 2.0 - 1.0) as f32;
    match (id, v) {
        (ParamId::Volume, Some(v)) => t.mixer.volume_db = level_at(v, MAX_VOLUME_DB),
        (ParamId::Pan, Some(v)) => {
            if let Pan::Stereo(x) = &mut t.mixer.pan {
                *x = pan(v);
            }
        }
        (ParamId::PanLeft | ParamId::PanRight, Some(v)) => {
            if let Pan::Split { left, right } = &mut t.mixer.pan {
                *(if id == ParamId::PanLeft { left } else { right }) = pan(v);
            }
        }
        (ParamId::Send(r), Some(v)) => {
            if v > 0.0 || t.mixer.sends.contains_key(&r) {
                t.mixer.sends.insert(r, level_at(v, MAX_SEND_DB));
            }
        }
        (ParamId::TrackOn, Some(v)) => t.active = v >= 0.5,
        (ParamId::DeviceOn(d), Some(v)) => {
            if let Some(d) = rack::device_mut(&mut t.chain, d) {
                d.on = v >= 0.5;
            } else if let Some(c) = rack::chain_mut(&mut t.chain, d) {
                c.on = v >= 0.5;
            }
        }
        (ParamId::Device(d, k), v) => {
            if let Some(d) = rack::device_mut(&mut t.chain, d) {
                d.set_value(k, v);
            } else if let (Some(c), Some(v)) = (rack::chain_mut(&mut t.chain, d), v) {
                c.set_value(k, v);
            }
        }
        _ => {}
    }
}

/// Copies one parameter exactly.
fn restore(to: &mut Track, from: &Track, id: ParamId) {
    match id {
        ParamId::Volume => to.mixer.volume_db = from.mixer.volume_db,
        ParamId::Pan | ParamId::PanLeft | ParamId::PanRight => match (&mut to.mixer.pan, from.mixer.pan) {
            (Pan::Stereo(a), Pan::Stereo(b)) => *a = b,
            (Pan::Split { left, .. }, Pan::Split { left: b, .. }) if id == ParamId::PanLeft => *left = b,
            (Pan::Split { right, .. }, Pan::Split { right: b, .. }) if id == ParamId::PanRight => *right = b,
            _ => {}
        },
        ParamId::Send(r) => match from.mixer.sends.get(&r) {
            Some(db) => drop(to.mixer.sends.insert(r, *db)),
            None => drop(to.mixer.sends.remove(&r)),
        },
        _ => set_value(to, id, value(from, id)),
    }
}

/// Every parameter of a track whose value the document knows.
fn known(t: &Track) -> Vec<ParamId> {
    let mut v = vec![ParamId::Volume, ParamId::Pan, ParamId::PanLeft, ParamId::PanRight, ParamId::TrackOn];
    v.extend(t.mixer.sends.keys().map(|r| ParamId::Send(*r)));
    for i in rack::items(&t.chain) {
        let id = i.id();
        v.push(ParamId::DeviceOn(id));
        let params: Vec<u32> = match i {
            Item::Device(d) => match &d.kind {
                DeviceKind::Plugin(p) => p.now.values.keys().copied().collect(),
                DeviceKind::Native(n) => (0..n.model.specs().len() as u32).collect(),
                DeviceKind::Rack(_) => (0..=rack::SELECTOR).collect(),
                DeviceKind::Probe(_) => Vec::new(),
            },
            Item::Chain(c) => (0..rack::SEND + c.sends.len() as u32).collect(),
        };
        v.extend(params.into_iter().map(|k| ParamId::Device(id, k)));
    }
    v
}

impl Track {
    /// The envelope that drives a parameter now.
    pub fn active_envelope(&self, id: ParamId) -> Option<&Envelope> {
        self.automation.get(&id).filter(|_| !self.suspended.contains(&id))
    }

    pub fn active_envelopes(&self) -> impl Iterator<Item = (ParamId, &Envelope)> {
        self.automation.iter().filter(|(k, _)| !self.suspended.contains(k)).map(|(k, e)| (*k, e))
    }

    /// The track with its controls where the automation puts them at `t`.
    pub fn heard(&self, t: Ticks) -> Track {
        let mut out = self.clone();
        for (id, e) in self.active_envelopes() {
            set_value(&mut out, id, Some(e.value_at(t)));
        }
        out
    }
}

/// A parameter moved by hand while recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub track: TrackId,
    pub param: ParamId,
    pub value: f64,
}

/// The project with its controls where they are heard at `t`: where automation puts them, or
/// where the user holds them.
pub fn heard(p: &Project, t: Ticks, held: &[Move]) -> Project {
    let mut out = p.clone();
    for track in out.all_tracks_mut() {
        let mine: Vec<&Move> = held.iter().filter(|m| m.track == track.id && m.param != ParamId::Tempo).collect();
        if mine.is_empty() && track.active_envelopes().next().is_none() {
            continue;
        }
        let mut now = track.heard(t);
        mine.iter().for_each(|m| set_value(&mut now, m.param, Some(m.value)));
        *track = Arc::new(now);
        rack::settle(track);
    }
    out.tempo.bpm = p.tempo.bpm_at(t);
    if let Some(m) = held.iter().find(|m| m.param == ParamId::Tempo) {
        out.tempo.bpm = m.value;
    }
    out
}

/// Applies what the user does to the controls as they are heard at `t`; `held` are those
/// being recorded. An automated parameter that is moved is suspended at its new value; while
/// `recording`, moves are returned instead, and the document keeps its values. The value of
/// the tempo is in BPM.
pub fn touch(p: &mut Project, t: Ticks, recording: bool, held: &[Move], f: impl FnOnce(&mut Project)) -> Vec<Move> {
    let before = p.clone();
    let heard = heard(&before, t, held);
    let mut after = heard.clone();
    f(&mut after);
    let mut moves = Vec::new();
    for a in after.all_tracks_mut() {
        let (Some(h), Some(b)) = (heard.track(a.id), before.track(a.id)) else { continue };
        if Arc::ptr_eq(a, h) {
            *a = b.clone();
            continue;
        }
        let mut ids: BTreeSet<ParamId> = known(a).into_iter().chain(known(h)).collect();
        ids.extend(b.automation.keys());
        let a = Arc::make_mut(a);
        for id in ids {
            let (was, now) = (value(h, id), value(a, id));
            let automated = b.active_envelope(id).is_some() && a.automation.contains_key(&id);
            let is_held = held.iter().any(|m| (m.track, m.param) == (b.id, id));
            if was == now {
                if automated || is_held {
                    restore(a, b, id);
                }
            } else if recording && let Some(value) = now {
                restore(a, b, id);
                moves.push(Move { track: b.id, param: id, value });
            } else if automated {
                a.suspended.insert(id);
            }
        }
    }
    if after.tempo.bpm == heard.tempo.bpm {
        after.tempo.bpm = before.tempo.bpm;
    } else if recording {
        moves.push(Move { track: crate::project::MAIN, param: ParamId::Tempo, value: after.tempo.bpm });
        after.tempo.bpm = before.tempo.bpm;
    } else if before.tempo.active_points().is_some() && after.tempo.points == before.tempo.points {
        after.tempo.suspended = true;
    }
    *p = after;
    moves
}

/// The project as it sounds while the user holds controls and records them.
pub fn with_held(p: &Project, held: &[Move]) -> Project {
    let mut p = p.clone();
    for m in held {
        if m.param == ParamId::Tempo {
            p.tempo.bpm = m.value;
            p.tempo.suspended = true;
        } else if let Some(t) = crate::edit::track_mut(&mut p, m.track) {
            set_value(t, m.param, Some(m.value));
            t.suspended.insert(m.param);
        }
    }
    p
}

/// A parameter that is recorded.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub track: TrackId,
    pub param: ParamId,
    pub stepped: bool,
    /// Its value until now, when the document does not hold it.
    pub base: Option<f64>,
}

/// Writes recorded values, from the start of `r`, in the envelope of a parameter. Without
/// one, the parameter had the document's value until then, and keeps the last one afterwards.
/// `tolerance`: how far the envelope may pass from what was recorded.
pub fn write_take(p: &mut Project, to: Target, r: TickRange, points: &[Point], tolerance: f64) {
    let Target { track, param: id, stepped, base } = to;
    let Some(last) = points.last() else { return };
    let first = base.unwrap_or(points[0].value);
    let mut e = envelope(p, track, id).unwrap_or_else(|| {
        let base = match id {
            ParamId::Tempo => Some(tempo_pos(p, p.tempo.bpm)),
            _ => p.track(track).and_then(|t| value(t, id)),
        };
        let base = base.unwrap_or(first);
        let end = Point::new(r.end(), base);
        // The step to the last value, which holds.
        let from = if stepped { Point::new(Ticks::ZERO, base) } else { end };
        Envelope::new(vec![from, Point::new(r.end(), last.value)], stepped)
    });
    if stepped {
        // The last value holds until the next point.
        let kept = e.points.iter().filter(|q| q.at < r.start || q.at > r.end()).copied();
        let new = points.iter().map(|q| Point { at: q.at + r.start, ..*q });
        e = Envelope::new(kept.chain(new).collect(), true);
    } else {
        e.write(r, points);
        if tolerance > 0.0 {
            e.simplify(r, tolerance);
        }
    }
    set_envelope(p, track, id, e);
    re_enable(p, Some((track, id)));
}

/// Place of a tempo between the bounds shown.
pub fn tempo_pos(p: &Project, bpm: f64) -> f64 {
    let (lo, hi) = p.tempo_range;
    (bpm - lo) / (hi - lo)
}

pub fn tempo_at(p: &Project, pos: f64) -> f64 {
    let (lo, hi) = p.tempo_range;
    lo + pos * (hi - lo)
}

/// The envelope of a parameter. That of the tempo is made from the tempo map, over the range
/// the song shows it in.
pub fn envelope(p: &Project, track: TrackId, id: ParamId) -> Option<Envelope> {
    if id != ParamId::Tempo {
        return p.track(track)?.automation.get(&id).cloned();
    }
    let (lo, hi) = p.tempo_range;
    let shown = p.tempo.shown_points();
    let points = shown.iter().map(|q| Point::new(q.at, (q.bpm - lo) / (hi - lo)));
    // As it is: a tempo out of the shown range must stay.
    (!shown.is_empty()).then(|| Envelope { points: Arc::new(points.collect()), stepped: false })
}

/// Gives a parameter an envelope, or takes it away when it has no points.
pub fn set_envelope(p: &mut Project, track: TrackId, id: ParamId, e: Envelope) {
    if id == ParamId::Tempo {
        if !p.tempo.led.is_empty() {
            // It comes from the clips that lead.
            return;
        }
        let (lo, hi) = p.tempo_range;
        let old = p.tempo.points.clone();
        let points = e.points.iter().map(|q| {
            let bpm = lo + q.value * (hi - lo);
            // Those that did not move keep their exact tempo, even outside of what is shown.
            let same = old.iter().find(|o| o.at == q.at && (o.bpm.clamp(lo, hi) - bpm).abs() < 1e-6);
            TempoPoint { at: q.at, bpm: same.map_or(bpm, |o| o.bpm) }
        });
        p.tempo.points = points.collect();
        if e.is_empty() {
            p.tempo.suspended = false;
        }
        return;
    }
    let Some(t) = crate::edit::track_mut(p, track) else { return };
    if e.is_empty() {
        t.automation.remove(&id);
        t.suspended.remove(&id);
    } else {
        t.automation.insert(id, e);
    }
}

pub fn is_suspended(p: &Project, track: TrackId, id: ParamId) -> bool {
    match id {
        ParamId::Tempo => p.tempo.suspended && p.tempo.led.is_empty() && !p.tempo.points.is_empty(),
        _ => p.track(track).is_some_and(|t| t.suspended.contains(&id)),
    }
}

pub fn any_suspended(p: &Project) -> bool {
    p.tempo.suspended || p.all_tracks().any(|t| !t.suspended.is_empty())
}

/// "Re-Enable Automation": of one parameter, or of all.
pub fn re_enable(p: &mut Project, only: Option<(TrackId, ParamId)>) {
    if only.is_none_or(|o| o.1 == ParamId::Tempo) {
        p.tempo.suspended = false;
    }
    for t in p.all_tracks_mut().filter(|t| !t.suspended.is_empty()) {
        match only {
            Some((id, param)) if id == t.id && t.suspended.contains(&param) => {
                Arc::make_mut(t).suspended.remove(&param);
            }
            Some(_) => {}
            None => Arc::make_mut(t).suspended.clear(),
        }
    }
}

/// Automation of a range, by parameter, from its start.
pub type Lanes = Vec<(ParamId, Vec<Point>)>;

pub fn copy(t: &Track, r: TickRange) -> Lanes {
    t.automation.iter().map(|(id, e)| (*id, e.slice(r))).collect()
}

/// Whether a track has the control.
fn has(t: &Track, id: ParamId) -> bool {
    match id {
        // The document does not know all the parameters of a plug-in.
        ParamId::Device(d, _) if t.item(d).and_then(Item::device).is_some_and(|d| d.plugin().is_some()) => true,
        _ => value(t, id).is_some(),
    }
}

/// Writes copied automation on a track, for the parameters it has.
pub fn paste(t: &mut Track, r: TickRange, lanes: &Lanes) {
    for (id, points) in lanes.iter().filter(|(id, _)| has(t, *id)).collect::<Vec<_>>() {
        // A new envelope starts from where the control is.
        let base = value(t, *id);
        let e = t.automation.entry(*id).or_insert_with(|| {
            let from = base.map(|v| Point::new(Ticks::ZERO, v));
            Envelope::new(from.into_iter().collect(), id.is_switch())
        });
        e.write(r, points);
    }
}

pub fn clear(t: &mut Track, r: TickRange) {
    t.automation.values_mut().for_each(|e| e.clear(r));
}

/// Applies `f` to every envelope of the song, tempo included.
pub fn for_all(p: &mut Project, f: impl Fn(&mut Envelope)) {
    for t in p.all_tracks_mut().filter(|t| !t.automation.is_empty()) {
        Arc::make_mut(t).automation.values_mut().for_each(&f);
    }
    if !p.tempo.points.is_empty() {
        let (lo, hi) = (crate::time::MIN_BPM, crate::time::MAX_BPM);
        let points = p.tempo.points.iter().map(|q| Point::new(q.at, (q.bpm - lo) / (hi - lo)));
        let mut e = Envelope { points: Arc::new(points.collect()), stepped: false };
        f(&mut e);
        let round = |b: f64| (b * 1e9).round() / 1e9;
        let points = e.points.iter().map(|q| TempoPoint { at: q.at, bpm: round(lo + q.value * (hi - lo)) });
        p.tempo.points = points.collect();
    }
}

/// Sends the envelopes of devices to the track they are on now, then drops those of what no
/// longer exists.
pub fn follow(p: &mut Project) {
    let mut lost: Vec<(ParamId, Envelope, bool)> = Vec::new();
    for t in p.all_tracks() {
        let gone = |id: &ParamId| id.device().is_some_and(|d| t.item(d).is_none());
        let e = t.automation.iter().filter(|(id, _)| gone(id));
        lost.extend(e.map(|(id, e)| (*id, e.clone(), t.suspended.contains(id))));
    }
    for (id, e, waits) in lost {
        let home = p.all_tracks_mut().find(|t| id.device().is_some_and(|d| t.item(d).is_some()));
        if let Some(t) = home.map(Arc::make_mut) {
            t.automation.insert(id, e);
            if waits {
                t.suspended.insert(id);
            }
        }
    }
    clean(p);
}

/// Drops the envelopes of what no longer exists.
pub fn clean(p: &mut Project) {
    let returns: Vec<TrackId> = p.returns.iter().map(|r| r.id).collect();
    for t in p.all_tracks_mut() {
        rack::clean(t);
        let there = |id: &ParamId| match id {
            ParamId::Send(r) => returns.contains(r),
            _ => id.device().is_none_or(|d| t.item(d).is_some()),
        };
        if t.automation.keys().chain(&t.suspended).all(there) {
            continue;
        }
        let dead: Vec<ParamId> = t.automation.keys().chain(&t.suspended).filter(|id| !there(id)).copied().collect();
        let t = Arc::make_mut(t);
        t.automation.retain(|id, _| !dead.contains(id));
        t.suspended.retain(|id| !dead.contains(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{add_track, track_mut};

    fn q(n: f64) -> Ticks {
        Ticks::from_quarters(n)
    }

    fn env(points: &[(f64, f64, f64)]) -> Envelope {
        Envelope::new(points.iter().map(|&(t, v, c)| Point { at: q(t), value: v, curve: c }).collect(), false)
    }

    fn range(a: f64, b: f64) -> TickRange {
        TickRange::new(q(a), q(b))
    }

    fn close(a: &Envelope, b: &Envelope, shift: f64, from: f64, to: f64) {
        for i in 1..200 {
            let t = from + (to - from) * i as f64 / 200.0;
            let (x, y) = (a.value_at(q(t)), b.value_at(q(t + shift)));
            assert!((x - y).abs() < 1e-6, "at {t}: {x} {y}");
        }
    }

    #[test]
    fn cutting_and_moving_a_part_keeps_its_shape_and_the_rest() {
        let e = env(&[
            (0.0, 0.2, 4.0),
            (4.0, 1.0, -6.0),
            (8.0, 0.0, 0.0),
            (8.0, 0.7, 0.0),
            (12.0, 0.1, 2.0),
            (16.0, 0.9, 0.0),
        ]);
        let mut s = e.clone();
        for t in [1.0, 2.5, 5.0, 11.0] {
            s.split(q(t));
        }
        close(&e, &s, 0.0, 0.0, 16.0);
        // A step inside, a bend cut at both ends.
        let part = e.slice(range(5.0, 10.0));
        let mut d = e.clone();
        d.write(range(20.0, 25.0), &part);
        close(&e, &d, 15.0, 5.0, 10.0);
        close(&e, &d, 0.0, 0.0, 20.0);
        let mut c = e.clone();
        c.clear(range(5.0, 10.0));
        close(&e, &c, 0.0, 0.0, 5.0);
        close(&e, &c, 0.0, 10.0, 16.0);
        // Room for time, and back.
        let mut i = e.clone();
        i.insert_time(q(6.0), q(3.0));
        close(&e, &i, 3.0, 6.0, 16.0);
        assert!((i.value_at(q(7.0)) - e.value_at(q(6.0))).abs() < 1e-9);
        i.delete_time(range(6.0, 9.0));
        close(&e, &i, 0.0, 0.0, 16.0);
    }

    #[test]
    fn points_pushed_over_others_replace_them() {
        let mut e = env(&[(0.0, 0.0, 0.0), (1.0, 0.5, 0.0), (2.0, 0.6, 0.0), (3.0, 1.0, 0.0)]);
        e.move_points(&[1], q(1.5), 0.25);
        let p: Vec<_> = e.points.iter().map(|p| (p.at.as_quarters(), p.value)).collect();
        assert_eq!(p, [(0.0, 0.0), (2.5, 0.75), (3.0, 1.0)]);
        // Not before the song, not past the top.
        e.move_points(&[1, 2], q(-9.0), 0.5);
        let p: Vec<_> = e.points.iter().map(|p| (p.at.as_quarters(), p.value)).collect();
        assert_eq!(p, [(0.0, 1.0), (0.5, 1.0)]);
    }

    #[test]
    fn stretching_backwards_mirrors() {
        let e = env(&[(0.0, 0.5, 0.0), (4.0, 0.5, 0.0), (4.0, 0.0, 3.0), (8.0, 1.0, 0.0), (8.0, 0.5, 0.0)]);
        let mut m = e.clone();
        m.transform(range(4.0, 8.0), |t, v| (q(4.0) - t, v));
        for i in 1..40 {
            let t = i as f64 / 10.0;
            let (a, b) = (e.value_at(q(4.0 + t)), m.value_at(q(8.0 - t)));
            assert!((a - b).abs() < 1e-6, "{t}: {a} {b}");
        }
        assert_eq!(m.value_at(q(3.0)), 0.5);
        assert_eq!(m.value_at(q(9.0)), 0.5);
    }

    #[test]
    fn a_dense_envelope_becomes_a_few_bent_segments() {
        let target = env(&[(0.0, 0.1, 5.0), (4.0, 0.9, -3.0), (8.0, 0.2, 0.0)]);
        let dense: Vec<Point> =
            (0..=800).map(|i| q(i as f64 / 100.0)).map(|t| Point::new(t, target.value_at(t))).collect();
        let mut e = Envelope::new(dense, false);
        e.simplify(range(0.0, 8.0), 0.005);
        assert!(e.points.len() <= 6, "{}", e.points.len());
        for i in 0..800 {
            let t = q(i as f64 / 100.0);
            assert!((e.value_at(t) - target.value_at(t)).abs() < 0.01);
        }
    }

    #[test]
    fn shapes_fill_their_range_only() {
        for shape in Shape::ALL {
            let mut e = env(&[(0.0, 0.3, 0.0), (16.0, 0.3, 0.0)]);
            e.insert_shape(range(4.0, 8.0), shape);
            assert!((e.value_at(q(3.9)) - 0.3).abs() < 1e-9 && (e.value_at(q(8.1)) - 0.3).abs() < 1e-9, "{shape:?}");
        }
        let mut e = env(&[(0.0, 0.3, 0.0)]);
        e.insert_shape(range(0.0, 4.0), Shape::Sine);
        for i in 0..100 {
            let x = i as f64 / 100.0;
            let sine = 0.5 + 0.5 * (std::f64::consts::TAU * x).sin();
            assert!((e.value_at(q(4.0 * x)) - sine).abs() < 0.01, "{x}");
        }
    }

    #[test]
    fn moving_an_automated_control_suspends_it_and_nothing_else() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Audio, None);
        set_envelope(&mut p, t, ParamId::Volume, env(&[(0.0, 0.0, 0.0), (4.0, 1.0, 0.0)]));
        set_envelope(&mut p, t, ParamId::Pan, env(&[(0.0, 0.0, 0.0), (4.0, 1.0, 0.0)]));
        track_mut(&mut p, t).unwrap().mixer.volume_db = -20.0;
        let doc = p.clone();
        // From where it is heard, not from where the document left it.
        let louder = |p: &mut Project| track_mut(p, t).unwrap().mixer.volume_db -= 3.0;
        assert!(touch(&mut p, q(4.0), false, &[], louder).is_empty());
        let track = p.track(t).unwrap();
        assert_eq!(track.mixer.volume_db, MAX_VOLUME_DB - 3.0);
        assert_eq!((track.suspended.len(), track.mixer.pan), (1, Pan::Stereo(0.0)));
        assert!(any_suspended(&p) && is_suspended(&p, t, ParamId::Volume));
        re_enable(&mut p, None);
        assert_eq!(p.track(t).unwrap().heard(q(2.0)).mixer.volume_db, level_at(0.5, MAX_VOLUME_DB));
        // While recording, the document keeps its values.
        let mut p = doc.clone();
        let moves = touch(&mut p, q(4.0), true, &[], louder);
        assert_eq!((moves.len(), moves[0].param, &p), (1, ParamId::Volume, &doc));
        // Held where it was put, it goes on from there.
        let next = touch(&mut p, q(4.0), true, &moves, louder);
        assert!((level_at(next[0].value, MAX_VOLUME_DB) - (MAX_VOLUME_DB - 6.0)).abs() < 1e-3);
        assert!(touch(&mut p, q(4.0), true, &moves, |_| ()).is_empty());
        assert_eq!(p, doc);
        // Something else on the track leaves the automation alone.
        touch(&mut p, q(1.0), false, &[], |p| track_mut(p, t).unwrap().name = "x".into());
        assert!(!any_suspended(&p));
        assert_eq!(p.track(t).unwrap().mixer, doc.track(t).unwrap().mixer);
    }

    #[test]
    fn automation_goes_with_the_clips_unless_it_is_locked() {
        use crate::edit::{add_midi_clip, copy, duplicate, move_clips, paste};
        for locked in [false, true] {
            let mut p = Project { lock_envelopes: locked, ..Default::default() };
            let a = add_track(&mut p, TrackKind::Midi, None);
            let b = add_track(&mut p, TrackKind::Midi, None);
            let clip = add_midi_clip(&mut p, a, range(4.0, 8.0)).unwrap();
            let e = env(&[(0.0, 0.2, 0.0), (4.0, 0.2, 2.0), (6.0, 0.9, 0.0), (8.0, 0.4, 0.0), (8.0, 0.2, 0.0)]);
            set_envelope(&mut p, a, ParamId::Volume, e.clone());
            let start = p.clone();
            // Later, on the other track: it had no automation there.
            move_clips(&mut p, &[clip], q(8.0), 1, false);
            let there = p.track(b).unwrap().automation.get(&ParamId::Volume).cloned();
            let here = &p.track(a).unwrap().automation[&ParamId::Volume];
            if locked {
                assert_eq!((there, here), (None, &e));
                continue;
            }
            close(&e, &there.unwrap(), 8.0, 4.0, 8.0);
            assert_eq!(here.value_at(q(6.0)), 0.2);
            // A range copied and pasted, and a duplicate.
            let mut p = start.clone();
            let c = copy(&p, &[a], range(5.0, 7.0));
            paste(&mut p, &c, a, q(20.0));
            close(&e, &p.track(a).unwrap().automation[&ParamId::Volume], 15.0, 5.0, 7.0);
            duplicate(&mut p, &[a], range(4.0, 8.0));
            close(&e, &p.track(a).unwrap().automation[&ParamId::Volume], 4.0, 4.0, 8.0);
        }
    }

    #[test]
    fn device_automation_follows_the_device() {
        use crate::arrangement::{DeviceKind, Probe};
        use crate::edit::{delete_devices, duplicate_track, insert_device, place_devices};
        let mut p = Project::default();
        let a = add_track(&mut p, TrackKind::Audio, None);
        let b = add_track(&mut p, TrackKind::Audio, None);
        let d = insert_device(&mut p, a, 0, DeviceKind::Probe(Probe::Invert)).unwrap();
        set_envelope(&mut p, a, ParamId::DeviceOn(d), Envelope::new(vec![Point::new(q(1.0), 0.0)], true));
        let copy = duplicate_track(&mut p, a).unwrap();
        let t = p.track(copy).unwrap();
        assert_eq!(t.automation.keys().copied().collect::<Vec<_>>(), [ParamId::DeviceOn(t.chain[0].id)]);
        place_devices(&mut p, &[d], b, 0, false);
        assert!(p.track(a).unwrap().automation.is_empty());
        assert_eq!(p.track(b).unwrap().automation.len(), 1);
        delete_devices(&mut p, &[d]);
        assert!(p.track(b).unwrap().automation.is_empty());
    }

    fn target(track: TrackId, param: ParamId, stepped: bool) -> Target {
        Target { track, param, stepped, base: None }
    }

    #[test]
    fn a_recorded_move_ends_on_what_was_there_or_holds() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Audio, None);
        track_mut(&mut p, t).unwrap().mixer.volume_db = 0.0;
        let zero = level_pos(0.0, MAX_VOLUME_DB);
        let line: Vec<Point> = (0..=100).map(|i| Point::new(q(i as f64 / 50.0), 0.1 + i as f64 / 200.0)).collect();
        write_take(&mut p, target(t, ParamId::Volume, false), range(4.0, 6.0), &line, 0.005);
        let e = p.track(t).unwrap().automation[&ParamId::Volume].clone();
        assert_eq!((e.value_at(q(3.9)), e.value_at(q(4.0)), e.value_at(q(9.0))), (zero, 0.1, 0.6));
        assert!(e.points.len() <= 4, "{:?}", e.points);
        // Over an envelope: back to it at the end.
        write_take(
            &mut p,
            target(t, ParamId::Volume, false),
            range(8.0, 9.0),
            &[Point::new(q(0.0), 0.9), Point::new(q(1.0), 0.9)],
            0.005,
        );
        let e = &p.track(t).unwrap().automation[&ParamId::Volume];
        assert_eq!((e.value_at(q(7.9)), e.value_at(q(8.5)), e.value_at(q(9.0))), (0.6, 0.9, 0.6));
        // A switch holds until the next point.
        for (at, v) in [(2.0, 0.0), (6.0, 1.0)] {
            write_take(&mut p, target(t, ParamId::TrackOn, true), range(at, at), &[Point::new(q(0.0), v)], 0.0);
        }
        let e = &p.track(t).unwrap().automation[&ParamId::TrackOn];
        assert_eq!([1.0, 3.0, 5.9, 7.0].map(|t| e.value_at(q(t))), [1.0, 0.0, 0.0, 1.0]);
    }
}
