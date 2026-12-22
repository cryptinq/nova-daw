//! Changes to the pads of a Drum Rack: a pad is a note, and the chains that receive it.

use std::sync::Arc;

use crate::arrangement::{AssetId, Device, DeviceId, DeviceKind};
use crate::edit::{device_mut, find_device};
use crate::native::instruments::ONE_SHOT;
use crate::native::{Model, Native, Role, Sample, sampler};
use crate::project::Project;
use crate::rack::{Chain, FIRST_PAD, MAX_CHAINS, Rack, RackKind};
use crate::rack_edit;

impl Rack {
    /// The chains of a pad.
    pub fn pad(&self, note: u8) -> impl Iterator<Item = &Chain> {
        self.chains.iter().filter(move |c| c.receive == Some(note))
    }

    /// The first pad from `from` up without a chain, else the first one below.
    pub fn free_pad(&self, from: u8) -> Option<u8> {
        (from..128).chain(0..from.min(128)).find(|n| self.pad(*n).next().is_none())
    }
}

fn drum(p: &mut Project, id: DeviceId) -> Option<&mut Rack> {
    device_mut(p, id)?.rack_mut().filter(|r| r.kind == RackKind::Drum)
}

/// A new chain for a pad, with nothing in it.
pub fn add_to_pad(p: &mut Project, rack: DeviceId, note: u8) -> Option<DeviceId> {
    drum(p, rack)?;
    let c = rack_edit::add_chain(p, rack, false)?;
    crate::edit::chain_mut(p, c)?.receive = Some(note);
    Some(c)
}

/// What one pad plays goes to the other, and the other way round.
pub fn swap_pads(p: &mut Project, rack: DeviceId, a: u8, b: u8) {
    let Some(r) = drum(p, rack) else { return };
    for c in &mut r.chains {
        c.receive = match c.receive {
            Some(n) if n == a => Some(b),
            Some(n) if n == b => Some(a),
            n => n,
        };
    }
}

/// Puts the chains of two pads in a nested Instrument Rack, on the second.
pub fn layer_pads(p: &mut Project, rack: DeviceId, from: u8, to: u8) {
    let Some((_, r)) = find_device(p, rack).and_then(|(t, d)| Some((t, d.rack()?))) else { return };
    if from == to || r.pad(from).next().is_none() {
        return;
    }
    if r.pad(to).next().is_none() {
        return swap_pads(p, rack, from, to);
    }
    let on: Vec<Chain> = r.pad(to).chain(r.pad(from)).cloned().collect();
    layer(p, rack, to, on, &[from, to]);
}

/// Replaces the chains of these pads by one that plays them all.
fn layer(p: &mut Project, rack: DeviceId, note: u8, chains: Vec<Chain>, pads: &[u8]) {
    let (outer, inner) = (DeviceId(p.alloc_id()), DeviceId(p.alloc_id()));
    let Some(r) = drum(p, rack) else { return };
    let Some(first) = chains.first() else { return };
    let mut all = Chain::new(outer, String::new(), first.color);
    (all.receive, all.play, all.choke) = (Some(note), first.play, first.choke);
    all.sends = first.sends.clone();
    // A pad that is layers already takes more of them.
    let is_layers = |d: &Arc<Device>| d.on && d.rack().is_some_and(|r| r.kind == RackKind::Instrument);
    let mut nested = match &first.devices[..] {
        [d] if is_layers(d) && first.volume_db == 0.0 && first.pan == 0.0 && first.on => {
            all.name.clone_from(&first.name);
            all.name_is_auto = first.name_is_auto;
            all.devices = vec![d.clone()];
            chains[1..].to_vec()
        }
        _ => {
            let kind = DeviceKind::Rack(Box::new(Rack::new(RackKind::Instrument)));
            all.devices = vec![Arc::new(Device { id: inner, on: true, kind, sidechain: None })];
            chains
        }
    };
    for c in &mut nested {
        (c.receive, c.choke, c.solo) = (None, None, false);
        c.sends.clear();
    }
    if let Some(r) = Arc::make_mut(&mut all.devices[0]).rack_mut() {
        nested.truncate(MAX_CHAINS - r.chains.len());
        r.chains.extend(nested);
    }
    let gone = |c: &Chain| c.receive.is_some_and(|n| pads.contains(&n));
    let at = r.chains.iter().position(gone).unwrap_or(r.chains.len());
    r.chains.retain(|c| !gone(c));
    r.chains.insert(at.min(r.chains.len()), all);
    crate::edit::follow_devices(p);
}

