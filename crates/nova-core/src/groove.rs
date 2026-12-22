//! Grooves: the timing and the accents of a pattern, given to clips as they play
//! (`docs/spec/05-midi.md`, « Grooves »). Nothing changes in a clip until its groove is committed.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::arrangement::{Clip, ClipContent, Placement, PlacementId};
use crate::automation::{Envelope, Point};
use crate::clip_envelope::ClipParam;
use crate::edit;
use crate::note_ops::Rng;
use crate::notes::{Midi, Note};
use crate::project::{Project, TickRange};
use crate::time::Ticks;
use crate::warp::{Warp, WarpMap, WarpMarker};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GrooveId(pub u64);

/// Lengths of the grid a groove is measured against.
pub const BASES: [(&str, Ticks); 6] = [
    ("1/4", Ticks::beat(4)),
    ("1/8", Ticks::beat(8)),
    ("1/8T", Ticks::beat(12)),
    ("1/16", Ticks::beat(16)),
    ("1/16T", Ticks::beat(24)),
    ("1/32", Ticks::beat(32)),
];

pub const MAX_AMOUNT: u8 = 130;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hit {
    pub at: Ticks,
    pub velocity: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Groove {
    pub id: GrooveId,
    pub name: String,
    /// Sorted.
    pub hits: Arc<Vec<Hit>>,
    /// The pattern starts again after it.
    pub len: Ticks,
    /// One of [`BASES`].
    pub base: u8,
    /// Percents.
    pub quantize: u8,
    pub timing: u8,
    pub random: u8,
    /// -100 to 100; below zero the accents are the other way round.
    pub velocity: i8,
}

/// A groove with the amount of the set, ready to move things.
struct Feel<'a> {
    g: &'a Groove,
    base: i64,
    timing: f64,
    random: f64,
    velocity: f64,
    /// Lines of the grid in the pattern: how far from it, and how loud, what is played there is.
    lines: Vec<Option<(f64, f64)>>,
    mean: f64,
}

/// What is random is the same each time a clip plays.
fn drawn(line: i64, voice: u64) -> f64 {
    let mut r = Rng((line as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ voice.wrapping_mul(0xD1B5_4A32_D192_ED03));
    r.next()
}

impl Groove {
    pub fn new(name: &str, len: Ticks, base: u8, mut hits: Vec<Hit>) -> Groove {
        hits.sort_by_key(|h| h.at);
        Groove {
            id: GrooveId(0),
            name: name.to_owned(),
            hits: Arc::new(hits),
            len: len.max(Ticks(1)),
            base,
            quantize: 0,
            timing: 100,
            random: 0,
            velocity: 0,
        }
    }

    /// Every other note of a grid late, at `share` percent of the two (50: straight).
    pub fn swing(name: &str, base: u8, share: f64) -> Groove {
        let step = BASES[usize::from(base)].1.0;
        let late = (step as f64 * (share / 50.0 - 1.0)).round() as i64;
        let len = Ticks::quarters(4);
        let hits = (0..len.0 / step).map(|i| {
            let velocity = if i % 2 == 0 { 110 } else { 85 };
            Hit { at: Ticks(i * step + if i % 2 == 1 { late } else { 0 }), velocity }
        });
        Groove::new(name, len, base, hits.collect())
    }

    /// The same pattern and settings, whatever its name and number.
    fn same(&self, o: &Groove) -> bool {
        Groove { id: o.id, ..self.clone() } == *o
    }

    fn step(&self) -> i64 {
        BASES[usize::from(self.base).min(BASES.len() - 1)].1.0
    }

    fn feel(&self, amount: u8) -> Feel<'_> {
        let k = f64::from(amount.min(MAX_AMOUNT)) / 100.0;
        let base = self.step();
        // A pattern that does not fall on the grid goes on until it starts again.
        let count = ((self.len.0 as f64 / base as f64).round() as i64).max(1);
        let mut lines: Vec<Option<(f64, f64)>> = vec![None; count as usize];
        for h in self.hits.iter() {
            let line = (h.at.0 as f64 / base as f64).round() as i64;
            let off = (h.at.0 - line * base) as f64;
            let slot = &mut lines[line.rem_euclid(count) as usize];
            // The nearest one leads; together, the loudest is heard.
            let v = f64::from(h.velocity);
            *slot = Some(match *slot {
                Some((o, w)) if o.abs() < off.abs() => (o, w),
                Some((o, w)) if o.abs() == off.abs() => (o, w.max(v)),
                _ => (off, v),
            });
        }
        let known: Vec<f64> = lines.iter().flatten().map(|l| l.1).collect();
        Feel {
            g: self,
            base,
            timing: f64::from(self.timing) / 100.0 * k,
            random: f64::from(self.random) / 100.0 * k,
            velocity: f64::from(self.velocity) / 100.0 * k,
            mean: known.iter().sum::<f64>() / known.len().max(1) as f64,
            lines,
        }
    }
}

