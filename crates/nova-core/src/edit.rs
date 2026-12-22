//! Arrangement editing (`docs/spec/03-arrangement.md`). Every function keeps the lane rule:
//! placements sorted by start, positive length, no overlap. A clip dropped on another replaces
//! the part it covers.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::arrangement::{
    Asset, AssetId, COLORS, Clip, ClipContent, Device, DeviceId, DeviceKind, Fades, Pitch, Placement, PlacementId,
    SideChain, Track, TrackId, TrackKind,
};
use crate::automation::{self, ParamId};
use crate::clip_envelope::ClipParam;
use crate::freeze;
use crate::mixer::{Input, MAX_RETURNS, MidiSource, MidiTarget, Output, Tap, clean_references, try_edit};
use crate::native::Role;
use crate::notes::{Midi, Window};
use crate::project::{Locator, Project, TickRange};
use crate::rack::{self, Chain, Item};
use crate::time::{Meter, PPQ, Signature, SignatureChange, Ticks};
use crate::warp::{Warp, WarpMap, WarpMarker, WarpMode};

/// Source frames played between `a` and `b` by an unwarped clip of `asset`, `speed` times as
/// fast as the file.
pub fn source_frames(p: &Project, asset: AssetId, speed: f64, a: Ticks, b: Ticks) -> i64 {
    let rate = p.assets.get(&asset).map_or(48_000, |x| x.rate);
    let n = p.tempo.sample_at(b, rate) - p.tempo.sample_at(a, rate);
    if speed == 1.0 { n } else { (n as f64 * speed).round() as i64 }
}

/// Last position an unwarped audio placement starting at `start` with `offset` can reach.
pub fn audio_end_limit(p: &Project, asset: AssetId, speed: f64, start: Ticks, offset: i64) -> Ticks {
    let Some(a) = p.assets.get(&asset) else { return start };
    let secs = p.tempo.seconds_at(start) + (a.frames - offset) as f64 / speed / a.rate as f64;
    // Rounded down so the clip never reads past the file.
    let t = p.tempo.ticks_at_seconds(secs);
    if source_frames(p, asset, speed, start, t) > a.frames - offset { t - Ticks(1) } else { t }
}

fn clamp_fades(f: Fades, len: Ticks) -> Fades {
    let fade_in = f.fade_in.min(len).max(Ticks::ZERO);
    let fade_out = f.fade_out.min(len - fade_in).max(Ticks::ZERO);
    Fades { fade_in, fade_out, ..f }
}

/// Frame of the file that an audio clip plays at `t` (beyond its edges too).
pub fn frame_at(p: &Project, c: &Placement, t: Ticks) -> f64 {
    let Some((asset, offset)) = c.clip.audio() else { return 0.0 };
    match &c.clip.warp {
        Some(w) => w.map.frame_at(w.window().at(t - c.start)),
        None => (offset + source_frames(p, asset, c.clip.speed(), c.start, t)) as f64,
    }
}

/// Position where an audio clip plays, or would play, a frame of its file; the first time when
/// it loops.
pub fn tick_of_frame(p: &Project, c: &Placement, frame: f64) -> Ticks {
    let Some((asset, offset)) = c.clip.audio() else { return c.start };
    match &c.clip.warp {
        Some(w) => c.start - w.start + w.map.time_at(frame),
        None => {
            let rate = p.assets.get(&asset).map_or(48_000, |a| a.rate);
            p.tempo
                .ticks_at_seconds(p.tempo.seconds_at(c.start) + (frame - offset as f64) / c.clip.speed() / rate as f64)
        }
    }
}

/// The placement with its start moved to `t`; the content stays where it was in time.
pub fn trim_start(p: &Project, pl: &Placement, t: Ticks) -> Placement {
    let mut clip = (*pl.clip).clone();
    match &mut clip.content {
        ClipContent::Audio { offset, .. } => *offset = frame_at(p, pl, t).round() as i64,
        ClipContent::Midi(m) => m.window = m.window.moved(t - pl.start),
    }
    let mut by = t - pl.start;
    if let Some(w) = &mut clip.warp {
        let start = w.window().at(by);
        by = start - w.start;
        w.start = start;
    }
    clip.envelopes.advance(by, t - pl.start);
    if let Some(f) = &mut clip.frozen {
        f.at = f.at + (t - pl.start);
    }
    let len = pl.end() - t;
    clip.fades = clamp_fades(clip.fades, len);
    Placement { id: pl.id, start: t, len, clip: Arc::new(clip) }
}

/// The placement with its end moved to `t`.
pub fn trim_end(pl: &Placement, t: Ticks) -> Placement {
    let len = t - pl.start;
    let mut out = pl.clone();
    out.len = len;
    if pl.clip.fades != clamp_fades(pl.clip.fades, len) {
        Arc::make_mut(&mut out.clip).fades = clamp_fades(pl.clip.fades, len);
    }
    out
}

pub fn track_mut(p: &mut Project, id: TrackId) -> Option<&mut Track> {
    p.all_tracks_mut().find(|t| t.id == id).map(Arc::make_mut)
}

/// Clips of the main lane of a track or of a take lane.
pub fn clips_mut(p: &mut Project, lane: TrackId) -> Option<&mut Vec<Placement>> {
    let t = p.tracks.iter_mut().find(|t| t.lane(lane).is_some())?;
    Arc::make_mut(t).all_lanes_mut().find(|l| l.0 == lane).map(|l| l.1)
}

/// Removes everything in `range` from a lane, cutting the clips at its edges.
pub fn clear(p: &mut Project, track: TrackId, range: TickRange) {
    if range.is_empty() {
        return;
    }
    let Some((_, clips)) = p.lane(track) else { return };
    if !clips.iter().any(|c| c.start < range.end() && c.end() > range.start) {
        return;
    }
    let old = clips.clone();
    let mut out = Vec::with_capacity(old.len() + 1);
    for c in &old {
        if c.end() <= range.start || c.start >= range.end() {
            out.push(c.clone());
            continue;
        }
        if c.start < range.start {
            out.push(trim_end(c, range.start));
        }
        if c.end() > range.end() {
            let mut right = trim_start(p, c, range.end());
            if c.start < range.start {
                right.id = PlacementId(p.alloc_id());
            }
            out.push(right);
        }
    }
    if let Some(clips) = clips_mut(p, track) {
        *clips = out;
    }
}

/// Puts a clip on a lane, replacing what it covers. Returns its id. A track only
/// holds clips of its kind.
pub fn place(p: &mut Project, track: TrackId, mut pl: Placement) -> PlacementId {
    let id = pl.id;
    let Some(settled) = freeze::settle(p, track, pl).filter(|c| c.len > Ticks::ZERO) else { return id };
    pl = settled;
    clear(p, track, TickRange { start: pl.start, len: pl.len });
    if pl.id.0 == 0 {
        pl.id = PlacementId(p.alloc_id());
    }
    let id = pl.id;
    if let Some(clips) = clips_mut(p, track) {
        let at = clips.partition_point(|c| c.start < pl.start);
        clips.insert(at, pl);
    }
    id
}

/// Registers a file, or returns the id it already has.
pub fn add_asset(p: &mut Project, asset: Asset) -> AssetId {
    if let Some((id, _)) = p.assets.iter().find(|(_, a)| a.path == asset.path) {
        return *id;
    }
    let id = AssetId(p.alloc_id());
    p.assets.insert(id, asset);
    id
}

/// Adds an audio or MIDI track at `index` (the end when `None`).
pub fn add_track(p: &mut Project, kind: TrackKind, index: Option<usize>) -> TrackId {
    let id = TrackId(p.alloc_id());
    let n = p.tracks.len();
    let color = ((n as u64 * 7) % COLORS as u64) as u8;
    let name = format!("{} {}", n + 1, if kind == TrackKind::Midi { "MIDI" } else { "Audio" });
    let at = index.unwrap_or(n).min(n);
    let mut t = Track::new(id, kind, name, color);
    // Between two tracks of a group, the new one joins it.
    t.parent = p.tracks.get(at).and_then(|t| t.parent);
    p.tracks.insert(at, Arc::new(t));
    id
}

/// Adds a return track, sends to it silent. `None` when there are twelve already.
pub fn add_return(p: &mut Project) -> Option<TrackId> {
    let n = p.returns.len();
    if n >= MAX_RETURNS {
        return None;
    }
    let id = TrackId(p.alloc_id());
    let color = (12 + n as u64 * 5) % COLORS as u64;
    let t = Track::new(id, TrackKind::Return, "Return".into(), color as u8);
    p.returns.push(Arc::new(t));
    Some(id)
}

/// Copies a track (with new ids) right below it, a group with all it contains. Returns the
/// copy's id.
pub fn duplicate_track(p: &mut Project, id: TrackId) -> Option<TrackId> {
    let i = p.track_index(id)?;
    let end = p.subtree_end(i);
    let mut copies: Vec<Track> = p.tracks[i..end].iter().map(|t| (**t).clone()).collect();
    renew(p, &mut copies);
    let new = copies[0].id;
    p.tracks.splice(end..end, copies.into_iter().map(Arc::new));
    Some(new)
}

/// These tracks, those of the groups among them included, for [`paste_tracks`].
pub fn copy_tracks(p: &Project, ids: &[TrackId]) -> Vec<Track> {
    let mut out: Vec<Track> = Vec::new();
    for (i, t) in p.tracks.iter().enumerate() {
        if ids.contains(&t.id) && !out.iter().any(|o| o.id == t.id) {
            out.extend(p.tracks[i..p.subtree_end(i)].iter().map(|t| (**t).clone()));
        }
    }
    out
}

/// Puts copied tracks after `after`, in the same group, or at the end. Returns those that are not
/// in a copied group.
pub fn paste_tracks(p: &mut Project, copied: &[Track], after: Option<TrackId>) -> Vec<TrackId> {
    let near = after.and_then(|a| p.track_index(a));
    let parent = near.and_then(|i| p.tracks[i].parent);
    let at = near.map_or(p.tracks.len(), |i| p.subtree_end(i));
    let mut new = copied.to_vec();
    for t in &mut new {
        if !t.parent.is_some_and(|g| copied.iter().any(|c| c.id == g)) {
            t.parent = parent;
        }
    }
    renew(p, &mut new);
    let roots = new.iter().filter(|t| t.parent == parent).map(|t| t.id).collect();
    p.tracks.splice(at..at, new.into_iter().map(Arc::new));
    roots
}

/// Gives copied tracks, and all they have, ids of their own.
pub(crate) fn renew(p: &mut Project, copies: &mut [Track]) {
    let ids: Vec<(TrackId, TrackId)> = copies.iter().map(|t| (t.id, TrackId(p.alloc_id()))).collect();
    let renamed = |id: TrackId| ids.iter().find(|(old, _)| *old == id).map_or(id, |(_, new)| *new);
    let mut devices = BTreeMap::new();
    for t in copies.iter_mut() {
        t.id = renamed(t.id);
        t.parent = t.parent.map(renamed);
        t.mixer.solo = false;
        t.mixer.arm = false;
        t.link = None;
        for l in &mut t.lanes {
            let new = TrackId(p.alloc_id());
            if t.audition == Some(l.id) {
                t.audition = Some(new);
            }
            l.id = new;
        }
        for c in t.all_lanes_mut().flat_map(|l| l.1) {
            c.id = PlacementId(p.alloc_id());
        }
        // Routes between copied tracks stay between the copies.
        if let Input::Track { track, .. } = &mut t.routing.input {
            *track = renamed(*track);
        }
        if let Output::Track(o) = &mut t.routing.output {
            *o = renamed(*o);
        }
        if let MidiSource::Track(o) = &mut t.midi.input {
            *o = renamed(*o);
        }
        if let MidiTarget::Track(o) | MidiTarget::Device { track: o, .. } = &mut t.midi.output {
            *o = renamed(*o);
        }
        for d in &mut t.chain {
            *d = Arc::new(rack::copy(d, &mut || p.alloc_id(), &mut devices));
        }
        rack::each_mut(&mut t.chain, &|d| d.sidechain.is_some(), &mut |d| {
            d.sidechain.iter_mut().for_each(|s| s.track = renamed(s.track));
        });
    }
    for t in copies.iter_mut() {
        let new = |d: DeviceId| devices.get(&d).copied().unwrap_or(d);
        if let Input::Track { tap: Tap::Aux { device, .. }, .. } = &mut t.routing.input {
            *device = new(*device);
        }
        rack::each_mut(&mut t.chain, &|d| d.sidechain.is_some(), &mut |d| {
            if let Some(SideChain { tap: Tap::Aux { device, .. }, .. }) = &mut d.sidechain {
                *device = new(*device);
            }
        });
        if let MidiTarget::Device { device, .. } = &mut t.midi.output {
            *device = new(*device);
        }
        let rename = |id: ParamId| id.renamed(&devices);
        t.automation = std::mem::take(&mut t.automation).into_iter().map(|(k, e)| (rename(k), e)).collect();
        t.suspended = std::mem::take(&mut t.suspended).into_iter().map(rename).collect();
        for c in t
            .clips
            .iter_mut()
            .chain(t.lanes.iter_mut().flat_map(|l| &mut l.clips))
            .filter(|c| c.clip.envelopes.all.keys().any(|k| k.target().is_some()))
        {
            let clip = Arc::make_mut(&mut c.clip);
            let all = std::mem::take(&mut clip.envelopes.all).into_iter();
            let to = |k: ClipParam| k.target().map_or(k, |id| ClipParam::Track(rename(id)));
            clip.envelopes.all = all.map(|(k, e)| (to(k), e)).collect();
        }
    }
}

