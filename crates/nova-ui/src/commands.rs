//! Commands run from the keymap or menus. Each document change is one undo step.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nova_core::arrangement::{Asset, ClipContent, PlacementId, Track, TrackId, TrackKind};
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_core::{comp, edit};
use nova_engine::audio_data::AudioData;

use crate::app::Nova;
use crate::arrange::{FOLDED_HEIGHT, MAX_TRACK_HEIGHT, MIN_UNFOLDED_HEIGHT, Selection};
use crate::keymap::Action;
use crate::strings as s;

pub fn run(nova: &mut Nova, action: Action) {
    if crate::bounce::run(nova, action)
        || crate::takes::run(nova, action)
        || crate::nav::run(nova, action)
        || crate::automation_lane::run(nova, action, None)
    {
        return;
    }
    let p = nova.project().clone();
    let span = nova.arrange.selection.span(&p);
    let px = nova.arrange.px_per_quarter;
    match action {
        Action::Split => {
            if let Some((range, tracks)) = span {
                nova.history.edit(s::UNDO_SPLIT, |p| {
                    if range.is_empty() {
                        edit::split(p, &tracks, range.start);
                    } else {
                        edit::split_range(p, &tracks, range);
                    }
                });
            } else {
                let tracks: Vec<TrackId> = p.tracks.iter().map(|t| t.id).collect();
                let at = nova.view.insert;
                nova.history.edit(s::UNDO_SPLIT, |p| edit::split(p, &tracks, at));
            }
        }
        Action::Delete => match &nova.arrange.selection {
            Selection::Tracks(ids) => {
                let ids = ids.clone();
                nova.history.edit(s::UNDO_DELETE_TRACK, |p| edit::delete_tracks(p, &ids));
                nova.arrange.selection = Selection::None;
            }
            Selection::Clips(ids) => {
                let ids = ids.clone();
                nova.history.edit(s::UNDO_DELETE, |p| {
                    for id in &ids {
                        if let Some((t, c)) = edit::find(p, *id) {
                            let r = TickRange { start: c.start, len: c.len };
                            edit::delete(p, &[t], r);
                        }
                    }
                });
                nova.arrange.selection = Selection::None;
            }
            _ => {
                if let Some((range, tracks)) = span {
                    nova.history.edit(s::UNDO_DELETE, |p| edit::delete(p, &tracks, range));
                }
            }
        },
        Action::Duplicate if matches!(nova.arrange.selection, Selection::Tracks(_)) => {
            let Selection::Tracks(ids) = nova.arrange.selection.clone() else { return };
            // A copied group brings its tracks along.
            let inside = |t: TrackId| {
                let mut up = p.track(t).and_then(|t| t.parent);
                while let Some(g) = up {
                    if ids.contains(&g) {
                        return true;
                    }
                    up = p.track(g).and_then(|t| t.parent);
                }
                false
            };
            let roots: Vec<TrackId> = ids.iter().filter(|t| !inside(**t)).copied().collect();
            let copies: Vec<TrackId> = crate::plugins::edit_with_states(nova, s::UNDO_DUPLICATE_TRACK, |p| {
                roots.iter().filter_map(|t| edit::duplicate_track(p, *t)).collect()
            });
            if !copies.is_empty() {
                nova.arrange.selection = Selection::Tracks(copies);
            }
        }
        Action::Duplicate => {
            if let Some((range, tracks)) = span.filter(|(r, _)| !r.is_empty()) {
                let was_clips = matches!(nova.arrange.selection, Selection::Clips(_));
                let mut new_range = range;
                nova.history.edit(s::UNDO_DUPLICATE, |p| new_range = edit::duplicate(p, &tracks, range));
                nova.arrange.selection = if was_clips {
                    let p = nova.project();
                    let ids = tracks
                        .iter()
                        .filter_map(|t| p.lane(*t))
                        .flat_map(|(_, clips)| {
                            clips
                                .iter()
                                .filter(|c| c.start >= new_range.start && c.end() <= new_range.end())
                                .map(|c| c.id)
                        })
                        .collect();
                    Selection::Clips(ids)
                } else {
                    Selection::Range { range: new_range, tracks }
                };
                nova.view.insert = new_range.start;
            }
        }
        Action::Copy | Action::Cut if matches!(nova.arrange.selection, Selection::Tracks(_)) => {
            let Selection::Tracks(ids) = nova.arrange.selection.clone() else { return };
            let copied = edit::copy_tracks(&nova.plugins.rack.stamp(&p), &ids);
            if copied.is_empty() {
                return;
            }
            nova.arrange.copied_tracks = copied;
            (nova.arrange.clipboard, nova.automation.copied) = (None, None);
            if action == Action::Cut {
                let ids: Vec<TrackId> = nova.arrange.copied_tracks.iter().map(|t| t.id).collect();
                nova.history.edit(s::UNDO_CUT, |p| edit::delete_tracks(p, &ids));
                nova.arrange.selection = Selection::None;
            }
        }
        Action::Paste if !nova.arrange.copied_tracks.is_empty() => {
            let copied = nova.arrange.copied_tracks.clone();
            let after = nova.arrange.selection.lanes(&p).last().and_then(|l| p.lane(*l)).map(|(t, _)| t.id);
            let new = crate::plugins::edit_with_states(nova, s::UNDO_PASTE, |p| edit::paste_tracks(p, &copied, after));
            nova.arrange.selection = Selection::Tracks(new);
        }
        Action::Copy | Action::Cut => {
            if let Some((range, tracks)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.arrange.clipboard = Some(edit::copy(&p, &tracks, range));
                nova.arrange.copied_tracks.clear();
                nova.automation.copied = None;
                if action == Action::Cut {
                    nova.history.edit(s::UNDO_CUT, |p| edit::delete(p, &tracks, range));
                }
            }
        }
        Action::Paste => {
            if let Some(clip) = nova.arrange.clipboard.clone() {
                let first =
                    span.as_ref().and_then(|(_, t)| t.first().copied()).or_else(|| p.tracks.first().map(|t| t.id));
                if let Some(first) = first {
                    let at = nova.view.insert;
                    let mut written = Vec::new();
                    nova.history.edit(s::UNDO_PASTE, |p| written = edit::paste(p, &clip, first, at));
                    nova.arrange.selection =
                        Selection::Range { range: TickRange { start: at, len: clip.len }, tracks: written };
                    nova.view.insert = at + clip.len;
                }
            }
        }
        Action::CutTime | Action::CopyTime => {
            if let Some((range, _)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.arrange.clipboard = Some(edit::copy_time(&p, range));
                nova.arrange.copied_tracks.clear();
                nova.automation.copied = None;
                if action == Action::CutTime {
                    nova.history.edit(s::UNDO_CUT_TIME, |p| edit::delete_time(p, range));
                }
            }
        }
        Action::PasteTime => {
            if let Some(clip) = nova.arrange.clipboard.clone() {
                let at = nova.view.insert;
                nova.history.edit(s::UNDO_PASTE_TIME, |p| edit::paste_time(p, &clip, at));
            }
        }
        Action::DuplicateTime => {
            if let Some((range, _)) = span.filter(|(r, _)| !r.is_empty()) {
                let clip = edit::copy_time(&p, range);
                nova.history.edit(s::UNDO_DUPLICATE_TIME, |p| edit::paste_time(p, &clip, range.end()));
                let tracks = p.tracks.iter().map(|t| t.id).collect();
                nova.arrange.selection =
                    Selection::Range { range: TickRange { start: range.end(), len: range.len }, tracks };
            }
        }
        Action::DeleteTime => {
            if let Some((range, _)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.history.edit(s::UNDO_DELETE_TIME, |p| edit::delete_time(p, range));
            }
        }
        Action::InsertSilence => {
            if let Some((range, _)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.history.edit(s::UNDO_INSERT_SILENCE, |p| edit::insert_time(p, range.start, range.len));
            }
        }
        Action::Crop => {
            if let Some((range, tracks)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.history.edit(s::UNDO_CROP, |p| edit::crop(p, &tracks, range));
            }
        }
        Action::Deactivate => {
            let ids = clips_in_selection(nova);
            if !ids.is_empty() {
                // All on if any is off, otherwise all off.
                let any_off = ids.iter().any(|id| edit::find(&p, *id).is_some_and(|(_, c)| !c.clip.active));
                nova.history.edit(s::UNDO_DEACTIVATE, |p| edit::update_clips(p, &ids, |c, _| c.active = any_off));
            } else if let Selection::Tracks(ts) = &nova.arrange.selection {
                let ts = ts.clone();
                crate::automation::control(nova, s::UNDO_TRACK_ACTIVATOR, |p| {
                    for t in p.all_tracks_mut().filter(|t| ts.contains(&t.id) && t.kind != TrackKind::Main) {
                        Arc::make_mut(t).active = !t.active;
                    }
                });
            }
        }
        Action::Fade => {
            if let Some((range, tracks)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.history.edit(s::UNDO_FADE, |p| fade_range(p, &tracks, range));
            }
        }
        Action::Reverse => {
            if let Err(e) = reverse(nova) {
                nova.view.message = e;
            }
        }
        Action::Consolidate => {
            if let Err(e) = consolidate(nova) {
                nova.view.message = e;
            }
        }
        Action::SelectAll => {
            let end = p.content_end();
            let tracks = p.tracks.iter().map(|t| t.id).collect();
            nova.arrange.selection = Selection::Range { range: TickRange { start: Ticks::ZERO, len: end }, tracks };
        }
        Action::LoopSelection => {
            if let Some((range, _)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.history.edit(s::UNDO_LOOP, |p| {
                    p.loop_brace = range;
                    p.loop_on = true;
                });
            }
        }
        Action::NewMidiClip => crate::midi_clip::insert(nova),
        Action::NewAudioTrack | Action::NewMidiTrack => {
            let (kind, label) = match action {
                Action::NewMidiTrack => (TrackKind::Midi, s::INSERT_MIDI_TRACK),
                _ => (TrackKind::Audio, s::INSERT_AUDIO_TRACK),
            };
            let after = nova.arrange.selection.tracks(&p).iter().filter_map(|t| p.track_index(*t)).max();
            let mut id = TrackId(0);
            nova.history.edit(label, |p| id = edit::add_track(p, kind, after.map(|i| i + 1)));
            nova.arrange.selection = Selection::Tracks(vec![id]);
        }
        Action::NewReturn => {
            let mut id = None;
            nova.history.edit(s::UNDO_NEW_RETURN, |p| id = edit::add_return(p));
            match id {
                Some(id) => nova.arrange.selection = Selection::Tracks(vec![id]),
                None => nova.view.message = s::TOO_MANY_RETURNS.to_owned(),
            }
        }
        Action::GroupTracks => {
            let ids = nova.arrange.selection.tracks(&p);
            let mut group = None;
            nova.history.edit(s::GROUP_TRACKS, |p| group = edit::group_tracks(p, &ids));
            if let Some(g) = group {
                nova.arrange.selection = Selection::Tracks(vec![g]);
            }
        }
        Action::UngroupTracks => {
            let ids = nova.arrange.selection.tracks(&p);
            let inside = |t: &&Arc<Track>| t.parent.is_some_and(|g| ids.contains(&g));
            let left: Vec<TrackId> = p.tracks.iter().filter(inside).map(|t| t.id).collect();
            if !left.is_empty() {
                nova.history.edit(s::UNGROUP_TRACKS, |p| ids.iter().for_each(|id| edit::ungroup(p, *id)));
                nova.arrange.selection = Selection::Tracks(left);
            }
        }
        Action::Solo | Action::Arm => {
            let ids = nova.arrange.selection.tracks(&p);
            let is_on = |t: &Arc<Track>| if action == Action::Solo { t.mixer.solo } else { t.mixer.arm };
            // All on if any is off, otherwise all off.
            let on = ids.iter().filter_map(|id| p.track(*id)).any(|t| !is_on(t));
            match action {
                Action::Solo => crate::strip::solo(nova, &ids, on, false),
                _ => crate::strip::arm(nova, &ids, on, false),
            }
        }
        Action::Rename => {
            if let Some(t) = nova.arrange.selection.tracks(&p).first().and_then(|id| p.track(*id)) {
                nova.arrange.renaming = Some((t.id, t.name.clone()));
            }
        }
        Action::ZoomToSelection => {
            if let Some((range, _)) = span.filter(|(r, _)| !r.is_empty()) {
                nova.arrange.zoom_to(range);
            }
        }
        Action::ZoomBack => nova.arrange.zoom_back(),
        Action::ZoomIn | Action::ZoomOut => crate::nav::zoom_around_selection(nova, action == Action::ZoomIn),
        Action::FitWidth => {
            let end = p.content_end().max(Ticks::quarters(16));
            nova.arrange.zoom_to(TickRange { start: Ticks::ZERO, len: end });
        }
        Action::FitHeight => {
            let n = p.tracks.len().max(1) as f32;
            let h = (nova.arrange_height() / n).clamp(FOLDED_HEIGHT, MAX_TRACK_HEIGHT);
            nova.arrange.folded.clear();
            for t in &p.tracks {
                nova.arrange.heights.insert(t.id, h.max(MIN_UNFOLDED_HEIGHT));
            }
            nova.arrange.scroll_y = 0.0;
        }
        Action::Unfold => {
            for t in nova.arrange.selection.tracks(&p).iter().filter_map(|t| p.track(*t)) {
                nova.arrange.toggle_open(t);
            }
        }
        Action::UnfoldAll => {
            if nova.arrange.folded.is_empty() {
                nova.arrange.folded = p.tracks.iter().map(|t| t.id).collect();
            } else {
                nova.arrange.folded.clear();
            }
        }
        Action::TrackTaller | Action::TrackShorter => {
            let k = if action == Action::TrackTaller { 1.25 } else { 0.8 };
            for t in nova.arrange.selection.lanes(&p) {
                let (now, least) = match p.track(t) {
                    Some(_) => (nova.arrange.track_height(t), MIN_UNFOLDED_HEIGHT),
                    None => (nova.arrange.take_height(t), FOLDED_HEIGHT),
                };
                let h = (now * k).clamp(least, MAX_TRACK_HEIGHT);
                nova.arrange.folded.remove(&t);
                nova.arrange.heights.insert(t, h);
            }
        }
        Action::GridNarrower => nova.arrange.grid.narrower(),
        Action::GridWider => nova.arrange.grid.wider(),
        Action::GridTriplet => nova.arrange.grid.triplet = !nova.arrange.grid.triplet,
        Action::GridSnap => nova.arrange.grid.snap = !nova.arrange.grid.snap,
        Action::GridFixed => nova.arrange.grid.toggle_mode(px),
        Action::Left | Action::Right | Action::ExtendLeft | Action::ExtendRight => {
            let fwd = matches!(action, Action::Right | Action::ExtendRight);
            let extend = matches!(action, Action::ExtendLeft | Action::ExtendRight);
            let g = nova.arrange.grid;
            match (&nova.arrange.selection, extend) {
                (Selection::Range { range, tracks }, true) => {
                    let moving = if range.start < nova.view.insert { range.start } else { range.end() };
                    let fixed = if moving == range.start { range.end() } else { range.start };
                    let to = g.step_from(&p.meter, px, moving, fwd);
                    nova.arrange.selection =
                        Selection::Range { range: TickRange::new(fixed, to), tracks: tracks.clone() };
                }
                _ => {
                    let to = g.step_from(&p.meter, px, nova.view.insert, fwd);
                    nova.view.insert = to;
                    let tracks = nova.arrange.selection.lanes(&p);
                    nova.arrange.selection =
                        Selection::Range { range: TickRange { start: to, len: Ticks::ZERO }, tracks };
                }
            }
        }
        Action::NextEdge | Action::PrevEdge => {
            let tracks = nova.arrange.selection.lanes(&p);
            if let Some(t) = edit::next_edge(&p, &tracks, nova.view.insert, action == Action::NextEdge) {
                nova.view.insert = t;
                nova.arrange.selection = Selection::Range { range: TickRange { start: t, len: Ticks::ZERO }, tracks };
            }
        }
        Action::Up | Action::Down | Action::ExtendUp | Action::ExtendDown => {
            let up = matches!(action, Action::Up | Action::ExtendUp);
            let cur = nova.arrange.selection.lanes(&p);
            let all = nova.arrange.lane_order(&p);
            let idx: Vec<usize> = cur.iter().filter_map(|t| all.iter().position(|x| x == t)).collect();
            let edge = if up { idx.iter().min() } else { idx.iter().max() };
            let next = match edge {
                Some(&i) if up => i.saturating_sub(1),
                Some(&i) => (i + 1).min(all.len().saturating_sub(1)),
                None => 0,
            };
            if let Some(t) = all.get(next).copied() {
                let range = span.map_or(TickRange { start: nova.view.insert, len: Ticks::ZERO }, |(r, _)| r);
                let mut tracks = if matches!(action, Action::ExtendUp | Action::ExtendDown) { cur } else { Vec::new() };
                if !tracks.contains(&t) {
                    tracks.push(t);
                }
                let order = all.into_iter().filter(|id| tracks.contains(id)).collect();
                nova.arrange.selection = Selection::Range { range, tracks: order };
            }
        }
        _ => {}
    }
}

