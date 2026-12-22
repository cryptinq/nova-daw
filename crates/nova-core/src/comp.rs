//! Take lanes, and the main lane made of their best parts (`docs/spec/10-enregistrement.md` §5).

use std::sync::Arc;

use crate::arrangement::{ClipContent, Placement, PlacementId, TakeLane, Track, TrackId};
use crate::edit::{self, track_mut};
use crate::notes::Window;
use crate::project::{Project, TickRange};
use crate::time::Ticks;

/// Two positions in a file that differ by less, in frames, are the same one.
const SAME_FRAME: f64 = 1.5;

fn new_lane(p: &mut Project, t: &Track) -> TakeLane {
    let used = |n: usize| t.lanes.iter().any(|l| l.name == format!("Take {n}"));
    let n = (t.lanes.len() + 1..).find(|n| !used(*n)).unwrap_or(1);
    TakeLane { id: TrackId(p.alloc_id()), name: format!("Take {n}"), clips: Vec::new() }
}

/// Adds an empty lane below the others.
pub fn insert_lane(p: &mut Project, track: TrackId) -> Option<TrackId> {
    let t = p.track(track).filter(|t| t.kind.has_clips())?.clone();
    let lane = new_lane(p, &t);
    let id = lane.id;
    track_mut(p, track)?.lanes.push(lane);
    Some(id)
}

/// Copies a lane right below itself.
pub fn duplicate_lane(p: &mut Project, lane: TrackId) -> Option<TrackId> {
    let t = p.lane(lane)?.0.clone();
    let i = t.lanes.iter().position(|l| l.id == lane)?;
    let mut new = TakeLane { clips: t.lanes[i].clips.clone(), ..new_lane(p, &t) };
    for c in &mut new.clips {
        c.id = PlacementId(p.alloc_id());
    }
    let id = new.id;
    track_mut(p, t.id)?.lanes.insert(i + 1, new);
    Some(id)
}

/// Deletes the take lanes that are not kept.
fn retain(p: &mut Project, keep: impl Fn(&TakeLane) -> bool) {
    for t in p.tracks.iter_mut().filter(|t| !t.lanes.iter().all(&keep)) {
        let t = Arc::make_mut(t);
        t.lanes.retain(&keep);
        t.audition = t.audition.filter(|a| t.lanes.iter().any(|l| l.id == *a));
    }
}

pub fn delete_lanes(p: &mut Project, lanes: &[TrackId]) {
    retain(p, |l| !lanes.contains(&l.id));
}

/// Lanes of a track that nothing in the main lane comes from.
pub fn unused(p: &Project, track: TrackId) -> Vec<TrackId> {
    let used = used(p, track);
    let lanes = p.track(track).map_or(&[][..], |t| &t.lanes);
    lanes.iter().map(|l| l.id).filter(|l| !used.iter().any(|u| u.lane == *l)).collect()
}

/// Moves lanes one place up or down in their track.
pub fn step_lanes(p: &mut Project, lanes: &[TrackId], up: bool) {
    for t in p.tracks.iter_mut().filter(|t| t.lanes.iter().any(|l| lanes.contains(&l.id))) {
        let all = &mut Arc::make_mut(t).lanes;
        let moves = |l: &TakeLane| lanes.contains(&l.id);
        // From the side they go to, so that neighbours keep their order.
        let pairs: Vec<(usize, usize)> = if up {
            (1..all.len()).map(|i| (i, i - 1)).collect()
        } else {
            (1..all.len()).rev().map(|i| (i - 1, i)).collect()
        };
        for (from, to) in pairs {
            if moves(&all[from]) && !moves(&all[to]) {
                all.swap(from, to);
            }
        }
    }
}

/// Puts a lane at another place of its track.
pub fn move_lane(p: &mut Project, lane: TrackId, to: usize) {
    let Some(track) = p.lane(lane).map(|(t, _)| t.id) else { return };
    let Some(t) = track_mut(p, track) else { return };
    let Some(from) = t.lanes.iter().position(|l| l.id == lane) else { return };
    let l = t.lanes.remove(from);
    let to = if to > from { to - 1 } else { to };
    t.lanes.insert(to.min(t.lanes.len()), l);
}