/// Where devices are: on a track, or in a chain of a rack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Home {
    Track(TrackId),
    Chain(DeviceId),
}

impl From<TrackId> for Home {
    fn from(t: TrackId) -> Home {
        Home::Track(t)
    }
}

/// A device and its track.
pub fn find_device(p: &Project, id: DeviceId) -> Option<(TrackId, &Arc<Device>)> {
    p.all_tracks().find_map(|t| Some((t.id, t.item(id)?.device()?)))
}

/// The track that a device or a chain is on.
pub fn track_of(p: &Project, id: DeviceId) -> Option<TrackId> {
    p.all_tracks().find(|t| t.item(id).is_some()).map(|t| t.id)
}

pub fn device_mut(p: &mut Project, id: DeviceId) -> Option<&mut Device> {
    let t = track_of(p, id)?;
    rack::device_mut(&mut track_mut(p, t)?.chain, id)
}

pub fn chain_mut(p: &mut Project, id: DeviceId) -> Option<&mut Chain> {
    let t = track_of(p, id)?;
    rack::chain_mut(&mut track_mut(p, t)?.chain, id)
}

/// Where a device is, and its place there.
pub fn home_of(p: &Project, id: DeviceId) -> Option<(Home, usize)> {
    let place = |l: &[Arc<Device>]| l.iter().position(|d| d.id == id);
    p.all_tracks().find_map(|t| {
        if let Some(i) = place(&t.chain) {
            return Some((Home::Track(t.id), i));
        }
        rack::items(&t.chain).into_iter().find_map(|i| match i {
            Item::Chain(c) => Some((Home::Chain(c.id), place(&c.devices)?)),
            Item::Device(_) => None,
        })
    })
}

pub fn devices_at(p: &Project, home: Home) -> Option<&Vec<Arc<Device>>> {
    match home {
        Home::Track(t) => Some(&p.track(t)?.chain),
        Home::Chain(c) => p.all_tracks().find_map(|t| match t.item(c)? {
            Item::Chain(c) => Some(&c.devices),
            Item::Device(_) => None,
        }),
    }
}

pub(crate) fn devices_at_mut(p: &mut Project, home: Home) -> Option<&mut Vec<Arc<Device>>> {
    match home {
        Home::Track(t) => Some(&mut track_mut(p, t)?.chain),
        Home::Chain(c) => Some(&mut chain_mut(p, c)?.devices),
    }
}

/// The rack that a chain is in.
pub fn rack_of(p: &Project, chain: DeviceId) -> Option<&Arc<Device>> {
    let holds = |d: &&&Arc<Device>| d.rack().is_some_and(|r| r.chain(chain).is_some());
    p.all_tracks().find_map(|t| t.devices().iter().find(holds).copied())
}

/// Whether a device, or a chain, is on a frozen track: it does not change.
pub fn frozen(p: &Project, id: DeviceId) -> bool {
    track_of(p, id).and_then(|t| p.track(t)).is_some_and(|t| t.frozen.is_some())
}

/// Whether a device can sit somewhere. Instruments and MIDI effects need notes. The devices of
/// a frozen track do not change.
pub fn accepts(p: &Project, home: Home, role: Role) -> bool {
    let locked = match home {
        Home::Track(t) => p.track(t).is_some_and(|t| t.frozen.is_some()),
        Home::Chain(c) => frozen(p, c),
    };
    if locked {
        return false;
    }
    match home {
        Home::Track(t) => p.track(t).is_some_and(|t| t.kind == TrackKind::Midi || role == Role::Audio),
        Home::Chain(c) => rack_of(p, c).and_then(|d| d.rack()).is_some_and(|r| {
            let back = r.returns.iter().any(|x| x.id == c);
            if back { role == Role::Audio } else { r.kind.takes(role) }
        }),
    }
}

/// MIDI effects come first, then one instrument, then audio effects: `new` ones replace the
/// instrument that was there.
fn arrange(chain: &mut Vec<Arc<Device>>, new: &[DeviceId]) {
    let instrument = |d: &Arc<Device>| d.kind.is_instrument();
    let keep =
        chain.iter().rev().find(|d| instrument(d) && new.contains(&d.id)).or(chain.iter().find(|d| instrument(d)));
    if let Some(keep) = keep.map(|d| d.id) {
        chain.retain(|d| d.id == keep || !instrument(d));
    }
    chain.sort_by_key(|d| d.kind.role());
}

/// After a change: places, names and routes.
fn arranged(p: &mut Project, home: Home, new: &[DeviceId]) {
    if let Some(chain) = devices_at_mut(p, home) {
        arrange(chain, new);
    }
    follow_devices(p);
}

/// Puts a new device at `index` of a chain. `None` when it is refused there.
pub fn insert_device(p: &mut Project, home: impl Into<Home>, index: usize, kind: DeviceKind) -> Option<DeviceId> {
    let home = home.into();
    devices_at(p, home)?;
    if !accepts(p, home, kind.role()) {
        return None;
    }
    let id = DeviceId(p.alloc_id());
    let chain = devices_at_mut(p, home)?;
    chain.insert(index.min(chain.len()), Arc::new(Device { id, on: true, kind, sidechain: None }));
    // What listened to a replaced instrument.
    arranged(p, home, &[id]);
    Some(id)
}

/// Those of `ids` that are not inside another of them, in the order of the song.
fn whole_devices(p: &Project, ids: &[DeviceId]) -> Vec<Arc<Device>> {
    let all: Vec<&Arc<Device>> = p.all_tracks().flat_map(|t| t.devices()).filter(|d| ids.contains(&d.id)).collect();
    let inside = |d: &Device| all.iter().any(|o| o.rack().is_some_and(|r| r.holds(d.id)));
    all.iter().filter(|d| !inside(d)).map(|d| Arc::clone(d)).collect()
}

fn remove(p: &mut Project, ids: &[DeviceId]) {
    let homes: Vec<Home> = ids.iter().filter_map(|id| Some(home_of(p, *id)?.0)).collect();
    for h in homes {
        if let Some(l) = devices_at_mut(p, h) {
            l.retain(|d| !ids.contains(&d.id));
        }
    }
}

/// Moves devices, or copies them, in front of `index` of a chain. Returns their ids there;
/// empty when one of them is refused, would go inside itself, or a side-chain would loop.
pub fn place_devices(
    p: &mut Project,
    ids: &[DeviceId],
    home: impl Into<Home>,
    index: usize,
    copy: bool,
) -> Vec<DeviceId> {
    let home = home.into();
    let found = whole_devices(p, ids);
    let itself = |d: &Arc<Device>| matches!(home, Home::Chain(c) if d.rack().is_some_and(|r| r.holds(c)));
    if found.is_empty()
        || !copy && found.iter().any(|d| frozen(p, d.id))
        || found.iter().any(|d| !accepts(p, home, d.kind.role()) || itself(d) && !copy)
    {
        return Vec::new();
    }
    let Some(to) = devices_at(p, home) else { return Vec::new() };
    let before = to.iter().take(index).filter(|d| copy || !ids.contains(&d.id)).count();
    let mut placed = Vec::new();
    let done = crate::mixer::try_edit(p, |p| {
        let mut new = Vec::new();
        if copy {
            for d in &found {
                new.push(Arc::new(rack::copy(d, &mut || p.alloc_id(), &mut BTreeMap::new())));
            }
        } else {
            remove(p, ids);
            new = found;
        }
        placed = new.iter().map(|d| d.id).collect();
        if let Some(l) = devices_at_mut(p, home) {
            let at = before.min(l.len());
            l.splice(at..at, new);
        }
        // An input that listens to an extra output follows its device.
        arranged(p, home, &placed);
    });
    if done { placed } else { Vec::new() }
}

/// Adds copies of devices taken earlier, in front of `index`. Returns their ids; empty when
/// one of them is refused. A side-chain that is gone or would loop is dropped.
pub fn paste_devices(p: &mut Project, devices: &[Arc<Device>], home: impl Into<Home>, index: usize) -> Vec<DeviceId> {
    let home = home.into();
    if devices_at(p, home).is_none() || devices.iter().any(|d| !accepts(p, home, d.kind.role())) {
        return Vec::new();
    }
    let mut sides: Vec<(DeviceId, SideChain)> = Vec::new();
    let mut new = Vec::new();
    for d in devices {
        let mut d = rack::copy(d, &mut || p.alloc_id(), &mut BTreeMap::new());
        let mut take = |d: &mut Device| sides.extend(d.sidechain.take().map(|s| (d.id, s)));
        take(&mut d);
        let mut d = [Arc::new(d)];
        rack::each_mut(&mut d, &|d| d.sidechain.is_some(), &mut take);
        new.extend(d);
    }
    let mut placed: Vec<DeviceId> = new.iter().map(|d| d.id).collect();
    if let Some(l) = devices_at_mut(p, home) {
        let at = index.min(l.len());
        l.splice(at..at, new);
    }
    for (id, side) in sides.into_iter().filter(|(_, s)| p.track(s.track).is_some()).collect::<Vec<_>>() {
        try_edit(p, |p| {
            if let Some(d) = device_mut(p, id) {
                d.sidechain = Some(side);
            }
        });
    }
    arranged(p, home, &placed);
    let left = devices_at(p, home).map(|l| l.iter().map(|d| d.id).collect::<Vec<_>>()).unwrap_or_default();
    placed.retain(|id| left.contains(id));
    placed
}

pub fn delete_devices(p: &mut Project, ids: &[DeviceId]) {
    let ids: Vec<DeviceId> = ids.iter().filter(|id| !frozen(p, **id)).copied().collect();
    remove(p, &ids);
    follow_devices(p);
}

/// Points the connections taken at a device to the track it is on now, and drops those whose
/// device is gone.
pub(crate) fn follow_devices(p: &mut Project) {
    automation::follow(p);
    let at: Vec<(DeviceId, TrackId)> =
        p.all_tracks().flat_map(|t| rack::items(&t.chain).into_iter().map(|i| (i.id(), t.id))).collect();
    let home = |tap: &Tap, track: TrackId| match tap {
        Tap::Aux { device, .. } => at.iter().find(|(d, _)| d == device).map(|(_, t)| *t),
        _ => Some(track),
    };
    for t in p.all_tracks_mut() {
        if let Input::Track { track, tap } = t.routing.input
            && home(&tap, track) != Some(track)
        {
            Arc::make_mut(t).routing.input = home(&tap, track).map_or(Input::None, |track| Input::Track { track, tap });
        }
        if let MidiTarget::Device { track, device, channel } = t.midi.output {
            let now = at.iter().find(|(d, _)| *d == device).map(|(_, t)| *t);
            if now != Some(track) {
                let to = |track| MidiTarget::Device { track, device, channel };
                Arc::make_mut(t).midi.output = now.map_or(MidiTarget::None, to);
            }
        }
        let moved = |d: &Device| d.sidechain.is_some_and(|s| home(&s.tap, s.track) != Some(s.track));
        if t.devices().iter().any(|d| moved(d)) {
            rack::each_mut(&mut Arc::make_mut(t).chain, &moved, &mut |d| {
                let new = |s: SideChain| Some(SideChain { track: home(&s.tap, s.track)?, ..s });
                d.sidechain = d.sidechain.and_then(new);
            });
        }
    }
}

/// Deletes tracks and returns, groups with all they contain. Main stays.
pub fn delete_tracks(p: &mut Project, ids: &[TrackId]) {
    let mut dead = ids.to_vec();
    for t in &p.tracks {
        // Parents come first in the list.
        if t.parent.is_some_and(|g| dead.contains(&g)) {
            dead.push(t.id);
        }
    }
    p.tracks.retain(|t| !dead.contains(&t.id));
    p.returns.retain(|t| !dead.contains(&t.id));
    clean_references(p);
    crate::links::tidy(p);
}

/// The given tracks without those already inside another one of them, in project order.
fn outermost(p: &Project, ids: &[TrackId]) -> Vec<TrackId> {
    let inside = |mut t: Option<TrackId>| {
        while let Some(id) = t {
            if ids.contains(&id) {
                return true;
            }
            t = p.track(id).and_then(|t| t.parent);
        }
        false
    };
    p.tracks.iter().filter(|t| ids.contains(&t.id) && !inside(t.parent)).map(|t| t.id).collect()
}

