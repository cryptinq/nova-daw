//! Changes to racks: grouping devices, moving chains, mapping macros, keeping variations.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::arrangement::{Device, DeviceId, DeviceKind};
use crate::automation::{self, ParamId};
use crate::edit::{Home, accepts, device_mut, devices_at, find_device, home_of, insert_device, place_devices, rack_of};
use crate::mixer::MIN_DB;
use crate::native::Role;
use crate::project::Project;
use crate::rack::{self, Chain, MACROS, MAX_CHAINS, MAX_RETURNS, Mapping, Rack, RackKind, Variation};

fn rack_mut(p: &mut Project, id: DeviceId) -> Option<&mut Rack> {
    device_mut(p, id)?.rack_mut()
}

fn rack(p: &Project, id: DeviceId) -> Option<&Rack> {
    find_device(p, id)?.1.rack()
}

/// The kind of rack that holds devices of these roles.
fn kind_for(roles: impl Iterator<Item = Role> + Clone) -> RackKind {
    if roles.clone().all(|r| r == Role::Midi) {
        RackKind::Midi
    } else if roles.clone().all(|r| r == Role::Audio) {
        RackKind::Audio
    } else {
        RackKind::Instrument
    }
}

/// Puts devices of one place in a new rack, in one chain. Those between them go with them.
/// `drum`: a Drum Rack, for an instrument.
pub fn group(p: &mut Project, ids: &[DeviceId], drum: bool) -> Option<DeviceId> {
    let (home, _) = home_of(p, *ids.first()?)?;
    let all = devices_at(p, home)?;
    let place = |id: &DeviceId| all.iter().position(|d| d.id == *id);
    let places: Vec<usize> = ids.iter().filter_map(place).collect();
    let (from, to) = (*places.iter().min()?, *places.iter().max()?);
    let inside: Vec<Arc<Device>> = all[from..=to].to_vec();
    let color = home_color(p, home);
    let kind = if drum { RackKind::Drum } else { kind_for(inside.iter().map(|d| d.kind.role())) };
    let mut r = Rack::new(kind);
    let mut chain = Chain::new(DeviceId(p.alloc_id()), String::new(), color);
    if drum {
        chain.receive = Some(crate::rack::FIRST_PAD);
    }
    chain.devices = inside.clone();
    r.chains.push(chain);
    let id = DeviceId(p.alloc_id());
    let rack = Arc::new(Device { id, on: true, kind: DeviceKind::Rack(Box::new(r)), sidechain: None });
    let l = crate::edit::devices_at_mut(p, home)?;
    l.splice(from..=to, [rack]);
    Some(id)
}

fn home_color(p: &Project, home: Home) -> u8 {
    match home {
        Home::Track(t) => p.track(t).map_or(0, |t| t.color),
        Home::Chain(c) => rack_of(p, c).and_then(|d| d.rack()?.chain(c)).map_or(0, |c| c.color),
    }
}

/// Whether a rack can be undone: it has one chain.
pub fn can_ungroup(p: &Project, id: DeviceId) -> bool {
    rack(p, id).is_some_and(|r| r.chains.len() == 1 && r.returns.is_empty())
}

/// Puts the devices of a rack of one chain where the rack was. Returns them.
pub fn ungroup(p: &mut Project, id: DeviceId) -> Vec<DeviceId> {
    if !can_ungroup(p, id) {
        return Vec::new();
    }
    let Some((home, i)) = home_of(p, id) else { return Vec::new() };
    let inside = rack(p, id).map(|r| r.chains[0].devices.clone()).unwrap_or_default();
    let ids = inside.iter().map(|d| d.id).collect();
    if let Some(l) = crate::edit::devices_at_mut(p, home) {
        l.splice(i..=i, inside);
    }
    crate::edit::follow_devices(p);
    ids
}

/// Adds an empty chain, `returns`: among the returns of a Drum Rack.
pub fn add_chain(p: &mut Project, id: DeviceId, returns: bool) -> Option<DeviceId> {
    let color = home_color(p, home_of(p, id)?.0);
    let new = DeviceId(p.alloc_id());
    let r = rack_mut(p, id)?;
    let mut chain = Chain::new(new, String::new(), color);
    if returns {
        if r.kind != RackKind::Drum || r.returns.len() >= MAX_RETURNS {
            return None;
        }
        r.returns.push(chain);
        r.chains.iter_mut().for_each(|c| c.sends.push(MIN_DB));
    } else {
        if r.chains.len() >= MAX_CHAINS {
            return None;
        }
        chain.sends = vec![MIN_DB; r.returns.len()];
        take_pad(r, &mut chain, false);
        r.chains.push(chain);
    }
    Some(new)
}

