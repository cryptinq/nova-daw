//! What comes from another project: tracks, clips, devices. Presets and saved clips are small
//! projects too.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::arrangement::{
    AssetId, Clip, ClipContent, Device, DeviceId, DeviceKind, Placement, PlacementId, Track, TrackId, TrackKind,
};
use crate::edit::{self, Home};
use crate::groove;
use crate::project::Project;
use crate::rack;
use crate::time::Ticks;

/// The files of another project, as this one knows them.
fn adopt(p: &mut Project, from: &Project) -> BTreeMap<AssetId, AssetId> {
    from.assets.iter().map(|(id, a)| (*id, edit::add_asset(p, a.clone()))).collect()
}

/// The grooves its clips have, as this one knows them.
fn with_groove(p: &mut Project, from: &Project, clip: &mut Clip) {
    clip.groove = clip.groove.and_then(|g| groove::find(from, g)).map(|g| groove::add(p, g));
}

fn with_assets(clip: &mut Clip, new: &BTreeMap<AssetId, AssetId>) {
    let to = |id: &mut AssetId| *id = new.get(id).copied().unwrap_or(*id);
    if let ClipContent::Audio { asset, .. } = &mut clip.content {
        to(asset);
    }
    if let Some(f) = &mut clip.frozen {
        to(&mut f.asset);
    }
}

fn devices_with(devices: &mut [Arc<Device>], new: &BTreeMap<AssetId, AssetId>) {
    rack::each_mut(devices, &|d| d.native().is_some_and(|n| n.sample.is_some()), &mut |d| {
        if let Some(s) = d.native_mut().and_then(|n| n.sample.as_mut()) {
            s.asset = new.get(&s.asset).copied().unwrap_or(s.asset);
        }
    });
}

/// The project with these tracks only, those of the groups among them included; what they took
/// from the others is dropped.
pub fn only(from: &Project, ids: &[TrackId]) -> Project {
    let mut keep: Vec<TrackId> = Vec::new();
    for id in ids {
        if let Some(i) = from.track_index(*id) {
            keep.extend(from.tracks[i..from.subtree_end(i)].iter().map(|t| t.id));
        }
    }
    let mut out = Project { remote: Vec::new(), ..from.clone() };
    let rest: Vec<TrackId> =
        from.tracks.iter().chain(&from.returns).map(|t| t.id).filter(|t| !keep.contains(t)).collect();
    // A group that stays behind lets go of its tracks first.
    for t in out.tracks.iter_mut().filter(|t| t.parent.is_some_and(|g| !keep.contains(&g))) {
        if keep.contains(&t.id) {
            Arc::make_mut(t).parent = None;
        }
    }
    edit::delete_tracks(&mut out, &rest);
    let used = out.used_assets();
    out.assets.retain(|id, _| used.contains(id));
    out
}

/// Adds tracks of another project at `index` (the end when `None`). Returns their ids there.
pub fn tracks(p: &mut Project, from: &Project, ids: &[TrackId], index: Option<usize>) -> Vec<TrackId> {
    let from = only(from, ids);
    let assets = adopt(p, &from);
    let mut new: Vec<Track> = from.tracks.iter().map(|t| (**t).clone()).collect();
    if new.is_empty() {
        return Vec::new();
    }
    edit::renew(p, &mut new);
    let at = index.unwrap_or(p.tracks.len()).min(p.tracks.len());
    let parent = p.tracks.get(at).and_then(|t| t.parent);
    for t in &mut new {
        t.parent = t.parent.or(parent);
        devices_with(&mut t.chain, &assets);
        for c in t.clips.iter_mut().chain(t.lanes.iter_mut().flat_map(|l| &mut l.clips)) {
            if c.clip.audio().is_some() || c.clip.frozen.is_some() {
                with_assets(Arc::make_mut(&mut c.clip), &assets);
            }
            if c.clip.groove.is_some() {
                with_groove(p, &from, Arc::make_mut(&mut c.clip));
            }
        }
        if let Some(f) = &mut t.frozen {
            f.asset = assets.get(&f.asset).copied().unwrap_or(f.asset);
        }
    }
    let ids = new.iter().map(|t| t.id).collect();
    p.tracks.splice(at..at, new.into_iter().map(Arc::new));
    ids
}