/// A sampler that plays the whole of a sound when a pad is hit.
fn hit(asset: AssetId, frames: i64) -> Native {
    let mut n = Native::new(Model::Sampler);
    n.sample = Some(Sample::new(asset, frames));
    n.set(sampler::MODE, ONE_SHOT as f64);
    n
}

/// Puts a sound on a pad. Of a pad that has one, only the instrument changes: the effects
/// around it stay. Returns the chain.
pub fn sound_on_pad(p: &mut Project, rack: DeviceId, note: u8, asset: AssetId, frames: i64) -> Option<DeviceId> {
    let (new, kind) = (DeviceId(p.alloc_id()), DeviceKind::Native(Box::new(hit(asset, frames))));
    let there = drum(p, rack)?.pad(note).next().map(|c| c.id);
    let chain = match there {
        Some(c) => c,
        None => add_to_pad(p, rack, note)?,
    };
    let c = crate::edit::chain_mut(p, chain)?;
    let place = c.devices.iter().position(|d| d.kind.role() == Role::Instrument);
    let device = Arc::new(Device { id: new, on: true, kind, sidechain: None });
    match place {
        Some(i) => c.devices[i] = device,
        None => {
            // After what changes notes, before what changes sound.
            let i = c.devices.iter().take_while(|d| d.kind.role() == Role::Midi).count();
            c.devices.insert(i, device);
        }
    }
    crate::edit::follow_devices(p);
    Some(chain)
}

/// Puts sounds on pads from `note` up, or all of them on that one. Returns their chains.
pub fn sounds_on_pads(
    p: &mut Project,
    rack: DeviceId,
    note: u8,
    sounds: &[(AssetId, i64)],
    layered: bool,
) -> Vec<DeviceId> {
    if !layered || sounds.len() < 2 {
        let pads = (note..128).zip(sounds);
        return pads.filter_map(|(n, (a, frames))| sound_on_pad(p, rack, n, *a, *frames)).collect();
    }
    let color = drum(p, rack).and_then(|r| r.chains.first()).map_or(0, |c| c.color);
    let chains: Vec<Chain> = sounds
        .iter()
        .map(|(a, frames)| {
            let mut c = Chain::new(DeviceId(p.alloc_id()), String::new(), color);
            let kind = DeviceKind::Native(Box::new(hit(*a, *frames)));
            c.devices.push(Arc::new(Device { id: DeviceId(p.alloc_id()), on: true, kind, sidechain: None }));
            c
        })
        .collect();
    let sends = drum(p, rack).map_or(0, |r| r.returns.len());
    layer(p, rack, note, chains, &[note]);
    let new = drum(p, rack).and_then(|r| r.chains.iter_mut().find(|c| c.receive == Some(note)));
    new.map_or(Vec::new(), |c| {
        c.sends.resize(sends, crate::mixer::MIN_DB);
        vec![c.id]
    })
}

