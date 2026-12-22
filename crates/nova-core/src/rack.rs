//! Racks (`docs/spec/08-devices.md` §3): chains of devices side by side, with zones that
//! choose what each one gets, and macros that move several parameters at once.
//!
//! The parameters of a rack and of its chains have ids like those of devices, so that
//! automation, clips and macros reach them the same way.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::arrangement::{Device, DeviceId, DeviceKind, Track};
use crate::automation::ParamId;
use crate::mixer::{MAX_VOLUME_DB, level_at, level_pos};
use crate::native::Role;
use crate::project::Project;

pub const MACROS: usize = 16;
/// Macros of a new rack that are shown.
pub const SHOWN_MACROS: u8 = 8;
/// Parameter of a rack: the chain selector, after the macros.
pub const SELECTOR: u32 = MACROS as u32;
/// Parameters of a chain.
pub const VOLUME: u32 = 0;
pub const PAN: u32 = 1;
/// First of the sends of a drum chain.
pub const SEND: u32 = 2;
pub const MAX_RETURNS: usize = 6;
pub const MAX_CHAINS: usize = 128;
/// Note of the lowest pad shown: C1.
pub const FIRST_PAD: u8 = 36;
pub const CHOKE_GROUPS: u8 = 16;
/// Top of the sends of drum chains.
pub const MAX_SEND_DB: f32 = 0.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RackKind {
    Midi,
    Audio,
    Instrument,
    Drum,
}

impl RackKind {
    pub fn role(self) -> Role {
        match self {
            RackKind::Midi => Role::Midi,
            RackKind::Audio => Role::Audio,
            RackKind::Instrument | RackKind::Drum => Role::Instrument,
        }
    }

    /// Whether a device of this role can be in its chains.
    pub fn takes(self, role: Role) -> bool {
        match self {
            RackKind::Midi => role == Role::Midi,
            RackKind::Audio => role == Role::Audio,
            RackKind::Instrument | RackKind::Drum => true,
        }
    }
}

/// Values a chain takes, with a fade inside each end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    pub lo: u8,
    pub hi: u8,
    #[serde(default)]
    pub fade_lo: u8,
    #[serde(default)]
    pub fade_hi: u8,
}

impl Zone {
    pub const ALL: Zone = Zone { lo: 0, hi: 127, fade_lo: 0, fade_hi: 0 };

    pub fn at(v: u8) -> Zone {
        Zone { lo: v, hi: v, fade_lo: 0, fade_hi: 0 }
    }

    pub fn holds(&self, v: f64) -> bool {
        v > f64::from(self.lo) - 0.5 && v < f64::from(self.hi) + 0.5
    }

    /// Level that the fades leave, from 0 to 1: silent beyond an end that has one, whole
    /// beyond an end that has none. The first value of a fade is already heard.
    pub fn level(&self, v: f64) -> f64 {
        let side = |inside: f64, fade: u8| {
            if fade == 0 { 1.0 } else { ((inside + 1.0) / (f64::from(fade) + 1.0)).clamp(0.0, 1.0) }
        };
        side(v - f64::from(self.lo), self.fade_lo) * side(f64::from(self.hi) - v, self.fade_hi)
    }

    /// Whether some value is attenuated.
    pub fn fades(&self) -> bool {
        self.fade_lo > 0 || self.fade_hi > 0
    }

