//! What becomes of the notes that were played: takes, record quantization, Capture MIDI
//! (`docs/spec/10-enregistrement.md`).

use std::sync::Arc;

use crate::arrangement::{AssetId, Clip, ClipContent, Fades, PlacementId, TrackId, TrackKind};
use crate::automation::{Envelope, Point};
use crate::clip_envelope::{ClipParam, Moves, joined};
use crate::comp;
use crate::edit;
use crate::notes::{Midi, Note, NoteId};
use crate::project::{Project, RecordQuantization, TickRange};
use crate::time::{Meter, Ticks};
use crate::warp::{Warp, WarpMap, WarpMarker, WarpMode};

/// A stretch of the song recorded in one go, and its notes in song time.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub range: TickRange,
    pub notes: Vec<Note>,
    /// Controllers, in song time.
    pub moves: Vec<Moves>,
}

/// A stretch of the song recorded from a sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub range: TickRange,
    pub asset: AssetId,
    /// Frame of the file at the start of `range`, and at its end.
    pub frame: i64,
    pub end: i64,
    /// Frames where the tempo changed while it was played, in song time.
    pub joints: Vec<(Ticks, i64)>,
    pub name: String,
}

/// Writes sounds on the main lane of an audio track in the order they were played, the last one
/// over the others, and each on a take lane.
pub fn write_audio(p: &mut Project, track: TrackId, sounds: &[Sound]) -> Vec<PlacementId> {
    let mut out = Vec::new();
    for s in sounds.iter().filter(|s| !s.range.is_empty()) {
        let Some(mut c) = edit::new_audio_placement(p, track, s.asset, s.range.start, &s.name) else { continue };
        c.len = s.range.len;
        let clip = Arc::make_mut(&mut c.clip);
        clip.content = ClipContent::Audio { asset: s.asset, offset: s.frame };
        if !s.joints.is_empty() {
            // It keeps its place in the bars, whatever the tempo is there now.
            let ends = [(s.range.start, s.frame), (s.range.end(), s.end)];
            let markers = ends.iter().take(1).chain(&s.joints).chain(&ends[1..]);
            let markers = markers.map(|(t, frame)| WarpMarker { frame: *frame, at: *t - s.range.start });
            clip.warp = WarpMap::new(markers.collect()).map(|map| Warp::new(map, WarpMode::Beats, Ticks::ZERO));
        }
        out.push(edit::place(p, track, c.clone()));
        if let Some(lane) = comp::for_take(p, track, c.start) {
            edit::place(p, lane, c);
        }
    }
    // Those that a later pass covered are gone.
    out.retain(|id| edit::find(p, *id).is_some());
    out
}

/// What a take does to an envelope, in song time: `None` puts it back at rest.
type Patch = (ClipParam, TickRange, Option<Envelope>);

fn patches(take: &Take, overdub: bool, before: &[Patch]) -> Vec<Patch> {
    let mut out: Vec<Patch> = Vec::new();
    let played = |id: ClipParam| take.moves.iter().any(|m| m.param == id);
    for (id, ..) in before.iter().filter(|b| !overdub && !played(b.0)) {
        if !out.iter().any(|o| o.0 == *id) {
            out.push((*id, take.range, None));
        }
    }
    for m in &take.moves {
        let (Some(first), Some(last)) = (m.points.first(), m.points.last()) else { continue };
        // Added to what is there, it only counts while it moves.
        let range = if overdub && last.0 > first.0 { TickRange::new(first.0, last.0) } else { take.range };
        out.push((m.param, range, Some(m.envelope(take.range.start))));
    }
    out
}