/// Clip ids touched by the selection.
pub fn clips_in_selection(nova: &Nova) -> Vec<PlacementId> {
    let p = nova.project();
    match &nova.arrange.selection {
        Selection::Clips(v) => v.clone(),
        Selection::Envelope { .. } => Vec::new(),
        sel => match sel.span(p) {
            Some((range, tracks)) => tracks
                .iter()
                .filter_map(|t| p.lane(*t))
                .flat_map(|(_, clips)| {
                    clips
                        .iter()
                        .filter(|c| c.start < range.end().max(range.start + Ticks(1)) && c.end() > range.start)
                        .map(|c| c.id)
                })
                .collect(),
            None => Vec::new(),
        },
    }
}

/// `Ctrl+Alt+F` on a range: a fade-in where the range covers a clip start, a fade-out where it
/// covers a clip end; across the boundary of two neighbours, both (a crossfade).
fn fade_range(p: &mut Project, tracks: &[TrackId], range: TickRange) {
    for &tid in tracks {
        let Some((_, clips)) = p.lane(tid) else { continue };
        let clips = clips.clone();
        for c in &clips {
            if c.start >= range.start && c.start < range.end() && c.end() > range.end() {
                edit::set_fade(p, c.id, true, range.end() - c.start, c.clip.fades.in_curve);
            }
            if c.end() > range.start && c.end() <= range.end() && c.start < range.start {
                edit::set_fade(p, c.id, false, c.end() - range.start, c.clip.fades.out_curve);
            }
        }
    }
}