pub fn rename(p: &mut Project, lane: TrackId, name: String) {
    let Some(track) = p.lane(lane).map(|(t, _)| t.id) else { return };
    if let Some(l) = track_mut(p, track).and_then(|t| t.lanes.iter_mut().find(|l| l.id == lane)) {
        l.name = name;
    }
}

/// Hears a lane instead of the main one, or the main one again.
pub fn audition(p: &mut Project, lane: TrackId, on: bool) {
    let Some(track) = p.lane(lane).map(|(t, _)| t.id).filter(|t| *t != lane) else { return };
    if let Some(t) = track_mut(p, track) {
        t.audition = if on { Some(lane) } else { t.audition.filter(|a| *a != lane) };
    }
}

/// The lane for a take that starts there: the first one with nothing after, or a new one.
pub fn for_take(p: &mut Project, track: TrackId, start: Ticks) -> Option<TrackId> {
    let free = |l: &&TakeLane| l.clips.last().is_none_or(|c| c.end() <= start);
    let there = p.track(track)?.lanes.iter().find(free).map(|l| l.id);
    there.or_else(|| insert_lane(p, track))
}

/// Two clips play the same thing at `t`, and go on alike.
pub fn same_material(p: &Project, a: &Placement, b: &Placement, t: Ticks) -> bool {
    let (x, y) = (&a.clip, &b.clip);
    if (x.active, x.gain_db) != (y.active, y.gain_db) || x.envelopes.all != y.envelopes.all {
        return false;
    }
    match (&x.content, &y.content) {
        (ClipContent::Audio { asset: i, .. }, ClipContent::Audio { asset: j, .. }) => {
            let warp = match (&x.warp, &y.warp) {
                (None, None) => true,
                (Some(v), Some(w)) => crate::warp::Warp { start: w.start, ..v.clone() } == *w,
                _ => false,
            };
            let env = x.envelopes.all.is_empty() || x.envelopes.start - a.start == y.envelopes.start - b.start;
            i == j
                && warp
                && x.pitch == y.pitch
                && env
                && (edit::frame_at(p, a, t) - edit::frame_at(p, b, t)).abs() < SAME_FRAME
        }
        (ClipContent::Midi(m), ClipContent::Midi(n)) => {
            // Without what is not heard: where a clip starts in its content.
            let from = |w: &Window, start: Ticks| w.moved(t - start);
            m.notes == n.notes && m.groups == n.groups && from(&m.window, a.start) == from(&n.window, b.start)
        }
        _ => false,
    }
}

/// A part of a take that the main lane plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Used {
    pub lane: TrackId,
    /// The clip of the take, and the one of the main lane.
    pub clip: PlacementId,
    pub main: PlacementId,
    pub range: TickRange,
}

/// The parts of the take lanes that the main lane plays, lane by lane.
pub fn used(p: &Project, track: TrackId) -> Vec<Used> {
    let Some(t) = p.track(track) else { return Vec::new() };
    let mut out = Vec::new();
    for l in &t.lanes {
        for c in &l.clips {
            let from = t.clips.partition_point(|m| m.end() <= c.start);
            for m in t.clips[from..].iter().take_while(|m| m.start < c.end()) {
                let range = TickRange::new(c.start.max(m.start), c.end().min(m.end()));
                if same_material(p, c, m, range.start) {
                    out.push(Used { lane: l.id, clip: c.id, main: m.id, range });
                }
            }
        }
    }
    out
}

/// Joins two clips of a lane when the second one goes on with the first at `at`.
fn heal(p: &mut Project, lane: TrackId, at: Ticks) {
    let Some((_, clips)) = p.lane(lane) else { return };
    let Some(i) = clips.iter().position(|c| c.start == at).filter(|i| *i > 0) else { return };
    let (a, b) = (&clips[i - 1], &clips[i]);
    let faded = a.clip.fades.fade_out > Ticks::ZERO || b.clip.fades.fade_in > Ticks::ZERO;
    if a.end() != at || faded || !same_material(p, a, b, at) {
        return;
    }
    let (len, end) = (b.end() - a.start, b.clip.fades);
    let Some(clips) = edit::clips_mut(p, lane) else { return };
    clips.remove(i);
    let a = &mut clips[i - 1];
    a.len = len;
    if a.clip.fades != (crate::arrangement::Fades { fade_out: end.fade_out, out_curve: end.out_curve, ..a.clip.fades })
    {
        let f = &mut Arc::make_mut(&mut a.clip).fades;
        (f.fade_out, f.out_curve) = (end.fade_out, end.out_curve);
    }
}