impl Feel<'_> {
    fn line(&self, i: i64) -> Option<(f64, f64)> {
        self.lines[i.rem_euclid(self.lines.len() as i64) as usize]
    }

    /// How far a line of the grid goes.
    fn offset(&self, i: i64) -> f64 {
        self.line(i).map_or(0.0, |l| l.0) * self.timing
    }

    /// Between two lines, what is played follows both.
    fn moved(&self, t: f64) -> f64 {
        let x = t / self.base as f64;
        let i = x.floor();
        let (a, b) = (self.offset(i as i64), self.offset(i as i64 + 1));
        t + a + (b - a) * (x - i)
    }

    fn nearest(&self, t: Ticks) -> i64 {
        (t.0 as f64 / self.base as f64).round() as i64
    }

    /// A quarter of the grid at most, on either side.
    fn random(&self, line: i64, voice: u64) -> f64 {
        if self.random == 0.0 { 0.0 } else { drawn(line, voice) * self.random * self.base as f64 / 4.0 }
    }

    fn note(&self, n: &Note) -> Note {
        let line = self.nearest(n.start);
        let straight = n.start.0 as f64 + (line * self.base - n.start.0) as f64 * f64::from(self.g.quantize) / 100.0;
        let voice = u64::from(n.key) << 32 | u64::from(n.id.0);
        let at = self.moved(straight) + self.random(line, voice);
        let accent = self.line(line).map_or(0.0, |l| (l.1 - self.mean) * self.velocity);
        let velocity = (f64::from(n.velocity) + accent).round().clamp(1.0, 127.0) as u8;
        Note { start: Ticks(at.round() as i64), velocity, ..*n }
    }

    fn midi(&self, m: &mut Midi) {
        let w = m.window;
        let mut edges = vec![w.start];
        if w.looped {
            edges.extend([w.brace.start, w.brace.end()]);
        }
        let mut notes: Vec<Note> = Vec::with_capacity(m.notes.len());
        for n in m.notes.iter() {
            let mut new = self.note(n);
            // What starts with the clip or its loop is still heard, and nothing comes twice.
            for e in &edges {
                if n.start >= *e {
                    new.start = new.start.max(*e);
                } else {
                    new.start = new.start.min(*e - Ticks(1));
                }
            }
            notes.push(new);
        }
        notes.sort_by_key(|n| (n.start, n.key, n.id));
        // A note ends where the next one of its key starts.
        let mut next = [None::<Ticks>; 128];
        for n in notes.iter_mut().rev() {
            let k = usize::from(n.key.min(127));
            if let Some(t) = next[k].filter(|t| *t > n.start) {
                n.len = n.len.min(t - n.start);
            }
            next[k] = Some(n.start);
        }
        m.notes = Arc::new(notes);
    }

    /// `sounds`: where sounds start in the file, of `frames`.
    fn audio(&self, w: &mut Warp, sounds: &[i64], frames: i64) {
        let base = self.base;
        if self.g.quantize > 0 {
            let line = |t: Ticks| Ticks(self.nearest(t) * base);
            w.map = w.map.quantized(sounds, line, f64::from(self.g.quantize) / 100.0);
        }
        if self.timing == 0.0 && self.random == 0.0 {
            return;
        }
        let (a, b) = (self.nearest(w.map.time_at(0.0)), self.nearest(w.map.time_at(frames as f64)));
        let shift = |i: i64| self.offset(i) + self.random(i, 0);
        let mut found: Vec<WarpMarker> = Vec::new();
        for i in a - 1..=b + 1 {
            let at = Ticks(i * base);
            let frame = w.map.frame_at(at);
            // The sound that is on the line, or the line when there is none.
            let near = {
                let k = sounds.partition_point(|s| (*s as f64) < frame);
                let around = sounds[k.saturating_sub(1)..(k + 1).min(sounds.len())].iter().copied();
                let time = |s: i64| (w.map.time_at(s as f64) - at).0.abs();
                around.filter(|s| time(*s) < base / 4).min_by_key(|s| time(*s))
            };
            let frame = near.unwrap_or(frame.round() as i64);
            let from = near.map_or(at, |s| w.map.time_at(s as f64));
            found.push(WarpMarker { frame, at: from + Ticks(shift(i).round() as i64) });
        }
        // What was warped between two lines goes along with them.
        let own = w.map.markers().iter().filter(|m| m.frame > 0 && m.frame < frames);
        let own: Vec<WarpMarker> = own
            .filter(|m| found.iter().all(|f| (w.map.time_at(f.frame as f64) - m.at).0.abs() > base / 8))
            .map(|m| WarpMarker { at: Ticks(self.moved(m.at.0 as f64).round() as i64), ..*m })
            .collect();
        found.extend(own);
        found.sort_by_key(|m| m.frame);
        let mut all: Vec<WarpMarker> = Vec::with_capacity(found.len());
        for m in found {
            if all.last().is_none_or(|l| m.frame > l.frame && m.at > l.at) {
                all.push(m);
            }
        }
        // Those on a line between two others are not needed.
        let mut kept: Vec<WarpMarker> = Vec::with_capacity(all.len());
        for (i, m) in all.iter().enumerate() {
            let straight = kept.last().zip(all.get(i + 1)).is_some_and(|(l, n)| {
                let due =
                    l.at.0 as f64 + (n.at - l.at).0 as f64 * (m.frame - l.frame) as f64 / (n.frame - l.frame) as f64;
                (due - m.at.0 as f64).abs() < base as f64 / 4_096.0
            });
            if !straight {
                kept.push(*m);
            }
        }
        if let Some(map) = WarpMap::new(kept) {
            w.map = map;
        }
    }

    /// Accents of an audio clip: steps of its volume, the loudest one as it is.
    fn accents(&self, range: TickRange, by: Ticks) -> Option<Envelope> {
        let top = self.lines.iter().flatten().map(|l| l.1).fold(0.0, f64::max);
        if self.velocity <= 0.0 || top <= 0.0 {
            return None;
        }
        let gain = |i: i64| 1.0 - self.velocity * (1.0 - self.line(i).map_or(self.mean, |l| l.1) / top);
        let (a, b) = (range.start.0.div_euclid(self.base), range.end().0.div_euclid(self.base) + 1);
        let mut points: Vec<Point> = Vec::new();
        for i in a..=b {
            let at = (i * self.base) as f64 + self.offset(i) + self.random(i, 0);
            let value = gain(i).clamp(0.0, 1.0);
            // Just before the sound, not to cut its start.
            let at = Ticks(at.round() as i64 - self.base / 32) + by;
            if points.last().is_none_or(|p| p.at < at && p.value != value) {
                points.push(Point::new(at, value));
            }
        }
        Some(Envelope::new(points, true))
    }
}

