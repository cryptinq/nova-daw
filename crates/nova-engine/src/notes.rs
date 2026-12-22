//! MIDI clips on the song timeline, and the notes a track is playing.
//!
//! A note that has started always ends: when its time comes, when the position moves, when the
//! transport stops, or when the plan no longer has it.

use std::sync::Arc;

use nova_core::arrangement::Placement;
use nova_core::notes::GroupMode;
use nova_core::time::TempoMap;

use crate::graph::{Chunk, NoteEvent};

/// Notes of one key follow each other: at most this many sound at once.
const KEYS: usize = 128;
/// Events a block can carry. Ends always find a place.
pub const MAX_EVENTS: usize = 4_096;

/// One note on the song timeline, in samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteSpan {
    pub on: i64,
    pub off: i64,
    /// The same from one plan to the next.
    pub id: u64,
    /// Notes with the same draw share it.
    pub draw: u64,
    pub key: u8,
    pub velocity: u8,
    pub release: u8,
    pub deviation: i8,
    pub probability: u8,
    /// Place in a group that plays one note, and how many it has.
    pub one_of: Option<(u16, u16)>,
}

/// The notes of a track, sorted by start.
#[derive(Debug, Clone, Default)]
pub struct NotePlan {
    pub spans: Arc<[NoteSpan]>,
    /// Longest note, to know how far back to look for those that sound.
    pub longest: i64,
}