/// Puts a clip of another project on a lane.
pub fn clip(p: &mut Project, from: &Project, id: PlacementId, lane: TrackId, at: Ticks) -> Option<PlacementId> {
    let mut c = edit::find(from, id)?.1.clone();
    let assets = adopt(p, &only_assets(from, &c));
    with_assets(Arc::make_mut(&mut c.clip), &assets);
    (c.id, c.start) = (PlacementId(0), at);
    let own = p.track(lane).or_else(|| p.lane(lane).map(|l| l.0))?;
    if !own.kind.holds(&c.clip) || own.frozen.is_some() {
        return None;
    }
    let clip = Arc::make_mut(&mut c.clip);
    clip.frozen = None;
    with_groove(p, from, clip);
    // It cannot modulate devices that are not there.
    clip.envelopes.all.retain(|k, _| k.target().is_none_or(|t| t.device().is_none()));
    clip.envelopes.all.retain(|k, _| !matches!(k.target(), Some(crate::automation::ParamId::Send(_))));
    let id = edit::place(p, lane, c);
    edit::find(p, id).map(|_| id)
}

fn only_assets(from: &Project, c: &Placement) -> Project {
    let used = c.clip.audio().map(|a| a.0);
    let assets = from.assets.iter().filter(|(id, _)| Some(**id) == used).map(|(id, a)| (*id, a.clone())).collect();
    Project { assets, ..Project::default() }
}

/// Gives a new clip what was kept for its file ("Save Default Clip").
pub fn as_saved(p: &mut Project, id: PlacementId, saved: &Project) {
    let Some(kept) = saved.tracks.first().and_then(|t| t.clips.first()) else { return };
    let Some((lane, new)) = edit::find(p, id).map(|(t, c)| (t, c.clone())) else { return };
    let (Some((asset, _)), Some(_)) = (new.clip.audio(), kept.clip.audio()) else { return };
    let next = p.lane(lane).and_then(|(_, all)| all.iter().map(|o| o.start).filter(|s| *s > new.start).min());
    let mut c = Placement { id, start: new.start, ..kept.clone() };
    let clip = Arc::make_mut(&mut c.clip);
    if let ClipContent::Audio { asset: a, .. } = &mut clip.content {
        *a = asset;
    }
    with_groove(p, saved, clip);
    if let Some(next) = next {
        c.len = c.len.min(next - c.start);
    }
    edit::place(p, lane, c);
}

/// The devices of a preset, with the files they play added to the project.
pub fn devices(p: &mut Project, preset: &Project) -> Vec<Arc<Device>> {
    let assets = adopt(p, preset);
    let mut all = preset.tracks.first().map_or(Vec::new(), |t| t.chain.clone());
    devices_with(&mut all, &assets);
    all
}

/// A device as a project of its own.
pub fn preset(p: &Project, id: DeviceId) -> Option<Project> {
    let d = edit::find_device(p, id)?.1.clone();
    let mut out = Project::default();
    let t = edit::add_track(&mut out, TrackKind::Midi, None);
    let samples =
        rack::items(std::slice::from_ref(&d)).into_iter().filter_map(|i| i.device()?.native()?.sample.clone());
    for s in samples.collect::<Vec<_>>() {
        if let Some(a) = p.assets.get(&s.asset) {
            out.assets.insert(s.asset, a.clone());
        }
    }
    let mut chain = [d];
    rack::each_mut(&mut chain, &|d| d.sidechain.is_some(), &mut |d| d.sidechain = None);
    edit::track_mut(&mut out, t)?.chain.extend(chain);
    out.next_id = p.next_id;
    Some(out)
}

