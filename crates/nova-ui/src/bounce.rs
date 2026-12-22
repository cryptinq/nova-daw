//! Freezing tracks and bouncing to audio (`docs/spec/11-navigateur-projets-export.md`).

use std::path::PathBuf;
use std::sync::Arc;

use egui::Ui;
use nova_core::arrangement::{AssetId, Placement, PlacementId, Track, TrackId, TrackKind};
use nova_core::freeze::{self, Freeze};
use nova_core::mixer::Tap;
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_core::{automation, edit};
use nova_io::bounce::{Piece, Take, render, scene};

use crate::app::Nova;
use crate::arrange::Selection;
use crate::commands;
use crate::keymap::Action;
use crate::strings as s;
use crate::work;

/// Commands of this module, and those that a frozen track refuses. `false`: not one of them.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    match action {
        Action::Freeze => freeze(nova),
        Action::BounceInPlace => in_place(nova),
        Action::BounceToNew => to_new(nova),
        Action::PasteBounced => paste(nova),
        Action::Reverse
        | Action::Fade
        | Action::Consolidate
        | Action::NewMidiClip
        | Action::Arm
        | Action::HalveLength
        | Action::DoubleLength
        | Action::InsertTakeLane
        | Action::AuditionTake
        | Action::CopyToMain
            if selected(nova).iter().any(|t| t.frozen.is_some()) =>
        {
            nova.view.message = s::TRACK_IS_FROZEN.to_owned();
        }
        _ => return false,
    }
    true
}

fn selected(nova: &Nova) -> Vec<Arc<Track>> {
    let p = nova.project();
    nova.arrange.selection.tracks(p).iter().filter_map(|t| p.track(*t)).cloned().collect()
}

fn range_of(c: &Placement) -> TickRange {
    TickRange { start: c.start, len: c.len }
}

/// What the menu of a track says.
pub fn track_items(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    let mut items = Vec::new();
    if t.kind.has_clips() {
        items.push((if t.frozen.is_some() { s::UNFREEZE_TRACK } else { s::FREEZE_TRACK }, Action::Freeze));
        items.push((s::BOUNCE_IN_PLACE, Action::BounceInPlace));
    } else if t.kind == TrackKind::Group {
        items.push((s::BOUNCE_GROUP_IN_PLACE, Action::BounceInPlace));
    } else {
        return;
    }
    items.push((s::BOUNCE_TO_NEW, Action::BounceToNew));
    show(nova, ui, &items);
    ui.separator();
}

/// What the menu of clips and of a selected time says.
pub fn clip_items(nova: &mut Nova, ui: &mut Ui) {
    let all = selected(nova);
    if all.is_empty() {
        return;
    }
    ui.separator();
    let frozen = all.iter().all(|t| t.frozen.is_some());
    let name = if frozen { s::UNFREEZE_TRACK } else { s::FREEZE_TRACK };
    let mut items = vec![
        (name, Action::Freeze),
        (s::BOUNCE_IN_PLACE, Action::BounceInPlace),
        (s::BOUNCE_TO_NEW, Action::BounceToNew),
    ];
    if nova.arrange.clipboard.is_some() {
        items.push((s::PASTE_BOUNCED, Action::PasteBounced));
    }
    show(nova, ui, &items);
}

fn show(nova: &mut Nova, ui: &mut Ui, items: &[(&str, Action)]) {
    for (label, action) in items {
        let shortcut = nova.keymap.shortcut(*action).unwrap_or_default();
        if ui.add(egui::Button::new(*label).shortcut_text(shortcut)).clicked() {
            run(nova, *action);
            ui.close();
        }
    }
}

/// What was rendered, as the document and the interface take it.
struct Made {
    take: Take,
    ready: crate::media::Decoded,
}

impl Made {
    /// Gives the file to the document.
    fn add(&self, p: &mut Project) -> (AssetId, Freeze) {
        let id = edit::add_asset(p, self.take.asset.clone());
        (id, self.take.freeze(p, id))
    }
}

/// Renders `pieces` of `heard`, apart, then gives the files to `then`.
fn start(
    nova: &mut Nova,
    title: &'static str,
    dir: PathBuf,
    heard: Project,
    pieces: Vec<Piece>,
    then: impl FnOnce(&mut Nova, Vec<Made>) + Send + 'static,
) {
    let rate = nova.rate();
    let options = nova.render_options();
    match work::prepare(nova, &heard, rate) {
        Ok((library, rack)) => work::start(nova, title, rack, move |go| {
            let takes = render(&heard, library, options, rate, &pieces, &dir, &|part| go.on(part))?;
            let made: Result<Vec<Made>, String> = takes
                .into_iter()
                .map(|take| Ok(Made { ready: crate::media::ready(&take.data, rate)?, take }))
                .collect();
            let made = made?;
            Ok(Box::new(move |nova: &mut Nova| then(nova, made)))
        }),
        Err(e) => nova.view.message = e,
    }
}