pub fn find(p: &Project, id: GrooveId) -> Option<&Groove> {
    p.grooves.iter().find(|g| g.id == id)
}

/// Puts a groove in the pool, unless it is there already.
pub fn add(p: &mut Project, g: &Groove) -> GrooveId {
    if let Some(there) = p.grooves.iter().find(|o| o.same(g)) {
        return there.id;
    }
    let id = GrooveId(p.alloc_id());
    p.grooves.push(Groove { id, ..g.clone() });
    id
}

/// Whether a clip can have one: audio must be warped.
pub fn takes(c: &Clip) -> bool {
    c.frozen.is_none() && (c.midi().is_some() || c.warp.is_some())
}

pub fn users(p: &Project, id: GrooveId) -> usize {
    clips(p).filter(|c| c.clip.groove == Some(id)).count()
}

pub fn clips(p: &Project) -> impl Iterator<Item = &Placement> {
    p.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1)
}

pub fn is_used(p: &Project) -> bool {
    clips(p).any(|c| c.clip.groove.is_some())
}

/// Writes the groove of a clip in it.
pub fn commit(p: &mut Project, id: PlacementId, sounds: &[i64]) {
    let new = edit::find(p, id).and_then(|(_, c)| applied(p, c, sounds));
    if let Some(new) = new {
        edit::update_clips(p, &[id], |c, _| *c = new.clone());
    }
}