/// Applies them to the envelopes of a clip that starts at `start`.
fn patch(all: &mut crate::clip_envelope::ClipEnvelopes, start: Ticks, patches: &[Patch]) {
    for (id, range, new) in patches {
        let local = TickRange { start: range.start - start, len: range.len };
        let old = all.get(*id).map(|e| e.envelope.clone());
        let e = match (old, new) {
            (None, None) => continue,
            (None, Some(new)) => {
                Envelope::new(new.points.iter().map(|p| Point { at: p.at - start, ..*p }).collect(), false)
            }
            (Some(mut e), Some(new)) => {
                e.write(local, &new.slice(*range));
                e
            }
            (Some(mut e), None) => {
                e.write(local, &[Point::new(Ticks::ZERO, id.neutral()), Point::new(range.len, id.neutral())]);
                e
            }
        };
        let rest = e.points.iter().all(|p| p.value == id.neutral());
        all.set(*id, if rest { Envelope::default() } else { e });
    }
}

/// A clip that was recorded, and which of its notes are new.
pub type Recorded = (PlacementId, Vec<NoteId>);

fn moved(notes: &[Note], by: Ticks) -> impl Iterator<Item = Note> {
    notes.iter().map(move |n| Note { start: n.start + by, ..*n })
}

/// Writes takes on a MIDI track, in the order they were played. Those that touch make one
/// clip with overdub, and add to each other and to the clips; otherwise each has its own, and
/// the last one played at a place replaces the rest.
fn write_on(p: &mut Project, track: TrackId, takes: &[Take], overdub: bool) -> Vec<Recorded> {
    let Some((_, before)) = p.lane(track).filter(|(t, _)| t.kind == TrackKind::Midi) else { return Vec::new() };
    let before = before.clone();
    let mut regions: Vec<(Take, Vec<Patch>)> = Vec::new();
    for take in takes.iter().filter(|t| !t.range.is_empty()) {
        let touches = |r: &Take| overdub && r.range.start <= take.range.end() && take.range.start <= r.range.end();
        match regions.iter_mut().rev().find(|r| touches(&r.0)) {
            Some((r, all)) => {
                all.extend(patches(take, true, all));
                r.notes.extend(&take.notes);
                r.range = TickRange::new(r.range.start.min(take.range.start), r.range.end().max(take.range.end()));
            }
            None => regions.push((take.clone(), patches(take, overdub, &[]))),
        }
    }
    let mut out = Vec::new();
    for (r, all) in regions {
        let mut midi = Midi { scale: p.scale, ..Midi::new(r.range.len) };
        let mut name = String::new();
        if overdub {
            for c in before.iter().filter(|c| c.clip.active) {
                let (Some(m), Some(both)) =
                    (c.clip.midi(), r.range.intersect(TickRange { start: c.start, len: c.len }))
                else {
                    continue;
                };
                if name.is_empty() {
                    (name, midi.scale) = (c.clip.name.clone(), m.scale);
                }
                let part = Midi { window: m.window.moved(both.start - c.start), ..m.clone() };
                midi.write(both.start - r.range.start, &part, both.len);
            }
        }
        // One at a time where they overlap: the last one played wins.
        let ids = midi.put(moved(&r.notes, Ticks::ZERO - r.range.start));
        let mut envelopes = if overdub { joined(&before, r.range) } else { Default::default() };
        patch(&mut envelopes, r.range.start, &all);
        let id = edit::place_midi(p, track, r.range, midi, name);
        edit::update_clips(p, &[id], |c, _| c.envelopes = envelopes.clone());
        out.push((id, ids));
    }
    out
}

/// Writes takes on the main lane of a MIDI track, and each on a take lane of its own.
pub fn write(p: &mut Project, track: TrackId, takes: &[Take]) -> Vec<Recorded> {
    let mut out = write_on(p, track, takes, p.overdub);
    for take in takes.iter().filter(|t| !t.range.is_empty()) {
        let Some(lane) = comp::for_take(p, track, take.range.start) else { break };
        out.extend(write_on(p, lane, std::slice::from_ref(take), false));
    }
    out.retain(|r| edit::find(p, r.0).is_some());
    out
}

