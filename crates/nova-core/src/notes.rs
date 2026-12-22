//! Notes of a MIDI clip and the time of a clip's content (`docs/spec/05-midi.md`).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::project::TickRange;
use crate::scale::Scale;
use crate::time::Ticks;

/// Unique in its clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NoteId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    /// 60 is C3.
    pub key: u8,
    /// In the clip's own time; may be negative.
    pub start: Ticks,
    pub len: Ticks,
    /// 1 to 127.
    pub velocity: u8,
    /// Range of the random part added to the velocity each time the note plays.
    #[serde(default)]
    pub deviation: i8,
    #[serde(default = "default_release")]
    pub release: u8,
    /// Chance to play, in percent.
    #[serde(default = "certain")]
    pub probability: u8,
    /// A deactivated note stays visible and is not played.
    #[serde(default = "yes")]
    pub on: bool,
    /// Notes that share one draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u32>,
}

fn default_release() -> u8 {
    64
}

fn certain() -> u8 {
    100
}

fn yes() -> bool {
    true
}

impl Note {
    pub fn new(key: u8, start: Ticks, len: Ticks, velocity: u8) -> Note {
        Note {
            id: NoteId(0),
            key: key.min(127),
            start,
            len,
            velocity: velocity.clamp(1, 127),
            deviation: 0,
            release: default_release(),
            probability: certain(),
            on: true,
            group: None,
        }
    }

    pub fn end(&self) -> Ticks {
        self.start + self.len
    }
}

/// Which part of its content a clip plays: from `start`, then around the brace when looped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    /// Content time at the clip's start.
    pub start: Ticks,
    pub brace: TickRange,
    pub looped: bool,
}

/// Part of a clip that plays its content in one go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// From the start of the clip.
    pub at: Ticks,
    /// Content time there.
    pub from: Ticks,
    pub len: Ticks,
}

impl Window {
    pub fn looping(len: Ticks) -> Window {
        Window { start: Ticks::ZERO, brace: TickRange { start: Ticks::ZERO, len }, looped: true }
    }

    fn wraps(&self) -> bool {
        self.looped && self.brace.len > Ticks::ZERO
    }

    /// Content time at `rel` from the clip's start, which may be before it.
    pub fn at(&self, rel: Ticks) -> Ticks {
        let t = self.start + rel;
        let b = self.brace;
        let past = t >= b.end() && self.start < b.end();
        let before = t < b.start && self.start >= b.start && self.start < b.end();
        if self.wraps() && (past || before) { b.start + Ticks((t - b.start).0.rem_euclid(b.len.0)) } else { t }
    }

    /// The window of the same clip starting `rel` later (or earlier).
    pub fn moved(&self, rel: Ticks) -> Window {
        Window { start: self.at(rel), ..*self }
    }

    /// The pieces a clip of this length is made of.
    pub fn pieces(&self, len: Ticks) -> impl Iterator<Item = Piece> {
        let w = *self;
        let mut at = Ticks::ZERO;
        std::iter::from_fn(move || {
            if at >= len {
                return None;
            }
            let from = w.at(at);
            let left = len - at;
            let n = if w.wraps() && from < w.brace.end() { left.min(w.brace.end() - from) } else { left };
            let p = Piece { at, from, len: n };
            at = at + n;
            Some(p)
        })
    }
}

/// What a group of notes does when its draw succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupMode {
    PlayAll,
    /// One note, drawn among them.
    PlayOne,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Midi {
    /// Sorted by start then key; two notes of one key never overlap.
    pub notes: Arc<Vec<Note>>,
    pub window: Window,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<(u32, GroupMode)>,
    #[serde(default)]
    pub scale: Scale,
}

impl Midi {
    /// An empty clip that loops over its whole length.
    pub fn new(len: Ticks) -> Midi {
        Midi { notes: Arc::default(), window: Window::looping(len), groups: Vec::new(), scale: Scale::default() }
    }

