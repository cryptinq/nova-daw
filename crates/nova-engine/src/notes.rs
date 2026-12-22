//! MIDI clips on the song timeline, and the notes a track is playing.
//!
//! A note that has started always ends: when its time comes, when the position moves, when the
//! transport stops, or when the plan no longer has it.

use std::ops::Range;
use std::sync::Arc;

use nova_core::arrangement::Placement;
use nova_core::clip_envelope::{ClipParam, MAX_CONTROLLER, Written};
use nova_core::notes::GroupMode;
use nova_core::scale::Scale;
use nova_core::time::TempoMap;

use nova_core::midi::Message;

use crate::automation::{Curve, STEP};
use crate::graph::Chunk;
use crate::live::{MAX_EVENTS, MidiEvent, SPARE};

/// Notes of one key follow each other: at most this many sound at once.
const KEYS: usize = 128;
/// Controllers, the bend wheel and the pressure.
const CONTROLS: usize = MAX_CONTROLLER as usize + 3;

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
    /// Where the clips are, in order.
    pub clips: Arc<[(i64, i64)]>,
    pub controls: Arc<[Control]>,
    /// The scale of each clip.
    scales: Arc<[Scale]>,
}

/// A controller that clips move.
#[derive(Debug, Clone)]
pub struct Control {
    param: ClipParam,
    curve: Curve,
    /// Clips that have it, in order.
    ranges: Vec<(i64, i64)>,
}

impl Control {
    fn at(&self, song: i64) -> Option<Message> {
        let i = self.ranges.partition_point(|r| r.1 <= song);
        self.ranges.get(i).filter(|r| r.0 <= song)?;
        self.param.message(self.curve.value(song))
    }
}

/// Place of a controller among those a player remembers.
fn slot(p: ClipParam) -> Option<usize> {
    match p {
        ClipParam::Control(c) => Some(usize::from(c)),
        ClipParam::Bend => Some(CONTROLS - 2),
        ClipParam::Pressure => Some(CONTROLS - 1),
        _ => None,
    }
}

