//! What the interface knows of the parameters of devices, whatever they are: plug-ins, devices
//! of Nova, racks and their chains.

use nova_core::arrangement::{Device, DeviceId, DeviceKind};
use nova_core::automation::ParamId;
use nova_core::mixer::{MAX_VOLUME_DB, level_at, level_pos};
use nova_core::native::Spec;
use nova_core::project::Project;
use nova_core::rack::{self, Item, Rack, RackKind};

use crate::app::Nova;
use crate::automation::number;
use crate::strings as s;

#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub name: String,
    pub default: f64,
    /// Values besides the first, for what goes by steps.
    pub steps: u32,
    pub automatable: bool,
}

pub fn item(p: &Project, id: DeviceId) -> Option<Item<'_>> {
    p.all_tracks().find_map(|t| t.item(id))
}

/// Name of a device.
pub fn device_name(d: &Device) -> String {
    match &d.kind {
        DeviceKind::Plugin(p) => p.id.name.clone(),
        DeviceKind::Native(n) => s::native(n.model.name()).to_owned(),
        DeviceKind::Rack(r) => r.name.clone().unwrap_or_else(|| rack_kind(r.kind).to_owned()),
        DeviceKind::Probe(_) => String::new(),
    }
}

pub fn rack_kind(k: RackKind) -> &'static str {
    match k {
        RackKind::Midi => s::MIDI_EFFECT_RACK,
        RackKind::Audio => s::AUDIO_EFFECT_RACK,
        RackKind::Instrument => s::INSTRUMENT_RACK,
        RackKind::Drum => s::DRUM_RACK,
    }
}

/// A macro with a name of its own keeps it; one that moves a single thing takes its name.
pub fn macro_name(nova: &Nova, p: &Project, r: &Rack, k: usize) -> String {
    if let Some(n) = r.macros.get(k).and_then(|m| m.name.clone()) {
        return n;
    }
    let mut of = r.maps.iter().filter(|m| usize::from(m.index) == k);
    match (of.next(), of.next()) {
        (Some(m), None) => crate::automation::name(nova, p, m.target),
        _ => s::macro_number(k + 1),
    }
}

fn native(p: &Project, id: DeviceId, k: u32) -> Option<&'static Spec> {
    item(p, id)?.device()?.native()?.model.spec(k)
}

/// `None`: no such parameter, or a plug-in that is not there.
pub fn info(nova: &Nova, p: &Project, id: DeviceId, k: u32) -> Option<Info> {
    let free = |name: String, default: f64| Info { name, default, steps: 0, automatable: true };
    match item(p, id)? {
        Item::Chain(c) => match k {
            rack::VOLUME => Some(free(s::CHAIN_VOLUME.to_owned(), level_pos(0.0, MAX_VOLUME_DB))),
            rack::PAN => Some(free(s::CHAIN_PAN.to_owned(), 0.5)),
            k => {
                let i = (k - rack::SEND) as usize;
                (i < c.sends.len()).then(|| free(s::send(&s::return_letter(i)), 0.0))
            }
        },
        Item::Device(d) => match &d.kind {
            DeviceKind::Plugin(_) => {
                let i = nova.plugins.rack.get(id)?.params().iter().find(|p| p.id == k)?;
                let automatable = i.automatable && !i.read_only;
                Some(Info { name: i.name.clone(), default: i.default, steps: i.steps, automatable })
            }
            DeviceKind::Native(n) => {
                let spec = n.model.spec(k)?;
                let steps = spec.steps().map_or(0, |n| n as u32 - 1);
                Some(Info { steps, automatable: !spec.fixed, ..free(s::native(spec.name).to_owned(), spec.start()) })
            }
            DeviceKind::Rack(_) if k == rack::SELECTOR => {
                Some(Info { steps: 127, ..free(s::CHAIN_SELECTOR.to_owned(), 0.0) })
            }
            DeviceKind::Rack(r) => (k < rack::SELECTOR).then(|| free(macro_name(nova, p, r, k as usize), 0.0)),
            DeviceKind::Probe(_) => None,
        },
    }
}