    /// Adds notes, new or moved, giving an id to those that have none. A note that covers the
    /// start of another of the same key replaces it; one that starts inside it shortens it.
    /// Returns the ids of the notes that are there in the end.
    pub fn put(&mut self, new: impl IntoIterator<Item = Note>) -> Vec<NoteId> {
        let notes = Arc::make_mut(&mut self.notes);
        let mut next = notes.iter().map(|n| n.id.0).max().unwrap_or(0) + 1;
        let mut ids = Vec::new();
        let mut added: Vec<Note> = new.into_iter().filter(|n| n.len > Ticks::ZERO && n.key < 128).collect();
        for n in &added {
            next = next.max(n.id.0 + 1);
        }
        for n in &mut added {
            if n.id.0 == 0 {
                n.id = NoteId(next);
                next += 1;
            }
            ids.push(n.id);
        }
        // By key: one pass over what is there, whatever the number of notes added.
        added.sort_by_key(|n| (n.key, n.start));
        let mut kept: Vec<Note> = Vec::with_capacity(added.len());
        for n in added {
            if let Some(last) = kept.last_mut().filter(|l| l.key == n.key && l.end() > n.start) {
                if last.start == n.start {
                    *last = n;
                    continue;
                }
                last.len = n.start - last.start;
            }
            kept.push(n);
        }
        notes.retain_mut(|o| {
            let i = kept.partition_point(|n| (n.key, n.end()) <= (o.key, o.start));
            if let Some(n) = kept.get(i).filter(|n| n.key == o.key && n.start < o.end()) {
                if n.start <= o.start {
                    return false;
                }
                o.len = n.start - o.start;
            }
            true
        });
        notes.extend(kept);
        notes.sort_by_key(|n| (n.start, n.key));
        let there: std::collections::HashSet<NoteId> = notes.iter().map(|n| n.id).collect();
        ids.retain(|id| there.contains(id));
        ids
    }

    /// Takes notes out.
    pub fn take(&mut self, ids: &[NoteId]) -> Vec<Note> {
        let ids: std::collections::HashSet<NoteId> = ids.iter().copied().collect();
        let (out, left) = self.notes.iter().partition(|n| ids.contains(&n.id));
        self.notes = Arc::new(left);
        out
    }

    /// Changes notes, then applies the rule of [`Midi::put`].
    pub fn update(&mut self, ids: &[NoteId], mut f: impl FnMut(&mut Note)) -> Vec<NoteId> {
        let mut notes = self.take(ids);
        notes.iter_mut().for_each(&mut f);
        self.put(notes)
    }

    /// Everything `k` times as long.
    pub fn stretched(&self, k: f64) -> Midi {
        let f = |t: Ticks| Ticks((t.0 as f64 * k).round() as i64);
        // Ends are stretched, not lengths: notes that touched still do.
        let notes = self.notes.iter().map(|n| Note { start: f(n.start), len: f(n.end()) - f(n.start), ..*n });
        let w = self.window;
        let brace = TickRange { start: f(w.brace.start), len: f(w.brace.len).max(Ticks(1)) };
        // The shortest may be gone, and starts that were apart may be one.
        let mut notes: Vec<Note> = notes.filter(|n| n.len > Ticks::ZERO).collect();
        notes.sort_by_key(|n| (n.start, n.key));
        let notes = Arc::new(notes);
        Midi { notes, window: Window { start: f(w.start), brace, looped: w.looped }, ..self.clone() }
    }

    /// Adds what a clip of this length plays, loops written out, `at` ticks from the start of
    /// this one. Each turn of a loop keeps its own groups, since it draws for itself.
    pub fn write(&mut self, at: Ticks, other: &Midi, len: Ticks) {
        let mut out = Vec::new();
        for p in other.window.pieces(len) {
            let end = p.from + p.len;
            let mut groups: Vec<(u32, u32)> = Vec::new();
            let first = other.notes.partition_point(|n| n.start < p.from);
            for n in other.notes[first..].iter().take_while(|n| n.start < end) {
                let group = n.group.map(|g| match groups.iter().find(|x| x.0 == g) {
                    Some(x) => x.1,
                    None => {
                        let new = self.groups.iter().map(|x| x.0 + 1).max().unwrap_or(0);
                        self.groups.push((new, other.mode(g)));
                        groups.push((g, new));
                        new
                    }
                });
                let (start, len) = (at + p.at + (n.start - p.from), n.len.min(end - n.start));
                out.push(Note { id: NoteId(0), start, len, group, ..*n });
            }
        }
        self.put(out);
    }

