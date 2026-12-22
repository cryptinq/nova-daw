//! « Find and Select » (`docs/spec/05-midi.md`): filters that combine.

use crate::notes::{Midi, Note, NoteId};
use crate::time::Ticks;

/// A filter: off, on, or on and reversed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filter<T> {
    pub on: bool,
    pub invert: bool,
    pub want: T,
}

impl<T> Filter<T> {
    pub const fn new(want: T) -> Filter<T> {
        Filter { on: false, invert: false, want }
    }

    fn pass(&self, f: impl FnOnce(&T) -> bool) -> bool {
        !self.on || f(&self.want) != self.invert
    }
}

/// Part of a repeated span: `start` and `len`, again every `every` (never when zero).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    pub start: Ticks,
    pub len: Ticks,
    pub every: Ticks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    Active,
    /// A chance below 100 %.
    Chance,
    Deviation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Find {
    /// Pitch classes, one bit each from C.
    pub pitch: Filter<u16>,
    pub time: Filter<Times>,
    pub chance: Filter<(u8, u8)>,
    pub condition: Filter<Condition>,
    /// One note (or chord) out of `n`, from the `offset`-th.
    pub count: Filter<(u32, u32)>,
    pub duration: Filter<(Ticks, Ticks)>,
    /// In the clip's scale.
    pub scale: Filter<()>,
    pub velocity: Filter<(u8, u8)>,
}

impl Default for Find {
    fn default() -> Self {
        let bar = Ticks::quarters(4);
        Find {
            pitch: Filter::new(1),
            time: Filter::new(Times { start: Ticks::ZERO, len: Ticks::quarters(1), every: bar }),
            chance: Filter::new((0, 99)),
            condition: Filter::new(Condition::Active),
            count: Filter::new((2, 0)),
            duration: Filter::new((Ticks::ZERO, Ticks::beat(16))),
            scale: Filter::new(()),
            velocity: Filter::new((1, 64)),
        }
    }
}

impl Find {
    pub fn is_on(&self) -> bool {
        self.pitch.on
            || self.time.on
            || self.chance.on
            || self.condition.on
            || self.count.on
            || self.duration.on
            || self.scale.on
            || self.velocity.on
    }

    /// The notes that pass every filter that is on; none when all are off.
    pub fn select(&self, m: &Midi) -> Vec<NoteId> {
        if !self.is_on() {
            return Vec::new();
        }
        let mut nth = 0u32;
        let mut last = None;
        let mut out = Vec::new();
        for n in m.notes.iter() {
            // Notes that start together count as one.
            if last.is_some_and(|t| t != n.start) {
                nth += 1;
            }
            last = Some(n.start);
            if self.matches(m, n, nth) {
                out.push(n.id);
            }
        }
        out
    }

    fn matches(&self, m: &Midi, n: &Note, nth: u32) -> bool {
        self.pitch.pass(|mask| mask >> (n.key % 12) & 1 == 1)
            && self.time.pass(|t| {
                let rel = n.start - t.start;
                let at = if t.every > Ticks::ZERO { Ticks(rel.0.rem_euclid(t.every.0)) } else { rel };
                at >= Ticks::ZERO && at < t.len
            })
            && self.chance.pass(|(lo, hi)| (*lo..=*hi).contains(&n.probability))
            && self.condition.pass(|c| match c {
                Condition::Active => n.on,
                Condition::Chance => n.probability < 100,
                Condition::Deviation => n.deviation != 0,
            })
            && self.count.pass(|(every, offset)| nth % (*every).max(1) == *offset % (*every).max(1))
            && self.duration.pass(|(lo, hi)| n.len >= *lo && n.len <= *hi)
            && self.scale.pass(|_| m.scale.contains(n.key))
            && self.velocity.pass(|(lo, hi)| (*lo..=*hi).contains(&n.velocity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_combine() {
        let mut m = Midi::new(Ticks::quarters(8));
        let ids = m.put((0..8).flat_map(|i| {
            [60, 64]
                .map(|k| Note::new(k, Ticks::quarters(i), Ticks::beat(if i < 4 { 8 } else { 4 }), 10 + i as u8 * 10))
        }));
        let mut f = Find::default();
        assert!(f.select(&m).is_empty());
        f.pitch.on = true;
        assert_eq!(f.select(&m).len(), 8);
        // Beats 1, 3, 5, 7.
        f.count.on = true;
        assert_eq!(f.select(&m), [0, 4, 8, 12].map(|i| ids[i]));
        // Only the first beat of each bar.
        f.time.on = true;
        assert_eq!(f.select(&m), [0, 8].map(|i| ids[i]));
        f.duration.on = true;
        assert!(f.select(&m).is_empty());
        f.duration.invert = true;
        assert_eq!(f.select(&m).len(), 2);
    }
}