/// Nearest line of the grid, from the start of the bar.
fn near(meter: &Meter, q: RecordQuantization, t: Ticks) -> Ticks {
    let (n, straight, triplet) = match q {
        RecordQuantization::None => return t,
        RecordQuantization::Straight(n) => (n, true, false),
        RecordQuantization::Triplet(n) => (n, false, true),
        RecordQuantization::Both(n) => (n, true, true),
    };
    let bar = meter.to_bar_beat(t).bar;
    let (a, b) = (meter.from_bar_beat(bar, 1, 1), meter.from_bar_beat(bar + 1, 1, 1));
    let step = Ticks::beat(n).0;
    let on = |step: i64| Ticks((a.0 + ((t - a).0 + step / 2).div_euclid(step) * step).min(b.0));
    let lines = [straight.then(|| on(step)), triplet.then(|| on(step * 2 / 3))];
    lines.into_iter().flatten().min_by_key(|x| (x.0 - t.0).abs()).unwrap_or(t)
}

/// Moves recorded notes to the grid of the song. A note played just before the end of the
/// loop, for its first beat, goes there.
pub fn quantize(p: &mut Project, recorded: &[Recorded]) {
    let (q, meter) = (p.record_quantization, p.meter.clone());
    if q == RecordQuantization::None {
        return;
    }
    let brace = p.loop_on.then_some(p.loop_brace);
    for (clip, ids) in recorded {
        let Some((_, c)) = edit::find(p, *clip) else { continue };
        // Part of the clip may be covered already: its content starts and ends elsewhere.
        let Some(w) = c.clip.midi().map(|m| m.window) else { continue };
        let start = c.start - w.start;
        let end = start + w.brace.end();
        edit::edit_midi(p, *clip, |m| {
            m.update(ids, |n| {
                let mut to = near(&meter, q, start + n.start).max(start);
                if to >= end {
                    match brace {
                        Some(b) if b.end() == end && b.start >= start => to = b.start,
                        _ => return,
                    }
                }
                n.start = to - start;
                n.len = n.len.min(end - to);
            });
        });
    }
}

/// Tempo and length of a phrase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phrase {
    pub bpm: f64,
    /// From the first note, in quarter notes.
    pub quarters: f64,
}

pub const CAPTURE_BPM: (f64, f64) = (80.0, 160.0);
/// Notes closer than this make a chord.
const CHORD: f64 = 0.04;
/// Bars a captured loop may have.
const BARS: [i64; 4] = [1, 2, 4, 8];

/// Finds the tempo of a phrase and how long it lasts, from the notes' starts in seconds, the
/// end of the last one, and the length of a bar in quarter notes. The first note is taken to
/// be on the first beat; a last one on the first beat of a bar ends the phrase.
pub fn detect(starts: &[f64], end: f64, bar: f64) -> Option<Phrase> {
    let first = *starts.first()?;
    let mut on: Vec<f64> = Vec::new();
    for s in starts.iter().map(|s| s - first) {
        if on.last().is_none_or(|l| s - l > CHORD) {
            on.push(s);
        }
    }
    let last = *on.last()?;
    let (lo, hi) = CAPTURE_BPM;
    if on.len() == 1 {
        // One note, held: it lasts one of the possible lengths.
        let len = end - first;
        let bpm = |n: i64| 60.0 * bar * n as f64 / len;
        let n = BARS.into_iter().find(|n| (lo..=hi).contains(&bpm(*n)))?;
        return Some(Phrase { bpm: bpm(n), quarters: bar * n as f64 });
    }
    let cost = |bpm: f64| {
        let beats = |s: f64| s * bpm / 60.0;
        let grid: f64 = on
            .iter()
            .skip(1)
            .map(|&s| {
                let x = beats(s) * 4.0;
                let place = x.round();
                // Notes are more often on the beat than between.
                let odd = match place as i64 {
                    i if i % 4 == 0 => 0.0,
                    i if i % 2 == 0 => 0.02,
                    _ => 0.06,
                };
                (x - place).powi(2) * 4.0 + odd
            })
            .sum::<f64>()
            / (on.len() - 1) as f64;
        // Players are asked to end on a first beat.
        let bars = beats(last) / bar;
        let whole = bars.round() >= 1.0 && (bars - bars.round()).abs() * bar < 0.12;
        let even = whole && BARS.contains(&(bars.round() as i64));
        // Of two tempos that fit as well, the middle of the range.
        grid + if even { 0.0 } else { 0.05 } + (bpm / 113.0).ln().abs() * 0.02
    };
    let steps = ((hi - lo) / 0.1).round() as i64;
    let rough = (0..=steps).map(|i| lo + i as f64 * 0.1).min_by(|a, b| cost(*a).total_cmp(&cost(*b)))?;
    // Least squares on the places found.
    let places = on.iter().map(|s| (s * rough / 15.0).round() / 4.0);
    let (num, den) = places.zip(&on).fold((0.0, 0.0), |(n, d), (q, s)| (n + q * s, d + s * s));
    let bpm = if num > 0.0 { (num / den * 60.0).clamp(lo, hi) } else { rough };
    let bpm = (bpm * 100.0).round() / 100.0;
    let quarters = last * bpm / 60.0;
    Some(Phrase { bpm, quarters: whole_bars(quarters, bar) * bar })
}