/// In a Drum Rack, a chain that comes gets a pad of its own.
fn take_pad(r: &Rack, c: &mut Chain, copied: bool) {
    let free = |n: u8| copied && r.pad(n).next().is_none();
    if r.kind == RackKind::Drum && !c.receive.is_some_and(free) {
        let after = c.receive.map_or(rack::FIRST_PAD, |n| n.saturating_add(1).min(127));
        c.receive = r.free_pad(after).or(c.receive);
    }
}

/// Deletes chains; the sends to a return go with it.
pub fn delete_chains(p: &mut Project, ids: &[DeviceId]) {
    for id in ids {
        let Some(owner) = rack_of(p, *id).map(|d| d.id) else { continue };
        let Some(r) = rack_mut(p, owner) else { continue };
        take_chain(r, *id);
    }
    crate::edit::follow_devices(p);
}

fn take_chain(r: &mut Rack, id: DeviceId) -> Option<Chain> {
    if let Some(i) = r.returns.iter().position(|c| c.id == id) {
        for c in &mut r.chains {
            if i < c.sends.len() {
                c.sends.remove(i);
            }
        }
        return Some(r.returns.remove(i));
    }
    let i = r.chains.iter().position(|c| c.id == id)?;
    Some(r.chains.remove(i))
}

/// Puts copies of a chain after it. Returns the copies.
pub fn duplicate_chains(p: &mut Project, ids: &[DeviceId]) -> Vec<DeviceId> {
    let mut new = Vec::new();
    for id in ids {
        let Some(owner) = rack_of(p, *id).cloned() else { continue };
        let Some(r) = owner.rack() else { continue };
        let Some(i) = r.chains.iter().position(|c| c.id == *id).filter(|_| r.chains.len() < MAX_CHAINS) else {
            continue;
        };
        let mut renamed = BTreeMap::new();
        let mut copy = rack::copy_chain(&r.chains[i], &mut || p.alloc_id(), &mut renamed);
        if copy.receive.is_some() {
            take_pad(r, &mut copy, true);
        }
        new.push(copy.id);
        // What macros move in it, they move in the copy.
        let inside = |m: &&Mapping| m.target.device().is_some_and(|d| renamed.contains_key(&d));
        let maps: Vec<Mapping> =
            r.maps.iter().filter(inside).map(|m| Mapping { target: m.target.renamed(&renamed), ..*m }).collect();
        if let Some(r) = rack_mut(p, owner.id) {
            r.chains.insert(i + 1, copy);
            r.maps.extend(maps);
        }
    }
    new
}

/// Adds copies of chains taken earlier at the end of a rack. Empty when one is refused there.
pub fn paste_chains(p: &mut Project, chains: &[Chain], id: DeviceId) -> Vec<DeviceId> {
    let takes = |r: &Rack| {
        r.chains.len() + chains.len() <= MAX_CHAINS
            && chains.iter().flat_map(|c| &c.devices).all(|d| r.kind.takes(d.kind.role()))
    };
    let Some(sends) = rack(p, id).filter(|r| takes(r)).map(|r| r.returns.len()) else { return Vec::new() };
    let mut new = Vec::new();
    for c in chains {
        let mut c = rack::copy_chain(c, &mut || p.alloc_id(), &mut BTreeMap::new());
        c.sends.resize(sends, MIN_DB);
        rack::each_mut(&mut c.devices, &|d| d.sidechain.is_some(), &mut |d| d.sidechain = None);
        new.push(c.id);
        if let Some(r) = rack_mut(p, id) {
            take_pad(r, &mut c, true);
            r.chains.push(c);
        }
    }
    new
}