/// A clip as a project of its own, at the start of the song.
pub fn saved_clip(p: &Project, id: PlacementId) -> Option<Project> {
    let c = edit::find(p, id)?.1;
    let mut out = Project { tempo: crate::time::TempoMap::constant(p.tempo.bpm_at(c.start)), ..Project::default() };
    out.assets = only_assets(p, c).assets;
    out.next_id = p.next_id;
    let kind = if c.clip.midi().is_some() { TrackKind::Midi } else { TrackKind::Audio };
    let t = edit::add_track(&mut out, kind, None);
    let mut c = c.clone();
    (c.id, c.start) = (PlacementId(0), Ticks::ZERO);
    let clip = Arc::make_mut(&mut c.clip);
    clip.frozen = None;
    with_groove(&mut out, p, clip);
    edit::place(&mut out, t, c);
    Some(out)
}

/// Puts what a preset has in the place of a device. The same device keeps its automation: only
/// its settings change. Returns the device that is there now.
pub fn swap(p: &mut Project, id: DeviceId, new: &[Arc<Device>]) -> Option<DeviceId> {
    let (home, at) = edit::home_of(p, id)?;
    if edit::frozen(p, id) {
        return None;
    }
    if let [one] = new
        && let Some(old) = edit::device_mut(p, id)
    {
        let same = match (&old.kind, &one.kind) {
            (DeviceKind::Native(a), DeviceKind::Native(b)) => a.model == b.model,
            (DeviceKind::Plugin(a), DeviceKind::Plugin(b)) => a.id == b.id,
            _ => false,
        };
        if same {
            old.kind = one.kind.clone();
            return Some(id);
        }
    }
    let role = edit::find_device(p, id)?.1.kind.role();
    let before = p.clone();
    let fits = |h: Home| new.iter().all(|d| edit::accepts(p, h, d.kind.role()) && d.kind.role() == role);
    if !fits(home) {
        return None;
    }
    edit::delete_devices(p, &[id]);
    let placed = edit::paste_devices(p, new, home, at);
    if placed.is_empty() {
        *p = before;
    }
    placed.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::Asset;
    use crate::automation::{Envelope, ParamId, Point};
    use crate::mixer::{Input, Tap};
    use crate::native::{Model, Native, Sample};
    use crate::rack::{Rack, RackKind};

    fn asset(path: &str) -> Asset {
        Asset { path: path.into(), rate: 48_000, channels: 1, frames: 96_000 }
    }

    fn native(m: Model) -> DeviceKind {
        DeviceKind::Native(Box::new(Native::new(m)))
    }

    /// A group with an audio track, which listens to a MIDI track that has a sampler in a rack.
    fn song() -> (Project, [TrackId; 3], DeviceId) {
        let mut p = Project::default();
        let a = edit::add_track(&mut p, TrackKind::Audio, None);
        let clip = edit::import_audio(&mut p, a, asset("/a.wav"), Ticks::quarters(1), "a").unwrap();
        let m = edit::add_track(&mut p, TrackKind::Midi, None);
        let sound = edit::add_asset(&mut p, asset("/s.wav"));
        let r = edit::insert_device(&mut p, m, 0, DeviceKind::Rack(Box::new(Rack::new(RackKind::Instrument)))).unwrap();
        let c = crate::rack_edit::add_chain(&mut p, r, false).unwrap();
        let s = edit::insert_device(&mut p, Home::Chain(c), 0, native(Model::Sampler)).unwrap();
        edit::device_mut(&mut p, s).unwrap().native_mut().unwrap().sample = Some(Sample::new(sound, 96_000));
        let g = edit::group_tracks(&mut p, &[a]).unwrap();
        let back = edit::add_return(&mut p).unwrap();
        let t = edit::track_mut(&mut p, a).unwrap();
        t.mixer.sends.insert(back, -6.0);
        t.routing.input = Input::Track { track: m, tap: Tap::PostFx };
        assert!(edit::find(&p, clip).is_some());
        (p, [g, a, m], r)
    }

    #[test]
    fn tracks_come_with_their_files_and_not_their_ties() {
        let (from, [g, _, m], _) = song();
        let mut p = Project::default();
        let own = edit::add_track(&mut p, TrackKind::Audio, None);
        edit::import_audio(&mut p, own, asset("/own.wav"), Ticks::ZERO, "own").unwrap();
        let before = p.clone();
        let new = tracks(&mut p, &from, &[g], Some(0));
        assert_eq!(new.len(), 2);
        assert_eq!(p.tracks[2].id, own);
        assert_eq!(p.tracks[1].parent, Some(new[0]));
        assert_eq!((p.tracks[1].mixer.sends.len(), p.tracks[1].routing.input), (0, Input::None));
        let file = p.tracks[1].clips[0].clip.audio().unwrap().0;
        assert_eq!(p.assets[&file].path, "/a.wav");
        assert_eq!(p.assets.len(), 2, "only what is needed");
        assert!(edit::lanes_are_valid(&p));
        // Together, they stay tied; the sound of the sampler is found.
        let mut p = before;
        let new = tracks(&mut p, &from, &[g, m], None);
        assert_eq!(new.len(), 3);
        assert_eq!(p.track(new[1]).unwrap().routing.input, Input::Track { track: new[2], tap: Tap::PostFx });
        let sound = p.track(new[2]).unwrap().devices().iter().find_map(|d| d.native()?.sample.clone()).unwrap();
        assert_eq!(p.assets[&sound.asset].path, "/s.wav");
        let mut ids: Vec<u64> = p.all_tracks().map(|t| t.id.0).collect();
        ids.extend(p.all_tracks().flat_map(|t| rack::items(&t.chain)).map(|i| i.id().0));
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 5 + 3);
    }

    #[test]
    fn a_preset_takes_the_place_of_a_device() {
        let (from, [_, _, m], r) = song();
        let saved = preset(&from, r).unwrap();
        assert_eq!(saved.assets.len(), 1);
        let (mut p, id) = (Project::default(), |p: &Project, k: usize| p.tracks[0].chain[k].id);
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        edit::insert_device(&mut p, t, 0, native(Model::Synth)).unwrap();
        edit::insert_device(&mut p, t, 1, native(Model::Reverb)).unwrap();
        let new = devices(&mut p, &saved);
        let old = id(&p, 0);
        let there = swap(&mut p, old, &new).unwrap();
        assert_eq!((there, p.tracks[0].chain.len()), (id(&p, 0), 2));
        assert!(p.tracks[0].chain[0].rack().is_some() && !from.track(m).unwrap().chain.is_empty());
        // An effect does not take the place of an instrument.
        let reverb = [Arc::new(Device { id: DeviceId(1), on: true, kind: native(Model::Reverb), sidechain: None })];
        assert!(swap(&mut p, there, &reverb).is_none());
        // The same device keeps its automation.
        let old = id(&p, 1);
        let line = Envelope::new(vec![Point::new(Ticks::ZERO, 0.5)], false);
        crate::automation::set_envelope(&mut p, t, ParamId::Device(old, 0), line);
        let mut set = Native::new(Model::Reverb);
        set.set(0, 9.0);
        let kind = DeviceKind::Native(Box::new(set));
        let set = [Arc::new(Device { id: DeviceId(1), on: true, kind, sidechain: None })];
        assert_eq!(swap(&mut p, old, &set), Some(old));
        assert_eq!(p.tracks[0].automation.len(), 1);
        assert_eq!(p.tracks[0].chain[1].kind, set[0].kind);
    }

    #[test]
    fn a_clip_is_kept_and_placed() {
        let (from, [_, a, m], _) = song();
        let id = from.track(a).unwrap().clips[0].id;
        let kept = saved_clip(&from, id).unwrap();
        let one = kept.tracks[0].clips[0].id;
        let mut p = from.clone();
        let there = clip(&mut p, &kept, one, a, Ticks::quarters(40)).unwrap();
        assert_eq!(p.assets.len(), from.assets.len());
        let (new, old) = (edit::find(&p, there).unwrap().1, edit::find(&p, id).unwrap().1);
        assert_eq!((new.start, new.len, &new.clip), (Ticks::quarters(40), old.len, &old.clip));
        assert!(clip(&mut p, &kept, one, m, Ticks::ZERO).is_none());
    }
}
