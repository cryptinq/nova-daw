//! Standard MIDI files: reading one into the song, writing a clip.

use midly::num::{u4, u7, u15, u24, u28};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use nova_core::arrangement::{Placement, PlacementId, TrackKind};
use nova_core::clip_envelope::{Moves, joined};
use nova_core::edit;
use nova_core::midi::Message;
use nova_core::notes::{Midi, Note};
use nova_core::project::{Project, TickRange};
use nova_core::time::{MAX_BPM, MIN_BPM, PPQ, Signature, SignatureChange, TempoPoint, Ticks};

/// Written files: 480 and 384 divide it, so notes from most files go back where they were.
const PER_QUARTER: i64 = 1_920;
/// A tempo ramp is written as steps this far apart.
const RAMP_STEP: i64 = PPQ / 4;
/// So are the moves of a controller.
const MOVE_STEP: i64 = PPQ / 64;

#[derive(Debug, Clone, PartialEq)]
pub struct FileTrack {
    pub name: String,
    pub notes: Vec<Note>,
    /// Controllers, bend and pressure.
    pub moves: Vec<Moves>,
    pub len: Ticks,
}

/// What a file holds that Nova uses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MidiFile {
    /// Those with notes.
    pub tracks: Vec<FileTrack>,
    /// Each tempo holds until the next.
    pub tempos: Vec<(Ticks, f64)>,
    pub signatures: Vec<(Ticks, Signature)>,
}

/// Tempo of a number of microseconds per quarter note. Files round it: the plain number that
/// gives the same is the one that was meant.
fn bpm(micros: u32) -> f64 {
    let exact = 60e6 / f64::from(micros.max(1));
    let plain = (exact * 100.0).round() / 100.0;
    let bpm = if self::micros(plain) == micros { plain } else { exact };
    bpm.clamp(MIN_BPM, MAX_BPM)
}

fn micros(bpm: f64) -> u32 {
    (60e6 / bpm).round() as u32
}

/// The last value at each place, and only where it changes.
fn changes<T: PartialEq + Copy>(mut v: Vec<(Ticks, T)>) -> Vec<(Ticks, T)> {
    v.sort_by_key(|x| x.0);
    let mut out: Vec<(Ticks, T)> = Vec::new();
    for (at, x) in v {
        if out.last().is_some_and(|l| l.0 == at) {
            out.pop();
        }
        if out.last().is_none_or(|l| l.1 != x) {
            out.push((at, x));
        }
    }
    out
}

