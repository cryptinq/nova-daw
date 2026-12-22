//! Recording notes: the take in progress, step recording and Capture MIDI
//! (`docs/spec/10-enregistrement.md`).

use std::collections::HashMap;
use std::sync::Arc;

use nova_core::arrangement::{Asset, PlacementId, TrackId, TrackKind};
use nova_core::clip_envelope::{ClipParam, Moves};
use nova_core::edit;
use nova_core::mixer::Monitor;
use nova_core::notes::{Note, NoteId};
use nova_core::project::{CountIn, Project, TickRange};
use nova_core::record::{self, Recorded, Sound, Take};
use nova_core::time::{TempoMap, Ticks};
use nova_engine::capture::{Log, Pass, Played};
use nova_engine::realtime::Command;
use nova_io::tape::{Reel, Setup};

use crate::app::Nova;
use crate::arrange::Selection;
use crate::note_editor as editor;
use crate::strings as s;

/// A silence this long, in seconds, separates two phrases.
const SILENCE: f64 = 4.0;
/// The finest grid line: 1/64 notes and their triplets.
const LINE: i64 = nova_core::time::PPQ / 48;
/// A tempo change moves the song by less than this.
const JOINT: i64 = nova_core::time::PPQ / 1_000;

#[derive(Debug)]
pub struct Recorder {
    log: Log,
    /// The tempo maps given to the engine, by id.
    tempos: HashMap<u32, TempoMap>,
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
    /// Files of the take, as far as they are written.
    reels: Vec<Reel>,
    /// The end was seen then: the files should follow.
    ended: Option<std::time::Instant>,
}

/// The files are waited for this long.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(3);

impl Default for Recorder {
    fn default() -> Self {
        Recorder {
            log: Log::default(),
            tempos: HashMap::new(),
            starts_playback: true,
            tracks: Vec::new(),
            preview: None,
            ending: false,
            now: 0,
            rate: 48_000,
            steps: Vec::new(),
            reels: Vec::new(),
            ended: None,
        }
    }
}

impl Recorder {
    /// The engine was given a plan.
    pub(crate) fn sent(&mut self, id: u32, tempo: &TempoMap) {
        self.tempos.entry(id).or_insert_with(|| tempo.clone());
    }

    fn tempo<'a>(&'a self, id: u32, p: &'a Project) -> &'a TempoMap {
        self.tempos.get(&id).unwrap_or(&p.tempo)
    }

    /// A take is in progress.
    pub fn is_on(&self) -> bool {
        self.log.take.is_some()
    }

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
    if !nova.automation.arm && !nova.project().tracks.iter().any(|t| t.kind.has_clips() && t.mixer.arm) {
        nova.view.message = s::NOTHING_ARMED.to_owned();
    }
    nova.audio.send(Command::Record(true));
    if !nova.status.playing && nova.recorder.starts_playback != other {
        play(nova, nova.view.insert, true);
    }
}

/// Song time at a clock of a pass that may be made of several parts.
fn tick(r: &Recorder, p: &Project, parts: &[Pass], clock: i64) -> Ticks {
    let part = parts.iter().find(|x| clock <= x.end()).or(parts.last());
    let Some(x) = part else { return Ticks::ZERO };
    r.tempo(x.tempo, p).ticks_at_seconds(((x.song + clock - x.clock) as f64 + 0.5) / f64::from(r.rate))
}

/// The passes of the take in song time, each with its parts.
fn passes(p: &Project, r: &Recorder) -> Vec<(TickRange, Vec<Pass>)> {
    let (a, b) = p.punch_range();
    // Each pass, cut where the tempo changed.
    let mut passes: Vec<(TickRange, Vec<Pass>)> = Vec::new();
    for pass in r.log.take_passes(r.now) {
        let tempo = r.tempo(pass.tempo, p);
        let at = |t: Ticks| tempo.sample_at(t, r.rate);
        let Some(pass) = pass.within(a.map_or(0, at), b.map_or(i64::MAX, at)) else { continue };
        // The ends that are known exactly stay exact.
        let edge = |clock: i64| {
            let sample = pass.song + clock - pass.clock;
            let near = tick(r, p, &[pass], clock);
            let known = [a, b, Some(p.loop_brace.start), Some(p.loop_brace.end()), Some(Ticks::ZERO)];
            // So does playback that started on a grid line, which is where songs usually start.
            let line = Ticks((near.0 + LINE / 2).div_euclid(LINE) * LINE);
            known.into_iter().flatten().chain([line]).find(|t| at(*t) == sample).unwrap_or(near)
        };
        let range = TickRange::new(edge(pass.clock), edge(pass.end()));
        match passes.last_mut() {
            Some((before, parts))
                if parts.last().is_some_and(|l| l.end() == pass.clock)
                    && (before.end().0 - range.start.0).abs() < JOINT =>
            {
                *before = TickRange::new(before.start, range.end());
                parts.push(pass);
            }
            _ => passes.push((range, vec![pass])),
        }
    }
    passes
}