/// Takes tracks out with their content and puts them in front of the track `before` (at the
/// end when `None`), inside the group `parent`. Refused when that would put a group in
/// itself or split another group, or close a routing loop.
pub fn move_tracks(p: &mut Project, ids: &[TrackId], before: Option<TrackId>, parent: Option<TrackId>) -> bool {
    let ids = outermost(p, ids);
    if ids.is_empty() {
        return false;
    }
    try_edit_valid(p, |p| {
        let mut taken = Vec::new();
        for &id in &ids {
            let Some(i) = p.track_index(id) else { continue };
            let end = p.subtree_end(i);
            let mut part: Vec<Arc<Track>> = p.tracks.drain(i..end).collect();
            if part[0].parent != parent {
                Arc::make_mut(&mut part[0]).parent = parent;
            }
            taken.extend(part);
        }
        let at = before.map_or(Some(p.tracks.len()), |b| p.track_index(b));
        // `before` was among the moved tracks: put an invalid tree, which is refused.
        let Some(at) = at else {
            p.tracks.clear();
            return;
        };
        p.tracks.splice(at..at, taken);
    })
}

/// [`try_edit`], also refused if the groups or the number of tracks no longer hold.
fn try_edit_valid(p: &mut Project, f: impl FnOnce(&mut Project)) -> bool {
    let mut q = p.clone();
    let ok = try_edit(&mut q, f) && tree_is_valid(&q) && q.tracks.len() == p.tracks.len();
    if ok {
        *p = q;
    }
    ok
}

/// Puts tracks in a new group, where the first one was. Returns the group.
pub fn group_tracks(p: &mut Project, ids: &[TrackId]) -> Option<TrackId> {
    let ids = outermost(p, ids);
    let first = p.track(*ids.first()?)?;
    let (parent, color) = (first.parent, first.color);
    let backup = p.clone();
    let at = p.track_index(ids[0])?;
    let gid = TrackId(p.alloc_id());
    let mut g = Track::new(gid, TrackKind::Group, "Group".into(), color);
    g.parent = parent;
    p.tracks.insert(at, Arc::new(g));
    // Behind the group, in front of the first track that stays.
    let stays = p.tracks[at + 1..].iter().find(|t| {
        let i = ids.iter().filter_map(|id| p.track_index(*id));
        let k = p.track_index(t.id).unwrap_or(0);
        !i.into_iter().any(|i| (i..p.subtree_end(i)).contains(&k))
    });
    let before = stays.map(|t| t.id);
    if move_tracks(p, &ids, before, Some(gid)) {
        Some(gid)
    } else {
        *p = backup;
        None
    }
}

/// Dissolves a group: its tracks go where it was.
pub fn ungroup(p: &mut Project, id: TrackId) {
    let Some(g) = p.track(id).filter(|t| t.kind == TrackKind::Group) else { return };
    let parent = g.parent;
    for t in p.tracks.iter_mut().filter(|t| t.parent == Some(id)) {
        Arc::make_mut(t).parent = parent;
    }
    p.tracks.retain(|t| t.id != id);
    clean_references(p);
}

/// Every track directly follows its group or another track of it.
pub fn tree_is_valid(p: &Project) -> bool {
    // Groups open at this point of the list, innermost last.
    let mut open: Vec<TrackId> = Vec::new();
    p.tracks.iter().all(|t| {
        match t.parent {
            None => open.clear(),
            Some(g) => match open.iter().position(|o| *o == g) {
                Some(k) => open.truncate(k + 1),
                None => return false,
            },
        }
        if t.kind == TrackKind::Group {
            open.push(t.id);
        }
        true
    })
}

/// A new audio clip covering the whole file from `start`.
pub fn new_audio_placement(p: &Project, track: TrackId, asset: AssetId, start: Ticks, name: &str) -> Option<Placement> {
    let color = p.lane(track)?.0.color;
    let end = audio_end_limit(p, asset, 1.0, start, 0);
    let clip = Clip {
        name: name.to_owned(),
        color,
        active: true,
        gain_db: 0.0,
        fades: Fades::default(),
        content: ClipContent::Audio { asset, offset: 0 },
        warp: None,
        pitch: Default::default(),
        envelopes: Default::default(),
        frozen: None,
        rendered: None,
        groove: None,
    };
    Some(Placement { id: PlacementId(0), start, len: end - start, clip: Arc::new(clip) })
}

/// A new, empty MIDI clip.
pub fn add_midi_clip(p: &mut Project, track: TrackId, range: TickRange) -> Option<PlacementId> {
    p.lane(track).filter(|(t, _)| t.kind == TrackKind::Midi && !range.is_empty())?;
    let midi = Midi { scale: p.scale, ..Midi::new(range.len) };
    Some(place_midi(p, track, range, midi, String::new()))
}

/// Places notes as a new clip of a MIDI track, over what was there.
pub fn place_midi(p: &mut Project, track: TrackId, range: TickRange, midi: Midi, name: String) -> PlacementId {
    let color = p.lane(track).map_or(0, |(t, _)| t.color);
    let clip = crate::record::midi_clip(color, midi, name);
    place(p, track, Placement { id: PlacementId(0), start: range.start, len: range.len, clip })
}

/// Changes the notes or the window of a MIDI clip.
pub fn edit_midi<R>(p: &mut Project, id: PlacementId, f: impl FnOnce(&mut Midi) -> R) -> Option<R> {
    let (tid, _) = find(p, id)?;
    let c = clips_mut(p, tid)?.iter_mut().find(|c| c.id == id)?;
    Arc::make_mut(&mut c.clip).midi_mut().map(f)
}

/// The track a clip is on, in one of its take lanes or not.
pub fn track_of_clip(p: &Project, id: PlacementId) -> Option<TrackId> {
    p.lane(find(p, id)?.0).map(|(t, _)| t.id)
}

/// Which part of its content a MIDI or warped clip plays.
pub fn set_window(p: &mut Project, id: PlacementId, window: Window) {
    let Some(old) = find(p, id).and_then(|(_, c)| c.clip.warp.as_ref()).map(Warp::window) else {
        edit_midi(p, id, |m| m.window = window);
        return;
    };
    if old.brace != window.brace {
        set_brace(p, id, window.brace);
    }
    if old.looped != window.looped {
        set_loop(p, id, window.looped);
    }
    if window.looped && old.start != window.start {
        set_loop_start(p, id, window.start);
    }
}

/// Imports a file as a clip on `track` at `start`; the track takes the file's name while its
/// name is automatic.
pub fn import_audio(p: &mut Project, track: TrackId, asset: Asset, start: Ticks, name: &str) -> Option<PlacementId> {
    let aid = add_asset(p, asset);
    let pl = new_audio_placement(p, track, aid, start, name)?;
    if let Some(t) = track_mut(p, track)
        && t.name_is_auto
        && t.clips.is_empty()
    {
        t.name = name.to_owned();
    }
    Some(place(p, track, pl))
}

/// Cuts every clip of `tracks` that crosses `at`.
pub fn split(p: &mut Project, tracks: &[TrackId], at: Ticks) {
    for &tid in tracks {
        let Some((_, clips)) = p.lane(tid) else { continue };
        let Some(c) = clips.iter().find(|c| c.start < at && c.end() > at).cloned() else { continue };
        let left = trim_end(&c, at);
        let mut right = trim_start(p, &c, at);
        right.id = PlacementId(p.alloc_id());
        if let Some(clips) = clips_mut(p, tid) {
            let i = clips.iter().position(|x| x.id == c.id).unwrap_or(0);
            clips[i] = left;
            clips.insert(i + 1, right);
        }
    }
}

/// Split with a range selected: isolates the selection.
pub fn split_range(p: &mut Project, tracks: &[TrackId], range: TickRange) {
    split(p, tracks, range.start);
    split(p, tracks, range.end());
}

/// Clips copied from a range, positions relative to the range start, one lane per track.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clipboard {
    pub len: Ticks,
    pub lanes: Vec<Vec<Placement>>,
    /// Signature changes in a copied range of time, from its start.
    pub signatures: Vec<(Ticks, Signature)>,
    /// Automation of each lane.
    pub automation: Vec<automation::Lanes>,
    /// The lanes it was taken from.
    pub from: Vec<TrackId>,
}

pub fn copy(p: &Project, tracks: &[TrackId], range: TickRange) -> Clipboard {
    let mut lanes = Vec::new();
    for &tid in tracks {
        let mut lane = Vec::new();
        if let Some((_, clips)) = p.lane(tid) {
            for c in clips.iter().filter(|c| c.start < range.end() && c.end() > range.start) {
                let mut piece = c.clone();
                if piece.start < range.start {
                    piece = trim_start(p, &piece, range.start);
                }
                if piece.end() > range.end() {
                    piece = trim_end(&piece, range.end());
                }
                piece.start = piece.start - range.start;
                piece.id = PlacementId(0);
                lane.push(piece);
            }
        }
        lanes.push(lane);
    }
    let follows = |id: &TrackId| p.track(*id).filter(|_| !p.lock_envelopes).map(|t| automation::copy(t, range));
    let automation = tracks.iter().map(|id| follows(id).unwrap_or_default()).collect();
    Clipboard { len: range.len, lanes, signatures: Vec::new(), automation, from: tracks.to_vec() }
}

/// A lane and those below it: the take lanes of its track when it is one, else tracks.
pub fn from_lane(p: &Project, first: TrackId) -> Vec<TrackId> {
    let below = |ids: Vec<TrackId>| ids.into_iter().skip_while(|t| *t != first).collect::<Vec<_>>();
    match p.lane(first) {
        Some((t, _)) if t.id != first => below(t.lanes.iter().map(|l| l.id).collect()),
        _ => below(p.tracks.iter().map(|t| t.id).collect()),
    }
}

/// Pastes at `at`, the first lane on `first_track` and the next ones below it: the take lanes of
/// its track when it is one, else tracks. Returns the lanes written to.
pub fn paste(p: &mut Project, clip: &Clipboard, first_track: TrackId, at: Ticks) -> Vec<TrackId> {
    let to = from_lane(p, first_track);
    let mut written = Vec::new();
    for (i, lane) in clip.lanes.iter().enumerate() {
        let Some(&tid) = to.get(i).filter(|t| p.lane(**t).is_some()) else { break };
        // Audio does not go on a MIDI track, nor notes on an audio track.
        if lane.iter().any(|c| !freeze::takes(p, tid, c)) {
            continue;
        }
        clear(p, tid, TickRange { start: at, len: clip.len });
        for pl in lane {
            let mut pl = pl.clone();
            pl.start = pl.start + at;
            place(p, tid, pl);
        }
        if let Some(lanes) = clip.automation.get(i).filter(|l| !l.is_empty())
            && let Some(t) = track_mut(p, tid)
        {
            automation::paste(t, TickRange { start: at, len: clip.len }, lanes);
        }
        written.push(tid);
    }
    written
}

/// Copies the range right after itself. Returns the range of the copy.
pub fn duplicate(p: &mut Project, tracks: &[TrackId], range: TickRange) -> TickRange {
    let c = copy(p, tracks, range);
    for (i, &tid) in tracks.iter().enumerate() {
        let automation = vec![c.automation[i].clone()];
        let lane = Clipboard {
            len: c.len,
            lanes: vec![c.lanes[i].clone()],
            signatures: Vec::new(),
            automation,
            from: vec![tid],
        };
        paste(p, &lane, tid, range.end());
    }
    TickRange { start: range.end(), len: range.len }
}

/// Empties a range: clips, and automation unless it is locked.
pub fn delete(p: &mut Project, tracks: &[TrackId], range: TickRange) {
    let free = !p.lock_envelopes;
    for &t in tracks {
        clear(p, t, range);
        if let Some(t) = track_mut(p, t).filter(|t| free && !t.automation.is_empty()) {
            automation::clear(t, range);
        }
    }
}

/// Keeps only the part of each clip inside the range, on the clips the range touches.
pub fn crop(p: &mut Project, tracks: &[TrackId], range: TickRange) {
    for &tid in tracks {
        let Some((_, clips)) = p.lane(tid) else { continue };
        let touched: Vec<Placement> =
            clips.iter().filter(|c| c.start < range.end() && c.end() > range.start).cloned().collect();
        for c in touched {
            clear(p, tid, TickRange { start: c.start, len: c.len });
            let mut keep = c.clone();
            if keep.start < range.start {
                keep = trim_start(p, &keep, range.start);
            }
            if keep.end() > range.end() {
                keep = trim_end(&keep, range.end());
            }
            keep.id = c.id;
            place(p, tid, keep);
        }
    }
}

/// Finds a placement: the lane it is on, which is a track's own or a take lane, and itself.
pub fn find(p: &Project, id: PlacementId) -> Option<(TrackId, &Placement)> {
    p.tracks.iter().flat_map(|t| t.all_lanes()).find_map(|(t, l)| l.iter().find(|c| c.id == id).map(|c| (t, c)))
}

/// Finds a placement and the track that has it, on any of its lanes.
pub fn find_on_track(p: &Project, id: PlacementId) -> Option<(TrackId, &Placement)> {
    find(p, id).and_then(|(lane, c)| Some((p.lane(lane)?.0.id, c)))
}