/// Moves chains in front of `index` of a rack. `false` when one of them is refused there.
pub fn move_chains(p: &mut Project, ids: &[DeviceId], to: DeviceId, index: usize) -> bool {
    let Some(r) = rack(p, to) else { return false };
    let all: Vec<(DeviceId, Chain)> = ids
        .iter()
        .filter_map(|id| {
            let d = rack_of(p, *id)?;
            let r = d.rack()?;
            Some((d.id, r.chains.iter().find(|c| c.id == *id)?.clone()))
        })
        .collect();
    let refused =
        |c: &Chain| rack::find(&c.devices, to).is_some() || c.devices.iter().any(|d| !r.kind.takes(d.kind.role()));
    let coming = all.iter().filter(|(from, _)| *from != to).count();
    if all.is_empty() || all.iter().any(|(_, c)| refused(c)) || r.chains.len() + coming > MAX_CHAINS {
        return false;
    }
    let before = r.chains.iter().take(index).filter(|c| !ids.contains(&c.id)).count();
    let sends = r.returns.len();
    // Refused when a side-chain would loop.
    crate::mixer::try_edit(p, |p| {
        for (from, c) in &all {
            if let Some(r) = rack_mut(p, *from) {
                r.chains.retain(|x| x.id != c.id);
            }
        }
        if let Some(r) = rack_mut(p, to) {
            let chains = all.iter().map(|(from, c)| {
                let mut c = c.clone();
                if *from != to {
                    c.sends = vec![MIN_DB; sends];
                }
                c
            });
            let chains: Vec<Chain> = chains.collect();
            for (k, (mut c, (from, _))) in chains.into_iter().zip(&all).enumerate() {
                if *from != to {
                    take_pad(r, &mut c, true);
                }
                r.chains.insert(before + k, c);
            }
        }
        crate::edit::follow_devices(p);
    })
}

/// Moves chains to a track or to another chain, in a rack like theirs. Returns that rack.
pub fn move_chains_out(p: &mut Project, ids: &[DeviceId], home: Home, index: usize) -> Option<DeviceId> {
    let owner = rack_of(p, *ids.first()?)?;
    let kind = owner.rack()?.kind;
    // Not inside one of themselves.
    if let Home::Chain(c) = home
        && (ids.contains(&c)
            || ids.iter().any(|id| devices_at(p, Home::Chain(*id)).is_some_and(|l| rack::find(l, c).is_some())))
    {
        return None;
    }
    if !accepts(p, home, kind.role()) {
        return None;
    }
    let new = insert_device(p, home, index, DeviceKind::Rack(Box::new(Rack::new(kind))))?;
    move_chains(p, ids, new, 0).then_some(new)
}

/// Puts devices in a new chain of a rack, moved or copied. Returns the chain.
pub fn chain_of(p: &mut Project, ids: &[DeviceId], to: DeviceId, copy: bool) -> Option<DeviceId> {
    let new = add_chain(p, to, false)?;
    let placed = place_devices(p, ids, Home::Chain(new), 0, copy);
    if placed.is_empty() {
        delete_chains(p, &[new]);
        return None;
    }
    Some(new)
}

/// What the zones of the selector of these chains become when they share its range.
pub fn spread_select(p: &mut Project, ids: &[DeviceId], each: Option<u8>) {
    let n = ids.len();
    for (i, id) in ids.iter().enumerate() {
        let (lo, hi) = match each {
            Some(len) => {
                let lo = (i * usize::from(len)).min(127);
                (lo, (lo + usize::from(len) - 1).min(127))
            }
            None => (i * 128 / n, ((i + 1) * 128 / n).saturating_sub(1)),
        };
        if let Some(c) = crate::edit::chain_mut(p, *id) {
            c.select = rack::Zone { lo: lo as u8, hi: hi.max(lo) as u8, fade_lo: 0, fade_hi: 0 };
        }
    }
}

// ---- Macros ----

/// Makes a macro move a parameter over all its range. The parameter goes where the macro is,
/// or the macro where the parameter was when it moved nothing yet.
pub fn map(p: &mut Project, id: DeviceId, index: u8, target: ParamId) {
    let Some((track, d)) = find_device(p, id) else { return };
    let Some(r) = d.rack() else { return };
    let first = !r.maps.iter().any(|m| m.index == index);
    let inside = target.device().is_some_and(|x| r.holds(x));
    let now = p.track(track).and_then(|t| automation::value(t, target));
    // The outermost rack wins: a parameter has one macro.
    if !inside || usize::from(index) >= MACROS || p.track(track).is_some_and(|t| t.mapped(target).is_some()) {
        return;
    }
    if let Some(r) = rack_mut(p, id) {
        r.maps.push(Mapping { index, target, min: 0.0, max: 1.0 });
        r.shown = r.shown.max(index + 1);
        if let (true, Some(v)) = (first, now) {
            r.macros[usize::from(index)].value = v;
        }
    }
}

