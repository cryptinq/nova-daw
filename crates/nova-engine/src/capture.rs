//! What was played, for recording and Capture MIDI. The audio thread logs the notes that reach
//! the tracks and every move of the transport, all dated by one clock: the samples rendered
//! since the engine started. The interface keeps the log and tells where in the song each note
//! was heard, once the take is over.

use std::collections::VecDeque;

use nova_core::arrangement::TrackId;
use nova_core::midi::Message;

/// Entries the audio thread can hold between two callbacks.
pub const MAX_LOGGED: usize = 4_096;
/// Notes, and moves of controllers, kept by the interface.
const MAX_PLAYED: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Logged {
    /// From here the transport runs from this sample of the song, or stands still. `tempo` is
    /// [`crate::plan::RenderPlan::tempo_id`].
    Move { song: Option<i64>, tempo: u32 },
    /// Recording starts or ends.
    Record(bool),
    /// A key of a track that is armed or monitored. Its clock is when the player heard the
    /// song as they pressed it, not when it was rendered.
    Key { track: TrackId, channel: u8, message: Message },
}

/// Frames in one packet.
pub const PACKET: usize = 128;

/// What a packet is about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Packed {
    /// Sound an armed track takes in. `late`: its samples were played over what the song
    /// rendered that much earlier.
    Sound { track: TrackId, late: i64, mono: bool },
    /// Same as [`Logged::Record`].
    Record(bool),
    /// Nothing more: the clock went on until here.
    Tick,
}

/// Sound for the files, dated by the clock of the log.
#[derive(Debug, Clone, Copy)]
pub struct Packet {
    pub clock: i64,
    pub what: Packed,
    pub n: usize,
    pub frames: [[f32; 2]; PACKET],
}

impl Packet {
    pub fn new(clock: i64, what: Packed) -> Packet {
        Packet { clock, what, n: 0, frames: [[0.0; 2]; PACKET] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry {
    pub clock: i64,
    pub what: Logged,
}

/// A key pressed on a track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Played {
    pub track: TrackId,
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    pub release: u8,
    pub on: i64,
    /// `None` while it is held.
    pub off: Option<i64>,
}

/// A stretch of the song played in one go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    pub clock: i64,
    /// Sample of the song at `clock`.
    pub song: i64,
    pub len: i64,
    /// Tempo map that the samples of the song are counted with.
    pub tempo: u32,
}

impl Pass {
    pub fn end(&self) -> i64 {
        self.clock + self.len
    }

    /// The part of it inside a range of the song.
    pub fn within(self, from: i64, to: i64) -> Option<Pass> {
        let a = self.song.max(from);
        let b = (self.song + self.len).min(to);
        (a < b).then(|| Pass { clock: self.clock + a - self.song, song: a, len: b - a, ..self })
    }
}

/// The interface's side of the log.
#[derive(Debug, Default)]
pub struct Log {
    moves: VecDeque<(i64, Option<i64>, u32)>,
    pub played: VecDeque<Played>,
    /// Controllers, bend and pressure of the tracks, with their clocks.
    pub moved: VecDeque<(i64, TrackId, Message)>,
    /// Start of the take, and its end once known.
    pub take: Option<(i64, Option<i64>)>,
    /// Changes with each finished note and each move of the transport.
    pub version: u64,
}

impl Log {
    pub fn push(&mut self, e: Entry) {
        match e.what {
            Logged::Move { song, tempo } => {
                // Two moves at once: the last one counts.
                if self.moves.back().is_some_and(|m| m.0 == e.clock) {
                    self.moves.pop_back();
                }
                self.moves.push_back((e.clock, song, tempo));
                self.version += 1;
                self.trim();
            }
            Logged::Record(true) => self.take = Some((e.clock, None)),
            Logged::Record(false) => {
                if let Some(t) = &mut self.take {
                    t.1.get_or_insert(e.clock.max(t.0));
                }
            }
            Logged::Key { track, channel, message } => {
                let same = |p: &&mut Played, key| p.track == track && p.channel == channel && p.key == key;
                match message {
                    Message::On { key, velocity } => {
                        if let Some(p) = self.played.iter_mut().rev().find(|p| same(p, key) && p.off.is_none()) {
                            p.off = Some(e.clock);
                        }
                        if self.played.len() >= MAX_PLAYED && self.take.is_none() {
                            self.played.pop_front();
                        }
                        let p = Played { track, channel, key, velocity, release: 64, on: e.clock, off: None };
                        self.played.push_back(p);
                    }
                    Message::Off { key, velocity } => {
                        if let Some(p) = self.played.iter_mut().rev().find(|p| same(p, key) && p.off.is_none()) {
                            (p.off, p.release) = (Some(e.clock.max(p.on + 1)), velocity);
                            self.version += 1;
                        }
                    }
                    Message::KeyPressure { .. } => {}
                    m => {
                        if self.moved.len() >= MAX_PLAYED && self.take.is_none() {
                            self.moved.pop_front();
                        }
                        self.moved.push_back((e.clock, track, m));
                        self.version += 1;
                    }
                }
            }
        }
    }