/// The files of a track, cut to the passes.
fn recordings(p: &mut Project, r: &Recorder, track: TrackId, passes: &[(TickRange, Vec<Pass>)]) -> Vec<Sound> {
    let mut out = Vec::new();
    for (range, parts) in passes {
        let (first, last) = (parts[0].clock, parts[parts.len() - 1].end());
        for reel in r.reels.iter().filter(|x| x.track == track && x.frames > 0) {
            // Clocks of the song that the file covers.
            let from = reel.clock - reel.late;
            let (a, b) = (first.max(from), last.min(from + reel.frames));
            if a >= b {
                continue;
            }
            let start = if a == first { range.start } else { tick(r, p, parts, a) };
            let end = if b == last { range.end() } else { tick(r, p, parts, b) };
            // Where the tempo changed: the sound was played at the one before, then at the next.
            let joints = parts[1..].iter().filter(|x| x.clock > a && x.clock < b);
            let joints = joints.map(|x| (tick(r, p, parts, x.clock), x.clock - from)).collect();
            let path = reel.path.to_string_lossy().into_owned();
            let asset = Asset { path, rate: reel.rate, channels: reel.channels, frames: reel.frames };
            let name = reel.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let asset = edit::add_asset(p, asset);
            out.push(Sound { range: TickRange::new(start, end), asset, frame: a - from, joints, end: b - from, name });
        }
    }
    out
}

/// The takes of a MIDI track so far.
fn takes(p: &Project, r: &Recorder, track: TrackId, passes: &[(TickRange, Vec<Pass>)]) -> Vec<Take> {
    let one = |(i, (range, parts)): (usize, &(TickRange, Vec<Pass>))| {
        let (from, to) = (parts[0].clock, parts[parts.len() - 1].end());
        let notes = r.log.notes_of(track, from, to, i == 0).map(|(n, from, to)| {
            let start = tick(r, p, parts, from).max(range.start);
            let end = tick(r, p, parts, to).min(range.end()).max(start + Ticks(1));
            Note { release: n.release, ..Note::new(n.key, start, end - start, n.velocity) }
        });
        let mut moves = Vec::new();
        for (clock, m) in r.log.moves_of(track, from, to) {
            Moves::add(&mut moves, tick(r, p, parts, clock).max(range.start).min(range.end()), m);
        }
        before(r, track, from, &mut moves);
        Take { range: *range, notes: notes.collect(), moves }
    };
    passes.iter().enumerate().map(one).collect()
}

/// Where each controller stood before it moved.
fn before(r: &Recorder, track: TrackId, from: i64, moves: &mut [Moves]) {
    for (_, m) in r.log.moves_of(track, i64::MIN, from) {
        if let Some((id, v)) = ClipParam::of_message(m)
            && let Some(x) = moves.iter_mut().find(|x| x.param == id)
        {
            x.before = Some(v);
        }
    }
}

/// Writes the take; tells which clips are new, with their new notes.
fn write(p: &mut Project, r: &Recorder) -> Vec<Recorded> {
    let passes = passes(p, r);
    let mut out = Vec::new();
    for t in &r.tracks {
        if p.track(*t).is_some_and(|t| t.kind == TrackKind::Midi) {
            let takes = takes(p, r, *t, &passes);
            out.extend(record::write(p, *t, &takes));
        } else {
            let sounds = recordings(p, r, *t, &passes);
            out.extend(record::write_audio(p, *t, &sounds).into_iter().map(|id| (id, Vec::new())));
        }
    }
    out
}

/// Puts the take in the document. Its quantization can be undone alone.
fn finish(nova: &mut Nova) {
    nova.recorder.reels = nova.audio.reels();
    nova.media.live.clear();
    let lost: i64 = nova.recorder.reels.iter().map(|r| r.missing).sum();
    if lost > 0 {
        nova.view.message = s::lost_samples(lost);
    }
    let r = std::mem::take(&mut nova.recorder);
    let mut made = Vec::new();
    nova.history.edit(s::UNDO_RECORD, |p| made = write(p, &r));
    nova.history.edit(s::UNDO_RECORD_QUANTIZATION, |p| record::quantize(p, &made));
    nova.recorder = Recorder { preview: None, tracks: Vec::new(), reels: Vec::new(), ending: false, ended: None, ..r };
    nova.recorder.log.take = None;
    if !made.is_empty() {
        nova.arrange.selection = Selection::Clips(made.iter().map(|m| m.0).collect());
    }
}