/// A clip as its groove makes it sound, without it. `sounds`: where sounds start in its file.
pub fn applied(p: &Project, c: &Placement, sounds: &[i64]) -> Option<Clip> {
    let g = find(p, c.clip.groove?)?;
    let feel = g.feel(p.groove_amount);
    let mut out = Clip { groove: None, ..(*c.clip).clone() };
    if let ClipContent::Audio { asset, .. } = out.content {
        let frames = p.assets.get(&asset)?.frames;
        let w = out.warp.as_mut()?;
        let sounds = w.transients.apply(sounds);
        feel.audio(w, &sounds, frames);
        let mut range = TickRange { start: w.start, len: c.len };
        if w.looped {
            range = TickRange::new(range.start.min(w.brace.start), range.end().max(w.brace.end()));
        }
        // Envelopes have a time of their own.
        let by = out.envelopes.start - w.start;
        if let Some(e) = feel.accents(range, by) {
            out.envelopes.set(ClipParam::Gain, e);
        }
    } else if let ClipContent::Midi(m) = &mut out.content {
        feel.midi(m);
    }
    Some(out)
}

/// The project as its grooves make it sound. `None` when no clip has one.
pub fn playing<'a>(p: &Project, sounds: impl Fn(&Placement) -> &'a [i64]) -> Option<Project> {
    let has = |c: &Placement| c.clip.groove.is_some() && c.clip.frozen.is_none();
    if !p.tracks.iter().any(|t| t.heard_clips().iter().any(has)) {
        return None;
    }
    let mut out = p.clone();
    for t in out.tracks.iter_mut().filter(|t| t.heard_clips().iter().any(has)) {
        let mut all = t.heard_clips().clone();
        for c in all.iter_mut().filter(|c| has(c)) {
            if let Some(new) = applied(p, c, sounds(c)) {
                c.clip = Arc::new(new);
            }
        }
        let t = Arc::make_mut(t);
        (t.clips, t.audition) = (all, None);
    }
    Some(out)
}