    /// Forgets the moves no kept note needs.
    fn trim(&mut self) {
        let take = self.take.map_or(i64::MAX, |t| t.0);
        let oldest = self.played.front().map_or(i64::MAX, |p| p.on).min(take);
        while self.moves.len() > 64 && self.moves[1].0 < oldest {
            self.moves.pop_front();
        }
    }

    /// Where the transport was between two clocks, in order.
    pub fn passes(&self, from: i64, to: i64) -> Vec<Pass> {
        let mut out: Vec<Pass> = Vec::new();
        for (i, &(clock, song, tempo)) in self.moves.iter().enumerate() {
            let Some(song) = song else { continue };
            let end = self.moves.get(i + 1).map_or(to, |m| m.0).min(to);
            let start = clock.max(from);
            if start >= end {
                continue;
            }
            let p = Pass { clock: start, song: song + start - clock, len: end - start, tempo };
            // A plan or a button that changes nothing to the song does not cut it.
            match out.last_mut() {
                Some(l) if l.end() == p.clock && l.song + l.len == p.song && l.tempo == tempo => l.len += p.len,
                _ => out.push(p),
            }
        }
        out
    }

    /// Sample of the song heard at a clock, and the tempo map it is counted with.
    pub fn song_at(&self, clock: i64) -> Option<(i64, u32)> {
        let i = self.moves.partition_point(|m| m.0 <= clock).checked_sub(1)?;
        let (c, song, tempo) = self.moves[i];
        song.map(|s| (s + clock - c, tempo))
    }

    /// Controllers a track took in between two clocks.
    pub fn moves_of(&self, track: TrackId, from: i64, to: i64) -> impl Iterator<Item = (i64, Message)> {
        self.moved.iter().filter(move |m| m.1 == track && (from..to).contains(&m.0)).map(|m| (m.0, m.2))
    }

    /// What the take covers up to `now`.
    pub fn take_passes(&self, now: i64) -> Vec<Pass> {
        self.take.map_or_else(Vec::new, |(a, b)| self.passes(a, b.unwrap_or(now)))
    }

    /// Notes of a track between two clocks, with the clocks they start and end at. A note
    /// belongs to the pass it starts in and ends with it. One that is held as the `first`
    /// pass starts, a little early, starts with it.
    pub fn notes_of(
        &self,
        track: TrackId,
        from: i64,
        to: i64,
        first: bool,
    ) -> impl Iterator<Item = (Played, i64, i64)> {
        self.played.iter().filter(move |n| n.track == track).filter_map(move |n| {
            let off = n.off.unwrap_or(i64::MAX);
            let early = first && n.on < from && off > from;
            if !early && !(from..to).contains(&n.on) {
                return None;
            }
            Some((*n, n.on.clamp(from, to), off.clamp(from, to)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(entries: &[(i64, Logged)]) -> Log {
        let mut l = Log::default();
        entries.iter().for_each(|&(clock, what)| l.push(Entry { clock, what }));
        l
    }

    fn key(key: u8, on: bool) -> Logged {
        let message = if on { Message::On { key, velocity: 100 } } else { Message::Off { key, velocity: 0 } };
        Logged::Key { track: TrackId(1), channel: 0, message }
    }

    #[test]
    fn a_loop_makes_passes_and_cuts_the_notes_held_through_it() {
        use Logged::Record;
        let go = |song| Logged::Move { song, tempo: 0 };
        let l = log(&[
            (0, Record(true)),
            (90, key(1, true)),
            (100, go(Some(1_000))),
            (150, key(1, false)),
            (180, key(2, true)),
            (200, go(Some(1_000))),
            (230, key(2, false)),
            (240, key(3, true)),
            (250, Record(false)),
            (260, go(None)),
        ]);
        let p = l.take_passes(999);
        let pass = |clock, song, len| Pass { clock, song, len, tempo: 0 };
        assert_eq!(p, [pass(100, 1_000, 100), pass(200, 1_000, 50)]);
        let notes = |p: Pass, first| {
            l.notes_of(TrackId(1), p.clock, p.end(), first).map(|(n, a, b)| (n.key, a, b)).collect::<Vec<_>>()
        };
        assert_eq!(notes(p[0], true), [(1, 100, 150), (2, 180, 200)]);
        assert_eq!(notes(p[1], false), [(3, 240, 250)]);
        // Punched: only what is in the range.
        assert_eq!([p[0], p[1]].map(|p| p.within(1_020, 1_060).unwrap()), [pass(120, 1_020, 40), pass(220, 1_020, 30)]);
        assert_eq!((l.song_at(130), l.song_at(50), l.song_at(300)), (Some((1_030, 0)), None, None));
    }
}
