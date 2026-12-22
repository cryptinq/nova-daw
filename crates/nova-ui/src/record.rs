//! Recording notes: the take in progress, step recording and Capture MIDI
//! (`docs/spec/10-enregistrement.md`).

use std::sync::Arc;

use nova_core::arrangement::{PlacementId, TrackId, TrackKind};
use nova_core::edit;
use nova_core::mixer::Monitor;
use nova_core::notes::{Note, NoteId};
use nova_core::project::{CountIn, Project, TickRange};
use nova_core::record::{self, Recorded, Take};
use nova_core::time::Ticks;
use nova_engine::capture::{Log, Played};
use nova_engine::realtime::Command;

use crate::app::Nova;
use crate::arrange::Selection;
use crate::note_editor as editor;
use crate::strings as s;

/// A silence this long, in seconds, separates two phrases.
const SILENCE: f64 = 4.0;
/// The finest grid line: 1/64 notes and their triplets.
const LINE: i64 = nova_core::time::PPQ / 48;

#[derive(Debug)]
pub struct Recorder {
    log: Log,
    /// "Start Playback with Record" (a setting).
    pub starts_playback: bool,
    /// Tracks armed at some point of the take.
    tracks: Vec<TrackId>,
    /// The document with the take in progress written in, as it will be.
    preview: Option<Arc<Project>>,
    /// The end of the take was seen: its last notes are in by the next frame.
    ending: bool,
    /// Clock heard now, and its rate.
    now: i64,
    rate: u32,
    /// Notes put by step recording for the keys still held: when the key was pressed, and the
    /// note.
    steps: Vec<(i64, u8, PlacementId, NoteId)>,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder {
            log: Log::default(),
            starts_playback: true,
            tracks: Vec::new(),
            preview: None,
            ending: false,
            now: 0,
            rate: 48_000,
            steps: Vec::new(),
        }
    }
}

impl Recorder {
    /// The document as heard and shown during a take.
    pub fn preview(&self) -> Option<&Arc<Project>> {
        self.preview.as_ref()
    }

    /// Changes when the take has something new to be heard.
    pub fn version(&self) -> Option<u64> {
        self.preview.as_ref().map(|_| self.log.version)
    }
}

/// Starts playback, after the count-in when recording.
pub fn play(nova: &mut Nova, from: Ticks, recording: bool) {
    nova.audio.send(Command::Play(from));
    if let (true, CountIn::Bars(n)) = (recording, nova.project().metronome.count_in) {
        let bar = nova.project().meter.signature_at(from).bar_len();
        nova.audio.send(Command::CountIn(Ticks(bar.0 * i64::from(n))));
    }
}

/// The record button. `other`: does the opposite of "Start Playback with Record".
pub fn toggle(nova: &mut Nova, other: bool) {
    if nova.status.recording {
        nova.audio.send(Command::Record(false));
        return;
    }
    if !nova.project().tracks.iter().any(|t| t.kind == TrackKind::Midi && t.mixer.arm) {
        nova.view.message = s::NOTHING_ARMED.to_owned();
    }
    nova.audio.send(Command::Record(true));
    if !nova.status.playing && nova.recorder.starts_playback != other {
        play(nova, nova.view.insert, true);
    }
}

/// The takes of a track so far, in song time.
fn takes(p: &Project, r: &Recorder, track: TrackId) -> Vec<Take> {
    let (a, b) = p.punch_range();
    let at = |t: Ticks| p.tempo.sample_at(t, r.rate);
    let passes = r.log.take_passes(r.now, a.map_or(0, at), b.map_or(i64::MAX, at));
    let ticks = |sample: i64| p.tempo.ticks_at_seconds((sample as f64 + 0.5) / f64::from(r.rate));
    let one = |i: usize| {
        let pass = passes[i];
        // The ends that are known exactly stay exact.
        let edge = |sample: i64| {
            let known = [a, b, Some(p.loop_brace.start), Some(p.loop_brace.end()), Some(Ticks::ZERO)];
            // So does playback that started on a grid line, which is where songs usually start.
            let line = Ticks((ticks(sample).0 + LINE / 2).div_euclid(LINE) * LINE);
            let exact = known.into_iter().flatten().chain([line]).find(|t| at(*t) == sample);
            exact.unwrap_or_else(|| ticks(sample))
        };
        let range = TickRange::new(edge(pass.song), edge(pass.song + pass.len));
        let notes = r.log.notes_of(track, &passes, i).map(|(n, from, to)| {
            let start = ticks(from).max(range.start);
            let end = ticks(to).min(range.end()).max(start + Ticks(1));
            Note { release: n.release, ..Note::new(n.key, start, end - start, n.velocity) }
        });
        Take { range, notes: notes.collect() }
    };
    (0..passes.len()).map(one).collect()
}