/// What a clip plays once, as a groove. `hits`: from the start of its loop or of the clip, over
/// `len`.
pub fn extracted(name: &str, len: Ticks, mut hits: Vec<Hit>) -> Option<Groove> {
    hits.retain(|h| h.at >= Ticks::ZERO && h.at < len);
    let beat = Ticks::beat(4).0;
    let whole = Ticks(((len.0 as f64 / beat as f64).round() as i64).max(1) * beat);
    // The finest grid that is more than half filled.
    let filled = |b: usize| {
        let step = BASES[b].1.0;
        let mut lines: Vec<i64> = hits.iter().map(|h| (h.at.0 as f64 / step as f64).round() as i64).collect();
        lines.dedup();
        lines.len() as i64 * 2 > whole.0 / step
    };
    let base = [5usize, 3, 1].into_iter().find(|b| filled(*b)).unwrap_or(3);
    (!hits.is_empty()).then(|| Groove::new(name, whole, base as u8, hits))
}

/// The notes of a MIDI clip, for [`extracted`].
pub fn hits_of(c: &Placement) -> (Ticks, Vec<Hit>) {
    let Some(m) = c.clip.midi() else { return (c.len, Vec::new()) };
    let r = played(m.window.looped.then_some(m.window.brace), m.window.start, c.len);
    let on = m.notes.iter().filter(|n| n.on && n.start >= r.start && n.start < r.end());
    (r.len, on.map(|n| Hit { at: n.start - r.start, velocity: n.velocity }).collect())
}

/// The part of the content that a clip plays: its loop, or all it plays.
pub fn played(brace: Option<TickRange>, start: Ticks, len: Ticks) -> TickRange {
    brace.filter(|b| !b.is_empty()).unwrap_or(TickRange { start, len })
}