/// Where a view of sixteen pads can start, for the one that shows `note`.
pub fn page_of(note: u8) -> u8 {
    let first = FIRST_PAD % 16;
    if note < first { 0 } else { first + (note - first) / 16 * 16 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::TrackKind;
    use crate::edit::{self, Home};

    fn rig() -> (Project, DeviceId) {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let kind = DeviceKind::Rack(Box::new(Rack::new(RackKind::Drum)));
        let r = edit::insert_device(&mut p, t, 0, kind).unwrap();
        (p, r)
    }

    fn pads(p: &Project, r: DeviceId) -> Vec<(u8, usize)> {
        let r = find_device(p, r).unwrap().1.rack().unwrap();
        r.chains.iter().map(|c| (c.receive.unwrap(), c.devices.len())).collect()
    }

    #[test]
    fn sounds_fill_pads_and_leave_the_effects() {
        let (mut p, r) = rig();
        let new = sounds_on_pads(&mut p, r, 36, &[(AssetId(1), 10), (AssetId(2), 20)], false);
        assert_eq!(pads(&p, r), [(36, 1), (37, 1)]);
        for m in [Model::Reverb, Model::Pitch] {
            let at = if m == Model::Pitch { 0 } else { 9 };
            let kind = DeviceKind::Native(Box::new(Native::new(m)));
            edit::insert_device(&mut p, Home::Chain(new[0]), at, kind).unwrap();
        }
        // Again, from the same pad: the sound alone is replaced.
        sounds_on_pads(&mut p, r, 36, &[(AssetId(3), 30)], false);
        assert_eq!(pads(&p, r), [(36, 3), (37, 1)]);
        let l = edit::devices_at(&p, Home::Chain(new[0])).unwrap();
        assert_eq!(l[1].native().unwrap().sample.as_ref().unwrap().asset, AssetId(3));
        // No pad above the last one.
        assert_eq!(sounds_on_pads(&mut p, r, 127, &[(AssetId(1), 1), (AssetId(2), 1)], false).len(), 1);
    }

    #[test]
    fn pads_are_swapped_or_layered() {
        let (mut p, r) = rig();
        let c = sounds_on_pads(&mut p, r, 36, &[(AssetId(1), 10), (AssetId(2), 20), (AssetId(3), 30)], false);
        swap_pads(&mut p, r, 36, 37);
        swap_pads(&mut p, r, 38, 50);
        assert_eq!(pads(&p, r), [(37, 1), (36, 1), (50, 1)]);
        edit::chain_mut(&mut p, c[0]).unwrap().volume_db = -6.0;
        let nested = |p: &Project| {
            let r = find_device(p, r).unwrap().1.rack().unwrap();
            let c = r.pad(37).next().unwrap();
            c.devices[0].rack().unwrap().chains.iter().map(|c| c.volume_db).collect::<Vec<_>>()
        };
        layer_pads(&mut p, r, 36, 37);
        assert_eq!(pads(&p, r), [(37, 1), (50, 1)]);
        assert_eq!(nested(&p), [-6.0, 0.0]);
        // One more goes beside them, not one level deeper.
        layer_pads(&mut p, r, 50, 37);
        assert_eq!(nested(&p), [-6.0, 0.0, 0.0]);
        // Several at once.
        sounds_on_pads(&mut p, r, 40, &[(AssetId(1), 10), (AssetId(2), 20)], true);
        assert_eq!(pads(&p, r), [(37, 1), (40, 1)]);
    }

    #[test]
    fn new_chains_take_free_pads() {
        let (mut p, r) = rig();
        let a = rack_edit::add_chain(&mut p, r, false).unwrap();
        rack_edit::duplicate_chains(&mut p, &[a]);
        assert_eq!(pads(&p, r), [(36, 0), (37, 0)]);
        let kept: Vec<Chain> = find_device(&p, r).unwrap().1.rack().unwrap().chains.clone();
        rack_edit::paste_chains(&mut p, &kept, r);
        assert_eq!(pads(&p, r).iter().map(|x| x.0).collect::<Vec<_>>(), [36, 37, 38, 39]);
        assert_eq!([0, 3, 4, 36, 51, 52, 127].map(page_of), [0, 0, 4, 36, 36, 52, 116]);
    }
}
