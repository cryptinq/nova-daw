//! Clips that lead the tempo (`docs/spec/04-audio-warp.md` §7): where one plays, the song has
//! the tempo of its file, so that the clip plays as if it were not warped. Elsewhere the song
//! keeps its own tempo. When several play, the one on the lowest track leads.

use std::sync::Arc;

use crate::arrangement::Placement;
use crate::edit;
use crate::project::Project;
use crate::time::{MAX_BPM, MIN_BPM, TempoMap, TempoPoint, Ticks};

/// A stretch of the song at one tempo.
type Part = (Ticks, Ticks, f64);

fn leads(c: &Placement) -> bool {
    c.clip.active && c.clip.warp.as_ref().is_some_and(|w| w.lead)
}

/// Makes the tempo again from the clips that lead. Called after every change of the document.
pub fn refresh(p: &mut Project) {
    let some = p.tracks.iter().any(|t| t.clips.iter().any(leads));
    if !some && p.tempo.led.is_empty() {
        return;
    }
    let mut parts: Vec<Part> = Vec::new();
    for c in p.tracks.iter().flat_map(|t| t.clips.iter()).filter(|c| leads(c)) {
        let Some(rate) = c.clip.audio().and_then(|(a, _)| p.assets.get(&a)).map(|a| f64::from(a.rate)) else {
            continue;
        };
        let (start, end) = (c.start, c.end());
        // Lower tracks come later, and take the place of those above.
        let around = |(a, b, bpm): Part| [(a, b.min(start), bpm), (a.max(end), b, bpm)];
        parts = parts.into_iter().flat_map(around).filter(|(a, b, _)| b > a).collect();
        for s in edit::spans(p, c) {
            let bpm = (s.len.as_quarters() * 60.0 * rate / (s.to - s.from)).clamp(MIN_BPM, MAX_BPM);
            parts.push((start + s.at, start + s.at + s.len, bpm));
        }
    }
    parts.sort_by_key(|x| x.0);
    let own = TempoMap { led: Vec::new(), ..p.tempo.clone() };
    p.tempo.led = points(&own, &parts);
}

fn points(own: &TempoMap, parts: &[Part]) -> Vec<TempoPoint> {
    let mut out: Vec<TempoPoint> = Vec::new();
    let mut push = |at: Ticks, bpm: f64| {
        // Three points at one tempo say no more than two.
        let same = |x: &TempoPoint| (x.bpm / bpm - 1.0).abs() < 1e-9;
        if let [.., a, b] = &out[..]
            && same(a)
            && same(b)
        {
            out.pop();
        }
        if out.last() != Some(&TempoPoint { at, bpm }) {
            out.push(TempoPoint { at, bpm });
        }
    };
    let inner = |a: Ticks, b: Ticks| {
        own.active_points().unwrap_or_default().iter().copied().filter(move |q| q.at > a && q.at < b)
    };
    let mut at = Ticks::ZERO;
    for &(a, b, bpm) in parts {
        if a > at {
            push(at, own.bpm_at(at));
            inner(at, a).for_each(|q| push(q.at, q.bpm));
            push(a, own.bpm_at(a - Ticks(1)));
        }
        push(a, bpm);
        push(b, bpm);
        at = b;
    }
    if !parts.is_empty() {
        push(at, own.bpm_at(at));
        inner(at, Ticks(i64::MAX)).for_each(|q| push(q.at, q.bpm));
    }
    out
}

/// "Unfollow Tempo Automation": no clip leads any more, and the tempo they gave stays as an
/// automation that can be edited.
pub fn unfollow(p: &mut Project) {
    let led = std::mem::take(&mut p.tempo.led);
    if led.is_empty() {
        return;
    }
    (p.tempo.points, p.tempo.suspended) = (led, false);
    for t in &mut p.tracks {
        if t.clips.iter().any(|c| c.clip.warp.as_ref().is_some_and(|w| w.lead)) {
            for c in &mut Arc::make_mut(t).clips {
                if c.clip.warp.as_ref().is_some_and(|w| w.lead)
                    && let Some(w) = &mut Arc::make_mut(&mut c.clip).warp
                {
                    w.lead = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::{Asset, TrackKind};
    use crate::history::History;
    use crate::warp::{WarpMap, WarpMode};

    fn q(n: i64) -> Ticks {
        Ticks::quarters(n)
    }

    /// Two audio tracks, each with a warped clip of 8 quarters: at 100 BPM from 4, and at 150
    /// from 8.
    fn song() -> History {
        let mut h = History::new(Project::default());
        h.edit("setup", |p| {
            for (start, bpm) in [(4, 100.0), (8, 150.0)] {
                let t = edit::add_track(p, TrackKind::Audio, None);
                let frames = (8.0 * 60.0 / bpm * 48_000.0) as i64;
                let asset = Asset { path: format!("{bpm}.wav"), rate: 48_000, channels: 1, frames };
                let id = edit::import_audio(p, t, asset, q(start), "x").unwrap();
                edit::set_warp(p, id, Some(WarpMap::constant(frames, 48_000, bpm)), WarpMode::Beats);
            }
        });
        h
    }

    fn lead(p: &mut Project, track: usize, on: bool) {
        let id = p.tracks[track].clips[0].id;
        edit::update_clips(p, &[id], |c, _| c.warp.as_mut().unwrap().lead = on);
    }

    fn tempos(p: &Project) -> Vec<f64> {
        [0, 5, 9, 13, 20].map(|n| (p.tempo.bpm_at(q(n)) * 1e6).round() / 1e6).to_vec()
    }

    #[test]
    fn the_song_has_the_tempo_of_the_lowest_leader() {
        let mut h = song();
        h.edit("lead", |p| lead(p, 0, true));
        assert_eq!(tempos(h.project()), [120.0, 100.0, 100.0, 120.0, 120.0]);
        h.edit("lead", |p| lead(p, 1, true));
        assert_eq!(tempos(h.project()), [120.0, 100.0, 150.0, 150.0, 120.0]);
        // The clip lasts what its file does.
        let s = h.project().tempo.seconds_between(q(8), q(16));
        assert!((s - 3.2).abs() < 1e-9, "{s}");
        // It moves with the clip, and goes with it.
        h.edit("move", |p| {
            Arc::make_mut(&mut p.tracks[1]).clips.clear();
        });
        assert_eq!(tempos(h.project()), [120.0, 100.0, 100.0, 120.0, 120.0]);
        h.edit("follow", |p| lead(p, 0, false));
        assert!(h.project().tempo.led.is_empty() && h.project().tempo.bpm == 120.0);
    }

    #[test]
    fn unfollowing_keeps_the_tempo_as_an_automation() {
        let mut h = song();
        h.edit("lead", |p| {
            lead(p, 0, true);
            lead(p, 1, true);
        });
        let before = tempos(h.project());
        h.edit("unfollow", unfollow);
        assert_eq!(tempos(h.project()), before);
        assert!(h.project().tempo.led.is_empty() && !h.project().tempo.points.is_empty());
        assert!(h.project().tracks.iter().all(|t| !leads(&t.clips[0])));
    }
}