/// Where files written by Nova go: next to the saved project, else in the cache.
/// Where the files of a project stay until it is saved; they go to its folder then.
pub fn unsaved_dir() -> PathBuf {
    nova_io::decode::data_dir().join("Unsaved")
}

pub fn processed_dir(nova: &Nova, kind: &str) -> PathBuf {
    let base = match &nova.view.file {
        Some(f) => f.parent().map(Path::to_path_buf).unwrap_or_default().join("Samples").join("Processed"),
        None => unsaved_dir().join("Samples").join("Processed"),
    };
    base.join(kind)
}

/// Where takes go: next to the saved project, else where they stay until it is saved.
pub fn recorded_dir(nova: &Nova) -> PathBuf {
    let base = match &nova.view.file {
        Some(f) => f.parent().map(Path::to_path_buf).unwrap_or_default(),
        None => unsaved_dir(),
    };
    base.join("Samples").join("Recorded")
}

fn asset_for(path: &Path, data: &AudioData) -> Asset {
    Asset {
        path: path.to_string_lossy().into_owned(),
        rate: data.rate,
        channels: data.channels.len() as u16,
        frames: data.frames as i64,
    }
}

/// The audio of an asset at its own rate.
fn source_audio(nova: &Nova, asset: nova_core::arrangement::AssetId) -> Result<Arc<AudioData>, String> {
    let a = nova.project().assets.get(&asset).ok_or("missing file")?;
    let lib = nova.media.library();
    if lib.rate == a.rate
        && let Some(d) = lib.files.get(&asset)
    {
        return Ok(d.clone());
    }
    Ok(Arc::new(nova_io::decode::decode(Path::new(&a.path))?))
}