/// "Copy Selection to Main Lane": what a lane has in the range replaces what is there. Tells
/// whether there was something.
pub fn copy_to_main(p: &mut Project, lane: TrackId, range: TickRange) -> bool {
    let Some(track) = p.lane(lane).map(|(t, _)| t.id).filter(|t| *t != lane && !range.is_empty()) else { return false };
    let pieces = edit::copy(p, &[lane], range).lanes.swap_remove(0);
    let any = !pieces.is_empty();
    for mut c in pieces {
        c.start = c.start + range.start;
        let (a, b) = (c.start, c.end());
        edit::place(p, track, c);
        heal(p, track, a);
        heal(p, track, b);
    }
    any
}

/// Replaces what the main lane has in the range by the next or previous take. Empty lanes are
/// skipped. Returns the lane that is used now.
pub fn swap(p: &mut Project, track: TrackId, range: TickRange, forward: bool) -> Option<TrackId> {
    let now = used(p, track).into_iter().find(|u| u.range.intersect(range).is_some()).map(|u| u.lane);
    let next = beside(p, track, now, range, forward)?;
    copy_to_main(p, next, range).then_some(next)
}

/// The next or previous lane with something in the range.
pub fn beside(p: &Project, track: TrackId, from: Option<TrackId>, range: TickRange, forward: bool) -> Option<TrackId> {
    let t = p.track(track)?;
    let full = |l: &&TakeLane| l.clips.iter().any(|c| c.start < range.end() && c.end() > range.start);
    let i = from.and_then(|f| t.lanes.iter().position(|l| l.id == f));
    let next = match (i, forward) {
        (Some(i), true) => t.lanes[i + 1..].iter().find(full),
        (Some(i), false) => t.lanes[..i].iter().rev().find(full),
        (None, true) => t.lanes.iter().find(full),
        (None, false) => t.lanes.iter().rev().find(full),
    };
    next.map(|l| l.id)
}

