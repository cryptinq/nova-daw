//! What the note editor does to notes (`docs/spec/05-midi.md`). Every function returns the notes
//! to select afterwards; an empty list of notes means nothing to do.

use std::sync::Arc;

use crate::notes::{GroupMode, Midi, Note, NoteId, Window};
use crate::project::TickRange;
use crate::time::Ticks;

/// Shortest note an edit makes.
pub const MIN_LEN: Ticks = Ticks::beat(128);

/// A small generator, so that a given seed always gives the same result.
#[derive(Debug)]
pub(crate) struct Rng(pub u64);

impl Rng {
    /// From -1 to 1.
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^= x >> 31;
        (x >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

pub(crate) fn scaled(t: Ticks, k: f64) -> Ticks {
    Ticks((t.0 as f64 * k).round() as i64)
}

pub(crate) fn velocity(v: f64) -> u8 {
    v.round().clamp(1.0, 127.0) as u8
}

impl Midi {
    pub fn get(&self, ids: &[NoteId]) -> Vec<Note> {
        let ids: std::collections::HashSet<NoteId> = ids.iter().copied().collect();
        self.notes.iter().filter(|n| ids.contains(&n.id)).copied().collect()
    }

    pub fn all(&self) -> Vec<NoteId> {
        self.notes.iter().map(|n| n.id).collect()
    }

    /// From the first start to the last end.
    pub fn span(&self, ids: &[NoteId]) -> Option<TickRange> {
        let notes = self.get(ids);
        let start = notes.iter().map(|n| n.start).min()?;
        Some(TickRange::new(start, notes.iter().map(|n| n.end()).max()?))
    }

    /// Notes that lie entirely in `range`.
    pub fn inside(&self, range: TickRange) -> Vec<NoteId> {
        let inside = |n: &&Note| n.start >= range.start && n.end() <= range.end();
        self.notes.iter().filter(inside).map(|n| n.id).collect()
    }

    /// Moves notes, or copies of them. The pitch stops where the first one reaches the end of the
    /// keyboard.
    pub fn shift(&mut self, ids: &[NoteId], dt: Ticks, dkey: i32, copy: bool) -> Vec<NoteId> {
        let mut notes = if copy { self.get(ids) } else { self.take(ids) };
        let lo = notes.iter().map(|n| n.key).min().unwrap_or(0) as i32;
        let hi = notes.iter().map(|n| n.key).max().unwrap_or(0) as i32;
        let dkey = dkey.clamp(-lo, 127 - hi);
        for n in &mut notes {
            n.start = n.start + dt;
            n.key = (n.key as i32 + dkey) as u8;
            if copy {
                n.id = NoteId(0);
            }
        }
        self.put(notes)
    }

    /// Transposes by semitones, or by degrees when the clip has a scale.
    pub fn transpose(&mut self, ids: &[NoteId], by: i32) -> Vec<NoteId> {
        if !self.scale.on {
            return self.shift(ids, Ticks::ZERO, by, false);
        }
        let scale = self.scale;
        if self.get(ids).iter().any(|n| !(0..128).contains(&scale.moved(n.key, by))) {
            return ids.to_vec();
        }
        self.update(ids, |n| n.key = scale.moved(n.key, by) as u8)
    }

    /// Moves the starts (`end`: the ends) by `dt`.
    pub fn lengthen(&mut self, ids: &[NoteId], end: bool, dt: Ticks) -> Vec<NoteId> {
        self.update(ids, |n| {
            if end {
                n.len = (n.len + dt).max(MIN_LEN.min(n.len));
            } else {
                let start = (n.start + dt).min(n.end() - MIN_LEN.min(n.len));
                n.len = n.end() - start;
                n.start = start;
            }
        })
    }

    /// Stretches notes around `pivot`; a negative factor mirrors them.
    pub fn scale_time(&mut self, ids: &[NoteId], pivot: Ticks, k: f64) -> Vec<NoteId> {
        self.update(ids, |n| {
            let (a, b) = (pivot + scaled(n.start - pivot, k), pivot + scaled(n.end() - pivot, k));
            (n.start, n.len) = (a.min(b), (a.max(b) - a.min(b)).max(Ticks(1)));
        })
    }

    /// Cuts each note where `cuts` says, given the note.
    fn cut(&mut self, ids: &[NoteId], cuts: impl Fn(&Note) -> Vec<Ticks>) -> Vec<NoteId> {
        let mut out = Vec::new();
        for n in self.take(ids) {
            let mut at = n.start;
            for t in cuts(&n).into_iter().chain([n.end()]).filter(|t| *t <= n.end()) {
                if t > at {
                    let id = if at == n.start { n.id } else { NoteId(0) };
                    out.push(Note { id, start: at, len: t - at, ..n });
                    at = t;
                }
            }
        }
        self.put(out)
    }

    /// Cuts the notes that cross one of `at`.
    pub fn split(&mut self, at: &[Ticks]) -> Vec<NoteId> {
        let crossed = |n: &&Note| at.iter().any(|t| n.start < *t && n.end() > *t);
        let ids: Vec<NoteId> = self.notes.iter().filter(crossed).map(|n| n.id).collect();
        self.cut(&ids, |n| at.iter().copied().filter(|t| *t > n.start).collect())
    }

    /// Cuts one note at `t`.
    pub fn split_note(&mut self, id: NoteId, t: Ticks) -> Vec<NoteId> {
        self.cut(&[id], |_| vec![t])
    }

    /// Cuts each note into parts of `step`, from its start.
    pub fn chop(&mut self, ids: &[NoteId], step: Ticks) -> Vec<NoteId> {
        let step = step.max(MIN_LEN);
        self.cut(ids, |n| (1..=n.len.0 / step.0).map(|k| n.start + Ticks(step.0 * k)).collect())
    }

    /// One note per key, from the first start to the last end.
    pub fn join(&mut self, ids: &[NoteId]) -> Vec<NoteId> {
        let mut out: Vec<Note> = Vec::new();
        for n in self.take(ids) {
            match out.iter_mut().find(|o| o.key == n.key) {
                Some(o) => o.len = o.end().max(n.end()) - o.start,
                None => out.push(n),
            }
        }
        self.put(out)
    }

    /// Every note takes the whole range.
    pub fn fit(&mut self, ids: &[NoteId], range: TickRange) -> Vec<NoteId> {
        self.update(ids, |n| (n.start, n.len) = (range.start, range.len.max(Ticks(1))))
    }

    /// Moves starts, ends or both towards the nearest multiple of `step`, by `amount` of the way.
    pub fn quantize(&mut self, ids: &[NoteId], step: Ticks, starts: bool, ends: bool, amount: f64) -> Vec<NoteId> {
        let near = |t: Ticks| {
            let to = Ticks((t.0 + step.0 / 2).div_euclid(step.0) * step.0);
            t + scaled(to - t, amount)
        };
        self.update(ids, |n| {
            let end = n.end();
            if starts {
                n.start = near(n.start);
            }
            if ends {
                // A note shorter than half a step still lasts something.
                n.len = near(end) - n.start;
                if n.len <= Ticks::ZERO {
                    n.len = step;
                }
            }
        })
    }

    /// Moves notes to the nearest key of the clip's scale.
    pub fn fit_scale(&mut self, ids: &[NoteId]) -> Vec<NoteId> {
        let scale = self.scale;
        self.update(ids, |n| n.key = scale.nearest(n.key))
    }

    /// Swaps high and low, by degrees when the clip has a scale.
    pub fn invert(&mut self, ids: &[NoteId]) -> Vec<NoteId> {
        let notes = self.get(ids);
        let (Some(lo), Some(hi)) = (notes.iter().map(|n| n.key).min(), notes.iter().map(|n| n.key).max()) else {
            return Vec::new();
        };
        let scale = self.scale;
        self.update(ids, |n| {
            n.key = if scale.on {
                scale.moved(lo, scale.degrees_between(n.key, hi)).clamp(0, 127) as u8
            } else {
                lo + (hi - n.key)
            }
        })
    }

    /// Mirrors notes in time.
    pub fn reverse(&mut self, ids: &[NoteId]) -> Vec<NoteId> {
        let Some(r) = self.span(ids) else { return Vec::new() };
        self.update(ids, |n| n.start = r.start + (r.end() - n.end()))
    }

    /// Adds each note again `by` semitones (or degrees) away; returns the new notes.
    pub fn add_interval(&mut self, ids: &[NoteId], by: i32) -> Vec<NoteId> {
        let scale = self.scale;
        let to = |k: u8| if scale.on { scale.moved(k, by) } else { k as i32 + by };
        let new = self.get(ids).into_iter().filter(|n| by != 0 && (0..128).contains(&to(n.key)));
        let new: Vec<Note> = new.map(|n| Note { id: NoteId(0), key: to(n.key) as u8, ..n }).collect();
        self.put(new)
    }

    /// Each note lasts until the next start; the last one until `end`.
    pub fn legato(&mut self, ids: &[NoteId], end: Ticks) -> Vec<NoteId> {
        let mut starts: Vec<Ticks> = self.get(ids).iter().map(|n| n.start).collect();
        starts.dedup();
        self.update(ids, |n| {
            let next = starts.iter().copied().find(|s| *s > n.start).unwrap_or(end);
            if next > n.start {
                n.len = next - n.start;
            }
        })
    }

    pub fn set_len(&mut self, ids: &[NoteId], len: Ticks) -> Vec<NoteId> {
        self.update(ids, |n| n.len = len.max(MIN_LEN))
    }

    /// Moves each start at random, by at most `amount` of a quarter of `step`.
    pub fn humanize(&mut self, ids: &[NoteId], step: Ticks, amount: f64, seed: u64) -> Vec<NoteId> {
        let mut rng = Rng(seed);
        self.update(ids, |n| n.start = n.start + scaled(step, rng.next() * amount / 4.0))
    }

    /// Velocities at random around their value.
    pub fn randomize_velocity(&mut self, ids: &[NoteId], amount: u8, seed: u64) -> Vec<NoteId> {
        let mut rng = Rng(seed);
        self.update(ids, |n| n.velocity = velocity(n.velocity as f64 + rng.next() * amount as f64))
    }

    /// Velocities in a straight line from the first start to the last.
    pub fn ramp_velocity(&mut self, ids: &[NoteId], from: u8, to: u8) -> Vec<NoteId> {
        let notes = self.get(ids);
        let (Some(a), Some(b)) = (notes.first().map(|n| n.start), notes.last().map(|n| n.start)) else {
            return Vec::new();
        };
        self.update(ids, |n| {
            let u = (n.start - a).0 as f64 / (b - a).0.max(1) as f64;
            n.velocity = velocity(from as f64 + (to as f64 - from as f64) * u);
        })
    }

    /// Notes that draw together, once out of the groups they were in.
    pub fn group(&mut self, ids: &[NoteId], mode: GroupMode) {
        let new = self.groups.iter().map(|g| g.0 + 1).max().unwrap_or(0);
        self.update(ids, |n| n.group = Some(new));
        self.groups.push((new, mode));
        self.drop_empty_groups();
    }

    pub fn ungroup(&mut self, ids: &[NoteId]) {
        let groups: Vec<u32> = self.get(ids).iter().filter_map(|n| n.group).collect();
        let all: Vec<NoteId> =
            self.notes.iter().filter(|n| n.group.is_some_and(|g| groups.contains(&g))).map(|n| n.id).collect();
        self.update(&all, |n| n.group = None);
        self.drop_empty_groups();
    }

    fn drop_empty_groups(&mut self) {
        let used: std::collections::HashSet<u32> = self.notes.iter().filter_map(|n| n.group).collect();
        self.groups.retain(|g| used.contains(&g.0));
    }

    /// The part of each note inside `range`, with `range.start` as zero.
    pub fn copy_range(&self, range: TickRange) -> Vec<Note> {
        let part = |n: &Note| {
            let (a, b) = (n.start.max(range.start), n.end().min(range.end()));
            (b > a).then(|| Note { id: NoteId(0), start: a - range.start, len: b - a, ..*n })
        };
        self.notes.iter().filter_map(part).collect()
    }

    /// Empties `range`, cutting the notes at its edges.
    pub fn clear_range(&mut self, range: TickRange) {
        self.split(&[range.start, range.end()]);
        let inside = self.inside(range);
        self.take(&inside);
        self.drop_empty_groups();
    }

    /// Later notes move away, `at` cutting those that cross it. The markers stay.
    pub fn insert_time(&mut self, at: Ticks, len: Ticks) {
        self.split(&[at]);
        let later: Vec<NoteId> = self.notes.iter().filter(|n| n.start >= at).map(|n| n.id).collect();
        self.shift(&later, len, 0, false);
    }

    /// Removes `range` and closes the gap. The markers stay.
    pub fn delete_time(&mut self, range: TickRange) {
        self.clear_range(range);
        let later: Vec<NoteId> = self.notes.iter().filter(|n| n.start >= range.end()).map(|n| n.id).collect();
        self.shift(&later, Ticks::ZERO - range.len, 0, false);
    }

    /// Repeats `range` right after itself, moving what follows.
    pub fn duplicate_time(&mut self, range: TickRange) -> Vec<NoteId> {
        let copy = self.copy_range(range);
        self.insert_time(range.end(), range.len);
        self.put(copy.into_iter().map(|n| Note { start: n.start + range.end(), ..n }))
    }

    /// Twice the loop, its notes repeated in the second half.
    pub fn double_loop(&mut self) {
        let b = self.window.brace;
        self.duplicate_time(b);
        self.window.brace.len = b.len + b.len;
    }

    /// Keeps only `range`, which becomes the loop or the whole content.
    pub fn crop(&mut self, range: TickRange) {
        self.split(&[range.start, range.end()]);
        let inside = self.inside(range);
        let notes = self.get(&inside);
        self.notes = Arc::new(notes);
        self.drop_empty_groups();
        let start = self.window.start.max(range.start).min(range.end() - Ticks(1));
        let brace = TickRange::new(self.window.brace.start.max(range.start), self.window.brace.end().min(range.end()));
        let brace = if brace.is_empty() { range } else { brace };
        self.window = Window { start, brace, ..self.window };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale::Scale;
    use proptest::prelude::*;

    const S: i64 = Ticks::beat(16).0;

    /// Notes in sixteenths: key, start, length.
    fn midi(notes: &[(u8, i64, i64)]) -> (Midi, Vec<NoteId>) {
        let mut m = Midi::new(Ticks(S * 16));
        let ids = m.put(notes.iter().map(|(k, a, l)| Note::new(*k, Ticks(a * S), Ticks(l * S), 100)));
        (m, ids)
    }

    fn all(m: &Midi) -> Vec<(u8, i64, i64)> {
        m.notes.iter().map(|n| (n.key, n.start.0 / S, n.len.0 / S)).collect()
    }

    #[test]
    fn chopping_splitting_and_joining() {
        let (mut m, ids) = midi(&[(60, 0, 4), (64, 0, 3)]);
        let parts = m.chop(&ids, Ticks(2 * S));
        assert_eq!(all(&m), [(60, 0, 2), (64, 0, 2), (60, 2, 2), (64, 2, 1)]);
        m.join(&parts);
        assert_eq!(all(&m), [(60, 0, 4), (64, 0, 3)]);
        m.split(&[Ticks(3 * S)]);
        assert_eq!(all(&m), [(60, 0, 3), (64, 0, 3), (60, 3, 1)]);
    }

    #[test]
    fn quantizing_moves_part_of_the_way() {
        let mut m = Midi::new(Ticks(S * 16));
        let ids = m.put([Note::new(60, Ticks(S + S / 4), Ticks(S), 100)]);
        m.quantize(&ids, Ticks(S), true, false, 0.5);
        assert_eq!(m.notes[0].start.0, S + S / 8);
        m.quantize(&ids, Ticks(S), true, true, 1.0);
        assert_eq!(all(&m), [(60, 1, 1)]);
    }

    #[test]
    fn pitch_and_time_tools() {
        let (mut m, ids) = midi(&[(60, 0, 2), (64, 4, 2), (67, 6, 1)]);
        m.reverse(&ids);
        assert_eq!(all(&m), [(67, 0, 1), (64, 1, 2), (60, 5, 2)]);
        m.invert(&ids);
        assert_eq!(all(&m), [(60, 0, 1), (63, 1, 2), (67, 5, 2)]);
        m.legato(&ids, Ticks(16 * S));
        assert_eq!(all(&m), [(60, 0, 1), (63, 1, 4), (67, 5, 11)]);
        m.scale_time(&ids, Ticks::ZERO, 0.5);
        assert_eq!(m.notes[2].start.0, 5 * S / 2);
        // Past the pivot, the order turns round.
        let (mut m, ids) = midi(&[(60, 0, 2), (64, 4, 1)]);
        m.scale_time(&ids, Ticks(5 * S), -1.0);
        assert_eq!(all(&m), [(64, 5, 1), (60, 8, 2)]);
        m.scale = Scale { on: true, root: 0, kind: 0 };
        m.transpose(&ids, 1);
        assert_eq!(all(&m), [(65, 5, 1), (62, 8, 2)]);
        let new = m.add_interval(&ids, 2);
        assert_eq!(m.get(&new).iter().map(|n| n.key).collect::<Vec<_>>(), [69, 65]);
    }

    #[test]
    fn time_commands_leave_the_markers() {
        let (mut m, _) = midi(&[(60, 0, 4), (62, 6, 2)]);
        let w = m.window;
        m.insert_time(Ticks(2 * S), Ticks(3 * S));
        assert_eq!(all(&m), [(60, 0, 2), (60, 5, 2), (62, 9, 2)]);
        m.delete_time(TickRange { start: Ticks(2 * S), len: Ticks(3 * S) });
        assert_eq!(all(&m), [(60, 0, 2), (60, 2, 2), (62, 6, 2)]);
        m.duplicate_time(TickRange { start: Ticks(S), len: Ticks(S) });
        assert_eq!(all(&m), [(60, 0, 2), (60, 2, 1), (60, 3, 2), (62, 7, 2)]);
        assert_eq!(m.window, w);
        m.double_loop();
        assert_eq!((m.window.brace.len.0, m.notes.len()), (32 * S, 8));
        m.crop(TickRange { start: Ticks(S), len: Ticks(3 * S) });
        assert_eq!(all(&m), [(60, 1, 1), (60, 2, 1), (60, 3, 1)]);
        assert_eq!((m.window.start.0, m.window.brace.len.0), (S, 3 * S));
    }

    #[test]
    fn groups_go_with_their_last_note() {
        let (mut m, ids) = midi(&[(60, 0, 1), (62, 0, 1), (64, 0, 1)]);
        m.group(&ids[..2], GroupMode::PlayOne);
        m.group(&ids[1..], GroupMode::PlayAll);
        assert_eq!((m.groups.len(), m.mode(m.notes[2].group.unwrap())), (2, GroupMode::PlayAll));
        m.ungroup(&ids[..1]);
        assert_eq!((m.groups.len(), m.notes[0].group), (1, None));
    }

    proptest! {
        #[test]
        fn anything_keeps_the_notes_valid(
            notes in proptest::collection::vec((55u8..70, -4i64..16, 1i64..6), 1..12),
            ops in proptest::collection::vec((0u8..20, any::<u16>(), -5i32..6), 1..12),
        ) {
            let (mut m, _) = midi(&notes);
            for (op, pick, x) in ops {
                let ids: Vec<NoteId> =
                    m.all().into_iter().enumerate().filter(|(i, _)| pick >> (i % 16) & 1 == 1).map(|x| x.1).collect();
                let at = Ticks((x as i64 + 5) * S / 2);
                let r = TickRange { start: at, len: Ticks(S * 3 / 2) };
                match op {
                    0 => { m.shift(&ids, Ticks(x as i64 * S / 3), x * 12, pick % 2 == 0); }
                    1 => { m.transpose(&ids, x); }
                    2 => { m.lengthen(&ids, pick % 2 == 0, Ticks(x as i64 * S / 2)); }
                    3 => { m.scale_time(&ids, at, x as f64 / 3.0); }
                    4 => { m.split(&[at, at + Ticks(7)]); }
                    5 => { m.chop(&ids, Ticks(S / 2)); }
                    6 => { m.join(&ids); }
                    7 => { m.fit(&ids, r); }
                    8 => { m.quantize(&ids, Ticks(S), pick % 2 == 0, pick % 3 == 0, 0.7); }
                    9 => { m.fit_scale(&ids); }
                    10 => { m.invert(&ids); }
                    11 => { m.reverse(&ids); }
                    12 => { m.add_interval(&ids, x); }
                    13 => { m.legato(&ids, at); }
                    14 => { m.humanize(&ids, Ticks(S), 1.0, pick as u64); }
                    15 => m.insert_time(at, Ticks(S)),
                    16 => m.delete_time(r),
                    17 => { m.duplicate_time(r); }
                    18 => m.crop(r),
                    _ => m.scale = Scale { on: !m.scale.on, root: (pick % 12) as u8, kind: (pick % 35) as u8 },
                }
                prop_assert!(m.is_valid(), "op {op}: {:?}", all(&m));
                prop_assert!(m.window.brace.len > Ticks::ZERO);
            }
        }
    }
}