/// `R`: reverses the audio of the selected clips (cut to the selection first). The reversed
/// audio is a new file; the original is untouched.
fn reverse(nova: &mut Nova) -> Result<(), String> {
    let p0 = nova.project().clone();
    let span = nova.arrange.selection.span(&p0);
    let mut p = p0.clone();
    if let (Some((range, tracks)), false) = (&span, matches!(nova.arrange.selection, Selection::Clips(_))) {
        if range.is_empty() {
            return Ok(());
        }
        edit::split_range(&mut p, tracks, *range);
    }
    let ids: Vec<PlacementId> = match &nova.arrange.selection {
        Selection::Clips(v) => v.clone(),
        _ => match &span {
            Some((range, tracks)) => tracks
                .iter()
                .filter_map(|t| p.lane(*t))
                .flat_map(|(_, clips)| {
                    clips.iter().filter(|c| c.start >= range.start && c.end() <= range.end()).map(|c| c.id)
                })
                .collect(),
            None => Vec::new(),
        },
    };
    rewrite_samples(nova, p, &ids, SampleEdit::Reverse)
}

/// What [`edit_samples`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleEdit {
    /// The part the clip plays, backwards.
    Reverse,
    /// The part the clip plays, alone.
    Crop,
}

/// Warp switch of these clips. Their beats are taken to be the song's until they are corrected.
pub fn set_warp(nova: &mut Nova, ids: &[PlacementId], on: bool) {
    let mode = nova.view.import.mode;
    nova.history.edit(s::UNDO_WARP, |p| {
        for id in ids {
            let map = edit::song_map(p, *id).filter(|_| on);
            edit::set_warp(p, *id, map, mode);
        }
    });
}