fn mix(a: u64, b: u64) -> u64 {
    // SplitMix64.
    let mut x = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl NotePlan {
    pub fn compile(clips: &[Placement], tempo: &TempoMap, rate: u32) -> NotePlan {
        let mut spans = Vec::new();
        for pl in clips.iter().filter(|c| c.clip.active) {
            let Some(m) = pl.clip.midi() else { continue };
            // Members of the groups that play one note, in order.
            let one = |g: u32| m.groups.iter().any(|(id, mode)| *id == g && *mode == GroupMode::PlayOne);
            let mut members: std::collections::HashMap<u32, u16> = Default::default();
            let place: Vec<Option<u16>> = m
                .notes
                .iter()
                .map(|n| {
                    let g = n.group.filter(|g| n.on && one(*g))?;
                    let c = members.entry(g).or_default();
                    *c += 1;
                    Some(*c - 1)
                })
                .collect();
            for (turn, piece) in m.window.pieces(pl.len).enumerate() {
                let end = piece.from + piece.len;
                let first = m.notes.partition_point(|n| n.start < piece.from);
                let last = m.notes.partition_point(|n| n.start < end);
                for (n, place) in m.notes[first..last].iter().zip(&place[first..last]).filter(|(n, _)| n.on) {
                    let at = pl.start + piece.at + (n.start - piece.from);
                    let on = tempo.sample_at(at, rate);
                    // The end of the clip, or of its loop, ends the notes.
                    let off = tempo.sample_at(at + n.len.min(end - n.start), rate).max(on + 1);
                    let here = mix(pl.id.0, turn as u64);
                    let id = mix(here, n.id.0 as u64);
                    spans.push(NoteSpan {
                        on,
                        off,
                        id,
                        draw: n.group.map_or(id, |g| mix(here, u64::MAX - g as u64)),
                        key: n.key,
                        velocity: n.velocity,
                        release: n.release,
                        deviation: n.deviation,
                        probability: n.probability,
                        one_of: place.map(|i| (i, members[&n.group.unwrap_or(0)])),
                    });
                }
            }
        }
        spans.sort_by_key(|s| (s.on, s.key));
        let longest = spans.iter().map(|s| s.off - s.on).max().unwrap_or(0);
        NotePlan { spans: spans.into(), longest }
    }

    /// Notes that started before `pos` and still sound there.
    fn sounding(&self, pos: i64) -> impl Iterator<Item = &NoteSpan> {
        let a = self.spans.partition_point(|s| s.on < pos - self.longest);
        let b = self.spans.partition_point(|s| s.on < pos);
        self.spans[a..b].iter().filter(move |s| s.off > pos)
    }
}

#[derive(Debug, Clone, Copy)]
struct Held {
    key: u8,
    release: u8,
    off: i64,
    id: u64,
}

/// What a track is playing. Lives as long as the track, whatever the plans.
#[derive(Debug)]
pub struct NotePlayer {
    held: Vec<Held>,
    /// Song position the next block should start from.
    next: Option<i64>,
    /// Counts the times the position moved: each pass draws again.
    pass: u64,
    pub events: Vec<NoteEvent>,
}

impl Default for NotePlayer {
    fn default() -> Self {
        NotePlayer { held: Vec::with_capacity(KEYS), next: None, pass: 0, events: Vec::with_capacity(MAX_EVENTS) }
    }
}

impl NotePlayer {
    /// Fills `events` with what happens during `chunk`. Allocates nothing.
    pub fn play(&mut self, plan: &NotePlan, chunk: &Chunk, on: bool, chase: bool) {
        self.events.clear();
        if !chunk.playing || !on {
            self.release_all(0);
            self.next = None;
            return;
        }
        for (i, seg) in chunk.segments().iter().enumerate() {
            let (s0, s1) = (seg.song, seg.song + seg.n as i64);
            if self.next != Some(s0) {
                self.release_all(seg.offset);
                self.pass += 1;
                if chase {
                    for s in plan.sounding(s0) {
                        self.start(s, seg.offset);
                    }
                }
            } else if i == 0 {
                self.follow(plan, s0, seg.offset);
            }
            let first = plan.spans.partition_point(|s| s.on < s0);
            for s in plan.spans[first..].iter().take_while(|s| s.on < s1) {
                self.release_until(s.on, s0, seg.offset);
                self.start(s, seg.offset + (s.on - s0) as usize);
            }
            self.release_until(s1 - 1, s0, seg.offset);
            self.next = Some(s1);
        }
    }

    /// After an edit: notes that are gone, or no longer sound here, end now.
    fn follow(&mut self, plan: &NotePlan, pos: i64, offset: usize) {
        if self.held.is_empty() {
            return;
        }
        let mut i = 0;
        while i < self.held.len() {
            let h = self.held[i];
            // A note that ends right here ends as planned.
            let found = plan.sounding(pos).find(|s| s.id == h.id && s.key == h.key);
            match found {
                Some(s) => {
                    self.held[i].off = s.off;
                    i += 1;
                }
                None if h.off == pos => i += 1,
                None => self.end(i, offset),
            }
        }
    }

    fn start(&mut self, s: &NoteSpan, offset: usize) {
        let draw = mix(self.pass, s.draw);
        if (draw % 100) as u8 >= s.probability {
            return;
        }
        if let Some((i, n)) = s.one_of
            && (draw >> 32) % n as u64 != i as u64
        {
            return;
        }
        // Two clips cannot overlap, but a chased note may meet one that starts.
        if let Some(i) = self.held.iter().position(|h| h.key == s.key) {
            self.end(i, offset);
        }
        // Room is kept for the ends.
        if self.held.len() >= KEYS || self.events.len() + self.held.len() + 2 > MAX_EVENTS {
            return;
        }
        let span = s.deviation.unsigned_abs() as u64 + 1;
        let extra = (mix(self.pass, s.id ^ 1) % span) as i32 * s.deviation.signum() as i32;
        let velocity = (s.velocity as i32 + extra).clamp(1, 127) as u8;
        self.events.push(NoteEvent { offset, channel: 0, key: s.key, velocity, on: true });
        self.held.push(Held { key: s.key, release: s.release, off: s.off, id: s.id });
    }

    fn end(&mut self, i: usize, offset: usize) {
        let h = self.held.swap_remove(i);
        self.events.push(NoteEvent { offset, channel: 0, key: h.key, velocity: h.release, on: false });
    }

    fn release_all(&mut self, offset: usize) {
        while !self.held.is_empty() {
            self.end(self.held.len() - 1, offset);
        }
    }

    /// Ends, in order, the notes that end up to `song`; the segment starts at `s0`.
    fn release_until(&mut self, song: i64, s0: i64, offset: usize) {
        while let Some((i, h)) = self.held.iter().enumerate().filter(|(_, h)| h.off <= song).min_by_key(|(_, h)| h.off)
        {
            let at = offset + (h.off - s0).max(0) as usize;
            self.end(i, at);
        }
    }
}

/// Holds notes back until the audio that goes with them arrives.
#[derive(Debug)]
pub struct NoteDelay {
    queue: std::collections::VecDeque<(u64, NoteEvent)>,
    clock: u64,
    /// Keys whose start found no room: their end is dropped too.
    dropped: [bool; KEYS],
    pub out: Vec<NoteEvent>,
}

impl Default for NoteDelay {
    fn default() -> Self {
        NoteDelay {
            queue: std::collections::VecDeque::with_capacity(MAX_EVENTS),
            clock: 0,
            dropped: [false; KEYS],
            out: Vec::with_capacity(MAX_EVENTS),
        }
    }
}

impl NoteDelay {
    /// The events of a block of `n` samples, `delay` samples later. Allocates nothing.
    pub fn run(&mut self, events: &[NoteEvent], delay: usize, n: usize) {
        self.out.clear();
        for e in events {
            let key = e.key as usize % KEYS;
            if e.on {
                // Room is kept for the end of every note that sounds.
                self.dropped[key] = self.queue.len() + 2 * KEYS > MAX_EVENTS;
            }
            if self.dropped[key] {
                continue;
            }
            self.queue.push_back((self.clock + (e.offset + delay) as u64, *e));
        }
        let end = self.clock + n as u64;
        while let Some((at, e)) = self.queue.front().copied().filter(|(at, _)| *at < end)
            && self.out.len() < MAX_EVENTS
        {
            self.queue.pop_front();
            self.out.push(NoteEvent { offset: at.saturating_sub(self.clock) as usize, ..e });
        }
        self.clock = end;
    }
}
