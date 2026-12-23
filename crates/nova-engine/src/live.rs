//! Notes played now: from a MIDI port, the computer keyboard, the editor, or another track.
//!
//! A key that a track let in is let go when it is released, whatever changed in between: its
//! routing, its arm button, the port itself.

use std::time::Instant;

use nova_core::arrangement::{DeviceId, TrackId};
use nova_core::midi::{ALL_NOTES_OFF, ALL_SOUND_OFF, BEND_CENTER, Message, SUSTAIN};

/// Events beyond this many in a block: only ends are added.
pub const MAX_EVENTS: usize = 4_096;
/// Room kept for those ends.
pub const SPARE: usize = 1_024;
/// Keys held at once, all sources together.
const MAX_HELD: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Place of the port in [`crate::plan::Library::ports`].
    Port(u16),
    Computer,
    /// The editor, heard on this track whatever its monitoring.
    Preview(TrackId),
    /// Notes another track gives.
    Track(TrackId),
    /// Notes that an instrument of another track makes.
    Instrument(DeviceId),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveEvent {
    pub from: Source,
    /// When it was played; `None` for as soon as possible.
    pub at: Option<Instant>,
    pub channel: u8,
    pub message: Message,
}

/// A message in a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MidiEvent {
    /// Sample in the block.
    pub offset: usize,
    pub channel: u8,
    pub message: Message,
}

/// A message for a port, `frame` samples after the start of the callback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SentEvent {
    pub frame: usize,
    pub port: u16,
    pub channel: u8,
    pub message: Message,
}

/// What the song tells those that follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pulse {
    /// 24 in a quarter note, while the song goes.
    Clock,
    /// It starts, or moved: the next [`Pulse::Go`] is on this sixteenth.
    Place(u16),
    Go,
    /// The first bar since the song started or moved.
    Bar,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Out {
    Message { port: u16, channel: u8, message: Message },
    Pulse(Pulse),
}

/// For the ports, with the time it is due.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutEvent {
    pub at: Instant,
    pub what: Out,
}

/// Adds an event after those of the same sample. Allocates nothing; `events` has room for
/// [`MAX_EVENTS`] and [`SPARE`].
pub fn insert(events: &mut Vec<MidiEvent>, e: MidiEvent) {
    if events.len() < events.capacity() {
        let at = events.partition_point(|x| x.offset <= e.offset);
        events.insert(at, e);
    }
}

/// What a message holds down: a key, the pedal, or the bend wheel.
const PEDAL: u8 = 128;
const WHEEL: u8 = 129;

/// What it holds, and whether it starts or ends.
fn holds(m: Message) -> Option<(u8, bool)> {
    match m {
        Message::On { key, .. } => Some((key, true)),
        Message::Off { key, .. } => Some((key, false)),
        Message::Control { controller: SUSTAIN, value } => Some((PEDAL, value >= 64)),
        Message::Bend(v) => Some((WHEEL, v != BEND_CENTER)),
        _ => None,
    }
}

/// Message that lets go of what is held.
fn end_of(held: u8) -> Message {
    match held {
        PEDAL => Message::Control { controller: SUSTAIN, value: 0 },
        WHEEL => Message::Bend(BEND_CENTER),
        key => Message::Off { key, velocity: 64 },
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Held<S> {
    from: S,
    channel: u8,
    what: u8,
}

/// What each source holds down.
#[derive(Debug)]
pub struct HeldKeys<S> {
    held: Vec<Held<S>>,
}

impl<S> Default for HeldKeys<S> {
    fn default() -> Self {
        HeldKeys { held: Vec::with_capacity(MAX_HELD) }
    }
}

impl<S: Copy + PartialEq> HeldKeys<S> {
    /// Whether to let `m` through. `open`: the source is listened to now.
    pub fn pass(&mut self, from: S, channel: u8, m: Message, open: bool) -> bool {
        let Some((what, starts)) = holds(m) else { return open };
        let h = Held { from, channel, what };
        let at = self.held.iter().position(|x| *x == h);
        match (starts, at) {
            (true, Some(_)) => open,
            (true, None) => {
                let room = open && self.held.len() < MAX_HELD;
                if room {
                    self.held.push(h);
                }
                room
            }
            (false, Some(i)) => {
                self.held.swap_remove(i);
                true
            }
            (false, None) => false,
        }
    }

    /// Lets go of what `gone` tells, by source and channel.
    pub fn release(&mut self, gone: impl Fn(S, u8) -> bool, mut emit: impl FnMut(S, u8, Message)) {
        self.held.retain(|h| {
            let out = gone(h.from, h.channel);
            if out {
                emit(h.from, h.channel, end_of(h.what));
            }
            !out
        });
    }
}

/// A message that asks for silence rather than plays.
pub fn is_panic(m: Message) -> bool {
    matches!(m, Message::Control { controller: ALL_NOTES_OFF | ALL_SOUND_OFF, .. })
}