/// Tempo and bars where a clip starts.
pub fn song_at(p: &Project, at: Ticks) -> nova_engine::auto_warp::Song {
    nova_engine::auto_warp::Song { bpm: p.tempo.bpm_at(at), bar: p.meter.signature_at(at).bar_len().as_quarters() }
}

/// Warps imported clips as the settings say, once their file is analysed.
pub fn warp_imports(nova: &mut Nova) {
    if nova.view.to_warp.is_empty() || nova.history.in_gesture() {
        return;
    }
    let how = nova.view.import;
    let mut later = Vec::new();
    for id in std::mem::take(&mut nova.view.to_warp) {
        let p = nova.project();
        // Undone since: nothing to do.
        let Some((_, c)) = edit::find(p, id) else { continue };
        let Some((aid, _)) = c.clip.audio() else { continue };
        let (Some(asset), song) = (p.assets.get(&aid), song_at(p, c.start)) else { continue };
        let Some(sounds) = nova.media.analysis(aid) else {
            if nova.media.error(aid).is_none() {
                later.push(id);
            }
            continue;
        };
        if let Some(warp) = (nova_engine::auto_warp::File { asset, sounds }).import(song, &how) {
            nova.history.amend(|p| edit::warp_import(p, id, &warp));
        }
    }
    nova.view.to_warp = later;
}