fn mix(a: u64, b: u64) -> u64 {
    // SplitMix64.
    let mut x = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl NotePlan {
    pub fn compile(clips: &[Placement], envelopes: &[Written], tempo: &TempoMap, rate: u32) -> NotePlan {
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
        let place = |c: &Placement| (tempo.sample_at(c.start, rate), tempo.sample_at(c.end(), rate));
        let midi = || clips.iter().filter(|c| c.clip.active).filter_map(|c| Some((c, c.clip.midi()?)));
        let scales = midi().map(|(_, m)| m.scale).collect();
        let clips = midi().map(|(c, _)| place(c)).collect();
        let sample = |t| tempo.sample_at(t, rate);
        let controls = envelopes.iter().filter(|w| w.param.is_midi()).map(|w| Control {
            param: w.param,
            curve: Curve::compile(&w.envelope, tempo, rate),
            ranges: w.ranges.iter().map(|r| (sample(r.start), sample(r.end()))).collect(),
        });
        NotePlan { spans: spans.into(), longest, clips, controls: controls.collect(), scales }
    }

    /// The scale of the clip that plays at this sample.
    pub fn scale(&self, song: i64) -> Option<Scale> {
        let i = self.clips.partition_point(|c| c.1 <= song);
        self.clips.get(i).filter(|c| c.0 <= song).and_then(|_| self.scales.get(i).copied())
    }

    /// Whether a clip plays at this sample.
    pub fn busy(&self, song: i64) -> bool {
        self.clips.get(self.clips.partition_point(|c| c.1 <= song)).is_some_and(|c| c.0 <= song)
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
    /// Where the clips put each controller.
    sent: [Option<ClipParam>; CONTROLS],
    last: [Option<Message>; CONTROLS],
    pub events: Vec<MidiEvent>,
}

impl Default for NotePlayer {
    fn default() -> Self {
        NotePlayer {
            held: Vec::with_capacity(KEYS),
            next: None,
            pass: 0,
            sent: [None; CONTROLS],
            last: [None; CONTROLS],
            events: Vec::with_capacity(MAX_EVENTS + SPARE),
        }
    }
}

impl NotePlayer {
    /// Fills `events` with what happens during `chunk`. `on` tells whether the segment that
    /// starts at a sample of the song plays. Allocates nothing.
    pub fn play(&mut self, plan: &NotePlan, chunk: &Chunk, on: impl Fn(i64) -> bool, chase: bool, reset: bool) {
        self.events.clear();
        if !chunk.playing {
            self.release_all(0);
            self.next = None;
            return;
        }
        for (i, seg) in chunk.segments().iter().enumerate() {
            let (s0, s1) = (seg.song, seg.song + seg.n as i64);
            if !on(s0) {
                self.release_all(seg.offset);
                self.next = None;
                continue;
            }
            let jumped = self.next != Some(s0);
            if jumped {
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
            if reset {
                self.reset(plan, s0..s1, seg.offset, jumped);
            }
            for c in plan.controls.iter() {
                self.control(c, s0..s1, seg.offset, jumped);
            }
        }
    }

    /// Follows one controller over a segment. `again`: its place is told even if it did not move.
    fn control(&mut self, c: &Control, song: Range<i64>, offset: usize, again: bool) {
        let Some(i) = slot(c.param) else { return };
        let mut tell = |s: i64, again: bool| {
            let Some(m) = c.at(s).filter(|m| again || self.last[i] != Some(*m)) else { return };
            (self.sent[i], self.last[i]) = (Some(c.param), Some(m));
            before_notes(&mut self.events, offset + (s - song.start) as usize, m);
        };
        let mut from = song.start;
        while from < song.end {
            tell(from, again && from == song.start);
            let to = (from + STEP as i64).min(song.end);
            c.curve.turns(from, to).for_each(|t| tell(t, false));
            from = to;
        }
    }

    /// Where a clip starts, the controllers it does not move go back to rest.
    fn reset(&mut self, plan: &NotePlan, song: Range<i64>, offset: usize, jumped: bool) {
        let first = plan.clips.partition_point(|c| c.1 <= song.start);
        for &(start, _) in plan.clips[first..].iter().take_while(|c| c.0 < song.end) {
            if start < song.start && !jumped {
                continue;
            }
            let at = start.max(song.start);
            for i in 0..CONTROLS {
                let Some(p) = self.sent[i].filter(|p| p.resets()) else { continue };
                if plan.controls.iter().any(|c| c.param == p && c.at(at).is_some()) {
                    continue;
                }
                if let Some(m) = p.message(p.neutral()) {
                    before_notes(&mut self.events, offset + (at - song.start) as usize, m);
                }
                (self.sent[i], self.last[i]) = (None, None);
            }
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
        self.events.push(MidiEvent { offset, channel: 0, message: Message::On { key: s.key, velocity } });
        self.held.push(Held { key: s.key, release: s.release, off: s.off, id: s.id });
    }

    fn end(&mut self, i: usize, offset: usize) {
        let h = self.held.swap_remove(i);
        let message = Message::Off { key: h.key, velocity: h.release };
        self.events.push(MidiEvent { offset, channel: 0, message });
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

/// Adds a controller before the notes of the same sample. Leaves room for these.
fn before_notes(events: &mut Vec<MidiEvent>, offset: usize, message: Message) {
    if events.len() < MAX_EVENTS / 2 {
        let at = events.partition_point(|e| e.offset < offset);
        events.insert(at, MidiEvent { offset, channel: 0, message });
    }
}

/// Holds notes back until the audio that goes with them arrives.
#[derive(Debug)]
pub struct NoteDelay {
    /// In the order they are due.
    queue: std::collections::VecDeque<(u64, MidiEvent)>,
    clock: u64,
    /// Keys whose start found no room, a bit each, by channel: their end is dropped too.
    dropped: [u128; 16],
    room: usize,
    pub out: Vec<MidiEvent>,
}

impl NoteDelay {
    /// Room for so many events, and for the ends of notes besides.
    pub fn new(events: usize, spare: usize) -> NoteDelay {
        NoteDelay {
            room: events,
            queue: std::collections::VecDeque::with_capacity(events + spare),
            clock: 0,
            dropped: [0; 16],
            out: Vec::with_capacity(events + spare),
        }
    }

    /// Adds an event of the coming block, `delay` samples later. Allocates nothing.
    pub fn push(&mut self, e: MidiEvent, delay: usize) {
        // Room is kept for the end of every note that sounds.
        let full = self.queue.len() >= self.room;
        let dropped = &mut self.dropped[(e.channel & 15) as usize];
        let skip = match e.message {
            Message::On { key, .. } => {
                let bit = 1u128 << (key & 127);
                *dropped = if full { *dropped | bit } else { *dropped & !bit };
                full
            }
            Message::Off { key, .. } => *dropped & (1u128 << (key & 127)) != 0,
            _ => full,
        };
        if skip || self.queue.len() == self.queue.capacity() {
            return;
        }
        let at = self.clock + (e.offset + delay) as u64;
        let place = self.queue.partition_point(|(t, _)| *t <= at);
        self.queue.insert(place, (at, e));
    }

    /// Fills `out` with what is due in a block of `n` samples. Allocates nothing.
    pub fn run(&mut self, n: usize) {
        self.out.clear();
        let end = self.clock + n as u64;
        while let Some((at, e)) = self.queue.front().copied().filter(|(at, _)| *at < end)
            && self.out.len() < self.out.capacity()
        {
            self.queue.pop_front();
            self.out.push(MidiEvent { offset: at.saturating_sub(self.clock) as usize, ..e });
        }
        self.clock = end;
    }
}