impl MidiFile {
    pub fn parse(bytes: &[u8]) -> Result<MidiFile, String> {
        let smf = Smf::parse(bytes).map_err(|e| e.to_string())?;
        // Ticks per unit of the file, as a fraction.
        let (num, den) = match smf.header.timing {
            Timing::Metrical(n) => (PPQ, i64::from(n.as_int())),
            // In real time: written as if the song were at 120 BPM.
            Timing::Timecode(fps, sub) => {
                (PPQ * 2_000, (f64::from(fps.as_f32()) * 1_000.0).round() as i64 * i64::from(sub))
            }
        };
        if den == 0 {
            return Err("no time division".to_owned());
        }
        let ticks = |t: i64| Ticks(((t as i128 * num as i128 + den as i128 / 2) / den as i128) as i64);
        let (mut tempos, mut signatures) = (Vec::new(), Vec::new());
        let mut tracks = Vec::new();
        // In a file of independent patterns, each starts where the one before ends.
        let mut origin = 0;
        for events in &smf.tracks {
            let mut now = origin;
            let mut name = String::new();
            let mut notes: Vec<Note> = Vec::new();
            let mut moves: Vec<Moves> = Vec::new();
            let mut held: Vec<(u4, u7, usize)> = Vec::new();
            for e in events {
                now += i64::from(e.delta.as_int());
                let at = ticks(now);
                let mut end = |channel, key, release: Option<u7>, notes: &mut Vec<Note>| {
                    let Some(i) = held.iter().position(|h| (h.0, h.1) == (channel, key)) else { return };
                    let n = &mut notes[held.remove(i).2];
                    n.len = (at - n.start).max(Ticks(1));
                    if let Some(r) = release {
                        n.release = r.as_int();
                    }
                };
                match e.kind {
                    TrackEventKind::Midi { channel, message } => match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            end(channel, key, None, &mut notes);
                            held.push((channel, key, notes.len()));
                            notes.push(Note::new(key.as_int(), at, Ticks(1), vel.as_int()));
                        }
                        MidiMessage::NoteOn { key, .. } => end(channel, key, None, &mut notes),
                        MidiMessage::NoteOff { key, vel } => end(channel, key, Some(vel), &mut notes),
                        MidiMessage::Controller { controller, value } => {
                            let (controller, value) = (controller.as_int(), value.as_int());
                            Moves::add(&mut moves, at, Message::Control { controller, value });
                        }
                        MidiMessage::PitchBend { bend } => {
                            Moves::add(&mut moves, at, Message::Bend(bend.0.as_int()));
                        }
                        MidiMessage::ChannelAftertouch { vel } => {
                            Moves::add(&mut moves, at, Message::Pressure(vel.as_int()));
                        }
                        _ => {}
                    },
                    TrackEventKind::Meta(MetaMessage::Tempo(us)) => tempos.push((at, bpm(us.as_int()))),
                    TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, ..)) => {
                        signatures
                            .extend(1u8.checked_shl(d.into()).and_then(|d| Signature::new(n, d)).map(|s| (at, s)));
                    }
                    TrackEventKind::Meta(MetaMessage::TrackName(n)) if name.is_empty() => {
                        name = String::from_utf8_lossy(n).trim().to_owned();
                    }
                    _ => {}
                }
            }
            let end = ticks(now);
            for (.., i) in held {
                notes[i].len = (end - notes[i].start).max(Ticks(1));
            }
            if !notes.is_empty() {
                let len = notes.iter().map(Note::end).max().unwrap_or(end).max(end);
                tracks.push(FileTrack { name, notes, moves, len });
            }
            if smf.header.format == Format::Sequential {
                origin = now;
            }
        }
        Ok(MidiFile { tracks, tempos: changes(tempos), signatures: changes(signatures) })
    }

    /// Whether the file says something of the tempo or the signature that the song does not
    /// already have at `at`.
    pub fn changes_time(&self, p: &Project, at: Ticks) -> bool {
        self.tempos.iter().any(|(t, b)| p.tempo.bpm_at(at + *t) != *b)
            || self.signatures.iter().any(|(t, s)| p.meter.signature_at(at + *t) != *s)
    }

    /// Puts each track of the file in a clip at `at`: the first on track `first` and the others
    /// below, on new tracks where there is no MIDI track. `time`: from there on, the song takes
    /// the tempo and the signatures of the file.
    pub fn import(
        &self,
        p: &mut Project,
        first: Option<usize>,
        at: Ticks,
        file_name: &str,
        time: bool,
    ) -> Vec<PlacementId> {
        if time {
            self.import_time(p, at);
        }
        let mut index = first;
        let mut out = Vec::new();
        for t in &self.tracks {
            let there = index.and_then(|i| p.tracks.get(i)).filter(|t| t.kind == TrackKind::Midi).map(|t| t.id);
            let id = there.unwrap_or_else(|| edit::add_track(p, TrackKind::Midi, None));
            index = p.track_index(id).map(|i| i + 1);
            let name = if t.name.is_empty() { file_name } else { &t.name };
            if let Some(track) = edit::track_mut(p, id)
                && track.name_is_auto
                && track.clips.is_empty()
            {
                track.name = name.to_owned();
            }
            // Whole bars, so that the clip can be repeated.
            let (start, sig) = p.meter.segment_at(at + t.len);
            let bar = sig.bar_len().0;
            let end = start + Ticks(((at + t.len - start).0 + bar - 1) / bar * bar);
            let range = TickRange::new(at, end);
            let mut midi = Midi { scale: p.scale, ..Midi::new(range.len) };
            midi.put(t.notes.iter().copied());
            let clip = edit::place_midi(p, id, range, midi, name.to_owned());
            edit::update_clips(p, &[clip], |c, _| {
                t.moves.iter().for_each(|m| c.envelopes.set(m.param, m.envelope(Ticks::ZERO)));
            });
            out.push(clip);
        }
        out
    }

    fn import_time(&self, p: &mut Project, at: Ticks) {
        match self.tempos[..] {
            [] => {}
            [(Ticks::ZERO, bpm)] if at == Ticks::ZERO => {
                p.tempo.bpm = bpm;
                p.tempo.points.clear();
            }
            _ => {
                let mut last = p.tempo.bpm_at(at);
                p.tempo.points.retain(|q| q.at < at);
                for &(t, bpm) in &self.tempos {
                    let at = at + t;
                    // A step: two points at one place.
                    if at > Ticks::ZERO {
                        p.tempo.points.push(TempoPoint { at, bpm: last });
                    }
                    p.tempo.points.push(TempoPoint { at, bpm });
                    last = bpm;
                }
            }
        }
        if !self.signatures.is_empty() {
            p.meter.changes.retain(|c| c.at < at);
            let new = self.signatures.iter().map(|&(t, signature)| SignatureChange { at: at + t, signature });
            p.meter.changes.extend(new);
        }
    }
}