/// Moves (or copies) clips by `dt` and `dtrack` tracks. Clips that would leave the track
/// list or start before zero are clamped. Returns the ids of the moved or new clips.
pub fn move_clips(p: &mut Project, ids: &[PlacementId], dt: Ticks, dtrack: isize, copy: bool) -> Vec<PlacementId> {
    let rows: Vec<TrackId> = p.tracks.iter().map(|t| t.id).collect();
    move_clips_among(p, &rows, ids, dt, dtrack, copy)
}

/// The same with the lanes that are shown, from top to bottom.
pub fn move_clips_among(
    p: &mut Project,
    rows: &[TrackId],
    ids: &[PlacementId],
    dt: Ticks,
    dtrack: isize,
    copy: bool,
) -> Vec<PlacementId> {
    let mut moving: Vec<(usize, Placement)> = Vec::new();
    for &id in ids {
        if let Some((tid, pl)) = find(p, id)
            && let Some(idx) = rows.iter().position(|r| *r == tid)
        {
            moving.push((idx, pl.clone()));
        }
    }
    if moving.is_empty() {
        return Vec::new();
    }
    let min_start = moving.iter().map(|(_, c)| c.start).min().unwrap_or(Ticks::ZERO);
    let dt = dt.max(Ticks::ZERO - min_start);
    let (lo, hi) = moving.iter().fold((usize::MAX, 0), |(lo, hi), (i, _)| (lo.min(*i), hi.max(*i)));
    let n = rows.len() as isize;
    let dtrack = dtrack.clamp(-(lo as isize), n - 1 - hi as isize);
    // A clip aimed at a group, or at a track of another kind, stays on its track.
    let to = |i: usize| rows.get((i as isize + dtrack) as usize).copied().unwrap_or(TrackId(0));
    let fits = |i: usize, c: &Placement| freeze::takes(p, to(i), c);
    let dtrack = if moving.iter().all(|(i, c)| fits(*i, c)) { dtrack } else { 0 };
    let to = |i: usize| rows.get((i as isize + dtrack) as usize).copied().unwrap_or(TrackId(0));
    // Automation goes with the clips of main lanes: all is taken before anything is written.
    let under = |c: &Placement| TickRange { start: c.start, len: c.len };
    let follows = !p.lock_envelopes && (dt != Ticks::ZERO || dtrack != 0);
    let carried: Vec<automation::Lanes> = moving
        .iter()
        .map(|(i, c)| match p.track(rows[*i]) {
            Some(t) if follows && p.track(to(*i)).is_some() => automation::copy(t, under(c)),
            _ => Vec::new(),
        })
        .collect();
    if !copy {
        for ((i, c), _) in moving.iter().zip(&carried).filter(|(_, l)| !l.is_empty()) {
            if let Some(t) = track_mut(p, rows[*i]) {
                automation::clear(t, under(c));
            }
        }
    }
    for ((i, c), lanes) in moving.iter().zip(&carried).filter(|(_, l)| !l.is_empty()) {
        if let Some(t) = track_mut(p, to(*i)) {
            automation::paste(t, TickRange { start: c.start + dt, len: c.len }, lanes);
        }
    }
    if !copy {
        for (idx, c) in &moving {
            if let Some(clips) = clips_mut(p, rows[*idx]) {
                clips.retain(|x| x.id != c.id);
            }
        }
    }
    let mut out = Vec::new();
    for (idx, mut c) in moving {
        c.start = c.start + dt;
        if copy {
            c.id = PlacementId(0);
        }
        out.push(place(p, to(idx), c));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

/// Moves one edge of a clip. An audio clip cannot reach beyond its file; the clip replaces
/// what it newly covers. A clip keeps at least `min_len`.
pub fn resize(p: &mut Project, id: PlacementId, edge: Edge, to: Ticks, min_len: Ticks) {
    let Some((tid, c)) = find(p, id) else { return };
    let c = c.clone();
    // A clip already shorter than the minimum is not stretched, maybe past its file.
    let min_len = min_len.min(c.len);
    // A frozen clip does not reach beyond what was played.
    let to = c.clip.frozen.map_or(to, |f| to.clamp(c.start - (f.at - f.from), c.start + (f.to - f.at)));
    let Some((asset, offset)) = c.clip.audio() else {
        let new = match edge {
            Edge::Start => trim_start(p, &c, to.max(Ticks::ZERO).min(c.end() - min_len)),
            Edge::End => trim_end(&c, to.max(c.start + min_len)),
        };
        if let Some(clips) = clips_mut(p, tid) {
            clips.retain(|x| x.id != id);
        }
        place(p, tid, new);
        return;
    };
    let frames = p.assets.get(&asset).map_or(0, |a| a.frames);
    let new = match edge {
        Edge::Start => {
            // Earliest start: where the file begins.
            let earliest = match &c.clip.warp {
                Some(w) if w.looped => Ticks::ZERO,
                Some(w) => c.start - w.start + w.map.time_ceil(0.0),
                None => {
                    let t = tick_of_frame(p, &c, 0.0);
                    if source_frames(p, asset, c.clip.speed(), t.max(Ticks::ZERO), c.start) > offset {
                        t + Ticks(1)
                    } else {
                        t
                    }
                }
            }
            .max(Ticks::ZERO);
            let t = to.max(earliest).min(c.end() - min_len);
            trim_start(p, &c, t)
        }
        Edge::End => {
            let limit = match &c.clip.warp {
                Some(w) if w.looped => Ticks(i64::MAX),
                Some(w) => c.start - w.start + w.map.time_floor(frames as f64),
                None => audio_end_limit(p, asset, c.clip.speed(), c.start, offset),
            };
            trim_end(&c, to.min(limit).max(c.start + min_len))
        }
    };
    if let Some(clips) = clips_mut(p, tid) {
        clips.retain(|x| x.id != id);
    }
    place(p, tid, new);
}

/// File frames an audio clip plays: first and one past the last. Those of the loop too.
pub fn source_region(p: &Project, c: &Placement) -> (i64, i64) {
    let (a, b) = region(p, c);
    (a.round() as i64, b.round() as i64)
}

fn region(p: &Project, c: &Placement) -> (f64, f64) {
    match c.clip.warp.as_ref().filter(|w| w.looped) {
        Some(w) => {
            let from = if w.start < w.brace.end() { w.start.min(w.brace.start) } else { w.start };
            let to = if w.start < w.brace.end() { w.brace.end() } else { w.start + c.len };
            (w.map.frame_at(from), w.map.frame_at(to))
        }
        None => match &c.clip.warp {
            Some(w) => (w.map.frame_at(w.start), w.map.frame_at(w.start + c.len)),
            None => (frame_at(p, c, c.start), frame_at(p, c, c.end())),
        },
    }
}

/// Part of a clip where the file goes by in a straight line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// From the start of the clip.
    pub at: Ticks,
    pub len: Ticks,
    /// Frames of the file at both ends.
    pub from: f64,
    pub to: f64,
}

/// The straight parts of an audio clip: cut at its warp markers and where it loops.
pub fn spans(p: &Project, c: &Placement) -> Vec<Span> {
    let Some(w) = &c.clip.warp else {
        let (from, to) = region(p, c);
        return vec![Span { at: Ticks::ZERO, len: c.len, from, to }];
    };
    let mut out = Vec::new();
    for piece in w.window().pieces(c.len) {
        let end = piece.from + piece.len;
        let marks = w.map.markers();
        // The first and the last segments go on beyond their markers.
        let inner = marks.get(1..marks.len() - 1).unwrap_or_default();
        let cuts = inner.iter().map(|m| m.at).filter(|t| *t > piece.from && *t < end);
        let mut from = piece.from;
        for to in cuts.chain([end]) {
            let at = piece.at + (from - piece.from);
            out.push(Span { at, len: to - from, from: w.map.frame_at(from), to: w.map.frame_at(to) });
            from = to;
        }
    }
    out
}

/// Changes how fast a clip plays its file, playing the same part of it. `fixed` is the edge
/// that stays in place.
fn respeed(p: &mut Project, id: PlacementId, fixed: Edge, change: impl FnOnce(&mut Clip)) {
    let Some((tid, c)) = find(p, id) else { return };
    let mut c = c.clone();
    let looped = c.clip.warp.clone().filter(|w| w.looped);
    let (a, b) = (frame_at(p, &c, c.start), region(p, &c).1);
    let old_len = c.len;
    let Some((asset, _)) = c.clip.audio() else { return };
    let frames = p.assets.get(&asset).map_or(0, |x| x.frames);
    let clip = Arc::make_mut(&mut c.clip);
    change(clip);
    if let Some(w) = &mut clip.warp {
        w.start = w.map.time_at(a);
    }
    // From the new map: its ticks may round a half frame the other way.
    let a = clip.warp.as_ref().map_or(a, |w| w.map.frame_at(w.start));
    clip.content = ClipContent::Audio { asset, offset: a.round() as i64 };
    let mut len = match (&looped, &mut clip.warp) {
        (Some(old), Some(new)) => {
            // It loops the same part, as many times.
            let at = |t: Ticks| new.map.time_at(old.map.frame_at(t));
            new.brace = TickRange::new(at(old.brace.start), at(old.brace.end()));
            Ticks((old_len.0 as f64 * new.brace.len.0 as f64 / old.brace.len.0.max(1) as f64).round() as i64)
        }
        _ => {
            let end = tick_of_frame(p, &c, b);
            // Rounding may not reach past the file.
            let limit = match &c.clip.warp {
                Some(w) => c.start - w.start + w.map.time_floor(frames as f64),
                None => audio_end_limit(p, asset, c.clip.speed(), c.start, a.round() as i64),
            };
            end.min(limit) - c.start
        }
    };
    if len <= Ticks::ZERO {
        return;
    }
    if (len - old_len).0.abs() <= 1 {
        // Rounding alone does not change a length.
        len = if looped.is_some() { old_len } else { len };
    }
    // Envelopes and fades keep their share of the clip.
    let ratio = len.0 as f64 / old_len.0 as f64;
    if ratio != 1.0 && !c.clip.envelopes.is_default() {
        Arc::make_mut(&mut c.clip).envelopes.stretch(ratio);
    }
    let k = |t: Ticks| Ticks((t.0 as f64 * ratio).round() as i64);
    let f = c.clip.fades;
    Arc::make_mut(&mut c.clip).fades = Fades { fade_in: k(f.fade_in), fade_out: k(f.fade_out), ..f };
    let mut c = trim_end(&c, c.start + len);
    if fixed == Edge::End {
        c.start = (c.start + (old_len - c.len)).max(Ticks::ZERO);
    }
    if let Some(clips) = clips_mut(p, tid) {
        clips.retain(|x| x.id != id);
    }
    place(p, tid, c);
}

/// A warp map for a clip that never had one: its file is taken to be at the song's tempo, so
/// that nothing moves.
pub fn song_map(p: &Project, id: PlacementId) -> Option<WarpMap> {
    let c = find(p, id)?.1;
    let a = p.assets.get(&c.clip.audio()?.0)?;
    Some(WarpMap::constant(a.frames, a.rate, p.tempo.bpm_at(c.start)))
}

/// Warp switch. `map` is where the beats of the file are.
pub fn set_warp(p: &mut Project, id: PlacementId, map: Option<WarpMap>, mode: WarpMode) {
    let Some((_, c)) = find(p, id) else { return };
    if c.clip.warp.is_some() == map.is_some() {
        return;
    }
    if let Some(w) = c.clip.warp.as_ref().filter(|w| w.looped) {
        // Unwarped clips do not loop: it plays up to the end of the loop.
        let once = if w.start < w.brace.end() { w.brace.end() - w.start } else { c.len };
        let once = once.min(c.len);
        let on = clips_of(p, id);
        if let Some(c) = on {
            c.len = once;
            let clip = Arc::make_mut(&mut c.clip);
            clip.fades = clamp_fades(clip.fades, once);
            if let Some(w) = &mut clip.warp {
                w.looped = false;
            }
        }
    }
    respeed(p, id, Edge::Start, |clip| {
        clip.warp = map.map(|m| Warp::new(m, mode, Ticks::ZERO));
    });
}

/// Warps an imported clip that was not touched since: it plays its whole file, or loops it.
/// Another clip after it stays.
pub fn warp_import(p: &mut Project, id: PlacementId, warp: &Warp) {
    let Some((lane, c)) = find(p, id) else { return };
    let Some((asset, 0)) = c.clip.audio().filter(|_| c.clip.warp.is_none()) else { return };
    let Some(a) = p.assets.get(&asset) else { return };
    if source_region(p, c) != (0, a.frames) {
        return;
    }
    let whole = if warp.looped { warp.brace.end() } else { warp.map.time_floor(a.frames as f64) };
    let next = p.lane(lane).and_then(|(_, all)| all.iter().map(|o| o.start).filter(|s| *s > c.start).min());
    let len = (whole - warp.start).min(next.map_or(whole - warp.start, |n| n - c.start));
    if len <= Ticks::ZERO {
        return;
    }
    let offset = warp.map.frame_at(warp.start).round() as i64;
    if let Some(c) = clips_of(p, id) {
        c.len = len;
        let clip = Arc::make_mut(&mut c.clip);
        clip.content = ClipContent::Audio { asset, offset };
        clip.envelopes.start = warp.start;
        clip.fades = clamp_fades(clip.fades, len);
        clip.warp = Some(warp.clone());
    }
}

/// The placement with this id, to change something that keeps the lane valid.
fn clips_of(p: &mut Project, id: PlacementId) -> Option<&mut Placement> {
    let lane = find(p, id)?.0;
    clips_mut(p, lane)?.iter_mut().find(|c| c.id == id)
}

/// Another map for a warped clip, which plays the same part of its file.
pub fn set_map(p: &mut Project, id: PlacementId, map: WarpMap) {
    if find(p, id).is_some_and(|(_, c)| c.clip.warp.as_ref().is_some_and(|w| w.map != map)) {
        respeed(p, id, Edge::Start, |c| {
            if let Some(w) = &mut c.warp {
                w.map = map;
            }
        });
    }
}

/// Other markers for a warped clip, which keeps its place and its length: what it plays there
/// changes. It never goes past its file.
pub fn set_markers(p: &mut Project, id: PlacementId, map: WarpMap) {
    let Some((_, c)) = find(p, id) else { return };
    let Some(a) = c.clip.audio().and_then(|(a, _)| p.assets.get(&a)) else { return };
    let (first, last) = (map.time_ceil(0.0), map.time_floor(a.frames as f64));
    let Some(c) = clips_of(p, id) else { return };
    let clip = Arc::make_mut(&mut c.clip);
    let Some(w) = &mut clip.warp else { return };
    // A tick is rounding.
    let late = if first - w.start > Ticks(1) { first - w.start } else { Ticks::ZERO };
    let end = if w.looped { w.start + c.len } else { (w.start + c.len).min(last) };
    if !w.looped && end - w.start - late <= Ticks::ZERO {
        return;
    }
    w.map = map;
    if !w.looped && late > Ticks::ZERO {
        w.start = w.start + late;
        clip.envelopes.advance(late, late);
        c.start = c.start + late;
    }
    let w = clip.warp.as_ref().map(|w| (w.map.frame_at(w.start), w.start));
    if let (Some((frame, start)), ClipContent::Audio { offset, .. }) = (w, &mut clip.content) {
        *offset = frame.round() as i64;
        c.len = end - start;
    }
    clip.fades = clamp_fades(clip.fades, c.len);
}

/// Time zero of a warped clip goes to this frame. Nothing moves in the song.
pub fn set_zero(p: &mut Project, id: PlacementId, frame: f64) {
    if let Some(c) = clips_of(p, id)
        && let Some(w) = &mut Arc::make_mut(&mut c.clip).warp
    {
        let by = Ticks::ZERO - w.map.time_at(frame);
        w.map = w.map.shifted(by);
        w.start = w.start + by;
        w.brace.start = w.brace.start + by;
    }
}

/// Makes a warped clip loop the frames `a` to `b` as `len`, once. Another clip after it stays.
pub fn loop_frames(p: &mut Project, id: PlacementId, (a, b): (i64, i64), len: Ticks) {
    let ends = vec![WarpMarker { frame: a, at: Ticks::ZERO }, WarpMarker { frame: b, at: len }];
    let Some(map) = WarpMap::new(ends) else { return };
    let Some((lane, c)) = find(p, id) else { return };
    let next = p.lane(lane).and_then(|(_, all)| all.iter().map(|o| o.start).filter(|s| *s > c.start).min());
    let room = next.map_or(len, |n| n - c.start);
    let Some(c) = clips_of(p, id) else { return };
    let clip = Arc::make_mut(&mut c.clip);
    let Some(w) = &mut clip.warp else { return };
    (w.map, w.start, w.looped) = (map, Ticks::ZERO, true);
    w.brace = TickRange { start: Ticks::ZERO, len };
    if let ClipContent::Audio { offset, .. } = &mut clip.content {
        *offset = a;
    }
    c.len = len.min(room);
    clip.fades = clamp_fades(clip.fades, c.len);
}

/// Changes the list of sounds of a warped clip.
pub fn edit_transients(p: &mut Project, id: PlacementId, f: impl FnOnce(&mut crate::warp::TransientEdits)) {
    if let Some(c) = clips_of(p, id)
        && let Some(w) = &mut Arc::make_mut(&mut c.clip).warp
    {
        f(&mut w.transients);
    }
}

/// Tempo of a warped clip's file. The clip gets longer or shorter in beats.
pub fn set_clip_bpm(p: &mut Project, id: PlacementId, bpm: f64) {
    let Some((_, c)) = find(p, id) else { return };
    let Some((asset, _)) = c.clip.audio() else { return };
    let (Some(w), Some(a)) = (&c.clip.warp, p.assets.get(&asset)) else { return };
    let map = w.map.with_bpm(a.rate, bpm);
    set_map(p, id, map);
}

/// Transposes an audio clip. Unwarped, it plays the same part of its file faster or slower.
pub fn set_pitch(p: &mut Project, id: PlacementId, pitch: Pitch) {
    let Some((_, c)) = find(p, id).filter(|(_, c)| c.clip.audio().is_some() && c.clip.pitch != pitch) else {
        return;
    };
    if c.clip.warp.is_some() {
        update_clips(p, &[id], |c, _| c.pitch = pitch);
    } else {
        respeed(p, id, Edge::Start, |c| c.pitch = pitch);
    }
}

/// Loop switch of a warped clip. At first, the loop is what the clip plays.
pub fn set_loop(p: &mut Project, id: PlacementId, on: bool) {
    let Some((_, c)) = find(p, id) else { return };
    let len = c.len;
    let frames = c.clip.audio().and_then(|(a, _)| p.assets.get(&a)).map_or(0, |a| a.frames);
    let Some(c) = clips_of(p, id) else { return };
    let Some(w) = &mut Arc::make_mut(&mut c.clip).warp else { return };
    if w.looped == on {
        return;
    }
    w.looped = on;
    if on {
        if w.brace.len <= Ticks::ZERO {
            w.brace = TickRange { start: w.start, len };
        }
        return;
    }
    let most = (w.map.time_floor(frames as f64) - w.start).max(Ticks(1));
    if len > most {
        *c = trim_end(c, c.start + most);
    }
}

/// Shortest loop: 8 ms at 120 BPM.
const MIN_BRACE: Ticks = Ticks(PPQ / 64);

/// Loop of a warped clip, in its own time.
pub fn set_brace(p: &mut Project, id: PlacementId, brace: TickRange) {
    if let Some(c) = clips_of(p, id)
        && let Some(w) = &mut Arc::make_mut(&mut c.clip).warp
        && brace.len > Ticks::ZERO
    {
        w.brace = TickRange { len: brace.len.max(MIN_BRACE), ..brace };
    }
}

/// Where a looped audio clip starts in its content; the clip stays where it is.
pub fn set_loop_start(p: &mut Project, id: PlacementId, at: Ticks) {
    if let Some(c) = clips_of(p, id) {
        let clip = Arc::make_mut(&mut c.clip);
        if let Some(w) = clip.warp.as_mut().filter(|w| w.looped) {
            let by = at - w.start;
            w.start = at;
            let frame = w.map.frame_at(at).round() as i64;
            clip.envelopes.start = clip.envelopes.start + by;
            if let ClipContent::Audio { offset, .. } = &mut clip.content {
                *offset = frame;
            }
        }
    }
}

/// Moves one edge of a MIDI or warped clip and stretches its content to fit. Does nothing on
/// an unwarped clip.
pub fn stretch(p: &mut Project, id: PlacementId, edge: Edge, to: Ticks, min_len: Ticks) {
    let Some((tid, c)) = find(p, id).filter(|(_, c)| c.clip.frozen.is_none()) else { return };
    if let Some(m) = c.clip.midi() {
        let (start, end) = match edge {
            Edge::Start => (to.max(Ticks::ZERO).min(c.end() - min_len.min(c.len)), c.end()),
            Edge::End => (c.start, to.max(c.start + min_len.min(c.len))),
        };
        let mut c = c.clone();
        let k = (end - start).0 as f64 / c.len.0 as f64;
        let content = ClipContent::Midi(m.stretched(k));
        let clip = Arc::make_mut(&mut c.clip);
        clip.content = content;
        clip.envelopes.stretch(k);
        (c.start, c.len) = (start, end - start);
        if let Some(clips) = clips_mut(p, tid) {
            clips.retain(|x| x.id != id);
        }
        place(p, tid, c);
        return;
    }
    let Some((asset, _)) = c.clip.audio() else { return };
    let (Some(w), Some(a)) = (&c.clip.warp, p.assets.get(&asset)) else { return };
    let (len, fixed) = match edge {
        Edge::Start => (c.end() - to.max(Ticks::ZERO), Edge::End),
        Edge::End => (to - c.start, Edge::Start),
    };
    let len = len.max(min_len.min(c.len));
    let bpm = w.map.bpm(a.rate) * len.0 as f64 / c.len.0 as f64;
    let map = w.map.with_bpm(a.rate, bpm);
    respeed(p, id, fixed, |c| {
        if let Some(w) = &mut c.warp {
            w.map = map;
        }
    });
}

/// Moves the Start or End of a clip to `frame` of its file (Clip View). The audio keeps its
/// place on the timeline: the clip's edge moves (`docs/decisions/0006-vue-clip.md`).
pub fn set_source_edge(p: &mut Project, id: PlacementId, edge: Edge, frame: i64) {
    let Some((_, c)) = find(p, id) else { return };
    if let Some(w) = c.clip.warp.as_ref().filter(|w| w.looped) {
        let at = w.map.time_at(frame as f64);
        match edge {
            Edge::Start => set_loop_start(p, id, at),
            Edge::End => {}
        }
        return;
    }
    let to = tick_of_frame(p, c, frame as f64);
    // At least one millisecond stays.
    let a_ms = p.tempo.ticks_at_seconds(p.tempo.seconds_at(c.start) + 0.001) - c.start;
    let min_len = a_ms.min(c.len).max(Ticks(1));
    resize(p, id, edge, to, min_len);
}

/// Plays another file in a clip. The region is kept only when both files have the same
/// length; otherwise the clip restarts at the new file's beginning, never longer than before.
pub fn replace_asset(p: &mut Project, id: PlacementId, new: AssetId) {
    let Some((tid, c)) = find(p, id) else { return };
    let mut c = c.clone();
    let Some((asset, offset)) = c.clip.audio() else { return };
    let (Some(old), Some(a)) = (p.assets.get(&asset), p.assets.get(&new)) else { return };
    let same = old.frames as i128 * a.rate as i128 == a.frames as i128 * old.rate as i128;
    let warp = c.clip.warp.as_ref().filter(|_| same);
    if let Some(w) = warp.and_then(|w| w.resampled(old.rate, a.rate)) {
        let offset = w.map.frame_at(w.start).round() as i64;
        let clip = Arc::make_mut(&mut c.clip);
        clip.content = ClipContent::Audio { asset: new, offset };
        clip.warp = Some(w);
        if let Some(x) = clips_mut(p, tid).and_then(|c| c.iter_mut().find(|x| x.id == id)) {
            *x = c;
        }
        return;
    }
    let offset = if same { (offset as f64 * a.rate as f64 / old.rate as f64).round() as i64 } else { 0 };
    let end = c.end().min(audio_end_limit(p, new, c.clip.pitch.ratio(), c.start, offset));
    if end <= c.start {
        return;
    }
    let clip = Arc::make_mut(&mut c.clip);
    clip.content = ClipContent::Audio { asset: new, offset };
    clip.warp = None;
    let c = trim_end(&c, end);
    if let Some(x) = clips_mut(p, tid).and_then(|c| c.iter_mut().find(|x| x.id == id)) {
        *x = c;
    }
}

/// Slides the audio inside a clip (`Ctrl+Shift+drag`), within the file.
pub fn slide_content(p: &mut Project, id: PlacementId, frames: i64) {
    let Some((tid, c)) = find(p, id).filter(|(_, c)| c.clip.frozen.is_none()) else { return };
    let Some((asset, offset)) = c.clip.audio() else { return };
    let Some(a) = p.assets.get(&asset) else { return };
    if let Some(w) = c.clip.warp.as_ref().filter(|w| w.looped) {
        // It turns in the loop, or slides up to it.
        let t = w.map.time_at((offset + frames) as f64);
        let b = w.brace;
        let inside = w.start >= b.start && w.start < b.end();
        let at = if inside { b.start + Ticks((t - b.start).0.rem_euclid(b.len.0.max(1))) } else { t };
        set_loop_start(p, id, at);
        return;
    }
    let moved = c.clip.warp.as_ref().map(|w| {
        // In clip time, so that the clip keeps its length in beats.
        let last = w.map.time_floor(a.frames as f64) - c.len;
        let first = w.map.time_ceil(0.0);
        let start = w.map.time_at((offset + frames) as f64).min(last).max(first);
        (Warp { start, ..w.clone() }, w.map.frame_at(start).round() as i64)
    });
    let used = source_frames(p, asset, c.clip.speed(), c.start, c.end());
    let new = match &moved {
        Some((_, frame)) => *frame,
        None => (offset + frames).clamp(0, (a.frames - used).max(0)),
    };
    let by = tick_of_frame(p, c, new as f64) - c.start;
    if let Some(clips) = clips_mut(p, tid)
        && let Some(x) = clips.iter_mut().find(|x| x.id == id)
    {
        let clip = Arc::make_mut(&mut x.clip);
        clip.content = ClipContent::Audio { asset, offset: new };
        // Envelopes stay with the audio they were drawn for.
        clip.envelopes.start = clip.envelopes.start + by;
        clip.warp = moved.map(|(w, _)| w);
    }
}

/// Applies `f` to the clips with these ids.
/// Of a clip that is frozen, only the name, the colour and the activator change.
pub fn update_clips(p: &mut Project, ids: &[PlacementId], mut f: impl FnMut(&mut Clip, Ticks)) {
    for t in p.tracks.iter_mut() {
        if !t.all_lanes().flat_map(|l| l.1).any(|c| ids.contains(&c.id)) {
            continue;
        }
        for c in Arc::make_mut(t).all_lanes_mut().flat_map(|l| l.1).filter(|c| ids.contains(&c.id)) {
            let len = c.len;
            if c.clip.frozen.is_some() {
                let mut new = (*c.clip).clone();
                f(&mut new, len);
                let clip = Arc::make_mut(&mut c.clip);
                (clip.name, clip.color, clip.active) = (new.name, new.color, new.active);
                continue;
            }
            f(Arc::make_mut(&mut c.clip), len);
        }
    }
}

/// Sets a fade of an audio clip, clamped so its two fades never overlap.
pub fn set_fade(p: &mut Project, id: PlacementId, fade_in: bool, len: Ticks, curve: f32) {
    if find(p, id).is_none_or(|(_, c)| c.clip.midi().is_some()) {
        return;
    }
    update_clips(p, &[id], |c, clip_len| {
        let curve = curve.clamp(-1.0, 1.0);
        if fade_in {
            c.fades.fade_in = len.clamp(Ticks::ZERO, clip_len - c.fades.fade_out);
            c.fades.in_curve = curve;
        } else {
            c.fades.fade_out = len.clamp(Ticks::ZERO, clip_len - c.fades.fade_in);
            c.fades.out_curve = curve;
        }
    });
}

/// Inserts `len` of silence at `at` on every track: later clips move right, a clip crossing
/// `at` is cut. Signature changes after `at` move too.
pub fn insert_time(p: &mut Project, at: Ticks, len: Ticks) {
    if len <= Ticks::ZERO {
        return;
    }
    let ids = p.lane_ids();
    split(p, &ids, at);
    automation::for_all(p, |e| e.insert_time(at, len));
    for t in p.tracks.iter_mut() {
        if t.all_lanes().flat_map(|l| l.1).any(|c| c.start >= at) {
            for c in Arc::make_mut(t).all_lanes_mut().flat_map(|l| l.1).filter(|c| c.start >= at) {
                c.start = c.start + len;
            }
        }
    }
    for s in p.meter.changes.iter_mut().filter(|s| s.at > at) {
        s.at = s.at + len;
    }
    for l in p.locators.iter_mut().filter(|l| l.at > at) {
        l.at = l.at + len;
    }
}

/// Removes a range of time from every track; what follows moves left.
pub fn delete_time(p: &mut Project, range: TickRange) {
    if range.is_empty() {
        return;
    }
    let ids = p.lane_ids();
    delete(p, &ids, range);
    automation::for_all(p, |e| e.delete_time(range));
    for t in p.tracks.iter_mut() {
        if t.all_lanes().flat_map(|l| l.1).any(|c| c.start >= range.end()) {
            for c in Arc::make_mut(t).all_lanes_mut().flat_map(|l| l.1).filter(|c| c.start >= range.end()) {
                c.start = c.start - range.len;
            }
        }
    }
    // What follows keeps its signature, even when the change that set it is deleted.
    let after = p.meter.signature_at(range.end());
    let before = p.meter.changes.len();
    p.meter.changes.retain(|s| s.at < range.start || s.at >= range.end());
    let removed = p.meter.changes.len() != before;
    for s in p.meter.changes.iter_mut().filter(|s| s.at >= range.end()) {
        s.at = s.at - range.len;
    }
    if removed && p.meter.signature_at(range.start) != after {
        set_signature(p, range.start, after);
    }
    p.locators.retain(|l| l.at < range.start || l.at >= range.end());
    for l in p.locators.iter_mut().filter(|l| l.at >= range.end()) {
        l.at = l.at - range.len;
    }
}

/// Places a signature change at `at`, replacing one already there.
pub fn set_signature(p: &mut Project, at: Ticks, signature: Signature) {
    p.meter.changes.retain(|c| c.at != at);
    let i = p.meter.changes.partition_point(|c| c.at < at);
    p.meter.changes.insert(i, SignatureChange { at, signature });
    if p.meter.changes.len() == 1 && at == Ticks::ZERO && signature == Signature::FOUR_FOUR {
        p.meter.changes.clear();
    }
}

pub fn delete_signature(p: &mut Project, at: Ticks) {
    p.meter.changes.retain(|c| c.at != at);
}

/// Moves a signature change; it replaces one already at `to`.
pub fn move_signature(p: &mut Project, from: Ticks, to: Ticks) {
    if let Some(c) = p.meter.changes.iter().find(|c| c.at == from).copied() {
        delete_signature(p, from);
        set_signature(p, to.max(Ticks::ZERO), c.signature);
    }
}

/// The incomplete bar that the change at `at` cuts short, and the time it lacks.
pub fn incomplete_bar(meter: &Meter, at: Ticks) -> Option<(TickRange, Ticks)> {
    if at <= Ticks::ZERO || !meter.changes.iter().any(|c| c.at == at) {
        return None;
    }
    let (start, sig) = meter.segment_at(at - Ticks(1));
    let bar = sig.bar_len().0;
    let rest = (at - start).0.rem_euclid(bar);
    (rest != 0).then(|| (TickRange { start: at - Ticks(rest), len: Ticks(rest) }, Ticks(bar - rest)))
}

/// Deletes the time of the incomplete bar before the change at `at`, on every track.
pub fn delete_incomplete_bar(p: &mut Project, at: Ticks) {
    if let Some((range, _)) = incomplete_bar(&p.meter, at) {
        delete_time(p, range);
    }
}

/// Inserts time before the change at `at` so that the bar it cuts short is complete.
pub fn complete_bar(p: &mut Project, at: Ticks) {
    if let Some((_, missing)) = incomplete_bar(&p.meter, at) {
        insert_time(p, at, missing);
        // The change itself moves with what follows it, and so does a locator on it.
        move_signature(p, at, at + missing);
        for l in p.locators.iter_mut().filter(|l| l.at == at) {
            l.at = at + missing;
        }
    }
}

/// Adds a locator, named after its number, and returns its id.
pub fn add_locator(p: &mut Project, at: Ticks) -> u64 {
    let id = p.alloc_id();
    let at = at.max(Ticks::ZERO);
    let name = (p.locators.len() + 1).to_string();
    let i = p.locators.partition_point(|l| l.at <= at);
    p.locators.insert(i, Locator { id, at, name, note: String::new() });
    id
}

pub fn move_locator(p: &mut Project, id: u64, to: Ticks) {
    if let Some(l) = p.locators.iter_mut().find(|l| l.id == id) {
        l.at = to.max(Ticks::ZERO);
        p.locators.sort_by_key(|l| l.at);
    }
}

/// Locator after or before `t`; beyond the last one, the end or the start of the song.
pub fn next_locator(p: &Project, t: Ticks, forward: bool) -> Ticks {
    let mut at = p.locators.iter().map(|l| l.at);
    if forward {
        at.find(|&l| l > t).unwrap_or(p.content_end().max(t))
    } else {
        at.rfind(|&l| l < t).unwrap_or(Ticks::ZERO)
    }
}

/// Pastes time: inserts the clipboard's length at `at` on every track, then pastes.
pub fn paste_time(p: &mut Project, clip: &Clipboard, at: Ticks) {
    let resume = p.meter.signature_at(at);
    insert_time(p, at, clip.len);
    for &(offset, sig) in &clip.signatures {
        set_signature(p, at + offset, sig);
    }
    let end = at + clip.len;
    if p.meter.signature_at(end) != resume && !p.meter.changes.iter().any(|c| c.at == end) {
        set_signature(p, end, resume);
    }
    if let Some(first) = p.tracks.first().map(|t| t.id) {
        paste(p, clip, first, at);
    }
}

/// Copies a range of time across all tracks.
pub fn copy_time(p: &Project, range: TickRange) -> Clipboard {
    let ids: Vec<TrackId> = p.tracks.iter().map(|t| t.id).collect();
    let mut c = copy(p, &ids, range);
    let inside = p.meter.changes.iter().filter(|s| s.at >= range.start && s.at < range.end());
    c.signatures = inside.map(|s| (s.at - range.start, s.signature)).collect();
    c
}

/// Next clip edge or locator after (`forward`) or before `t` on these tracks.
pub fn next_edge(p: &Project, tracks: &[TrackId], t: Ticks, forward: bool) -> Option<Ticks> {
    let edges = p
        .tracks
        .iter()
        .flat_map(|tr| tr.all_lanes())
        .filter(|(id, _)| tracks.contains(id) || tracks.is_empty() && p.track(*id).is_some())
        .flat_map(|(_, clips)| clips.iter().flat_map(|c| [c.start, c.end()]))
        .chain(p.locators.iter().map(|l| l.at));
    if forward { edges.filter(|&e| e > t).min() } else { edges.filter(|&e| e < t).max() }
}

/// Checks the lane rule on every track. Used by tests and debug assertions.
pub fn lanes_are_valid(p: &Project) -> bool {
    p.tracks.iter().flat_map(|t| t.all_lanes()).all(|(_, clips)| {
        clips.iter().all(|c| c.len > Ticks::ZERO && c.start >= Ticks::ZERO)
            && clips.windows(2).all(|w| w[0].end() <= w[1].start)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp;
    use crate::history::History;
    use proptest::prelude::*;

    fn project_with_clip() -> (Project, TrackId, PlacementId) {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Audio, None);
        // Ten seconds at 48 kHz: 20 beats at 120 BPM.
        let asset = Asset { path: "a.wav".into(), rate: 48_000, channels: 2, frames: 480_000 };
        let id = import_audio(&mut p, t, asset, Ticks::quarters(4), "a").unwrap();
        (p, t, id)
    }

    #[test]
    fn import_covers_the_file() {
        let (p, t, _) = project_with_clip();
        let c = &p.track(t).unwrap().clips[0];
        assert_eq!(c.len, Ticks::quarters(20));
        assert_eq!(p.track(t).unwrap().name, "a");
    }

    #[test]
    fn split_keeps_the_audio_continuous() {
        let (mut p, t, _) = project_with_clip();
        split(&mut p, &[t], Ticks::quarters(5));
        let clips = &p.track(t).unwrap().clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[1].clip.content, ClipContent::Audio { asset: AssetId(2), offset: 24_000 });
        assert!(lanes_are_valid(&p));
    }

    #[test]
    fn dropping_a_clip_replaces_the_covered_part() {
        let (mut p, t, id) = project_with_clip();
        let copy = move_clips(&mut p, &[id], Ticks::quarters(2), 0, true);
        let clips = &p.track(t).unwrap().clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].len, Ticks::quarters(2));
        assert_eq!(clips[1].id, copy[0]);
        assert!(lanes_are_valid(&p));
    }

    #[test]
    fn audio_clip_cannot_outgrow_its_file() {
        let (mut p, t, id) = project_with_clip();
        resize(&mut p, id, Edge::End, Ticks::quarters(100), Ticks(1));
        resize(&mut p, id, Edge::Start, Ticks::ZERO, Ticks(1));
        let c = &p.track(t).unwrap().clips[0];
        assert_eq!((c.start, c.len), (Ticks::quarters(4), Ticks::quarters(20)));
    }

    #[test]
    fn clip_view_start_and_end_trim_without_moving_the_audio() {
        let (mut p, _, id) = project_with_clip();
        set_source_edge(&mut p, id, Edge::Start, 48_000);
        set_source_edge(&mut p, id, Edge::End, 240_000);
        let c = find(&p, id).unwrap().1.clone();
        // One second is two beats: the clip starts two beats later, on the same audio.
        assert_eq!((c.start, c.end()), (Ticks::quarters(6), Ticks::quarters(14)));
        assert_eq!(source_region(&p, &c), (48_000, 240_000));
        // Start cannot pass End, nor leave the file.
        set_source_edge(&mut p, id, Edge::Start, 1_000_000);
        assert!(find(&p, id).unwrap().1.len > Ticks::ZERO);
        set_source_edge(&mut p, id, Edge::Start, -5);
        assert_eq!(source_region(&p, find(&p, id).unwrap().1).0, 0);
        assert!(lanes_are_valid(&p));
    }

    #[test]
    fn replacing_the_file_keeps_the_region_only_for_an_equal_length() {
        let (mut p, _, id) = project_with_clip();
        set_source_edge(&mut p, id, Edge::Start, 48_000);
        let same = add_asset(&mut p, Asset { path: "b.wav".into(), rate: 96_000, channels: 1, frames: 960_000 });
        replace_asset(&mut p, id, same);
        assert_eq!(source_region(&p, find(&p, id).unwrap().1), (96_000, 960_000));
        let short = add_asset(&mut p, Asset { path: "c.wav".into(), rate: 48_000, channels: 1, frames: 24_000 });
        replace_asset(&mut p, id, short);
        assert_eq!(source_region(&p, find(&p, id).unwrap().1), (0, 24_000));
        assert!(lanes_are_valid(&p));
    }

    fn warp_on(p: &mut Project, id: PlacementId) {
        let map = song_map(p, id);
        set_warp(p, id, map, WarpMode::Beats);
    }

    #[test]
    fn a_loop_goes_on_past_the_file_and_can_be_cut_anywhere() {
        let q = Ticks::quarters;
        let (mut p, t, id) = project_with_clip();
        warp_on(&mut p, id);
        let start = find(&p, id).unwrap().1.start;
        resize(&mut p, id, Edge::End, start + q(4), Ticks(1));
        set_loop(&mut p, id, true);
        resize(&mut p, id, Edge::End, start + q(30), Ticks(1));
        let c = find(&p, id).unwrap().1.clone();
        assert_eq!(c.len, q(30));
        let heard = |p: &Project, at: i64| {
            let c = p.track(t).unwrap().clips.iter().find(|c| c.end() > start + q(at)).unwrap();
            frame_at(p, c, start + q(at)).round() as i64
        };
        // Half a second for each beat, round and round over four.
        for (at, frame) in [(0, 0), (3, 72_000), (4, 0), (9, 24_000), (29, 24_000)] {
            assert_eq!(heard(&p, at), frame, "at {at}");
        }
        assert_eq!(spans(&p, &c).len(), 8);
        split(&mut p, &[t], start + q(7));
        let right = p.track(t).unwrap().clips[1].id;
        resize(&mut p, right, Edge::Start, start + q(6), Ticks(1));
        for (at, frame) in [(5, 24_000), (6, 48_000), (7, 72_000), (8, 0)] {
            assert_eq!(heard(&p, at), frame, "at {at}, cut");
        }
        // Another tempo: as many turns, twice as long.
        set_clip_bpm(&mut p, right, 240.0);
        assert_eq!(find(&p, right).unwrap().1.len, q(48));
        set_warp(&mut p, right, None, WarpMode::Beats);
        let c = find(&p, right).unwrap().1;
        assert_eq!((source_region(&p, c), c.len), ((48_000, 96_000), q(2)));
    }

    #[test]
    fn a_transposed_clip_without_warp_plays_the_same_part_faster() {
        let (mut p, _, id) = project_with_clip();
        let before = find(&p, id).unwrap().1.clone();
        set_pitch(&mut p, id, Pitch { semitones: 12, cents: 0 });
        let c = find(&p, id).unwrap().1.clone();
        assert_eq!((c.start, c.len.0 * 2), (before.start, before.len.0));
        assert_eq!(source_region(&p, &c), source_region(&p, &before));
        // Warped, its length does not change.
        warp_on(&mut p, id);
        set_pitch(&mut p, id, Pitch { semitones: -7, cents: 20 });
        let w = find(&p, id).unwrap().1;
        assert_eq!((w.len, source_region(&p, w)), (before.len, source_region(&p, &before)));
    }

    #[test]
    fn warping_keeps_the_region_and_bpm_scales_the_length() {
        let q = Ticks::quarters;
        let (mut p, t, id) = project_with_clip();
        set_source_edge(&mut p, id, Edge::Start, 48_000);
        let before = find(&p, id).unwrap().1.clone();
        warp_on(&mut p, id);
        let c = find(&p, id).unwrap().1.clone();
        assert_eq!((c.start, c.len, source_region(&p, &c)), (before.start, before.len, (48_000, 480_000)));
        // Taken as 60 BPM instead of 120: half as many beats for the same audio.
        set_clip_bpm(&mut p, id, 60.0);
        let c = find(&p, id).unwrap().1.clone();
        assert_eq!((c.start, c.len, source_region(&p, &c)), (before.start, q(9), (48_000, 480_000)));
        // Two beats of the clip are two seconds of the file.
        split(&mut p, &[t], before.start + q(2));
        let right = p.track(t).unwrap().clips[1].clone();
        assert_eq!(source_region(&p, &right), (144_000, 480_000));
        // Without warp, the right part keeps its audio: seven seconds, fourteen beats at 120.
        set_warp(&mut p, right.id, None, WarpMode::Beats);
        let c = find(&p, right.id).unwrap().1;
        assert_eq!((c.len, source_region(&p, c)), (q(14), (144_000, 480_000)));
        assert!(lanes_are_valid(&p));
    }

    #[test]
    fn stretching_moves_one_edge_and_keeps_the_audio() {
        let q = Ticks::quarters;
        let (mut p, _, id) = project_with_clip();
        warp_on(&mut p, id);
        let c = find(&p, id).unwrap().1.clone();
        let region = source_region(&p, &c);
        stretch(&mut p, id, Edge::Start, c.start + q(2), Ticks(1));
        let d = find(&p, id).unwrap().1.clone();
        assert_eq!((d.start, d.end(), source_region(&p, &d)), (c.start + q(2), c.end(), region));
        stretch(&mut p, id, Edge::End, c.end() + q(4), Ticks(1));
        let e = find(&p, id).unwrap().1.clone();
        assert_eq!((e.start, e.end(), source_region(&p, &e)), (d.start, c.end() + q(4), region));
    }

    #[test]
    fn grouping_moves_tracks_together() {
        let mut p = Project::default();
        let t: Vec<TrackId> = (0..4).map(|_| add_track(&mut p, TrackKind::Audio, None)).collect();
        let order = |p: &Project| p.tracks.iter().map(|t| t.id).collect::<Vec<_>>();
        let g = group_tracks(&mut p, &[t[1], t[3]]).unwrap();
        assert_eq!(order(&p), [t[0], g, t[1], t[3], t[2]]);
        assert_eq!(p.track(t[3]).unwrap().parent, Some(g));
        // A group inside it.
        let h = group_tracks(&mut p, &[t[3]]).unwrap();
        assert_eq!(order(&p), [t[0], g, t[1], h, t[3], t[2]]);
        assert_eq!(p.depth(t[3]), 2);
        // Not inside itself.
        assert!(!move_tracks(&mut p, &[g], Some(t[3]), Some(h)));
        assert!(move_tracks(&mut p, &[g], Some(t[0]), None));
        assert_eq!(order(&p), [g, t[1], h, t[3], t[0], t[2]]);
        ungroup(&mut p, g);
        assert_eq!(order(&p), [t[1], h, t[3], t[0], t[2]]);
        assert_eq!(p.track(h).unwrap().parent, None);
        delete_tracks(&mut p, &[h]);
        assert_eq!(order(&p), [t[1], t[0], t[2]]);
    }

    fn sig(n: u8, d: u8) -> Signature {
        Signature::new(n, d).unwrap()
    }

    #[test]
    fn incomplete_bars_are_deleted_or_completed() {
        let q = Ticks::quarters;
        let (mut p, _, _) = project_with_clip();
        set_signature(&mut p, q(6), sig(3, 4));
        let loc = add_locator(&mut p, q(10));
        assert_eq!(incomplete_bar(&p.meter, q(6)), Some((TickRange { start: q(4), len: q(2) }, q(2))));
        let mut done = p.clone();
        complete_bar(&mut done, q(6));
        assert_eq!(done.meter.changes, vec![SignatureChange { at: q(8), signature: sig(3, 4) }]);
        assert_eq!((done.locators[0].id, done.locators[0].at), (loc, q(12)));
        assert!(lanes_are_valid(&done));
        delete_incomplete_bar(&mut p, q(6));
        assert_eq!(p.meter.changes, vec![SignatureChange { at: q(4), signature: sig(3, 4) }]);
        assert_eq!(p.locators[0].at, q(8));
        assert_eq!(incomplete_bar(&p.meter, q(4)), None);
    }

    #[test]
    fn time_commands_carry_signatures() {
        let q = Ticks::quarters;
        let (mut p, _, _) = project_with_clip();
        set_signature(&mut p, q(4), sig(3, 4));
        set_signature(&mut p, q(7), sig(4, 4));
        let bar = copy_time(&p, TickRange { start: q(4), len: q(3) });
        paste_time(&mut p, &bar, q(11));
        let at = |p: &Project, t| p.meter.signature_at(q(t));
        assert_eq!((at(&p, 11), at(&p, 13), at(&p, 14)), (sig(3, 4), sig(3, 4), sig(4, 4)));
        // Deleting the change to 3/4 with half its bar keeps 3/4 for the rest.
        delete_time(&mut p, TickRange { start: q(10), len: q(2) });
        assert_eq!(at(&p, 10), sig(3, 4));
    }

    #[test]
    fn insert_and_delete_time_are_inverse() {
        let (mut p, _, _) = project_with_clip();
        let before = p.clone();
        insert_time(&mut p, Ticks::quarters(10), Ticks::quarters(3));
        delete_time(&mut p, TickRange { start: Ticks::quarters(10), len: Ticks::quarters(3) });
        // Same layout; the split leaves two clips that play the same audio.
        assert_eq!(p.track(TrackId(1)).unwrap().clips.len(), 2);
        assert_eq!(p.content_end(), before.content_end());
    }

    #[derive(Debug, Clone)]
    enum Op {
        Split(usize, i64),
        Move(usize, i64, isize, bool),
        Resize(usize, bool, i64),
        Delete(usize, i64, i64),
        Duplicate(usize, i64, i64),
        Crop(usize, i64, i64),
        InsertTime(i64, i64),
        DeleteTime(i64, i64),
        Fade(usize, bool, i64),
        AddTrack,
        Take(usize),
        Comp(usize, i64, i64),
        Swap(usize, i64, i64, bool),
        MoveSplit(usize, i64, i64),
        Group(usize, usize),
        Ungroup(usize),
        MoveTrack(usize, usize),
        DuplicateTrack(usize),
        Warp(usize, bool),
        Bpm(usize, i64),
        Slide(usize, i64),
        Stretch(usize, bool, i64),
        Loop(usize, bool),
        Brace(usize, i64, i64),
        Pitch(usize, i8),
        Marker(usize, i64, i64),
        Unmark(usize, usize),
        LoopFrames(usize, i64, i64),
    }

    fn warp_of(p: &Project, id: PlacementId) -> Option<(i64, Warp)> {
        let c = find(p, id)?.1;
        Some((p.assets.get(&c.clip.audio()?.0)?.frames, c.clip.warp.clone()?))
    }

    fn op() -> impl Strategy<Value = Op> {
        let q = 0i64..64;
        prop_oneof![
            (0usize..8, q.clone()).prop_map(|(c, t)| Op::Split(c, t)),
            (0usize..8, -16i64..16, -2isize..3, any::<bool>()).prop_map(|(c, d, k, cp)| Op::Move(c, d, k, cp)),
            (0usize..8, any::<bool>(), q.clone()).prop_map(|(c, s, t)| Op::Resize(c, s, t)),
            (0usize..3, q.clone(), 1i64..16).prop_map(|(t, a, l)| Op::Delete(t, a, l)),
            (0usize..3, q.clone(), 1i64..16).prop_map(|(t, a, l)| Op::Duplicate(t, a, l)),
            (0usize..3, q.clone(), 1i64..16).prop_map(|(t, a, l)| Op::Crop(t, a, l)),
            (q.clone(), 1i64..8).prop_map(|(a, l)| Op::InsertTime(a, l)),
            (q.clone(), 1i64..8).prop_map(|(a, l)| Op::DeleteTime(a, l)),
            (0usize..8, any::<bool>(), 0i64..8).prop_map(|(c, i, l)| Op::Fade(c, i, l)),
            Just(Op::AddTrack),
            (0usize..3).prop_map(Op::Take),
            (0usize..8, q.clone(), 1i64..16).prop_map(|(t, a, l)| Op::Comp(t, a, l)),
            (0usize..3, q.clone(), 1i64..16, any::<bool>()).prop_map(|(t, a, l, f)| Op::Swap(t, a, l, f)),
            (0usize..3, q.clone(), q.clone()).prop_map(|(t, a, b)| Op::MoveSplit(t, a, b)),
            (0usize..6, 0usize..6).prop_map(|(a, b)| Op::Group(a, b)),
            (0usize..6).prop_map(Op::Ungroup),
            (0usize..6, 0usize..7).prop_map(|(a, b)| Op::MoveTrack(a, b)),
            (0usize..6).prop_map(Op::DuplicateTrack),
            (0usize..8, any::<bool>()).prop_map(|(c, on)| Op::Warp(c, on)),
            (0usize..8, 40i64..240).prop_map(|(c, b)| Op::Bpm(c, b)),
            (0usize..8, 0i64..100, -12i64..12).prop_map(|(c, f, d)| Op::Marker(c, f, d)),
            (0usize..8, 0usize..4).prop_map(|(c, i)| Op::Unmark(c, i)),
            (0usize..8, 0i64..80, 1i64..20).prop_map(|(c, a, n)| Op::LoopFrames(c, a, n)),
            (0usize..8, -100_000i64..100_000).prop_map(|(c, f)| Op::Slide(c, f)),
            (0usize..8, any::<bool>(), 0i64..64).prop_map(|(c, e, t)| Op::Stretch(c, e, t)),
            (0usize..8, any::<bool>()).prop_map(|(c, on)| Op::Loop(c, on)),
            (0usize..8, -8i64..16, 1i64..9).prop_map(|(c, a, l)| Op::Brace(c, a, l)),
            (0usize..8, -24i8..24).prop_map(|(c, st)| Op::Pitch(c, st)),
        ]
    }

    fn nth_clip(p: &Project, n: usize) -> Option<PlacementId> {
        let all: Vec<PlacementId> =
            p.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1).map(|c| c.id).collect();
        (!all.is_empty()).then(|| all[n % all.len()])
    }

    fn nth_track(p: &Project, n: usize) -> TrackId {
        let all = p.lane_ids();
        all[n % all.len()]
    }

    fn apply(p: &mut Project, op: &Op) {
        let q = Ticks::quarters;
        match *op {
            Op::Split(c, t) => {
                if let Some(id) = nth_clip(p, c) {
                    let tid = find(p, id).map(|x| x.0).unwrap();
                    split(p, &[tid], q(t));
                }
            }
            Op::Move(c, d, k, cp) => {
                if let Some(id) = nth_clip(p, c) {
                    let rows = p.lane_ids();
                    move_clips_among(p, &rows, &[id], q(d), k, cp);
                }
            }
            Op::Resize(c, s, t) => {
                if let Some(id) = nth_clip(p, c) {
                    resize(p, id, if s { Edge::Start } else { Edge::End }, q(t), Ticks(PPQ_16));
                }
            }
            Op::Delete(t, a, l) => {
                let tid = nth_track(p, t);
                delete(p, &[tid], TickRange { start: q(a), len: q(l) });
            }
            Op::Duplicate(t, a, l) => {
                let tid = nth_track(p, t);
                duplicate(p, &[tid], TickRange { start: q(a), len: q(l) });
            }
            Op::Crop(t, a, l) => {
                let tid = nth_track(p, t);
                crop(p, &[tid], TickRange { start: q(a), len: q(l) });
            }
            Op::InsertTime(a, l) => insert_time(p, q(a), q(l)),
            Op::DeleteTime(a, l) => delete_time(p, TickRange { start: q(a), len: q(l) }),
            Op::Fade(c, i, l) => {
                if let Some(id) = nth_clip(p, c) {
                    set_fade(p, id, i, q(l), 0.0);
                }
            }
            Op::Warp(c, on) => {
                if let Some(id) = nth_clip(p, c) {
                    let map = song_map(p, id).filter(|_| on);
                    set_warp(p, id, map, WarpMode::Beats);
                }
            }
            Op::Bpm(c, b) => {
                if let Some(id) = nth_clip(p, c) {
                    set_clip_bpm(p, id, b as f64);
                }
            }
            Op::Stretch(c, start, t) => {
                if let Some(id) = nth_clip(p, c) {
                    let edge = if start { Edge::Start } else { Edge::End };
                    stretch(p, id, edge, Ticks(Ticks::beat(16).0 * t), Ticks(1));
                }
            }
            Op::Loop(c, on) => {
                if let Some(id) = nth_clip(p, c) {
                    set_loop(p, id, on);
                }
            }
            Op::Brace(c, a, l) => {
                if let Some(id) = nth_clip(p, c) {
                    set_brace(p, id, TickRange { start: q(a), len: q(l) });
                }
            }
            Op::Pitch(c, semitones) => {
                if let Some(id) = nth_clip(p, c) {
                    set_pitch(p, id, Pitch { semitones, cents: 0 });
                }
            }
            Op::Marker(c, f, d) => {
                if let Some(id) = nth_clip(p, c)
                    && let Some((frames, w)) = warp_of(p, id)
                {
                    let f = frames * f / 100;
                    let map = w.map.with_marker(f).unwrap_or(w.map);
                    set_markers(p, id, map.moved(&[f], Ticks(Ticks::beat(16).0 * d)));
                    if d == 0 {
                        set_zero(p, id, f as f64);
                    }
                }
            }
            Op::Unmark(c, i) => {
                if let Some(id) = nth_clip(p, c)
                    && let Some((_, w)) = warp_of(p, id)
                    && let Some(m) = w.map.markers().get(i)
                    && let Some(map) = w.map.without(&[m.frame])
                {
                    set_markers(p, id, map);
                }
            }
            Op::LoopFrames(c, a, n) => {
                if let Some(id) = nth_clip(p, c)
                    && let Some((frames, _)) = warp_of(p, id)
                {
                    let at = |k: i64| frames * k / 100;
                    loop_frames(p, id, (at(a), at(a + n)), q(n));
                }
            }
            Op::Slide(c, f) => {
                if let Some(id) = nth_clip(p, c) {
                    slide_content(p, id, f);
                }
            }
            Op::Group(a, b) => {
                let ids: Vec<TrackId> = [a, b].iter().filter_map(|i| p.tracks.get(*i)).map(|t| t.id).collect();
                group_tracks(p, &ids);
            }
            Op::Ungroup(i) => {
                if let Some(id) = p.tracks.get(i).map(|t| t.id) {
                    ungroup(p, id);
                }
            }
            Op::MoveTrack(a, b) => {
                if let Some(id) = p.tracks.get(a).map(|t| t.id) {
                    let before = p.tracks.get(b).map(|t| t.id);
                    let parent = p.tracks.get(b).and_then(|t| t.parent);
                    move_tracks(p, &[id], before, parent);
                }
            }
            Op::DuplicateTrack(i) => {
                if p.tracks.len() < 12
                    && let Some(id) = p.tracks.get(i).map(|t| t.id)
                {
                    duplicate_track(p, id);
                }
            }
            Op::Take(t) => {
                let tid = p.tracks[t % p.tracks.len()].id;
                if let Some(l) = p.track(tid).and_then(|t| t.lanes.first()).map(|l| l.id) {
                    comp::duplicate_lane(p, l);
                } else if let Some(l) = comp::insert_lane(p, tid) {
                    let c = copy(p, &[tid], TickRange { start: q(0), len: q(64) });
                    paste(p, &c, l, q(1));
                }
            }
            Op::Comp(t, a, l) => {
                let lane = nth_track(p, t);
                comp::copy_to_main(p, lane, TickRange { start: q(a), len: q(l) });
            }
            Op::Swap(t, a, l, f) => {
                let tid = p.tracks[t % p.tracks.len()].id;
                comp::swap(p, tid, TickRange { start: q(a), len: q(l) }, f);
            }
            Op::MoveSplit(t, i, to) => {
                let tid = p.tracks[t % p.tracks.len()].id;
                let used = comp::used(p, tid);
                if let Some(u) = used.get(i as usize % used.len().max(1)) {
                    comp::move_split(p, tid, u.lane, u.range.end(), true, q(to));
                }
            }
            Op::AddTrack => {
                add_track(p, TrackKind::Audio, None);
            }
        }
    }

    const PPQ_16: i64 = crate::time::PPQ / 4;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn random_edits_keep_lanes_valid_and_undo_exactly(ops in proptest::collection::vec(op(), 1..40)) {
            let (p0, t0, _) = project_with_clip();
            let mut p0 = p0;
            let t1 = add_track(&mut p0, TrackKind::Audio, None);
            let asset = Asset { path: "b.wav".into(), rate: 44_100, channels: 1, frames: 200_000 };
            import_audio(&mut p0, t1, asset, Ticks::quarters(1), "b");
            let t2 = add_track(&mut p0, TrackKind::Midi, None);
            let c = add_midi_clip(&mut p0, t2, TickRange { start: Ticks::quarters(2), len: Ticks::quarters(5) }).unwrap();
            let note = |i: i64| crate::notes::Note::new(60, Ticks::quarters(i), Ticks::quarters(1), 100);
            edit_midi(&mut p0, c, |m| m.put((0..5).map(note)));
            let _ = t0;
            let mut h = History::new(p0.clone());
            let mut steps = 0;
            for op in &ops {
                let before = h.revision();
                h.edit("op", |p| apply(p, op));
                prop_assert!(lanes_are_valid(h.project()), "after {op:?}");
                prop_assert!(tree_is_valid(h.project()), "groups after {op:?}");
                let fits = h.project().tracks.iter().all(|t| t.clips.iter().all(|c| t.kind.holds(&c.clip)));
                prop_assert!(fits, "clip on the wrong track after {op:?}");
                prop_assert!(fades_are_valid(h.project()), "fades after {op:?}");
                prop_assert!(regions_are_in_files(h.project()), "region after {op:?}");
                if h.revision() != before {
                    steps += 1;
                }
            }
            let last = h.project().clone();
            for _ in 0..steps {
                prop_assert!(h.undo());
            }
            prop_assert_eq!(h.project(), &p0);
            for _ in 0..steps {
                prop_assert!(h.redo());
            }
            prop_assert_eq!(h.project(), &last);
        }
    }

    fn regions_are_in_files(p: &Project) -> bool {
        p.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1).all(|c| {
            let Some((asset, offset)) = c.clip.audio() else { return c.clip.midi().unwrap().is_valid() };
            if c.clip.warp.as_ref().is_some_and(|w| w.looped) {
                // A loop may go beyond the file.
                return frame_at(p, c, c.start).round() as i64 == offset;
            }
            let (a, b) = source_region(p, c);
            // An unwarped clip may be off by the rounding of one sample when it is moved; one that
            // is transposed, by one more each time it is cut.
            let speed = c.clip.speed();
            let one = if speed == 1.0 { 1 } else { speed.ceil() as i64 + 20 };
            a >= -one && b <= p.assets[&asset].frames + one && a == offset
        })
    }

    fn fades_are_valid(p: &Project) -> bool {
        p.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1).all(|c| {
            let f = c.clip.fades;
            f.fade_in >= Ticks::ZERO && f.fade_out >= Ticks::ZERO && f.fade_in + f.fade_out <= c.len
        })
    }

    fn effect(instrument: bool) -> DeviceKind {
        use crate::plugin::{Plugin, PluginFormat, PluginId};
        let id = PluginId { format: PluginFormat::Vst3, uid: "1".into(), name: "E".into(), vendor: "V".into() };
        DeviceKind::Plugin(Box::new(Plugin::new(id, instrument)))
    }

    #[test]
    fn devices_move_copy_and_go() {
        let mut p = Project::default();
        let (a, b) = (add_track(&mut p, TrackKind::Audio, None), add_track(&mut p, TrackKind::Audio, None));
        let [x, y, z] = [0, 1, 2].map(|i| insert_device(&mut p, a, i, effect(false)).unwrap());
        assert_eq!(insert_device(&mut p, a, 0, effect(true)), None);
        let ids = |p: &Project, t| p.track(t).unwrap().chain.iter().map(|d| d.id).collect::<Vec<_>>();
        place_devices(&mut p, &[x], a, 2, false);
        assert_eq!(ids(&p, a), [y, x, z]);
        // The connections to an extra output follow the device.
        let c = add_track(&mut p, TrackKind::Audio, None);
        let tap = Tap::Aux { device: x, bus: 1 };
        track_mut(&mut p, c).unwrap().routing.input = Input::Track { track: a, tap };
        let copy = place_devices(&mut p, &[x, z], b, 0, true);
        assert_eq!(ids(&p, b), copy);
        assert!(!copy.contains(&x));
        place_devices(&mut p, &[x], b, 9, false);
        assert_eq!(ids(&p, a), [y, z]);
        assert_eq!(p.track(c).unwrap().routing.input, Input::Track { track: b, tap });
        delete_devices(&mut p, &[x]);
        assert_eq!(p.track(c).unwrap().routing.input, Input::None);
    }

    #[test]
    fn a_device_does_not_move_where_its_sidechain_would_loop() {
        let mut p = Project::default();
        let (a, b) = (add_track(&mut p, TrackKind::Audio, None), add_track(&mut p, TrackKind::Audio, None));
        let x = insert_device(&mut p, a, 0, effect(false)).unwrap();
        device_mut(&mut p, x).unwrap().sidechain = Some(SideChain::new(b, Tap::PostFx));
        track_mut(&mut p, a).unwrap().routing.output = Output::Track(b);
        track_mut(&mut p, b).unwrap().routing.monitor = crate::mixer::Monitor::In;
        assert!(crate::mixer::has_cycle(&p));
        track_mut(&mut p, a).unwrap().routing.output = Output::Main;
        assert!(place_devices(&mut p, &[x], b, 0, false).is_empty());
        assert_eq!(p.track(a).unwrap().chain.len(), 1);
    }
}