/// Reverses or crops the samples of whole clips (Clip View).
pub fn edit_samples(nova: &mut Nova, ids: &[PlacementId], kind: SampleEdit) -> Result<(), String> {
    let p = nova.project().clone();
    rewrite_samples(nova, p, ids, kind)
}

/// Gives each clip a new file holding the part it plays, then makes `p` the document.
fn rewrite_samples(nova: &mut Nova, mut p: Project, ids: &[PlacementId], kind: SampleEdit) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let (folder, suffix, label) = match kind {
        SampleEdit::Reverse => ("Reverse", " R", s::UNDO_REVERSE),
        SampleEdit::Crop => ("Crop", "", s::UNDO_CROP_SAMPLE),
    };
    let dir = processed_dir(nova, folder);
    let mut written: Vec<(nova_core::arrangement::AssetId, AudioData)> = Vec::new();
    for &id in ids {
        let Some((_, c)) = edit::find(&p, id) else { continue };
        let c = c.clone();
        // Only audio has samples to rewrite.
        let Some((asset, _)) = c.clip.audio() else { continue };
        let src = source_audio(nova, asset)?;
        let region = edit::source_region(&p, &c);
        let clamp = |f: i64| f.clamp(0, src.frames as i64) as usize;
        let (a, b) = (clamp(region.0), clamp(region.1));
        let channels = src
            .channels
            .iter()
            .map(|ch| match kind {
                SampleEdit::Reverse => ch[a..b].iter().rev().copied().collect(),
                SampleEdit::Crop => ch[a..b].to_vec(),
            })
            .collect();
        let new = AudioData { rate: src.rate, frames: b - a, channels };
        let path = nova_io::decode::unused(&dir, &format!("{}{suffix}", c.clip.name));
        nova_io::decode::write_wav(&path, &new)?;
        let aid = edit::add_asset(&mut p, asset_for(&path, &new));
        edit::update_clips(&mut p, &[id], |clip, _| {
            clip.content = ClipContent::Audio { asset: aid, offset: 0 };
            // The new file starts at frame `a` of the old one, or ends there when reversed.
            if let Some(w) = &mut clip.warp {
                *w = match kind {
                    SampleEdit::Crop => w.cropped(a as i64),
                    SampleEdit::Reverse => {
                        let sum = w.start + if w.looped { w.brace.start + w.brace.len } else { w.start + c.len };
                        w.cropped(a as i64).reversed((b - a) as i64, sum)
                    }
                };
                let frame = w.map.frame_at(w.start).round() as i64;
                clip.content = ClipContent::Audio { asset: aid, offset: frame };
            }
            if kind == SampleEdit::Reverse {
                std::mem::swap(&mut clip.fades.fade_in, &mut clip.fades.fade_out);
                std::mem::swap(&mut clip.fades.in_curve, &mut clip.fades.out_curve);
            }
        });
        written.push((aid, new));
    }
    if written.is_empty() {
        return Ok(());
    }
    for (aid, d) in &written {
        nova.media.insert(*aid, d);
    }
    nova.history.edit(label, |doc| *doc = p);
    Ok(())
}

