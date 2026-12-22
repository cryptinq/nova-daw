//! From an audio clip of the document to what reads its file: its path along the song's tempo,
//! then the pieces, grains or stretch of its warp mode.

use nova_core::arrangement::{Clip, MAX_TRANSPOSE, Placement};
use nova_core::automation::Envelope;
use nova_core::clip_envelope::{ClipParam, MAX_SAMPLE_OFFSET, written};
use nova_core::notes::Piece;
use nova_core::time::{PPQ, TempoMap, Ticks};
use nova_core::warp::{Preserve, TransientLoop, Warp, WarpMode};
use nova_dsp::analysis::Analysis;
use nova_dsp::grains::{Grain, Grains, Pitch, Tones};
use nova_dsp::line::{Line, Turn};
use nova_dsp::slices::{Fill, Slice, Slices, middle};
use nova_dsp::stretch::Stretching;
use nova_dsp::voice::{Source, Voice};

use crate::audio_data::AudioData;

/// Largest error allowed between the warp path and the exact position, in frames.
const PATH_ERROR: f64 = 0.05;
/// A marker this close to a transient does not cut the file again.
const SAME_CUT_SECONDS: f64 = 0.005;
/// One piece gives way to the next over this long.
const CROSS_SECONDS: f64 = 0.002;

/// Where a clip is played, in samples, with what its crossfades add.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    pub tempo: &'a TempoMap,
    pub rate: u32,
    pub pl: &'a Placement,
    /// Frames of the decoded file for one frame of the original.
    pub k: f64,
    pub start: i64,
    pub end: i64,
}