/// Bars of a phrase whose last note starts `last` quarter notes after the first one.
pub fn whole_bars(last: f64, bar: f64) -> f64 {
    let whole = (last / bar).round();
    let bars = if whole >= 1.0 && (last - whole * bar).abs() < 0.12 { whole } else { (last / bar).floor() + 1.0 };
    BARS.into_iter().map(|b| b as f64).find(|b| *b >= bars).unwrap_or(bars)
}

/// Notes of a clip captured while the song stands still: `notes` in time from the first beat,
/// those before the phrase being negative, and controllers.
pub fn capture_clip(
    p: &mut Project,
    track: TrackId,
    at: Ticks,
    len: Ticks,
    notes: &[Note],
    moves: &[Moves],
) -> Option<PlacementId> {
    p.track(track).filter(|t| t.kind == TrackKind::Midi && len > Ticks::ZERO)?;
    let mut midi = Midi { scale: p.scale, ..Midi::new(len) };
    midi.put(notes.iter().copied());
    let id = edit::place_midi(p, track, TickRange { start: at, len }, midi, String::new());
    set_moves(p, id, Ticks::ZERO, moves);
    Some(id)
}

/// Gives a clip the controllers played over it; `start`: its place in their time.
fn set_moves(p: &mut Project, id: PlacementId, start: Ticks, moves: &[Moves]) {
    edit::update_clips(p, &[id], |c, len| {
        let range = TickRange { start, len };
        let take = Take { range, notes: Vec::new(), moves: moves.to_vec() };
        patch(&mut c.envelopes, start, &patches(&take, false, &[]));
    });
}

/// Notes captured while the song plays, in song time: into the clips that are there, and into
/// a new one of whole bars for the others, with the controllers.
pub fn capture_playing(p: &mut Project, track: TrackId, notes: &[Note], moves: &[Moves]) -> Vec<PlacementId> {
    let mut out = Vec::new();
    let Some(t) = p.track(track).filter(|t| t.kind == TrackKind::Midi).cloned() else { return out };
    let mut alone = Vec::new();
    for n in notes {
        match t.clips.iter().find(|c| (c.start..c.end()).contains(&n.start)) {
            Some(c) => {
                edit::edit_midi(p, c.id, |m| {
                    let start = m.window.at(n.start - c.start);
                    m.put([Note { start, ..*n }]);
                });
                if !out.contains(&c.id) {
                    out.push(c.id);
                }
            }
            None => alone.push(*n),
        }
    }
    // One clip per stretch between those that are there.
    while let Some(first) = alone.iter().map(|n| n.start).min() {
        let before = t.clips.iter().map(|c| c.end()).filter(|e| *e <= first).max().unwrap_or(Ticks::ZERO);
        let after = t.clips.iter().map(|c| c.start).filter(|s| *s > first).min().unwrap_or(Ticks(i64::MAX));
        let (here, rest): (Vec<Note>, Vec<Note>) = alone.into_iter().partition(|n| n.start < after);
        alone = rest;
        let last = here.iter().map(|n| n.end()).max().unwrap_or(first);
        let bar = p.meter.to_bar_beat(first).bar;
        let start = p.meter.from_bar_beat(bar, 1, 1).max(before);
        let mut end = p.meter.from_bar_beat(p.meter.to_bar_beat(last - Ticks(1)).bar + 1, 1, 1);
        end = end.min(after);
        let range = TickRange::new(start, end);
        let mut midi = Midi { scale: p.scale, ..Midi::new(range.len) };
        midi.put(moved(&here, Ticks::ZERO - start));
        let id = edit::place_midi(p, track, range, midi, String::new());
        let here = |m: &Moves| Moves {
            points: m.points.iter().filter(|x| (range.start..range.end()).contains(&x.0)).copied().collect(),
            ..m.clone()
        };
        set_moves(p, id, range.start, &moves.iter().map(here).collect::<Vec<_>>());
        out.push(id);
    }
    out
}