fn write(p: &mut Project, r: &Recorder) -> Vec<Recorded> {
    let takes: Vec<(TrackId, Vec<Take>)> = r.tracks.iter().map(|t| (*t, takes(p, r, *t))).collect();
    takes.iter().flat_map(|(t, takes)| record::write(p, *t, takes)).collect()
}

/// Puts the take in the document. Its quantization can be undone alone.
fn finish(nova: &mut Nova) {
    let r = std::mem::take(&mut nova.recorder);
    let mut made = Vec::new();
    nova.history.edit(s::UNDO_RECORD, |p| made = write(p, &r));
    nova.history.edit(s::UNDO_RECORD_QUANTIZATION, |p| record::quantize(p, &made));
    nova.recorder = Recorder { preview: None, tracks: Vec::new(), ending: false, ..r };
    nova.recorder.log.take = None;
    if !made.is_empty() {
        nova.arrange.selection = Selection::Clips(made.iter().map(|m| m.0).collect());
    }
}

/// The engine is a new one, with a clock of its own.
pub fn engine_replaced(nova: &mut Nova) {
    if nova.recorder.log.take.is_some() {
        finish(nova);
    }
    nova.recorder.log = Log::default();
    nova.recorder.steps.clear();
}

/// Once per frame, after the status was read.
pub fn update(nova: &mut Nova) {
    if nova.recorder.ending {
        while let Some(e) = nova.audio.next_logged() {
            nova.recorder.log.push(e);
        }
        finish(nova);
        return;
    }
    let r = &mut nova.recorder;
    while let Some(e) = nova.audio.next_logged() {
        r.log.push(e);
    }
    (r.now, r.rate) = (nova.status.clock - nova.status.late, nova.status.rate.max(1));
    let Some((_, end)) = r.log.take else { return };
    for t in nova.history.project().tracks.iter().filter(|t| t.kind == TrackKind::Midi && t.mixer.arm) {
        if !r.tracks.contains(&t.id) {
            r.tracks.push(t.id);
        }
    }
    r.ending = end.is_some();
    let mut p = nova.history.project().clone();
    write(&mut p, r);
    r.preview = Some(Arc::new(p));
}

/// Keys held on a track.
fn held(r: &Recorder, track: TrackId) -> Vec<Played> {
    r.log.played.iter().filter(|p| p.track == track && p.off.is_none()).copied().collect()
}

/// Step recording: an arrow key in the note editor while keys are held. Forward, the held notes
/// are added, or last one step more; backward, those just added go. `false` when it does not
/// apply.
pub fn step(nova: &mut Nova, forward: bool) -> bool {
    if nova.status.playing || !nova.notes.preview {
        return false;
    }
    let clips = editor::clips(nova);
    let Some(c) = editor::active(nova, &clips).map(|i| &clips[i]).filter(|c| c.editable) else { return false };
    let Some(track) = edit::find(nova.project(), c.id).map(|(t, _)| t) else { return false };
    if !nova.project().track(track).is_some_and(|t| t.mixer.arm) {
        return false;
    }
    let held = held(&nova.recorder, track);
    if held.is_empty() {
        return false;
    }
    let len = nova.notes.step(&editor::meter(nova.project(), &clips));
    let steps = &mut nova.recorder.steps;
    steps.retain(|s| s.2 == c.id && held.iter().any(|h| (h.on, h.key) == (s.0, s.1)));
    let mine: Vec<NoteId> = steps.iter().map(|s| s.3).collect();
    if !forward {
        if mine.is_empty() {
            return false;
        }
        let first = c.midi.notes.iter().filter(|n| mine.contains(&n.id)).map(|n| n.start).min();
        nova.history.edit(s::UNDO_STEP, |p| {
            edit::edit_midi(p, c.id, |m| m.take(&mine));
        });
        nova.recorder.steps.clear();
        if let Some(t) = first {
            nova.notes.cursor = c.origin + t;
        }
        return true;
    }
    let at = nova.notes.cursor - c.origin;
    let mut added = Vec::new();
    nova.history.edit(s::UNDO_STEP, |p| {
        edit::edit_midi(p, c.id, |m| {
            m.update(&mine, |n| n.len = n.len + len);
            for h in held.iter().filter(|h| !nova.recorder.steps.iter().any(|s| (s.0, s.1) == (h.on, h.key))) {
                let ids = m.put([Note::new(h.key, at, len, h.velocity)]);
                added.extend(ids.first().map(|id| (h.on, h.key, c.id, *id)));
            }
        });
    });
    nova.recorder.steps.extend(added);
    nova.notes.cursor = nova.notes.cursor + len;
    nova.notes.clear_selection();
    true
}

