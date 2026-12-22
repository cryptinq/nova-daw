//! Linked tracks: what is done to the clips and take lanes of one is done to all
//! (`docs/spec/03-arrangement.md`, « Pistes liées »).

use std::sync::Arc;

use crate::arrangement::{Placement, PlacementId, TrackId};
use crate::edit::{self, Edge};
use crate::project::Project;
use crate::time::Ticks;

/// The tracks that hold clips among these, those inside of the groups included.
pub fn with_clips(p: &Project, ids: &[TrackId]) -> Vec<TrackId> {
    let mut out: Vec<TrackId> = Vec::new();
    for id in ids {
        let Some(i) = p.track_index(*id) else { continue };
        let inside = p.tracks[i..p.subtree_end(i)].iter().filter(|t| t.kind.has_clips()).map(|t| t.id);
        for t in inside {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// Links tracks together; `with`: they join the link of that track. They leave the one they had.
pub fn link(p: &mut Project, ids: &[TrackId], with: Option<TrackId>) {
    let ids = with_clips(p, ids);
    let there = with.and_then(|t| p.track(t)?.link);
    if there.is_none() && ids.len() < 2 {
        return;
    }
    let link = there.unwrap_or_else(|| p.alloc_id());
    for id in ids {
        if let Some(t) = edit::track_mut(p, id) {
            t.link = Some(link);
        }
    }
    tidy(p);
}

pub fn unlink(p: &mut Project, ids: &[TrackId]) {
    for id in with_clips(p, ids) {
        if let Some(t) = edit::track_mut(p, id) {
            t.link = None;
        }
    }
    tidy(p);
}

/// A track that is alone is not linked.
pub fn tidy(p: &mut Project) {
    let all: Vec<u64> = p.tracks.iter().filter_map(|t| t.link).collect();
    let alone = |l: u64| all.iter().filter(|x| **x == l).count() < 2;
    for t in p.tracks.iter_mut().filter(|t| t.link.is_some_and(alone)) {
        Arc::make_mut(t).link = None;
    }
}

pub fn any(p: &Project) -> bool {
    p.tracks.iter().any(|t| t.link.is_some())
}

/// The tracks of a link, in their order.
pub fn members(p: &Project, link: u64) -> Vec<TrackId> {
    p.tracks.iter().filter(|t| t.link == Some(link)).map(|t| t.id).collect()
}

/// A lane and those at the same place in the tracks linked to its own.
pub fn lanes(p: &Project, lane: TrackId) -> Vec<TrackId> {
    let Some((own, _)) = p.lane(lane) else { return vec![lane] };
    let Some(link) = own.link else { return vec![lane] };
    let take = own.lanes.iter().position(|l| l.id == lane);
    let same = p.tracks.iter().filter(|t| t.link == Some(link));
    same.filter_map(|t| take.map_or(Some(t.id), |k| t.lanes.get(k).map(|l| l.id))).collect()
}

/// These lanes, each with those linked to it.
pub fn all_lanes(p: &Project, ids: &[TrackId]) -> Vec<TrackId> {
    let mut out: Vec<TrackId> = Vec::new();
    for l in ids.iter().flat_map(|l| lanes(p, *l)) {
        if !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

/// Clips of the other linked lanes that `f` keeps.
fn beside(p: &Project, id: PlacementId, f: impl Fn(&Placement, &Placement) -> bool) -> Vec<PlacementId> {
    let Some((lane, c)) = edit::find(p, id) else { return Vec::new() };
    let others = lanes(p, lane).into_iter().filter(|l| *l != lane).filter_map(|l| p.lane(l));
    others.flat_map(|(_, clips)| clips).filter(|o| f(c, o)).map(|o| o.id).collect()
}

/// These clips, with those that play within their time on the linked lanes.
pub fn clips(p: &Project, ids: &[PlacementId]) -> Vec<PlacementId> {
    let mut out = ids.to_vec();
    for id in ids {
        for o in beside(p, *id, |c, o| o.start >= c.start && o.end() <= c.end()) {
            if !out.contains(&o) {
                out.push(o);
            }
        }
    }
    out
}

/// A clip, and those of the linked lanes whose edge is at the same place.
pub fn edges(p: &Project, id: PlacementId, edge: Edge) -> Vec<PlacementId> {
    let at = |c: &Placement| if edge == Edge::Start { c.start } else { c.end() };
    std::iter::once(id).chain(beside(p, id, |c, o| at(c) == at(o))).collect()
}

/// A clip, and those of the linked lanes whose fade starts at the same place.
pub fn fades(p: &Project, id: PlacementId, fade_in: bool) -> Vec<PlacementId> {
    let at = |c: &Placement| -> Ticks { if fade_in { c.start } else { c.end() - c.clip.fades.fade_out } };
    let same = |c: &Placement, o: &Placement| at(c) == at(o) && o.clip.audio().is_some();
    std::iter::once(id).chain(beside(p, id, same)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::TrackKind;
    use crate::project::TickRange;

    #[test]
    fn tracks_are_linked_and_their_clips_found() {
        let mut p = Project::default();
        let q = Ticks::quarters;
        let t: Vec<TrackId> = (0..4).map(|_| edit::add_track(&mut p, TrackKind::Midi, None)).collect();
        let clip = |p: &mut Project, t, a, n| edit::add_midi_clip(p, t, TickRange { start: q(a), len: q(n) }).unwrap();
        let a = clip(&mut p, t[0], 0, 4);
        let b = clip(&mut p, t[1], 0, 4);
        let c = clip(&mut p, t[2], 0, 2);
        let d = clip(&mut p, t[2], 2, 4);
        link(&mut p, &t[..2], None);
        assert_eq!(clips(&p, &[a]), [a, b]);
        assert_eq!(clips(&p, &[c]), [c]);
        // Another one joins; its clips inside of that time come along.
        link(&mut p, &[t[2]], Some(t[0]));
        assert_eq!(clips(&p, &[a]), [a, b, c]);
        assert_eq!(clips(&p, &clips(&p, &[a])), [a, b, c], "no more than once");
        assert_eq!(edges(&p, a, Edge::Start), [a, b, c]);
        assert_eq!(edges(&p, a, Edge::End), [a, b]);
        assert_eq!(edges(&p, d, Edge::End), [d]);
        // One link at a time, and none alone.
        link(&mut p, &t[2..], None);
        assert_eq!(lanes(&p, t[2]), [t[2], t[3]]);
        assert_eq!(lanes(&p, t[0]), [t[0], t[1]]);
        unlink(&mut p, &[t[0]]);
        assert_eq!(lanes(&p, t[1]), [t[1]]);
        assert!(p.track(t[1]).unwrap().link.is_none());
        edit::delete_tracks(&mut p, &[t[3]]);
        assert!(!any(&p));
    }

    #[test]
    fn take_lanes_go_by_their_place() {
        let mut p = Project::default();
        let t: Vec<TrackId> = (0..2).map(|_| edit::add_track(&mut p, TrackKind::Audio, None)).collect();
        link(&mut p, &t, None);
        let a = crate::comp::insert_lane(&mut p, t[0]).unwrap();
        assert_eq!(lanes(&p, a), [a]);
        let b = crate::comp::insert_lane(&mut p, t[1]).unwrap();
        assert_eq!(lanes(&p, a), [a, b]);
        // A copy is on its own.
        let copy = edit::duplicate_track(&mut p, t[0]).unwrap();
        assert!(p.track(copy).unwrap().link.is_none());
    }
}