/// A MIDI clip ready to be placed.
pub(crate) fn midi_clip(color: u8, midi: Midi, name: String) -> Arc<Clip> {
    Arc::new(Clip {
        name,
        color,
        active: true,
        gain_db: 0.0,
        fades: Fades::default(),
        content: ClipContent::Midi(midi),
        warp: None,
        pitch: Default::default(),
        envelopes: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const Q: i64 = Ticks::quarters(1).0;

    fn n(key: u8, start: f64, len: f64) -> Note {
        Note::new(key, Ticks((start * Q as f64) as i64), Ticks((len * Q as f64) as i64), 100)
    }

    fn range(a: i64, b: i64) -> TickRange {
        TickRange::new(Ticks(a * Q), Ticks(b * Q))
    }

    fn wheel(at: f64, value: u8) -> Vec<Moves> {
        let mut all = Vec::new();
        let m = crate::midi::Message::Control { controller: 1, value };
        Moves::add(&mut all, Ticks::from_quarters(at), m);
        all
    }

    /// The modulation wheel in each clip, at places of the song.
    fn heard(p: &Project, at: &[f64]) -> Vec<f64> {
        let all = crate::clip_envelope::on_track(&p.tracks[0].clips);
        let e = all.iter().find(|w| w.param == ClipParam::Control(1)).map(|w| w.envelope.clone());
        at.iter().map(|x| (e.as_ref().map_or(0.0, |e| e.value_at(Ticks::from_quarters(*x))) * 127.0).round()).collect()
    }

    type Content = Vec<(i64, i64, Vec<(u8, f64)>)>;

    fn content(p: &Project) -> Content {
        let q = |t: Ticks| t.0 as f64 / Q as f64;
        let notes = |c: &crate::arrangement::Placement| {
            c.clip.midi().unwrap().notes.iter().map(|n| (n.key, q(n.start))).collect()
        };
        p.tracks[0].clips.iter().map(|c| (c.start.0 / Q, c.end().0 / Q, notes(c))).collect()
    }

    #[test]
    fn takes_replace_or_add() {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let c = edit::add_midi_clip(&mut p, t, range(0, 8)).unwrap();
        edit::edit_midi(&mut p, c, |m| m.put([n(40, 1.0, 1.0), n(41, 5.0, 1.0)]));
        // Two passes over a loop, the second one stopped halfway.
        let takes = [
            Take { range: range(4, 8), notes: vec![n(60, 4.0, 1.0), n(62, 7.0, 1.0)], moves: wheel(4.5, 100) },
            Take { range: range(4, 6), notes: vec![n(64, 5.0, 1.0)], moves: Vec::new() },
        ];
        let mut q = p.clone();
        let made = write(&mut q, t, &takes);
        assert_eq!(
            content(&q),
            [(0, 4, vec![(40, 1.0), (41, 5.0)]), (4, 6, vec![(64, 1.0)]), (6, 8, vec![(60, 0.0), (62, 3.0)])]
        );
        // Two in the main lane, and each pass on a take lane.
        assert_eq!(made.len(), 4);
        let lanes: Vec<_> = q.track(t).unwrap().lanes.iter().map(|l| (l.clips.len(), l.clips[0].len)).collect();
        assert_eq!(lanes, [(1, Ticks::quarters(4)), (1, Ticks::quarters(2))]);
        // The second pass, without the wheel, puts it back at rest where it went.
        assert_eq!(heard(&q, &[4.2, 5.0, 6.5]), [0.0, 0.0, 100.0]);
        p.overdub = true;
        write(&mut p, t, &takes);
        let all = vec![(60, 0.0), (41, 1.0), (64, 1.0), (62, 3.0)];
        assert_eq!(content(&p)[1], (4, 8, all));
        assert_eq!(heard(&p, &[4.2, 5.0, 6.5]), [0.0, 100.0, 100.0]);
    }

    #[test]
    fn quantization_follows_the_song_and_wraps_the_loop() {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        (p.loop_on, p.loop_brace) = (true, range(0, 4));
        let notes = vec![n(60, 0.05, 0.5), n(61, 1.3, 0.5), n(62, 2.55, 0.5), n(63, 3.98, 0.02)];
        let made = write(&mut p, t, &[Take { range: range(0, 4), notes, moves: Vec::new() }]);
        let mut both = p.clone();
        p.record_quantization = RecordQuantization::Straight(8);
        quantize(&mut p, &made);
        assert_eq!(content(&p)[0].2, [(60, 0.0), (63, 0.0), (61, 1.5), (62, 2.5)]);
        both.record_quantization = RecordQuantization::Both(8);
        quantize(&mut both, &made);
        assert!((content(&both)[0].2[2].1 - 4.0 / 3.0).abs() < 1e-5);
    }

    #[test]
    fn the_tempo_of_a_phrase_is_found() {
        // Beats of two bars with a syncopation, ended on the first beat of the third.
        let beats = [0.0, 1.0, 1.5, 2.0, 3.0, 4.0, 4.75, 5.5, 6.0, 7.0, 8.0];
        // A player is not a machine: up to 12 ms off.
        let sway = [0.0, 0.008, -0.01, 0.012, -0.006, 0.004, 0.01, -0.012, 0.003, -0.004, 0.005];
        for bpm in [82.0, 97.5, 120.0, 133.0, 155.0] {
            let on: Vec<f64> = beats.iter().zip(sway).map(|(b, s)| 3.0 + b * 60.0 / bpm + s).collect();
            let f = detect(&on, on[10] + 0.3, 4.0).unwrap();
            assert!((f.bpm - bpm).abs() < 1.0, "{bpm}: {f:?}");
            assert_eq!(f.quarters, 8.0, "{bpm}: {f:?}");
        }
        // Not ended on a first beat: the bar is completed.
        let on: Vec<f64> = beats[..9].iter().map(|b| b * 0.5).collect();
        assert_eq!(detect(&on, 3.4, 4.0).unwrap().quarters, 8.0);
        // One note of 3.8 s: two bars.
        let one = detect(&[1.0], 4.8, 4.0).unwrap();
        assert_eq!(one.quarters, 8.0);
        assert!((one.bpm - 8.0 * 60.0 / 3.8).abs() < 1e-9);
        assert_eq!(detect(&[], 0.0, 4.0), None);
    }

    #[test]
    fn capture_adds_to_the_clip_that_plays() {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let c = edit::add_midi_clip(&mut p, t, range(4, 8)).unwrap();
        edit::resize(&mut p, c, edit::Edge::End, Ticks(12 * Q), Ticks(1));
        // In the second turn of the loop, then before the clip, then after it.
        capture_playing(&mut p, t, &[n(60, 9.0, 1.0), n(61, 2.5, 1.0), n(62, 13.0, 1.0)], &wheel(13.5, 64));
        let want = [(0, 4, vec![(61, 2.5)]), (4, 12, vec![(60, 1.0)]), (12, 16, vec![(62, 1.0)])];
        assert_eq!(content(&p), want);
    }
}