    /// What the notes of a group do.
    pub fn mode(&self, group: u32) -> GroupMode {
        self.groups.iter().find(|g| g.0 == group).map_or(GroupMode::PlayAll, |g| g.1)
    }

    pub fn is_valid(&self) -> bool {
        let sorted = self.notes.windows(2).all(|w| (w[0].start, w[0].key) <= (w[1].start, w[1].key));
        let mut ends = [Ticks(i64::MIN); 128];
        sorted
            && self.notes.iter().all(|n| {
                let free = n.len > Ticks::ZERO && ends[n.key as usize] <= n.start;
                ends[n.key as usize] = n.end();
                free
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn n(key: u8, start: i64, len: i64) -> Note {
        Note::new(key, Ticks(start), Ticks(len), 100)
    }

    fn spans(m: &Midi) -> Vec<(u8, i64, i64)> {
        m.notes.iter().map(|n| (n.key, n.start.0, n.len.0)).collect()
    }

    #[test]
    fn a_note_replaces_or_shortens_those_it_lands_on() {
        let mut m = Midi::new(Ticks(100));
        m.put([n(60, 0, 10), n(60, 20, 10), n(62, 5, 10)]);
        m.put([n(60, 5, 16)]);
        assert_eq!(spans(&m), [(60, 0, 5), (60, 5, 16), (62, 5, 10)]);
        assert!(m.is_valid());
    }

    #[test]
    fn a_looped_window_repeats_its_brace() {
        let w = Window { start: Ticks(2), brace: TickRange { start: Ticks(4), len: Ticks(4) }, looped: true };
        let got: Vec<_> = w.pieces(Ticks(12)).map(|p| (p.at.0, p.from.0, p.len.0)).collect();
        assert_eq!(got, [(0, 2, 6), (6, 4, 4), (10, 4, 2)]);
        let once = Window { looped: false, ..w };
        assert_eq!(once.pieces(Ticks(12)).count(), 1);
    }

    #[test]
    fn a_loop_is_written_out_with_its_groups() {
        let mut m = Midi::new(Ticks(10));
        m.put([Note { group: Some(3), ..n(60, 2, 20) }, Note { group: Some(3), ..n(62, 2, 4) }]);
        m.groups.push((3, GroupMode::PlayOne));
        let mut out = Midi::new(Ticks(40));
        out.write(Ticks(5), &m, Ticks(24));
        // The second turn starts the long note again; the third ends with the clip.
        assert_eq!(spans(&out), [(60, 7, 8), (62, 7, 4), (60, 17, 8), (62, 17, 4), (60, 27, 2), (62, 27, 2)]);
        assert_eq!(out.groups, [0, 1, 2].map(|g| (g, GroupMode::PlayOne)));
        assert_eq!(out.notes.iter().map(|n| n.group.unwrap()).collect::<Vec<_>>(), [0, 0, 1, 1, 2, 2]);
    }

    proptest! {
        #[test]
        fn notes_stay_valid(adds in proptest::collection::vec(
            proptest::collection::vec((60u8..63, -20i64..60, 0i64..20), 1..6), 1..12)) {
            let mut m = Midi::new(Ticks(100));
            for a in adds {
                let ids = m.put(a.into_iter().map(|(k, s, l)| n(k, s, l)));
                prop_assert!(m.is_valid(), "{:?}", spans(&m));
                prop_assert!(ids.iter().all(|i| m.notes.iter().filter(|n| n.id == *i).count() == 1));
                m.update(&ids, |n| { n.start = n.start + Ticks(3); n.key += 1; });
                prop_assert!(m.is_valid());
            }
        }

        #[test]
        fn a_window_reads_the_same_content_once_moved(
            start in -10i64..30, b in 0i64..20, len in 1i64..12, looped: bool, by in 0i64..40, rel in 0i64..40) {
            let w = Window { start: Ticks(start), brace: TickRange { start: Ticks(b), len: Ticks(len) }, looped };
            prop_assert_eq!(w.moved(Ticks(by)).at(Ticks(rel)), w.at(Ticks(by + rel)));
        }
    }
}