/// "Capture MIDI": makes a clip of what was just played.
pub fn capture(nova: &mut Nova) {
    let p = nova.project().clone();
    let midi = |armed: bool| {
        let on = move |t: &&Arc<nova_core::arrangement::Track>| {
            t.kind == TrackKind::Midi && if armed { t.mixer.arm } else { t.routing.monitor == Monitor::In }
        };
        p.tracks.iter().filter(on).map(|t| t.id).collect::<Vec<_>>()
    };
    let mut tracks = midi(true);
    if tracks.is_empty() {
        tracks = midi(false);
    }
    let r = &nova.recorder;
    let rate = f64::from(r.rate);
    let mut all: Vec<Played> = r.log.played.iter().filter(|n| tracks.contains(&n.track)).copied().collect();
    all.sort_by_key(|n| n.on);
    let off = |n: &Played| n.off.unwrap_or(r.now).max(n.on + 1);
    // The last phrase.
    let mut first = all.len();
    let mut until = i64::MAX;
    while first > 0 && {
        let end = all[..first].iter().map(off).max().unwrap_or(0);
        until == i64::MAX || ((until - end) as f64) < SILENCE * rate
    } {
        first -= 1;
        until = all[first].on;
    }
    let phrase = &all[first..];
    let Some(start) = phrase.first().map(|n| n.on) else {
        nova.view.message = s::NOTHING_TO_CAPTURE.to_owned();
        return;
    };
    let mut made = Vec::new();
    if nova.status.playing {
        let at = |sample: i64| p.tempo.ticks_at_seconds((sample as f64 + 0.5) / rate);
        let notes_of = |t: TrackId| {
            let notes = phrase.iter().filter(|n| n.track == t).filter_map(|n| {
                let song = r.log.song_at(n.on).filter(|s| *s >= 0)?;
                let (a, b) = (at(song), at(song + off(n) - n.on));
                Some(Note { release: n.release, ..Note::new(n.key, a, b - a, n.velocity) })
            });
            notes.collect::<Vec<_>>()
        };
        let notes: Vec<_> = tracks.iter().map(|t| (*t, notes_of(*t))).collect();
        nova.history.edit(s::UNDO_CAPTURE, |p| {
            for (t, notes) in &notes {
                made.extend(record::capture_playing(p, *t, notes));
            }
        });
    } else {
        let insert = nova.view.insert;
        let bar = p.meter.signature_at(insert).bar_len().as_quarters();
        let seconds = |c: i64| (c - start) as f64 / rate;
        let starts: Vec<f64> = phrase.iter().map(|n| seconds(n.on)).collect();
        let end = phrase.iter().map(|n| seconds(off(n))).fold(0.0, f64::max);
        let free = p.tempo.points.is_empty() && p.tracks.iter().all(|t| t.clips.is_empty());
        let found = if free { record::detect(&starts, end, bar) } else { None };
        let bpm = found.map_or(p.tempo.bpm_at(insert), |f| f.bpm);
        let last = starts.last().copied().unwrap_or(0.0) * bpm / 60.0;
        let len = Ticks::from_quarters(found.map_or_else(|| record::whole_bars(last, bar) * bar, |f| f.quarters));
        let ticks = |s: f64| Ticks::from_quarters(s * bpm / 60.0);
        // Those before the phrase stay in the clip, before its start.
        let notes_of = |t: TrackId| {
            let notes = all.iter().filter(|n| n.track == t).map(|n| {
                let (a, b) = (ticks(seconds(n.on)), ticks(seconds(off(n))));
                Note { release: n.release, ..Note::new(n.key, a, b - a, n.velocity) }
            });
            notes.collect::<Vec<_>>()
        };
        let mut notes: Vec<_> = tracks.iter().map(|t| (*t, notes_of(*t))).collect();
        // A track where nothing was played in the phrase gets no clip.
        notes.retain(|(t, _)| phrase.iter().any(|n| n.track == *t));
        nova.history.edit(s::UNDO_CAPTURE, |p| {
            if found.is_some() {
                p.tempo.bpm = bpm;
            }
            for (t, notes) in &notes {
                made.extend(record::capture_clip(p, *t, insert, len, notes));
            }
        });
        nova.audio.send(Command::Play(insert));
    }
    // What was taken is not taken twice.
    nova.recorder.log.played.retain(|n| n.off.is_none() || !tracks.contains(&n.track));
    nova.arrange.selection = Selection::Clips(made);
}