    /// Keeps the ends in order and the fades apart.
    pub fn tidy(self) -> Zone {
        let lo = self.lo.min(127);
        let hi = self.hi.clamp(lo, 127);
        let len = hi - lo;
        let fade_lo = self.fade_lo.min(len);
        Zone { lo, hi, fade_lo, fade_hi: self.fade_hi.min(len - fade_lo) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chain {
    /// Shares the ids of devices.
    pub id: DeviceId,
    pub name: String,
    /// The name follows the first device until the user changes it.
    pub name_is_auto: bool,
    pub color: u8,
    pub on: bool,
    #[serde(default)]
    pub solo: bool,
    pub volume_db: f32,
    pub pan: f32,
    /// To the returns of a Drum Rack, in dB, in their order; `MIN_DB` is silence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<f32>,
    pub key: Zone,
    pub velocity: Zone,
    pub select: Zone,
    /// Drum Rack: the note that plays the chain, or all.
    #[serde(default)]
    pub receive: Option<u8>,
    /// The note its devices get.
    #[serde(default = "middle")]
    pub play: u8,
    /// Group of chains that cut each other, from 0.
    #[serde(default)]
    pub choke: Option<u8>,
    pub devices: Vec<Arc<Device>>,
}

fn middle() -> u8 {
    60
}

impl Chain {
    pub fn new(id: DeviceId, name: String, color: u8) -> Chain {
        Chain {
            id,
            name,
            name_is_auto: true,
            color,
            on: true,
            solo: false,
            volume_db: 0.0,
            pan: 0.0,
            sends: Vec::new(),
            key: Zone::ALL,
            velocity: Zone { lo: 1, ..Zone::ALL },
            select: Zone::at(0),
            receive: None,
            play: middle(),
            choke: None,
            devices: Vec::new(),
        }
    }

    pub fn value(&self, param: u32) -> Option<f64> {
        match param {
            VOLUME => Some(level_pos(self.volume_db, MAX_VOLUME_DB)),
            PAN => Some((f64::from(self.pan) + 1.0) / 2.0),
            k => self.sends.get((k - SEND) as usize).map(|db| level_pos(*db, MAX_SEND_DB)),
        }
    }

    pub fn set_value(&mut self, param: u32, v: f64) {
        match param {
            VOLUME => self.volume_db = level_at(v, MAX_VOLUME_DB),
            PAN => self.pan = (v * 2.0 - 1.0) as f32,
            k => {
                if let Some(s) = self.sends.get_mut((k - SEND) as usize) {
                    *s = level_at(v, MAX_SEND_DB);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Macro {
    /// `None`: that of what it moves, or its number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    pub value: f64,
    /// Left alone by "Rand" and by the variations.
    #[serde(default)]
    pub no_random: bool,
    #[serde(default)]
    pub no_variation: bool,
}

/// A parameter that a macro moves, from `min` to `max`. The other way round when `min` is
/// above.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    pub index: u8,
    pub target: ParamId,
    pub min: f64,
    pub max: f64,
}

impl Mapping {
    pub fn value(&self, v: f64) -> f64 {
        self.min + (self.max - self.min) * v
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variation {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rack {
    pub kind: RackKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub chains: Vec<Chain>,
    /// Drum Racks: chains of effects that the others send to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub returns: Vec<Chain>,
    pub macros: Vec<Macro>,
    pub shown: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maps: Vec<Mapping>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variations: Vec<Variation>,
    /// Place of the chain selector.
    #[serde(default)]
    pub selector: f64,
    /// "Chain Selector Filters MIDI Ctrl".
    #[serde(default)]
    pub filter_controllers: bool,
}

impl Rack {
    pub fn new(kind: RackKind) -> Rack {
        Rack {
            kind,
            name: None,
            chains: Vec::new(),
            returns: Vec::new(),
            macros: vec![Macro::default(); MACROS],
            shown: SHOWN_MACROS,
            maps: Vec::new(),
            variations: Vec::new(),
            selector: 0.0,
            filter_controllers: false,
        }
    }

    pub fn value(&self, param: u32) -> Option<f64> {
        if param == SELECTOR { Some(self.selector) } else { self.macros.get(param as usize).map(|m| m.value) }
    }

    pub fn set_value(&mut self, param: u32, v: f64) {
        if param == SELECTOR {
            self.selector = v;
        } else if let Some(m) = self.macros.get_mut(param as usize) {
            m.value = v;
        }
    }

    pub fn all_chains(&self) -> impl Iterator<Item = &Chain> {
        self.chains.iter().chain(&self.returns)
    }

    pub fn all_chains_mut(&mut self) -> impl Iterator<Item = &mut Chain> {
        self.chains.iter_mut().chain(&mut self.returns)
    }

    pub fn mapping(&self, target: ParamId) -> Option<&Mapping> {
        self.maps.iter().find(|m| m.target == target)
    }

    /// Whether a chain is heard, given what is soloed among its neighbours.
    pub fn hears(&self, c: &Chain) -> bool {
        c.solo || !self.chains.iter().any(|o| o.solo) || self.returns.iter().any(|r| r.id == c.id)
    }

    /// The chain whose id is `id`.
    pub fn chain(&self, id: DeviceId) -> Option<&Chain> {
        self.all_chains().find(|c| c.id == id)
    }
}

/// A device or a chain, wherever it is.
#[derive(Debug, Clone, Copy)]
pub enum Item<'a> {
    Device(&'a Arc<Device>),
    Chain(&'a Chain),
}

impl<'a> Item<'a> {
    pub fn id(self) -> DeviceId {
        match self {
            Item::Device(d) => d.id,
            Item::Chain(c) => c.id,
        }
    }

    pub fn on(self) -> bool {
        match self {
            Item::Device(d) => d.on,
            Item::Chain(c) => c.on,
        }
    }

    /// Place of a parameter, when the document knows it.
    pub fn value(self, param: u32) -> Option<f64> {
        match self {
            Item::Device(d) => match &d.kind {
                DeviceKind::Plugin(p) => p.now.values.get(&param).copied(),
                DeviceKind::Native(n) => n.value(param),
                DeviceKind::Rack(r) => r.value(param),
                DeviceKind::Probe(_) => None,
            },
            Item::Chain(c) => c.value(param),
        }
    }

    pub fn device(self) -> Option<&'a Arc<Device>> {
        if let Item::Device(d) = self { Some(d) } else { None }
    }
}

/// Everything in a list of devices: each one, then what its chains hold.
pub fn items(devices: &[Arc<Device>]) -> Vec<Item<'_>> {
    fn walk<'a>(devices: &'a [Arc<Device>], out: &mut Vec<Item<'a>>) {
        for d in devices {
            out.push(Item::Device(d));
            for c in d.rack().into_iter().flat_map(|r| r.all_chains()) {
                out.push(Item::Chain(c));
                walk(&c.devices, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(devices, &mut out);
    out
}

pub fn find(devices: &[Arc<Device>], id: DeviceId) -> Option<Item<'_>> {
    devices.iter().find_map(|d| {
        if d.id == id {
            return Some(Item::Device(d));
        }
        d.rack()?.all_chains().find_map(|c| if c.id == id { Some(Item::Chain(c)) } else { find(&c.devices, id) })
    })
}

/// Changes a device, making new copies only along its way.
pub fn device_mut(devices: &mut [Arc<Device>], id: DeviceId) -> Option<&mut Device> {
    let i = devices.iter().position(|d| d.id == id || d.rack().is_some_and(|r| r.holds(id)))?;
    let d = Arc::make_mut(&mut devices[i]);
    if d.id == id {
        return Some(d);
    }
    d.rack_mut()?.all_chains_mut().find_map(|c| device_mut(&mut c.devices, id))
}

/// Changes every device, those in racks too. `f` tells whether to look at one more closely.
pub fn each_mut(devices: &mut [Arc<Device>], wants: &dyn Fn(&Device) -> bool, f: &mut dyn FnMut(&mut Device)) {
    for d in devices {
        let inside =
            |r: &Rack| r.all_chains().any(|c| items(&c.devices).iter().any(|i| i.device().is_some_and(|d| wants(d))));
        let own = wants(d);
        if !own && !d.rack().is_some_and(inside) {
            continue;
        }
        let d = Arc::make_mut(d);
        if own {
            f(d);
        }
        for c in d.rack_mut().into_iter().flat_map(|r| r.all_chains_mut()) {
            each_mut(&mut c.devices, wants, f);
        }
    }
}

pub fn chain_mut(devices: &mut [Arc<Device>], id: DeviceId) -> Option<&mut Chain> {
    let i = devices.iter().position(|d| d.id != id && d.rack().is_some_and(|r| r.holds(id)))?;
    let r = Arc::make_mut(&mut devices[i]).rack_mut()?;
    r.all_chains_mut().find_map(|c| if c.id == id { Some(c) } else { chain_mut(&mut c.devices, id) })
}

impl Rack {
    /// Whether a device or a chain is somewhere in it.
    pub fn holds(&self, id: DeviceId) -> bool {
        self.all_chains().any(|c| c.id == id || find(&c.devices, id).is_some())
    }
}

impl Track {
    /// Every device of the track, those of racks after the rack they are in.
    pub fn devices(&self) -> Vec<&Arc<Device>> {
        items(&self.chain).into_iter().filter_map(Item::device).collect()
    }

    pub fn item(&self, id: DeviceId) -> Option<Item<'_>> {
        find(&self.chain, id)
    }

    /// The rack whose macro moves a parameter.
    pub fn mapped(&self, target: ParamId) -> Option<(DeviceId, Mapping)> {
        fn seek(devices: &[Arc<Device>], target: ParamId) -> Option<(DeviceId, Mapping)> {
            devices.iter().find_map(|d| {
                let r = d.rack()?;
                let own = r.mapping(target).map(|m| (d.id, *m));
                own.or_else(|| r.all_chains().find_map(|c| seek(&c.devices, target)))
            })
        }
        seek(&self.chain, target)
    }

    fn has_maps(&self) -> bool {
        self.chain.iter().any(|d| d.rack().is_some())
            && self.devices().iter().any(|d| d.rack().is_some_and(|r| !r.maps.is_empty()))
    }
}

/// Puts the parameters that macros move where they say. Called after every change of the
/// document.
pub fn refresh(p: &mut Project) {
    p.all_tracks_mut().filter(|t| t.has_maps()).for_each(settle);
}

/// The same for one track.
pub fn settle(t: &mut Arc<Track>) {
    // Outer racks first: a macro can move those inside.
    let racks: Vec<DeviceId> = t.devices().iter().filter(|d| d.rack().is_some()).map(|d| d.id).collect();
    for id in racks {
        let Some(r) = t.item(id).and_then(Item::device).and_then(|d| d.rack()) else { continue };
        let moves: Vec<(ParamId, f64)> =
            r.maps.iter().map(|m| (m.target, m.value(r.macros[usize::from(m.index)].value))).collect();
        for (target, v) in moves {
            if crate::automation::value(t, target) != Some(v) {
                crate::automation::set_value(Arc::make_mut(t), target, Some(v));
            }
        }
    }
}

/// Drops the mappings whose target is not in the rack any more.
pub fn clean(t: &mut Arc<Track>) {
    let inside = |r: &Rack, m: &Mapping| m.target.device().is_some_and(|d| r.holds(d));
    let stale: Vec<DeviceId> = t
        .devices()
        .iter()
        .filter(|d| d.rack().is_some_and(|r| r.maps.iter().any(|m| !inside(r, m))))
        .map(|d| d.id)
        .collect();
    for id in stale {
        if let Some(r) = device_mut(&mut Arc::make_mut(t).chain, id).and_then(|d| d.rack_mut()) {
            let maps = std::mem::take(&mut r.maps);
            r.maps = maps.into_iter().filter(|m| inside(r, m)).collect();
        }
    }
}

/// A copy with new ids, which are added to `renamed`. Its macros move what is in the copy.
pub fn copy(d: &Device, alloc: &mut dyn FnMut() -> u64, renamed: &mut BTreeMap<DeviceId, DeviceId>) -> Device {
    let mut out = d.clone();
    out.id = DeviceId(alloc());
    renamed.insert(d.id, out.id);
    if let Some(r) = out.rack_mut() {
        for c in r.all_chains_mut() {
            let new = copy_chain(c, alloc, renamed);
            *c = new;
        }
        for m in &mut r.maps {
            m.target = m.target.renamed(renamed);
        }
    }
    out
}

pub fn copy_chain(c: &Chain, alloc: &mut dyn FnMut() -> u64, renamed: &mut BTreeMap<DeviceId, DeviceId>) -> Chain {
    let id = DeviceId(alloc());
    renamed.insert(c.id, id);
    let devices = c.devices.iter().map(|d| Arc::new(copy(d, alloc, renamed))).collect();
    Chain { id, devices, ..c.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_fade_at_their_ends() {
        let z = Zone { lo: 40, hi: 80, fade_lo: 4, fade_hi: 0 };
        for (v, want) in [(39.0, 0.0), (40.0, 0.2), (42.0, 0.6), (44.0, 1.0), (60.0, 1.0), (80.0, 1.0), (99.0, 1.0)] {
            assert!((z.level(v) - want).abs() < 1e-9, "{v}: {}", z.level(v));
        }
        assert!(z.holds(40.0) && z.holds(80.0) && !z.holds(39.0) && !z.holds(81.0));
        assert_eq!(Zone { lo: 100, hi: 20, fade_lo: 9, fade_hi: 9 }.tidy(), Zone::at(100));
    }

    #[test]
    fn devices_in_racks_are_edited_like_the_others() {
        use crate::arrangement::TrackKind;
        use crate::edit::{self, Home};
        use crate::native::{Model, Native, utility};
        use crate::project::Project;
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let other = edit::add_track(&mut p, TrackKind::Audio, None);
        let rack = |k| DeviceKind::Rack(Box::new(Rack::new(k)));
        let utility = || DeviceKind::Native(Box::new(Native::new(Model::Utility)));
        assert!(edit::insert_device(&mut p, t, 0, rack(RackKind::Instrument)).is_none());
        let r = edit::insert_device(&mut p, t, 0, rack(RackKind::Audio)).unwrap();
        let c = DeviceId(p.alloc_id());
        let chain = Chain::new(c, "A".into(), 3);
        edit::device_mut(&mut p, r).unwrap().rack_mut().unwrap().chains.push(chain);
        let u = edit::insert_device(&mut p, Home::Chain(c), 0, utility()).unwrap();
        assert_eq!(edit::home_of(&p, u), Some((Home::Chain(c), 0)));
        // A rack does not go inside itself, moved.
        assert!(edit::place_devices(&mut p, &[r], Home::Chain(c), 0, false).is_empty());
        // Its macro moves the device, on the copy of the track too.
        let target = ParamId::Device(u, utility::WIDTH as u32);
        let gone = ParamId::Device(DeviceId(9_999), 0);
        let rk = edit::device_mut(&mut p, r).unwrap().rack_mut().unwrap();
        rk.maps.push(Mapping { index: 0, target, min: 1.0, max: 0.5 });
        rk.maps.push(Mapping { index: 1, target: gone, min: 0.0, max: 1.0 });
        rk.macros[0].value = 0.5;
        crate::automation::clean(&mut p);
        refresh(&mut p);
        assert_eq!(p.track(t).unwrap().item(u).unwrap().value(utility::WIDTH as u32), Some(0.75));
        assert_eq!(p.track(t).unwrap().chain[0].rack().unwrap().maps.len(), 1);
        let copy = edit::duplicate_track(&mut p, t).unwrap();
        let of = |p: &Project| p.track(copy).unwrap().devices().iter().map(|d| d.id).collect::<Vec<_>>();
        let (r2, u2) = (of(&p)[0], of(&p)[1]);
        assert!(r2 != r && u2 != u);
        edit::device_mut(&mut p, r2).unwrap().rack_mut().unwrap().macros[0].value = 0.0;
        refresh(&mut p);
        assert_eq!(p.track(copy).unwrap().item(u2).unwrap().value(utility::WIDTH as u32), Some(1.0));
        assert_eq!(p.track(t).unwrap().item(u).unwrap().value(utility::WIDTH as u32), Some(0.75));
        // Taken out of the rack, it leaves the macro.
        edit::place_devices(&mut p, &[u], other, 0, false);
        crate::automation::clean(&mut p);
        assert_eq!(edit::home_of(&p, u), Some((Home::Track(other), 0)));
        assert!(p.track(t).unwrap().chain[0].rack().unwrap().maps.is_empty());
        edit::delete_devices(&mut p, &[r2, u2]);
        assert!(p.track(copy).unwrap().chain.is_empty());
        // The whole of it is saved, silence included.
        let c = edit::chain_mut(&mut p, c).unwrap();
        (c.volume_db, c.sends) = (crate::mixer::MIN_DB, vec![crate::mixer::MIN_DB, -6.0]);
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), p);
    }
}