/// One undo step that uses the files.
fn write(
    nova: &mut Nova,
    label: &'static str,
    made: Vec<Made>,
    f: impl FnOnce(&mut Project, &[(AssetId, Freeze, Vec<Ticks>)]),
) {
    let mut ids = Vec::new();
    nova.history.edit(label, |p| {
        let all: Vec<_> = made
            .iter()
            .map(|m| {
                let (id, freeze) = m.add(p);
                (id, freeze, m.take.ends.clone())
            })
            .collect();
        f(p, &all);
        ids = all.iter().map(|a| a.0).collect();
    });
    for (id, m) in ids.into_iter().zip(made) {
        nova.media.accept(id, m.ready);
    }
}

/// The whole track, clip by clip.
fn whole(t: &Track) -> Piece {
    Piece { track: t.id, tap: Tap::PostFx, ranges: t.clips.iter().map(range_of).collect(), name: s::bounced(&t.name) }
}

/// The project as it is now, plug-ins included.
fn now(nova: &Nova) -> Project {
    nova.plugins.rack.stamp(nova.project())
}

/// Freezes the selected tracks, or unfreezes them when they all are.
fn freeze(nova: &mut Nova) {
    let all: Vec<Arc<Track>> = selected(nova).into_iter().filter(|t| t.kind.has_clips()).collect();
    if !all.is_empty() && all.iter().all(|t| t.frozen.is_some()) {
        nova.history.edit(s::UNFREEZE_TRACK, |p| all.iter().for_each(|t| freeze::unfreeze(p, t.id)));
        return;
    }
    let all: Vec<Arc<Track>> = all.into_iter().filter(|t| freeze::can(t)).collect();
    if all.is_empty() {
        nova.view.message = s::NOTHING_TO_FREEZE.to_owned();
        return;
    }
    let p = now(nova);
    if all.iter().any(|t| freeze::tied(&p, t.id)) {
        nova.view.message = s::TRACK_IS_TIED.to_owned();
        return;
    }
    let ids: Vec<TrackId> = all.iter().map(|t| t.id).collect();
    let pieces = all.iter().map(|t| Piece { name: t.name.clone(), ..whole(t) }).collect();
    let dir = commands::processed_dir(nova, "Freeze");
    start(nova, s::FREEZING, dir, scene(&p, &ids), pieces, move |nova, made| {
        write(nova, s::FREEZE_TRACK, made, |p, files| freeze_all(p, &ids, files));
    });
}

fn freeze_all(p: &mut Project, ids: &[TrackId], files: &[(AssetId, Freeze, Vec<Ticks>)]) {
    for (t, (_, f, ends)) in ids.iter().zip(files) {
        let clips = p.track(*t).map_or(Vec::new(), |t| t.clips.iter().map(|c| c.id).collect());
        freeze::freeze(p, *t, f.clone(), &clips.into_iter().zip(ends.iter().copied()).collect());
    }
}

/// Of these tracks, those that are in none of the others.
fn outer(p: &Project, ids: &[TrackId]) -> Vec<TrackId> {
    let inside =
        |t: TrackId| std::iter::successors(p.track(t)?.parent, |g| p.track(*g)?.parent).find(|g| ids.contains(g));
    ids.iter().copied().filter(|t| inside(*t).is_none()).collect()
}

/// From the first to the last sound of a group.
fn extent(p: &Project, group: TrackId) -> Option<TickRange> {
    let i = p.track_index(group)?;
    let clips = || p.tracks[i..p.subtree_end(i)].iter().flat_map(|t| &t.clips);
    let (a, b) = (clips().map(|c| c.start).min()?, clips().map(|c| c.end()).max()?);
    Some(TickRange::new(a, b))
}