/// Writes sound made by Nova next to the project.
pub fn write_processed(nova: &Nova, folder: &str, name: &str, data: &AudioData) -> Result<Asset, String> {
    let path = nova_io::decode::unused(&processed_dir(nova, folder), name);
    nova_io::decode::write_wav(&path, data)?;
    Ok(asset_for(&path, data))
}

/// Writes a part of a file, in its own frames, to a new one.
pub fn write_part(
    nova: &Nova,
    asset: nova_core::arrangement::AssetId,
    (from, to): (i64, i64),
    kind: SampleEdit,
    name: &str,
) -> Result<(Asset, AudioData), String> {
    let src = source_audio(nova, asset)?;
    let clamp = |f: i64| f.clamp(0, src.frames as i64) as usize;
    let (a, b) = (clamp(from), clamp(to));
    let (folder, suffix) = match kind {
        SampleEdit::Reverse => ("Reverse", " R"),
        SampleEdit::Crop => ("Crop", ""),
    };
    let channel = |ch: &Vec<f32>| match kind {
        SampleEdit::Reverse => ch[a..b].iter().rev().copied().collect(),
        SampleEdit::Crop => ch[a..b].to_vec(),
    };
    let new = AudioData { rate: src.rate, frames: b - a, channels: src.channels.iter().map(channel).collect() };
    Ok((write_processed(nova, folder, &format!("{name}{suffix}"), &new)?, new))
}

/// Plays another file in these clips.
pub fn replace_file(nova: &mut Nova, ids: &[PlacementId], path: &Path) -> Result<(), String> {
    let asset = crate::media::probe_asset(path)?;
    nova.history.edit(s::UNDO_REPLACE_FILE, |p| {
        let aid = edit::add_asset(p, asset);
        for &id in ids {
            edit::replace_asset(p, id, aid);
        }
    });
    Ok(())
}

/// `Ctrl+J`: renders the selection of each track into one new clip, with clip gain and fades
/// but without track effects or mixer.
fn consolidate(nova: &mut Nova) -> Result<(), String> {
    let p0 = nova.project().clone();
    let Some((range, tracks)) = nova.arrange.selection.span(&p0).filter(|(r, _)| !r.is_empty()) else {
        return Ok(());
    };
    let rate = nova.media.library().rate;
    let dir = processed_dir(nova, "Consolidate");
    let mut p = p0.clone();
    let mut new_ids = Vec::new();
    for tid in tracks {
        let Some((track, clips)) = p0.lane(tid) else { continue };
        if track.kind == TrackKind::Midi {
            new_ids.extend(crate::midi_clip::consolidate(&mut p, tid, range));
            continue;
        }
        let Some(first) = clips.iter().find(|c| c.end() > range.start && c.start < range.end()) else { continue };
        let name = first.clip.name.clone();
        let a = p0.tempo.sample_at(range.start, rate);
        let b = p0.tempo.sample_at(range.end(), rate);
        let frames = (b - a).max(0) as usize;
        let opts = nova.render_options();
        let mut heard = p0.clone();
        if let Some(t) = edit::track_mut(&mut heard, track.id) {
            t.audition = Some(tid).filter(|t| *t != track.id);
        }
        let sides =
            nova_engine::offline::render_clips(&heard, track.id, nova.media.library(), opts, range.start, frames);
        let data = AudioData { rate, frames, channels: sides.into() };
        let path = nova_io::decode::unused(&dir, &name);
        nova_io::decode::write_wav(&path, &data)?;
        let aid = edit::add_asset(&mut p, asset_for(&path, &data));
        edit::clear(&mut p, tid, range);
        if let Some(mut pl) = edit::new_audio_placement(&p, tid, aid, range.start, &name) {
            Arc::make_mut(&mut pl.clip).color = first.clip.color;
            new_ids.push(edit::place(&mut p, tid, pl));
        }
        nova.media.insert(aid, &data);
    }
    nova.history.edit(s::UNDO_CONSOLIDATE, |doc| *doc = p);
    nova.arrange.selection = Selection::Clips(new_ids);
    Ok(())
}