/// A MIDI clip as a file: what it plays, loops written out, without its deactivated notes, and
/// the tempo and the signatures of the song under it. `None` for an audio clip.
pub fn export(p: &Project, clip: &Placement) -> Option<Vec<u8>> {
    let mut midi = Midi::new(clip.len);
    midi.write(Ticks::ZERO, clip.clip.midi()?, clip.len);
    let unit = |t: Ticks| (t.0 * PER_QUARTER + PPQ / 2).div_euclid(PPQ);
    // Time, then order at the same time: ends come before starts.
    let mut events: Vec<(i64, u8, TrackEventKind)> = Vec::new();
    let mut meta = |at: Ticks, m| events.push((unit(at), 0, TrackEventKind::Meta(m)));
    meta(Ticks::ZERO, MetaMessage::TrackName(clip.clip.name.as_bytes()));

    let (from, to) = (clip.start, clip.end());
    let inside = |t: &Ticks| *t > from && *t < to;
    let signatures = p.meter.changes.iter().map(|c| c.at).filter(inside);
    for at in std::iter::once(from).chain(signatures) {
        let s = p.meter.signature_at(at);
        let d = s.denominator.trailing_zeros() as u8;
        meta(at - from, MetaMessage::TimeSignature(s.numerator, d, (96 / s.denominator).max(1), 8));
    }
    let mut tempos: Vec<Ticks> = p.tempo.points.iter().map(|q| q.at).filter(inside).collect();
    for w in p.tempo.points.windows(2).filter(|w| w[0].bpm != w[1].bpm) {
        let steps = (w[0].at.0..w[1].at.0).step_by(RAMP_STEP as usize).skip(1);
        tempos.extend(steps.map(Ticks).filter(inside));
    }
    let tempos = std::iter::once(from).chain(tempos).map(|t| (t - from, micros(p.tempo.bpm_at(t)))).collect();
    for (at, us) in changes(tempos) {
        meta(at, MetaMessage::Tempo(u24::from(us)));
    }

    for n in midi.notes.iter().filter(|n| n.on) {
        let key = u7::from(n.key);
        let mut note = |at, order, message| {
            events.push((at, order, TrackEventKind::Midi { channel: u4::from(0), message }));
        };
        let (a, b) = (unit(n.start), unit(n.end()));
        note(a, 2, MidiMessage::NoteOn { key, vel: u7::from(n.velocity) });
        note(b.max(a + 1), 1, MidiMessage::NoteOff { key, vel: u7::from(n.release) });
    }
    let whole = TickRange { start: clip.start, len: clip.len };
    for (id, e) in joined(std::slice::from_ref(clip), whole).all.iter().filter(|(id, _)| id.is_midi()) {
        let grid = (0..clip.len.0).step_by(MOVE_STEP as usize).map(Ticks);
        let at: Vec<Ticks> = grid.chain(e.envelope.points.iter().map(|q| q.at)).filter(|t| *t < clip.len).collect();
        let sent = at.into_iter().filter_map(|t| Some((t, id.message(e.envelope.value_at(t))?)));
        for (t, m) in changes(sent.collect()) {
            let (status, _) = m.bytes(0);
            let message = match m {
                Message::Control { controller, value } => {
                    MidiMessage::Controller { controller: u7::from(controller), value: u7::from(value) }
                }
                Message::Bend(_) => {
                    let bend =
                        midly::PitchBend(midly::num::u14::from(u16::from(status[2]) << 7 | u16::from(status[1])));
                    MidiMessage::PitchBend { bend }
                }
                _ => MidiMessage::ChannelAftertouch { vel: u7::from(status[1]) },
            };
            events.push((unit(t), 1, TrackEventKind::Midi { channel: u4::from(0), message }));
        }
    }
    events.sort_by_key(|e| (e.0, e.1));
    let end = unit(clip.len).max(events.last().map_or(0, |e| e.0));
    events.push((end, 3, TrackEventKind::Meta(MetaMessage::EndOfTrack)));
    let mut now = 0;
    let track = events.into_iter().map(|(at, _, kind)| {
        let delta = u28::from((at - now) as u32);
        now = at;
        TrackEvent { delta, kind }
    });
    let header = Header::new(Format::SingleTrack, Timing::Metrical(u15::from(PER_QUARTER as u16)));
    let smf = Smf { header, tracks: vec![track.collect()] };
    let mut out = Vec::new();
    // Writing to memory does not fail.
    smf.write(&mut out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Plain = (u8, i64, i64, u8, u8);

    fn plain(notes: &[Note]) -> Vec<Plain> {
        let mut v: Vec<Plain> = notes.iter().map(|n| (n.key, n.start.0, n.len.0, n.velocity, n.release)).collect();
        v.sort_by_key(|n| (n.1, n.0));
        v
    }

    /// Writes a file the way other programs do, one list of (delta, event) per track.
    fn file(format: Format, per_quarter: u16, tracks: Vec<Vec<(u32, TrackEventKind<'_>)>>) -> Vec<u8> {
        let header = Header::new(format, Timing::Metrical(u15::from(per_quarter)));
        fn track(t: Vec<(u32, TrackEventKind<'_>)>) -> Vec<TrackEvent<'_>> {
            let end = (0, TrackEventKind::Meta(MetaMessage::EndOfTrack));
            t.into_iter().chain([end]).map(|(d, kind)| TrackEvent { delta: u28::from(d), kind }).collect()
        }
        let mut out = Vec::new();
        Smf { header, tracks: tracks.into_iter().map(track).collect() }.write(&mut out).unwrap();
        out
    }

    fn on(key: u8, vel: u8) -> TrackEventKind<'static> {
        let message = MidiMessage::NoteOn { key: u7::from(key), vel: u7::from(vel) };
        TrackEventKind::Midi { channel: u4::from(0), message }
    }

    fn tempo(bpm: f64) -> TrackEventKind<'static> {
        TrackEventKind::Meta(MetaMessage::Tempo(u24::from(micros(bpm))))
    }

    #[test]
    fn import_then_export_keeps_notes_velocities_tempo_and_signatures() {
        for per_quarter in [96u16, 120, 384, 480, 960] {
            let q = u32::from(per_quarter);
            let mut events =
                vec![(0, tempo(133.0)), (0, TrackEventKind::Meta(MetaMessage::TimeSignature(7, 3, 24, 8)))];
            for i in 0..40u8 {
                events.push((q / 3, on(40 + i, 1 + i * 3)));
                events.push((q / 4 + 1, on(40 + i, 0)));
                if i == 20 {
                    events.push((0, tempo(87.5)));
                    events.push((0, TrackEventKind::Meta(MetaMessage::TimeSignature(3, 2, 24, 8))));
                }
            }
            let a = MidiFile::parse(&file(Format::SingleTrack, per_quarter, vec![events])).unwrap();
            assert_eq!((a.tracks[0].notes.len(), a.tempos.len(), a.signatures.len()), (40, 2, 2));
            assert_eq!((a.tempos[0].1, a.tempos[1].1), (133.0, 87.5));
            // At the start of the song, and further on.
            for at in [Ticks::ZERO, Ticks::quarters(8)] {
                let mut p = Project::default();
                let made = a.import(&mut p, None, at, "file", true);
                let clip = edit::find(&p, made[0]).unwrap().1.clone();
                assert_eq!(p.tempo.bpm_at(at), 133.0);
                let b = MidiFile::parse(&export(&p, &clip).unwrap()).unwrap();
                assert_eq!(plain(&a.tracks[0].notes), plain(&b.tracks[0].notes), "{per_quarter}");
                assert_eq!((&a.tempos, &a.signatures), (&b.tempos, &b.signatures), "{per_quarter}");
            }
        }
    }

    #[test]
    fn each_track_of_a_file_gets_a_track_and_a_clip_of_whole_bars() {
        let named = |n: &'static str| (0, TrackEventKind::Meta(MetaMessage::TrackName(n.as_bytes())));
        let bytes = file(
            Format::Parallel,
            480,
            vec![
                vec![(0, tempo(100.0))],
                vec![named("Lead"), (0, on(60, 90)), (480 * 5, on(60, 0))],
                // Never released: it ends with the track.
                vec![(480, on(36, 100)), (480, on(38, 1)), (240, on(38, 0))],
            ],
        );
        let f = MidiFile::parse(&bytes).unwrap();
        let mut p = Project::default();
        let midi = edit::add_track(&mut p, TrackKind::Midi, None);
        edit::add_track(&mut p, TrackKind::Audio, None);
        assert!(f.changes_time(&p, Ticks::ZERO));
        let made = f.import(&mut p, Some(0), Ticks::quarters(4), "song", false);
        assert_eq!(p.tempo.bpm, 120.0);
        let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!((made.len(), names[0], names[2]), (2, "Lead", "song"));
        assert_eq!(p.track(midi).unwrap().clips[0].len, Ticks::quarters(8));
        let c = &p.tracks[2].clips[0];
        assert_eq!((c.start, c.len), (Ticks::quarters(4), Ticks::quarters(4)));
        let q = PPQ;
        assert_eq!(plain(&c.clip.midi().unwrap().notes), [(36, q, q * 3 / 2, 100, 64), (38, 2 * q, q / 2, 1, 64)]);
    }

    #[test]
    fn a_looped_clip_is_written_as_it_plays_and_a_ramp_as_steps() {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let mut m = Midi::new(Ticks::quarters(1));
        m.put([Note::new(60, Ticks::ZERO, Ticks(PPQ / 2), 80)]);
        m.put([Note { on: false, ..Note::new(61, Ticks::ZERO, Ticks(PPQ / 2), 80) }]);
        let range = TickRange { start: Ticks::quarters(4), len: Ticks::quarters(4) };
        let id = edit::place_midi(&mut p, t, range, m, "loop".to_owned());
        let point = |q, bpm| TempoPoint { at: Ticks::quarters(q), bpm };
        p.tempo.points = vec![point(4, 120.0), point(6, 60.0)];
        let f = MidiFile::parse(&export(&p, edit::find(&p, id).unwrap().1).unwrap()).unwrap();
        let starts: Vec<i64> = f.tracks[0].notes.iter().map(|n| n.start.0 / PPQ).collect();
        assert_eq!((starts, f.tracks[0].name.as_str()), (vec![0, 1, 2, 3], "loop"));
        let at = |q: f64| f.tempos.iter().rev().find(|t| t.0.as_quarters() <= q).unwrap().1;
        assert_eq!((f.tempos.len(), at(0.0), at(1.0), at(3.0)), (9, 120.0, 90.0, 60.0));
    }

    #[test]
    fn controllers_come_back_from_a_file() {
        use nova_core::automation::{Envelope, Point};
        use nova_core::clip_envelope::ClipParam;
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let mut m = Midi::new(Ticks::quarters(4));
        m.put([Note::new(60, Ticks::ZERO, Ticks(PPQ), 80)]);
        let range = TickRange { start: Ticks::quarters(4), len: Ticks::quarters(8) };
        let id = edit::place_midi(&mut p, t, range, m, "x".to_owned());
        let point = |q: f64, v| Point::new(Ticks::from_quarters(q), v);
        let ids = [ClipParam::Control(1), ClipParam::Control(64), ClipParam::Bend, ClipParam::Pressure];
        edit::update_clips(&mut p, &[id], |c, _| {
            let ramp = Envelope::new(vec![point(0.0, 0.0), point(2.0, 1.0), point(4.0, 0.25)], false);
            let steps = [point(0.0, 0.0), point(1.0, 0.0), point(1.0, 1.0), point(1.1, 1.0), point(1.1, 0.0)];
            ids.iter().for_each(|k| c.envelopes.set(*k, ramp.clone()));
            c.envelopes.set(ClipParam::Control(64), Envelope::new(steps.to_vec(), false));
        });
        let before = edit::find(&p, id).unwrap().1.clone();
        let f = MidiFile::parse(&export(&p, &before).unwrap()).unwrap();
        let mut q = Project::default();
        let made = f.import(&mut q, None, Ticks::ZERO, "x", false);
        let after = edit::find(&q, made[0]).unwrap().1.clone();
        let (a, b) = (joined(&[before], range), joined(&[after], TickRange { start: Ticks::ZERO, ..range }));
        for id in ids {
            let (a, b) = (&a.get(id).unwrap().envelope, &b.get(id).unwrap().envelope);
            assert!(b.points.len() < 40, "{id:?}: {}", b.points.len());
            for k in 0..790 {
                let t = Ticks::from_quarters(f64::from(k) / 100.0 + 0.003);
                assert!(
                    (a.value_at(t) - b.value_at(t)).abs() < 0.02,
                    "{id:?} {k}: {} {}",
                    a.value_at(t),
                    b.value_at(t)
                );
            }
        }
    }

    #[test]
    fn a_broken_file_is_an_error_not_a_crash() {
        assert!(MidiFile::parse(b"RIFF....").is_err());
        let good = file(Format::SingleTrack, 480, vec![vec![(0, on(60, 90)), (480, on(60, 0))]]);
        for cut in 0..good.len() {
            let _ = MidiFile::parse(&good[..cut]);
        }
        let mut bad = good;
        (bad[12], bad[13]) = (0, 0);
        assert!(MidiFile::parse(&bad).is_err());
    }
}