fn in_place(nova: &mut Nova) {
    let p = now(nova);
    let ids: Vec<TrackId> = selected(nova).iter().map(|t| t.id).collect();
    let (mut tracks, mut groups, mut pieces) = (Vec::new(), Vec::new(), Vec::new());
    let mut flat = Vec::new();
    for t in outer(&p, &ids).iter().filter_map(|t| p.track(*t)) {
        if t.kind.has_clips() && t.frozen.is_some() {
            flat.push(t.id);
        } else if freeze::can(t) {
            tracks.push(t.id);
            pieces.push(whole(t));
        }
    }
    for t in outer(&p, &ids).iter().filter_map(|t| p.track(*t)).filter(|t| t.kind == TrackKind::Group) {
        if let Some(range) = extent(&p, t.id) {
            groups.push((t.id, range.start, t.name.clone(), t.color));
            pieces.push(Piece { ranges: vec![range], ..whole(t) });
        }
    }
    if tracks.iter().any(|t| freeze::tied(&p, *t)) {
        nova.view.message = s::TRACK_IS_TIED.to_owned();
        return;
    }
    if pieces.is_empty() {
        if flat.is_empty() {
            nova.view.message = s::NOTHING_TO_BOUNCE.to_owned();
        } else {
            nova.history.edit(s::BOUNCE_IN_PLACE, |p| flat.iter().for_each(|t| flatten(p, *t)));
        }
        return;
    }
    let dir = commands::processed_dir(nova, "Bounce");
    let all: Vec<TrackId> = pieces.iter().map(|x| x.track).collect();
    start(nova, s::BOUNCING, dir, scene(&p, &all), pieces, move |nova, made| {
        let mut left = Vec::new();
        write(nova, s::BOUNCE_IN_PLACE, made, |p, files| {
            let (first, rest) = files.split_at(tracks.len());
            freeze_all(p, &tracks, first);
            for t in tracks.iter().chain(&flat) {
                flatten(p, *t);
                left.push(*t);
            }
            for ((id, start, name, color), (_, f, ends)) in groups.into_iter().zip(rest) {
                let name = s::bounced(&name);
                let clip = freeze::rendered(p, f, (start, ends[0]), name.clone(), color);
                left.extend(clip.and_then(|c| freeze::replace_group(p, id, name, c)));
            }
        });
        nova.arrange.selection = Selection::Tracks(left);
    });
}

fn flatten(p: &mut Project, track: TrackId) {
    freeze::flatten(p, track);
    let Some(t) = edit::track_mut(p, track) else { return };
    t.name = s::bounced(&t.name);
    t.name_is_auto = false;
    for c in &mut t.clips {
        let clip = Arc::make_mut(&mut c.clip);
        clip.name = s::bounced(&clip.name);
    }
}

/// The selected clips, or the selected time, on a new track; what they were made from is silent.
fn to_new(nova: &mut Nova) {
    let p = now(nova);
    let mut heard = p.clone();
    let mut pieces: Vec<Piece> = Vec::new();
    // Name and colour of each clip.
    let mut looks: Vec<Vec<(String, u8)>> = Vec::new();
    let selection = nova.arrange.selection.clone();
    let time = match &selection {
        Selection::Range { range, .. } | Selection::Envelope { range, .. } => Some(*range).filter(|r| !r.is_empty()),
        _ => None,
    };
    let picked: Vec<PlacementId> = match &selection {
        Selection::Clips(ids) => ids.clone(),
        Selection::Tracks(_) => p.tracks.iter().flat_map(|t| &t.clips).map(|c| c.id).collect(),
        _ => Vec::new(),
    };
    let ids: Vec<TrackId> = selection.lanes(&p).into_iter().filter(|t| p.track(*t).is_some()).collect();
    for t in outer(&p, &ids).iter().filter_map(|t| p.track(*t)) {
        let group = t.kind == TrackKind::Group;
        let range = if group { extent(&p, t.id).and_then(|r| time.map_or(Some(r), |x| x.intersect(r))) } else { time };
        if let Some(range) = range {
            let inside = with_children(&p, t.id);
            let sounds = |c: &&Placement| c.clip.active && range_of(c).intersect(range).is_some();
            let first = inside.iter().filter_map(|l| p.track(*l)).flat_map(|t| &t.clips).find(sounds);
            if let Some(first) = first {
                pieces.push(Piece {
                    tap: if group { Tap::PostMixer } else { Tap::PostFx },
                    ranges: vec![range],
                    ..whole(t)
                });
                let look = if group { (t.name.clone(), t.color) } else { (first.clip.name.clone(), first.clip.color) };
                looks.push(vec![look]);
            }
        } else if t.kind.has_clips() && time.is_none() {
            let mine = |c: &Placement| picked.contains(&c.id) && c.clip.active;
            if let Some(t) = edit::track_mut(&mut heard, t.id) {
                t.clips.retain(mine);
            }
            let clips: Vec<&Placement> = t.clips.iter().filter(|c| mine(c)).collect();
            if !clips.is_empty() {
                pieces.push(Piece { ranges: clips.iter().map(|c| range_of(c)).collect(), ..whole(t) });
                looks.push(clips.iter().map(|c| (c.clip.name.clone(), c.clip.color)).collect());
            }
        }
    }
    if pieces.is_empty() {
        nova.view.message = s::NOTHING_TO_BOUNCE.to_owned();
        return;
    }
    let dir = commands::processed_dir(nova, "Bounce");
    let all: Vec<TrackId> = pieces.iter().map(|x| x.track).collect();
    start(nova, s::BOUNCING, dir, scene(&heard, &all), pieces.clone(), move |nova, made| {
        let mut new = Vec::new();
        write(nova, s::BOUNCE_TO_NEW, made, |p, files| {
            for ((piece, look), (_, f, ends)) in pieces.iter().zip(looks).zip(files) {
                let parts = piece.ranges.iter().zip(ends).zip(look);
                let clips: Vec<Placement> = parts
                    .filter_map(|((r, end), (name, color))| {
                        // Selected time is taken as it is; clips, with what sounds after them.
                        let end = if time.is_some() { r.end() } else { *end };
                        freeze::rendered(p, f, (r.start, end), s::bounced(&name), color)
                    })
                    .collect();
                for l in with_children(p, piece.track) {
                    silence(p, l, &piece.ranges);
                }
                let mixed = piece.tap == Tap::PostMixer;
                new.extend(freeze::add_bounced(p, piece.track, piece.name.clone(), clips, mixed));
            }
        });
        nova.arrange.selection = Selection::Tracks(new);
    });
}