pub fn text(nova: &Nova, p: &Project, id: DeviceId, k: u32, v: f64) -> String {
    if let Some(spec) = native(p, id, k) {
        return match spec.steps() {
            Some(_) => s::native_text(&spec.text(v)),
            None => spec.text(v),
        };
    }
    match item(p, id) {
        Some(Item::Chain(_)) if k == rack::PAN => crate::strip::pan_text((v * 2.0 - 1.0) as f32),
        Some(Item::Chain(_)) => {
            let max = if k == rack::VOLUME { MAX_VOLUME_DB } else { rack::MAX_SEND_DB };
            format!("{} dB", crate::strip::level_text(level_at(v, max)))
        }
        // A macro goes from 0 to 127 like the selector.
        Some(Item::Device(d)) if d.rack().is_some() => format!("{:.0}", v * 127.0),
        _ => {
            let Some(i) = nova.plugins.rack.get(id) else { return format!("{:.1} %", v * 100.0) };
            let unit = i.params().iter().find(|p| p.id == k).map_or("", |p| &p.unit);
            let text = crate::device_view::short(i.text(k, v));
            if unit.is_empty() || text.ends_with(unit) { text } else { format!("{text} {unit}") }
        }
    }
}

pub fn parse(nova: &Nova, p: &Project, id: DeviceId, k: u32, typed: &str) -> Option<f64> {
    let low = typed.trim().to_lowercase();
    if let Some(spec) = native(p, id, k) {
        return spec.parse(typed);
    }
    match item(p, id) {
        Some(Item::Chain(_)) if k == rack::PAN => crate::automation::parse(nova, p, ParamId::Pan, typed),
        Some(Item::Chain(_)) => {
            let max = if k == rack::VOLUME { MAX_VOLUME_DB } else { rack::MAX_SEND_DB };
            if low.starts_with("-inf") { Some(0.0) } else { number(&low).map(|v| level_pos(v as f32, max)) }
        }
        Some(Item::Device(d)) if d.rack().is_some() => number(&low).map(|v| v / 127.0),
        _ => {
            // Plug-ins only write their values: the one that reads closest is the one meant.
            let Some(i) = nova.plugins.rack.get(id) else { return number(&low).map(|v| v / 100.0) };
            let steps = i.params().iter().find(|p| p.id == k).map_or(0, |i| i.steps);
            let n = if steps == 0 { 2_000 } else { steps.min(2_000) };
            let all = (0..=n).map(|x| f64::from(x) / f64::from(n));
            let same = |v: &f64| i.text(k, *v).trim().to_lowercase() == low;
            if let Some(v) = all.clone().find(same) {
                return Some(v);
            }
            let want = number(&low)?;
            let off = |v: f64| number(&i.text(k, v)).map(|x| (x - want).abs());
            Some(all.filter_map(|v| Some((v, off(v)?))).min_by(|a, b| a.1.total_cmp(&b.1))?.0)
        }
    }
}

/// Every parameter of a device or a chain that can be automated, without its switch.
pub fn all(nova: &Nova, i: Item<'_>) -> Vec<u32> {
    match i {
        Item::Chain(c) => (0..rack::SEND + c.sends.len() as u32).collect(),
        Item::Device(d) => match &d.kind {
            DeviceKind::Plugin(_) => {
                let params = nova.plugins.rack.get(d.id).map(|i| i.params()).unwrap_or_default();
                params.iter().filter(|p| !p.read_only && p.automatable).map(|p| p.id).collect()
            }
            DeviceKind::Native(n) => {
                let all = n.model.specs().iter().enumerate().filter(|(_, s)| !s.fixed);
                all.map(|(k, _)| k as u32).collect()
            }
            DeviceKind::Rack(r) => (0..u32::from(r.shown)).chain([rack::SELECTOR]).collect(),
            DeviceKind::Probe(_) => Vec::new(),
        },
    }
}

/// A parameter as it is heard: `p` is the project as `automation::shown` gives it.
pub fn heard(nova: &Nova, p: &Project, id: DeviceId, k: u32) -> f64 {
    let which = ParamId::Device(id, k);
    let held = || nova.automation.held().into_iter().find(|m| m.param == which).map(|m| m.value);
    let i = item(p, id);
    let plugin = i.and_then(Item::device).is_some_and(|d| d.plugin().is_some());
    // The document only knows a part of what a plug-in is at.
    let live = || nova.plugins.rack.get(id).map(|i| i.value(k)).filter(|_| plugin);
    let t = p.all_tracks().find(|t| t.item(id).is_some());
    let moves = t.is_some_and(|t| t.active_envelope(which).is_some() || t.mapped(which).is_some());
    let known = || i.and_then(|i| i.value(k));
    let v = if plugin && !moves { held().or_else(live).or_else(known) } else { held().or_else(known).or_else(live) };
    v.unwrap_or(0.0)
}
