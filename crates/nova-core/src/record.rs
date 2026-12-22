//! What becomes of the notes that were played: takes, record quantization, Capture MIDI
//! (`docs/spec/10-enregistrement.md`).

use std::sync::Arc;

use crate::arrangement::{Clip, ClipContent, Fades, PlacementId, TrackId, TrackKind};
use crate::edit;
use crate::notes::{Midi, Note, NoteId};
use crate::project::{Project, RecordQuantization, TickRange};
use crate::time::{Meter, Ticks};

/// A stretch of the song recorded in one go, and its notes in song time.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub range: TickRange,
    pub notes: Vec<Note>,
}

/// A clip that was recorded, and which of its notes are new.
pub type Recorded = (PlacementId, Vec<NoteId>);

fn moved(notes: &[Note], by: Ticks) -> impl Iterator<Item = Note> {
    notes.iter().map(move |n| Note { start: n.start + by, ..*n })
}

/// Empties a range of song time.
fn wipe(notes: &mut Vec<Note>, r: TickRange) {
    notes.retain_mut(|n| {
        if n.start < r.start && n.end() > r.start {
            n.len = r.start - n.start;
        }
        !(r.start..r.end()).contains(&n.start)
    });
}

/// Writes takes on a MIDI track, in the order they were played. Those that touch make one
/// clip. With overdub, they add to each other and to the clips; otherwise the last one played
/// at a place replaces the rest.
pub fn write(p: &mut Project, track: TrackId, takes: &[Take]) -> Vec<Recorded> {
    let Some(t) = p.track(track).filter(|t| t.kind == TrackKind::Midi).cloned() else { return Vec::new() };
    let mut regions: Vec<Take> = Vec::new();
    for take in takes.iter().filter(|t| !t.range.is_empty()) {
        let touches = |r: &Take| r.range.start <= take.range.end() && take.range.start <= r.range.end();
        match regions.iter_mut().rev().find(|r| touches(r)) {
            Some(r) => {
                if !p.overdub {
                    wipe(&mut r.notes, take.range);
                }
                r.notes.extend(&take.notes);
                r.range = TickRange::new(r.range.start.min(take.range.start), r.range.end().max(take.range.end()));
            }
            None => regions.push(take.clone()),
        }
    }
    let mut out = Vec::new();
    for r in regions {
        let mut midi = Midi { scale: p.scale, ..Midi::new(r.range.len) };
        let mut name = String::new();
        if p.overdub {
            for c in t.clips.iter().filter(|c| c.clip.active) {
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
        out.push((edit::place_midi(p, track, r.range, midi, name), ids));
    }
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
        let (start, end) = (c.start, c.end());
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
/// those before the phrase being negative.
pub fn capture_clip(p: &mut Project, track: TrackId, at: Ticks, len: Ticks, notes: &[Note]) -> Option<PlacementId> {
    p.track(track).filter(|t| t.kind == TrackKind::Midi && len > Ticks::ZERO)?;
    let mut midi = Midi { scale: p.scale, ..Midi::new(len) };
    midi.put(notes.iter().copied());
    Some(edit::place_midi(p, track, TickRange { start: at, len }, midi, String::new()))
}

/// Notes captured while the song plays, in song time: into the clips that are there, and into
/// a new one of whole bars for the others.
pub fn capture_playing(p: &mut Project, track: TrackId, notes: &[Note]) -> Vec<PlacementId> {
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
        out.push(edit::place_midi(p, track, range, midi, String::new()));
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
            Take { range: range(4, 8), notes: vec![n(60, 4.0, 1.0), n(62, 7.0, 1.0)] },
            Take { range: range(4, 6), notes: vec![n(64, 5.0, 1.0)] },
        ];
        let mut q = p.clone();
        let made = write(&mut q, t, &takes);
        assert_eq!(content(&q), [(0, 4, vec![(40, 1.0), (41, 5.0)]), (4, 8, vec![(64, 1.0), (62, 3.0)])]);
        assert_eq!(made.len(), 1);
        p.overdub = true;
        write(&mut p, t, &takes);
        let all = vec![(60, 0.0), (41, 1.0), (64, 1.0), (62, 3.0)];
        assert_eq!(content(&p)[1], (4, 8, all));
    }

    #[test]
    fn quantization_follows_the_song_and_wraps_the_loop() {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        (p.loop_on, p.loop_brace) = (true, range(0, 4));
        let notes = vec![n(60, 0.05, 0.5), n(61, 1.3, 0.5), n(62, 2.55, 0.5), n(63, 3.98, 0.02)];
        let made = write(&mut p, t, &[Take { range: range(0, 4), notes }]);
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
        capture_playing(&mut p, t, &[n(60, 9.0, 1.0), n(61, 2.5, 1.0), n(62, 13.0, 1.0)]);
        let want = [(0, 4, vec![(61, 2.5)]), (4, 12, vec![(60, 1.0)]), (12, 16, vec![(62, 1.0)])];
        assert_eq!(content(&p), want);
    }
}