/// A track, and those in it when it is a group.
fn with_children(p: &Project, track: TrackId) -> Vec<TrackId> {
    let Some(i) = p.track_index(track) else { return Vec::new() };
    p.tracks[i..p.subtree_end(i)].iter().map(|t| t.id).collect()
}

/// Deactivates what a track plays in these ranges.
fn silence(p: &mut Project, track: TrackId, ranges: &[TickRange]) {
    for r in ranges {
        edit::split_range(p, &[track], *r);
        let inside = |c: &&Placement| c.start >= r.start && c.end() <= r.end();
        let ids: Vec<PlacementId> =
            p.track(track).map_or(Vec::new(), |t| t.clips.iter().filter(inside).map(|c| c.id).collect());
        edit::update_clips(p, &ids, |c, _| c.active = false);
    }
}

/// What was copied, played by its tracks as they are now, pasted as audio.
fn paste(nova: &mut Nova) {
    let p = now(nova);
    let Some(copied) = nova.arrange.clipboard.clone() else {
        nova.view.message = s::NOTHING_COPIED.to_owned();
        return;
    };
    let at = nova.view.insert;
    let range = TickRange { start: at, len: copied.len };
    let first = nova.arrange.selection.lanes(&p).first().copied().or(p.tracks.first().map(|t| t.id));
    let to = first.map_or(Vec::new(), |f| edit::from_lane(&p, f));
    let mut heard = p.clone();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut places: Vec<(TrackId, String, u8)> = Vec::new();
    for (i, (lane, from)) in copied.lanes.iter().zip(&copied.from).enumerate() {
        let Some(source) = p.lane(*from).map(|(t, _)| t.id) else { continue };
        let (Some(to), Some(c)) = (to.get(i), lane.first()) else { continue };
        let mut trial = p.clone();
        let fits = |t: &Track| t.kind == TrackKind::Audio && t.frozen.is_none();
        if pieces.iter().any(|x| x.track == source)
            || !(p.lane(*to).is_some_and(|(t, _)| fits(t)) || freeze::become_audio(&mut trial, *to))
        {
            continue;
        }
        edit::clear(&mut heard, source, TickRange { start: Ticks::ZERO, len: Ticks(i64::MAX / 4) });
        for c in lane {
            edit::place(&mut heard, source, Placement { start: c.start + at, ..c.clone() });
        }
        if let (Some(lanes), Some(t)) = (copied.automation.get(i), edit::track_mut(&mut heard, source))
            && !lanes.is_empty()
        {
            automation::paste(t, range, lanes);
        }
        pieces.push(Piece { track: source, tap: Tap::PostFx, ranges: vec![range], name: s::bounced(&c.clip.name) });
        places.push((*to, s::bounced(&c.clip.name), c.clip.color));
    }
    if pieces.is_empty() {
        nova.view.message = s::NOTHING_COPIED.to_owned();
        return;
    }
    let dir = commands::processed_dir(nova, "Bounce");
    let all: Vec<TrackId> = pieces.iter().map(|x| x.track).collect();
    start(nova, s::BOUNCING, dir, scene(&heard, &all), pieces, move |nova, made| {
        let mut written = Vec::new();
        write(nova, s::PASTE_BOUNCED, made, |p, files| {
            for ((to, name, color), (_, f, ends)) in places.into_iter().zip(files) {
                freeze::become_audio(p, to);
                // What still sounds after it goes on over nothing only.
                let after = |l: &Vec<Placement>| {
                    l.iter().filter(|c| c.end() > range.end()).map(|c| c.start.max(range.end())).min()
                };
                let next = p.lane(to).and_then(|l| after(l.1));
                let end = next.map_or(ends[0], |n| ends[0].min(n));
                if let Some(c) = freeze::rendered(p, f, (at, end), name, color) {
                    edit::place(p, to, c);
                    written.push(to);
                }
            }
        });
        nova.arrange.selection = Selection::Range { range, tracks: written };
        nova.view.insert = range.end();
    });
}