/// The engine is a new one, with a clock of its own.
pub fn engine_replaced(nova: &mut Nova) {
    if nova.recorder.log.take.is_some() {
        finish(nova);
    } else {
        // Files of a take that is already in the document: their clocks mean nothing now.
        drop(nova.audio.reels());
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
        // The files end a little later than the notes.
        let since = *nova.recorder.ended.get_or_insert_with(std::time::Instant::now);
        let end = nova.recorder.log.take.and_then(|t| t.1);
        let sound = |t: &TrackId| nova.project().track(*t).is_some_and(|t| t.kind == TrackKind::Audio);
        let complete = nova.audio.take_ended() == end || !nova.recorder.tracks.iter().any(sound);
        if complete || since.elapsed() > PATIENCE {
            finish(nova);
        }
        return;
    }
    let names = nova.project().tracks.iter().filter(|t| t.kind == TrackKind::Audio);
    let setup = Setup {
        dir: crate::commands::recorded_dir(nova),
        bits: nova.view.bits,
        kind: nova.view.record_as,
        names: names.map(|t| (t.id, t.name.clone())).collect(),
    };
    let error = (nova.view.driver_error * nova.status.rate as f32 / 1e3).round() as i32;
    nova.audio.set_recording(&setup, error);
    if let Some(e) = nova.audio.tape_error() {
        nova.view.message = e;
    }
    let r = &mut nova.recorder;
    while let Some(e) = nova.audio.next_logged() {
        r.log.push(e);
    }
    (r.now, r.rate) = (nova.status.clock - nova.status.late, nova.status.rate.max(1));
    let Some((_, end)) = r.log.take else { return };
    for t in nova.history.project().tracks.iter().filter(|t| t.kind.has_clips() && t.mixer.arm) {
        if !r.tracks.contains(&t.id) {
            r.tracks.push(t.id);
        }
    }
    r.ending = end.is_some();
    r.reels = nova.audio.reels();
    let mut p = nova.history.project().clone();
    write(&mut p, r);
    // The files are in the preview under the numbers it gave them.
    let id = |path: &str| p.assets.iter().find(|a| a.1.path == path).map(|a| *a.0);
    let peaks = r.reels.iter().filter_map(|r| Some((id(&r.path.to_string_lossy())?, r.peaks.clone())));
    nova.media.live = peaks.collect();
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
    let Some(track) = edit::find_on_track(nova.project(), c.id).map(|(t, _)| t) else { return false };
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
    // From the first note on, and on their way to the end of the last one.
    let moves_of = |t: TrackId, at: &dyn Fn(i64) -> Option<Ticks>| {
        let mut moves = Vec::new();
        for (clock, m) in r.log.moves_of(t, start, i64::MAX) {
            if let Some(at) = at(clock) {
                Moves::add(&mut moves, at, m);
            }
        }
        before(r, t, start, &mut moves);
        moves
    };
    let mut made = Vec::new();
    if nova.status.playing {
        let at = |clock: i64| {
            let (song, tempo) = r.log.song_at(clock).filter(|s| s.0 >= 0)?;
            Some(r.tempo(tempo, &p).ticks_at_seconds((song as f64 + 0.5) / rate))
        };
        let notes_of = |t: TrackId| {
            let notes = phrase.iter().filter(|n| n.track == t).filter_map(|n| {
                let a = at(n.on)?;
                // Held through a jump of the song, it lasts as long as it was held.
                let held = Ticks::from_quarters((off(n) - n.on) as f64 / rate * p.tempo.bpm_at(a) / 60.0);
                let b = at(off(n)).filter(|b| *b > a).unwrap_or(a + held);
                Some(Note { release: n.release, ..Note::new(n.key, a, b - a, n.velocity) })
            });
            notes.collect::<Vec<_>>()
        };
        let notes: Vec<_> = tracks.iter().map(|t| (*t, notes_of(*t))).collect();
        nova.history.edit(s::UNDO_CAPTURE, |p| {
            for (t, notes) in &notes {
                made.extend(record::capture_playing(p, *t, notes, &moves_of(*t, &at)));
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
                let moves = moves_of(*t, &|c| Some(ticks(seconds(c))));
                made.extend(record::capture_clip(p, *t, insert, len, notes, &moves));
            }
        });
        nova.audio.send(Command::Play(insert));
    }
    // What was taken is not taken twice.
    nova.recorder.log.moved.retain(|m| !tracks.contains(&m.1));
    nova.recorder.log.played.retain(|n| n.off.is_none() || !tracks.contains(&n.track));
    nova.arrange.selection = Selection::Clips(made);
}