/// The notes of a groove, for a MIDI clip.
pub fn notes(g: &Groove) -> Vec<Note> {
    let len = Ticks(g.step() / 2);
    g.hits.iter().map(|h| Note::new(36, h.at.max(Ticks::ZERO), len, h.velocity)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::{Asset, TrackKind};
    use crate::warp::WarpMode;

    const S: Ticks = Ticks::beat(16);

    fn song(g: Groove) -> (Project, PlacementId) {
        let mut p = Project::default();
        let id = add(&mut p, &g);
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let c = edit::add_midi_clip(&mut p, t, TickRange { start: Ticks::ZERO, len: Ticks::quarters(4) }).unwrap();
        edit::edit_midi(&mut p, c, |m| m.put((0..16).map(|i| Note::new(60, Ticks(S.0 * i), S, 100))));
        edit::update_clips(&mut p, &[c], |c, _| c.groove = Some(id));
        (p, c)
    }

    fn starts(p: &Project, c: PlacementId) -> Vec<(i64, u8)> {
        let clip = applied(p, edit::find(p, c).unwrap().1, &[]).unwrap();
        clip.midi().unwrap().notes.iter().map(|n| (n.start.0, n.velocity)).collect()
    }

    #[test]
    fn swing_moves_every_other_note_and_the_amount_scales_it() {
        let (mut p, c) = song(Groove::swing("s", 3, 60.0));
        let late = S.0 / 5;
        let got = starts(&p, c);
        assert_eq!((got[0].0, got[1].0, got[2].0), (0, S.0 + late, 2 * S.0));
        p.groove_amount = 50;
        assert_eq!(starts(&p, c)[1].0, S.0 + late / 2);
        p.groove_amount = 0;
        assert_eq!(starts(&p, c), (0..16).map(|i| (S.0 * i, 100)).collect::<Vec<_>>());
        // Nothing of it is in the document.
        assert_eq!(edit::find(&p, c).unwrap().1.clip.midi().unwrap().notes[1].start, S);
    }

    #[test]
    fn accents_go_both_ways_and_random_is_steady() {
        let (mut p, c) = song(Groove::swing("s", 3, 50.0));
        p.grooves[0].velocity = 100;
        let v: Vec<u8> = starts(&p, c).iter().map(|n| n.1).collect();
        assert!(v[0] > 100 && v[1] < 100, "{v:?}");
        p.grooves[0].velocity = -100;
        let v: Vec<u8> = starts(&p, c).iter().map(|n| n.1).collect();
        assert!(v[0] < 100 && v[1] > 100, "{v:?}");
        p.grooves[0].random = 100;
        let a = starts(&p, c);
        assert_eq!(a, starts(&p, c));
        assert!(a.iter().enumerate().all(|(i, n)| (n.0 - S.0 * i as i64).abs() <= S.0 / 4));
        assert!(a.iter().enumerate().any(|(i, n)| (n.0 - S.0 * i as i64).abs() > S.0 / 50));
        assert!(a[0].0 >= 0, "still in the loop");
    }

    #[test]
    fn quantize_comes_first_whatever_the_groove() {
        let (mut p, c) = song(Groove::swing("s", 3, 66.0));
        edit::edit_midi(&mut p, c, |m| {
            let ids: Vec<_> = m.notes.iter().map(|n| n.id).collect();
            m.take(&ids);
            m.put([Note::new(60, Ticks(S.0 + S.0 / 5), S, 100)]);
        });
        (p.grooves[0].timing, p.grooves[0].quantize) = (0, 50);
        assert_eq!(starts(&p, c)[0].0, S.0 + S.0 / 10);
        p.grooves[0].quantize = 100;
        assert_eq!(starts(&p, c)[0].0, S.0);
    }

    #[test]
    fn audio_is_warped_and_its_accents_become_volume() {
        let mut p = Project::default();
        let g = add(&mut p, &Groove { velocity: 100, ..Groove::swing("s", 3, 60.0) });
        // One bar at 120, a sound on each sixteenth.
        let frames = 96_000;
        let asset = Asset { path: "a.wav".into(), rate: 48_000, channels: 1, frames };
        let a = edit::add_asset(&mut p, asset);
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let map = WarpMap::constant(frames, 48_000, 120.0);
        let warp = Warp::new(map, WarpMode::Beats, Ticks::ZERO);
        let clip = Clip {
            warp: Some(warp),
            groove: Some(g),
            ..(*edit::new_audio_placement(&p, t, a, Ticks::ZERO, "a").unwrap().clip).clone()
        };
        let c = Placement { id: PlacementId(0), start: Ticks::ZERO, len: Ticks::quarters(4), clip: Arc::new(clip) };
        let sounds: Vec<i64> = (0..16).map(|i| i * 6_000 + 20).collect();
        let out = applied(&p, &c, &sounds).unwrap();
        let w = out.warp.unwrap();
        // The sound itself has moved, not only the line beside it.
        let at = w.map.time_at(6_020.0) - WarpMap::constant(frames, 48_000, 120.0).time_at(6_020.0);
        assert!((at.0 - S.0 / 5).abs() <= 2, "{at:?}");
        assert!((w.map.time_at(12_020.0).0 - 2 * S.0).abs() < S.0 / 100);
        let e = &out.envelopes.get(ClipParam::Gain).unwrap().envelope;
        assert_eq!(e.value_at(Ticks(S.0 / 2)), 1.0);
        assert!((e.value_at(Ticks(S.0 * 3 / 2)) - 85.0 / 110.0).abs() < 1e-6);
        // Without warp, there is none.
        let plain = Placement { clip: Arc::new(Clip { warp: None, ..(*c.clip).clone() }), ..c };
        assert!(applied(&p, &plain, &sounds).is_none());
    }

    #[test]
    fn a_groove_is_taken_from_a_clip() {
        let (p, c) = song(Groove::swing("s", 3, 60.0));
        let p2 = {
            let mut q = p.clone();
            let clip = applied(&p, edit::find(&p, c).unwrap().1, &[]).unwrap();
            edit::update_clips(&mut q, &[c], |c, _| *c = clip.clone());
            q
        };
        let (len, hits) = hits_of(edit::find(&p2, c).unwrap().1);
        let g = extracted("new", len, hits).unwrap();
        assert_eq!((g.len, g.base, g.hits.len()), (Ticks::quarters(4), 3, 16));
        assert_eq!(g.hits[1].at.0, S.0 + S.0 / 5);
    }
}