impl Place<'_> {
    /// The pieces of a clip, and the samples of the song each one covers.
    fn pieces(&self, w: &Warp) -> Vec<(Piece, i64, i64)> {
        let mut pieces: Vec<Piece> = w.window().pieces(self.pl.len).collect();
        if w.mode == WarpMode::Beats
            && let Some(e) = self.pl.clip.envelopes.get(ClipParam::SampleOffset)
        {
            pieces = displaced(&pieces, &Envelope::new(written(self.pl, e), e.envelope.stepped));
        }
        let sample = |t: Ticks| self.tempo.sample_at(self.pl.start + t, self.rate);
        let last = pieces.len() - 1;
        let ends = pieces.iter().enumerate().map(|(i, p)| {
            // The first and the last ones reach over the edges.
            let a = if i == 0 { self.start } else { sample(p.at) };
            let b = if i == last { self.end } else { sample(p.at + p.len) };
            (*p, a, b)
        });
        ends.filter(|(_, a, b)| b > a).collect()
    }

    /// How the clip is transposed, with its modulation.
    pub fn turn(&self) -> Turn {
        let clip = &self.pl.clip;
        let Some(e) = clip.envelopes.get(ClipParam::Transpose) else { return Turn::Fixed(clip.pitch.ratio()) };
        let points = written(self.pl, e);
        let most = f64::from(MAX_TRANSPOSE);
        let own = f64::from(clip.pitch.semitones) + f64::from(clip.pitch.cents) / 100.0;
        let ratio = |v: f64| 2f64.powf((own + (v * 2.0 - 1.0) * most).clamp(-most, most) / 12.0);
        let at = |t: Ticks| self.tempo.sample_at(self.pl.start + t, self.rate) - self.start;
        let mut out = vec![(0i64, 0.0f64)];
        let mut go = |to: i64, ratio: f64| {
            let (from, sum) = out[out.len() - 1];
            if to > from {
                out.push((to, sum + (to - from) as f64 * ratio));
            }
        };
        let Some(first) = points.first() else { return Turn::Fixed(clip.pitch.ratio()) };
        go(at(first.at), ratio(first.value));
        for w in points.windows(2) {
            let (a, b) = (at(w[0].at), at(w[1].at));
            // A twentieth of a semitone at a time is not heard as steps.
            let n =
                ((w[1].value - w[0].value).abs() * 2.0 * most / 0.05).ceil().clamp(1.0, ((b - a).max(16) / 16) as f64);
            let n = if e.envelope.stepped { 1 } else { n as i64 };
            for i in 0..n {
                let k = if e.envelope.stepped { 0.0 } else { (i as f64 + 0.5) / n as f64 };
                go(a + (b - a) * (i + 1) / n, ratio(w[0].value + (w[1].value - w[0].value) * k));
            }
        }
        let last = points[points.len() - 1].value;
        // Lines go on beyond their last point.
        let end = at(points[points.len() - 1].at).max(0);
        go((self.end - self.start).max(end + 1), ratio(last));
        Turn::Moving(Line::new(out))
    }

    /// The frame due at each sample of the clip: straight between markers and tempo points, cut
    /// finer on tempo ramps.
    fn path(&self, w: &Warp) -> Line {
        let mut out = Vec::new();
        for (piece, s0, s1) in self.pieces(w) {
            // Song time minus clip time.
            let shift = self.pl.start + piece.at - piece.from;
            let frame = |s: i64| {
                let q = self.tempo.quarters_at_seconds(s as f64 / self.rate as f64);
                // Fractional ticks: whole ones would shake the position by a fortieth of a sample.
                let t = q * PPQ as f64 - shift.0 as f64;
                let whole = Ticks(t.floor() as i64);
                let (a, b) = (w.map.frame_at(whole), w.map.frame_at(whole + Ticks(1)));
                (a + (b - a) * t.fract().abs()) * self.k
            };
            let marks = w.map.markers().iter().map(|m| m.at + shift);
            let mut cuts: Vec<i64> = marks
                .chain(self.tempo.active_points().unwrap_or_default().iter().map(|p| p.at))
                .map(|t| self.tempo.sample_at(t, self.rate))
                .filter(|&s| s > s0 && s < s1)
                .collect();
            cuts.extend([s0, s1]);
            cuts.sort_unstable();
            cuts.dedup();
            out.push((s0 - self.start, frame(s0)));
            // Pieces still to check, nearest first.
            let mut todo: Vec<(i64, i64)> = cuts.windows(2).rev().map(|w| (w[0], w[1])).collect();
            while let Some((a, b)) = todo.pop() {
                let (fa, fb) = (frame(a), frame(b));
                let off = |s: i64| (fa + (fb - fa) * (s - a) as f64 / (b - a) as f64 - frame(s)).abs();
                let quarter = (b - a) / 4;
                if b - a > 64 && [1, 2, 3].iter().any(|i| off(a + i * quarter) > PATH_ERROR) {
                    let mid = a + (b - a) / 2;
                    todo.push((mid, b));
                    todo.push((a, mid));
                } else {
                    out.push((b - self.start, fb));
                }
            }
        }
        Line::new(out)
    }

    /// Where Beats cuts the file: (clip time, frame of the original).
    fn cuts(&self, w: &Warp, sounds: Option<&Analysis>, file: (u32, i64)) -> Vec<(Ticks, f64)> {
        let (rate, frames) = file;
        let end = frames as f64;
        let mut cuts: Vec<f64> = match w.params.preserve {
            Preserve::Transients => {
                let found = sounds.map_or(&[][..], |a| &a.transients);
                w.transients.apply(found).into_iter().map(|f| f as f64).collect()
            }
            Preserve::Division(n) => {
                let step = PPQ * 4 / i64::from(n.max(1));
                let (a, b) = (w.map.time_at(0.0).0.div_euclid(step) + 1, w.map.time_at(end).0.div_euclid(step));
                (a..=b).map(|i| w.map.frame_at(Ticks(i * step))).collect()
            }
        };
        let near = SAME_CUT_SECONDS * f64::from(rate);
        for m in w.map.markers().iter().map(|m| m.frame as f64) {
            let i = cuts.partition_point(|c| *c < m);
            let close = |c: Option<&f64>| c.is_some_and(|c| (c - m).abs() < near);
            if !close(cuts.get(i)) && !close(i.checked_sub(1).and_then(|i| cuts.get(i))) {
                cuts.insert(i, m);
            }
        }
        cuts.retain(|c| *c > 0.0 && *c < end);
        cuts.insert(0, 0.0);
        cuts.into_iter().map(|f| (w.map.time_at(f), f)).collect()
    }

    fn slices(&self, w: &Warp, turn: Turn, src: &Source, cuts: &[(Ticks, f64)], frames: f64) -> Slices {
        let mut all: Vec<Slice> = Vec::new();
        for (piece, a, b) in self.pieces(w) {
            let due = |t: Ticks| {
                let song = self.pl.start + piece.at + (t - piece.from);
                self.tempo.seconds_at(song) * f64::from(self.rate) - self.start as f64
            };
            let first = cuts.partition_point(|c| c.0 <= piece.from).max(1) - 1;
            for (i, c) in cuts.iter().enumerate().skip(first) {
                let at = due(c.0);
                let from = if i == first { a - self.start } else { at.round() as i64 };
                if from >= b - self.start {
                    break;
                }
                let next = cuts.get(i + 1).copied().unwrap_or((w.map.time_at(frames), frames));
                let (frame, len) = (c.1 * self.k, (next.1 - c.1) * self.k);
                // Nothing follows the end of the file.
                let lasts = if i + 1 < cuts.len() { (due(next.0) - at).max(1.0) } else { 1.0 };
                all.push(Slice { from, due: at, frame, len, lasts, mid: middle(src, frame, len) });
            }
        }
        Slices {
            all: all.into(),
            turn,
            fill: match w.params.transient_loop {
                TransientLoop::Off => Fill::Silence,
                TransientLoop::Forward => Fill::Forward,
                TransientLoop::BackAndForth => Fill::BackAndForth,
            },
            envelope: f64::from(w.params.envelope.min(100)) / 100.0,
            cross: CROSS_SECONDS * f64::from(self.rate),
        }
    }

    /// What reads a clip. `offset`: its frame of the decoded file at `start`, unwarped. `file`:
    /// rate and length of the original. `turn`: its transposition.
    pub fn voice(
        &self,
        clip: &Clip,
        offset: i64,
        data: &AudioData,
        sounds: Option<&Analysis>,
        file: (u32, i64),
        turn: Turn,
    ) -> Voice {
        let Some(w) = &clip.warp else {
            return match turn {
                Turn::Fixed(1.0) => Voice::Plain(offset),
                Turn::Fixed(r) => Voice::Path(Line::straight(offset as f64, r)),
                Turn::Moving(l) => {
                    Voice::Path(Line::new(l.points().iter().map(|p| (p.0, p.1 + offset as f64)).collect()))
                }
            };
        };
        let path = self.path(w);
        let level = turn == Turn::Fixed(1.0) || w.mode == WarpMode::RePitch;
        let p = path.points();
        // At its own tempo a file needs no treatment.
        let natural = p.windows(2).all(|w| w[0].0 == w[1].0 || off_by(&w[0], &w[1]) < 0.5);
        if level && natural && p.iter().all(|q| off_by(&p[0], q) < 0.5) {
            return Voice::Plain(p[0].1.round() as i64 - p[0].0);
        }
        if w.mode == WarpMode::RePitch || level && natural {
            return Voice::Path(path);
        }
        let src = Source { left: data.channel(0), right: data.channel(1) };
        let grains = |ms: f32, kind: Grain, path: Line, turn: Turn| {
            let hop = (f64::from(ms) / 2_000.0 * f64::from(self.rate)).round().max(8.0) as i64;
            Voice::Grains(Grains { path, turn, hop, origin: self.start, kind })
        };
        let q = &w.params;
        match w.mode {
            WarpMode::Beats => {
                let cuts = self.cuts(w, sounds, file);
                Voice::Slices(self.slices(w, turn, &src, &cuts, file.1 as f64))
            }
            WarpMode::Tones => {
                let pitch = sounds.map_or_else(Pitch::default, |a| a.pitch.resampled(self.k));
                let tones = Tones::new(pitch, &path, &turn);
                grains(q.tones_grain, Grain::Tones(tones), path, turn)
            }
            WarpMode::Texture => grains(q.texture_grain, Grain::Texture(f64::from(q.fluctuation) / 100.0), path, turn),
            WarpMode::Complex | WarpMode::RePitch => Voice::Stretch(Stretching::new(&path, turn, None)),
            WarpMode::ComplexPro => {
                let formants = (f32::from(q.formants) / 100.0, f32::from(q.order));
                Voice::Stretch(Stretching::new(&path, turn, Some(formants)))
            }
        }
    }
}

/// Pieces that play what is some sixteenths later or earlier, as `offsets` says for each
/// sixteenth of the clip.
fn displaced(pieces: &[Piece], offsets: &Envelope) -> Vec<Piece> {
    let step = Ticks::beat(16);
    let mut out: Vec<Piece> = Vec::new();
    for p in pieces {
        let mut at = p.at;
        while at < p.at + p.len {
            let next = Ticks((at.0.div_euclid(step.0) + 1) * step.0).min(p.at + p.len);
            let by = (offsets.value_at(at) * 2.0 - 1.0) * MAX_SAMPLE_OFFSET;
            let from = p.from + (at - p.at) + Ticks((by * step.0 as f64).round() as i64);
            match out.last_mut().filter(|l| l.from + l.len == from) {
                Some(l) => l.len = l.len + (next - at),
                None => out.push(Piece { at, from, len: next - at }),
            }
            at = next;
        }
    }
    out
}

/// Distance between two points of a path, had the file played at its own speed between them.
fn off_by(a: &(i64, f64), b: &(i64, f64)) -> f64 {
    (b.1 - a.1 - (b.0 - a.0) as f64).abs()
}