/// Moves an edge of a part that comes from `lane`: `end` tells which one, `at` where it is. The
/// part on the other side gives or takes the difference.
pub fn move_split(p: &mut Project, track: TrackId, lane: TrackId, at: Ticks, end: bool, to: Ticks) {
    let to = to.max(Ticks::ZERO);
    let gap = TickRange::new(at, to);
    if (to > at) == end {
        copy_to_main(p, lane, gap);
        return;
    }
    let other = used(p, track).into_iter().find(|u| if end { u.range.start == at } else { u.range.end() == at });
    if !other.is_some_and(|u| copy_to_main(p, u.lane, gap)) {
        edit::clear(p, track, gap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::{Asset, TrackKind};

    const Q: fn(i64) -> Ticks = Ticks::quarters;

    fn range(a: i64, b: i64) -> TickRange {
        TickRange::new(Q(a), Q(b))
    }

    /// Three takes of eight beats, from the first beat, the last one in the main lane.
    fn takes() -> (Project, TrackId, Vec<TrackId>) {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        for i in 0..3 {
            let asset = Asset { path: format!("{i}.wav"), rate: 48_000, channels: 1, frames: 192_000 };
            let asset = edit::add_asset(&mut p, asset);
            let s = crate::record::Sound {
                range: range(0, 8),
                asset,
                frame: 0,
                end: 192_000,
                joints: vec![],
                name: i.to_string(),
            };
            crate::record::write_audio(&mut p, t, &[s]);
        }
        let lanes = p.track(t).unwrap().lanes.iter().map(|l| l.id).collect();
        (p, t, lanes)
    }

    fn comp(p: &Project, t: TrackId) -> Vec<(i64, i64, String)> {
        let of = |c: &Placement| (c.start.0 / Q(1).0, c.end().0 / Q(1).0, c.clip.name.clone());
        p.track(t).unwrap().clips.iter().map(of).collect()
    }

    fn is(got: Vec<(i64, i64, String)>, want: &[(i64, i64, &str)]) {
        assert_eq!(got, want.iter().map(|w| (w.0, w.1, w.2.to_owned())).collect::<Vec<_>>());
    }

    #[test]
    fn a_comp_is_made_of_the_takes() {
        let (mut p, t, lanes) = takes();
        assert_eq!(lanes.len(), 3);
        is(comp(&p, t), &[(0, 8, "2")]);
        assert!(copy_to_main(&mut p, lanes[0], range(2, 4)));
        copy_to_main(&mut p, lanes[1], range(4, 6));
        is(comp(&p, t), &[(0, 2, "2"), (2, 4, "0"), (4, 6, "1"), (6, 8, "2")]);
        let u: Vec<_> = used(&p, t).iter().map(|u| (u.lane, u.range)).collect();
        assert_eq!(
            u,
            [(lanes[0], range(2, 4)), (lanes[1], range(4, 6)), (lanes[2], range(0, 2)), (lanes[2], range(6, 8))]
        );
        assert!(unused(&p, t).is_empty());
        // The same take again leaves one clip.
        copy_to_main(&mut p, lanes[2], range(2, 6));
        is(comp(&p, t), &[(0, 8, "2")]);
        assert_eq!(unused(&p, t), lanes[..2]);
        // A clip that is no longer the same is not shown as used.
        let id = p.track(t).unwrap().clips[0].id;
        edit::update_clips(&mut p, &[id], |c, _| c.gain_db = 3.0);
        assert!(used(&p, t).is_empty());
    }

    #[test]
    fn the_split_moves_between_two_takes() {
        let (mut p, t, lanes) = takes();
        copy_to_main(&mut p, lanes[0], range(0, 4));
        let base = p.clone();
        move_split(&mut p, t, lanes[0], Q(4), true, Q(6));
        is(comp(&p, t), &[(0, 6, "0"), (6, 8, "2")]);
        let mut p = base.clone();
        move_split(&mut p, t, lanes[0], Q(4), true, Q(1));
        is(comp(&p, t), &[(0, 1, "0"), (1, 8, "2")]);
        let mut p = base;
        move_split(&mut p, t, lanes[2], Q(4), false, Q(3));
        is(comp(&p, t), &[(0, 3, "0"), (3, 8, "2")]);
        // Nothing on the other side: the part gets shorter.
        move_split(&mut p, t, lanes[2], Q(8), true, Q(7));
        is(comp(&p, t), &[(0, 3, "0"), (3, 7, "2")]);
    }

    #[test]
    fn takes_follow_each_other_and_skip_empty_lanes() {
        let (mut p, t, lanes) = takes();
        let empty = insert_lane(&mut p, t).unwrap();
        move_lane(&mut p, empty, 1);
        assert_eq!(p.track(t).unwrap().lanes[1].id, empty);
        assert_eq!(swap(&mut p, t, range(2, 4), true), None);
        assert_eq!(swap(&mut p, t, range(2, 4), false), Some(lanes[1]));
        assert_eq!(swap(&mut p, t, range(2, 4), false), Some(lanes[0]));
        is(comp(&p, t), &[(0, 2, "2"), (2, 4, "0"), (4, 8, "2")]);
        step_lanes(&mut p, &[lanes[2]], true);
        let order: Vec<_> = p.track(t).unwrap().lanes.iter().map(|l| l.id).collect();
        assert_eq!(order, [lanes[0], empty, lanes[2], lanes[1]]);
        audition(&mut p, lanes[1], true);
        assert_eq!(p.track(t).unwrap().heard_clips()[0].clip.name, "1");
        delete_lanes(&mut p, &[lanes[1]]);
        assert_eq!(p.track(t).unwrap().heard_clips().len(), 3);
    }

    #[test]
    fn a_take_that_starts_after_the_others_goes_on_their_lane() {
        let (mut p, t, lanes) = takes();
        assert_eq!(for_take(&mut p, t, Q(8)), Some(lanes[0]));
        let new = for_take(&mut p, t, Q(7)).unwrap();
        assert!(!lanes.contains(&new));
    }
}