/// Imports files at `at`: the first on the lane `first` (a new track when `None`), the next
/// ones below, on new tracks or take lanes when there are no more.
pub fn import_files(nova: &mut Nova, paths: &[PathBuf], first: Option<TrackId>, at: Ticks) {
    let mut assets = Vec::new();
    let mut errors = Vec::new();
    let mut midi = Vec::new();
    for path in paths {
        if crate::files::is_midi(path) {
            midi.push(path);
            continue;
        }
        if !nova_io::decode::is_audio_file(path) {
            errors.push(format!("{}: {}", path.display(), s::NOT_AUDIO));
            continue;
        }
        match crate::media::probe_asset(path) {
            Ok(a) => assets.push((a, path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())),
            Err(e) => errors.push(e),
        }
    }
    if !assets.is_empty() {
        let (mut placed, mut to_warp) = (Vec::new(), Vec::new());
        // Settings that were kept for these files.
        let kept = |a: &Asset| nova_project::load(&crate::load::default_clip(Path::new(&a.path))).ok();
        let saved: std::collections::HashMap<String, Project> =
            assets.iter().filter_map(|(a, _)| Some((a.path.clone(), kept(a)?))).collect();
        nova.history.edit(s::UNDO_IMPORT, |p| {
            // The track whose take lanes are written to.
            let owner = first.and_then(|f| p.lane(f)).map(|(t, _)| t.id).filter(|t| Some(*t) != first);
            let all: Vec<TrackId> = match owner.and_then(|t| p.track(t)) {
                Some(t) => t.lanes.iter().map(|l| l.id).collect(),
                None => p.tracks.iter().map(|t| t.id).collect(),
            };
            let mut below = all.into_iter().skip_while(|t| Some(*t) != first);
            for (asset, name) in assets {
                let there = below.next().filter(|l| p.lane(*l).is_some_and(|(t, _)| t.kind == TrackKind::Audio));
                let new = |p: &mut Project| owner.and_then(|t| comp::insert_lane(p, t));
                let lane = there.or_else(|| new(p)).unwrap_or_else(|| edit::add_track(p, TrackKind::Audio, None));
                let kept = saved.get(&asset.path);
                if let Some(id) = edit::import_audio(p, lane, asset, at, &name) {
                    if let Some(kept) = kept {
                        nova_core::import::as_saved(p, id, kept);
                    } else {
                        to_warp.push(id);
                    }
                    placed.push(id);
                }
            }
        });
        nova.view.to_warp.extend(to_warp);
        nova.arrange.selection = Selection::Clips(placed);
    }
    let first = first.and_then(|f| nova.project().lane(f)).map(|(t, _)| t.id);
    let first = first.and_then(|t| nova.project().track_index(t));
    let midi = midi.into_iter().map(|p| p.to_path_buf()).collect();
    crate::files::import_midi_files(nova, midi, first, at, errors);
}

/// A MIDI track after all the others: a double-click below them.
pub fn add_midi_track_below(nova: &mut Nova) {
    let mut id = TrackId(0);
    nova.history.edit(s::INSERT_MIDI_TRACK, |p| id = edit::add_track(p, TrackKind::Midi, None));
    nova.arrange.selection = Selection::Tracks(vec![id]);
}