pub fn unmap(p: &mut Project, id: DeviceId, target: ParamId) {
    if let Some(r) = rack_mut(p, id) {
        r.maps.retain(|m| m.target != target);
    }
}

/// Moves by chance every macro that moves something, except those that are left out.
/// `draw` gives numbers from 0 to 1.
pub fn randomize(p: &mut Project, id: DeviceId, mut draw: impl FnMut() -> f64) {
    let Some(r) = rack_mut(p, id) else { return };
    for k in 0..usize::from(r.shown) {
        let used = r.maps.iter().any(|m| usize::from(m.index) == k);
        if used && !r.macros[k].no_random {
            r.macros[k].value = draw();
        }
    }
}

/// Keeps where the macros are, as a new variation or in place of one.
pub fn store_variation(p: &mut Project, id: DeviceId, over: Option<usize>, name: impl FnOnce(usize) -> String) {
    let Some(r) = rack_mut(p, id) else { return };
    let values = r.macros.iter().map(|m| m.value).collect();
    match over.and_then(|i| r.variations.get_mut(i)) {
        Some(v) => v.values = values,
        None => {
            let name = name(r.variations.len() + 1);
            r.variations.push(Variation { name, values });
        }
    }
}

pub fn recall_variation(p: &mut Project, id: DeviceId, i: usize) {
    let Some(r) = rack_mut(p, id) else { return };
    let Some(v) = r.variations.get(i) else { return };
    for (m, v) in r.macros.iter_mut().zip(&v.values).filter(|(m, _)| !m.no_variation) {
        m.value = *v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::{Probe, TrackKind};
    use crate::edit::{add_track, chain_mut};
    use crate::native::{Model, Native, utility};

    fn native(m: Model) -> DeviceKind {
        DeviceKind::Native(Box::new(Native::new(m)))
    }

    #[test]
    fn devices_are_grouped_and_ungrouped() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Midi, None);
        let [a, b, c] = [native(Model::Pitch), DeviceKind::Probe(Probe::Keys), native(Model::Utility)]
            .map(|k| insert_device(&mut p, t, 9, k).unwrap());
        let ids = |p: &Project| p.track(t).unwrap().chain.iter().map(|d| d.id).collect::<Vec<_>>();
        let kind = |p: &Project, id| rack(p, id).unwrap().kind;
        let before = p.clone();
        let m = group(&mut p, &[a], false).unwrap();
        let e = group(&mut p, &[c], false).unwrap();
        assert_eq!((kind(&p, m), kind(&p, e)), (RackKind::Midi, RackKind::Audio));
        // The instrument between them goes with them, in a rack that holds the other two.
        let all = group(&mut p, &[m, e], false).unwrap();
        assert_eq!((ids(&p), kind(&p, all)), (vec![all], RackKind::Instrument));
        assert_eq!(ungroup(&mut p, all), [m, b, e]);
        assert_eq!((ungroup(&mut p, m), ungroup(&mut p, e)), (vec![a], vec![c]));
        assert_eq!(p.tracks, before.tracks);
        // Several chains stay together.
        let r = group(&mut p, &[a, b, c], false).unwrap();
        add_chain(&mut p, r, false).unwrap();
        assert!(ungroup(&mut p, r).is_empty());
    }

    #[test]
    fn chains_move_and_multiply() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Audio, None);
        let other = add_track(&mut p, TrackKind::Audio, None);
        let u = insert_device(&mut p, t, 0, native(Model::Utility)).unwrap();
        let v = insert_device(&mut p, t, 1, native(Model::Utility)).unwrap();
        let r = group(&mut p, &[u], false).unwrap();
        let first = rack(&p, r).unwrap().chains[0].id;
        let target = ParamId::Device(u, utility::WIDTH as u32);
        map(&mut p, r, 2, target);
        // A macro that moved nothing goes where the parameter is.
        assert_eq!(rack(&p, r).unwrap().macros[2].value, 0.25);
        map(&mut p, r, 3, target);
        assert_eq!(rack(&p, r).unwrap().maps.len(), 1);
        // The copy is moved by the same macro.
        let copy = duplicate_chains(&mut p, &[first])[0];
        assert_eq!(rack(&p, r).unwrap().maps.len(), 2);
        let third = chain_of(&mut p, &[v], r, false).unwrap();
        let order = |p: &Project, r| rack(p, r).unwrap().chains.iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(order(&p, r), [first, copy, third]);
        assert!(move_chains(&mut p, &[third], r, 0));
        assert_eq!(order(&p, r), [third, first, copy]);
        spread_select(&mut p, &[third, first, copy], None);
        let zones: Vec<_> = rack(&p, r).unwrap().chains.iter().map(|c| (c.select.lo, c.select.hi)).collect();
        assert_eq!(zones, [(0, 41), (42, 84), (85, 127)]);
        // On another track, a rack of their own; the macro forgets them.
        let new = move_chains_out(&mut p, &[copy], Home::Track(other), 0).unwrap();
        crate::automation::clean(&mut p);
        assert_eq!((order(&p, new), order(&p, r)), (vec![copy], vec![third, first]));
        assert_eq!(rack(&p, r).unwrap().maps.len(), 1);
        // Not inside itself.
        let inner = insert_device(&mut p, Home::Chain(copy), 0, DeviceKind::Rack(Box::new(Rack::new(RackKind::Audio))));
        assert!(!move_chains(&mut p, &[copy], inner.unwrap(), 0));
        assert!(move_chains_out(&mut p, &[copy], Home::Chain(copy), 0).is_none());
        delete_chains(&mut p, &[first, third]);
        assert!(rack(&p, r).unwrap().chains.is_empty());
    }

    #[test]
    fn returns_have_their_sends() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Midi, None);
        let r = insert_device(&mut p, t, 0, DeviceKind::Rack(Box::new(Rack::new(RackKind::Drum)))).unwrap();
        let a = add_chain(&mut p, r, false).unwrap();
        let [x, y] = [0, 1].map(|_| add_chain(&mut p, r, true).unwrap());
        chain_mut(&mut p, a).unwrap().sends[1] = -6.0;
        let b = add_chain(&mut p, r, false).unwrap();
        let sends = |p: &Project, c| rack(p, r).unwrap().chain(c).unwrap().sends.clone();
        assert_eq!((sends(&p, a), sends(&p, b)), (vec![MIN_DB, -6.0], vec![MIN_DB; 2]));
        delete_chains(&mut p, &[x]);
        assert_eq!(sends(&p, a), [-6.0]);
        assert_eq!(rack(&p, r).unwrap().returns[0].id, y);
        (0..5).for_each(|_| assert!(add_chain(&mut p, r, true).is_some()));
        assert!(add_chain(&mut p, r, true).is_none());
    }

    #[test]
    fn variations_bring_macros_back_and_chance_leaves_some_alone() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Audio, None);
        let u = insert_device(&mut p, t, 0, native(Model::Utility)).unwrap();
        let r = group(&mut p, &[u], false).unwrap();
        for (i, k) in [utility::GAIN, utility::WIDTH, utility::BALANCE].into_iter().enumerate() {
            map(&mut p, r, i as u8, ParamId::Device(u, k as u32));
        }
        let at = |p: &Project| rack(p, r).unwrap().macros.iter().take(4).map(|m| m.value).collect::<Vec<_>>();
        let first = at(&p);
        store_variation(&mut p, r, None, |n| format!("Variation {n}"));
        rack_mut(&mut p, r).unwrap().macros[0].no_random = true;
        randomize(&mut p, r, || 0.9);
        assert_eq!(at(&p), [first[0], 0.9, 0.9, 0.0]);
        store_variation(&mut p, r, None, |n| format!("Variation {n}"));
        rack_mut(&mut p, r).unwrap().macros[1].no_variation = true;
        recall_variation(&mut p, r, 0);
        assert_eq!(at(&p), [first[0], 0.9, first[2], 0.0]);
        assert_eq!(rack(&p, r).unwrap().variations[1].name, "Variation 2");
        store_variation(&mut p, r, Some(1), |_| unreachable!());
        assert_eq!(rack(&p, r).unwrap().variations[1].values[2], first[2]);
    }
}
