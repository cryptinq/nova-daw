//! The Device View (`docs/spec/08-devices.md` §1, `docs/spec/09-plugins.md`): the chain
//! of the selected track, from left to right, with a meter between devices.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use egui::{Align2, CursorIcon, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Device, DeviceId, DeviceKind, SideChain, TrackId, TrackKind};
use nova_core::automation::ParamId;
use nova_core::drum_edit;
use nova_core::edit::{self, Home, device_mut, find_device};
use nova_core::mixer::{self, Tap};
use nova_core::native::{Model, Native, Role as Kind};
use nova_core::plugin::{Plugin, PluginFormat, PluginId, Settings};
use nova_core::project::Project;
use nova_core::rack::{Rack, RackKind};
use nova_core::rack_edit;
use nova_plugins::rack::Trouble;

use crate::app::Nova;
use crate::automation;
use crate::keymap::{Action, Context};
use crate::plugins::{self, edit_with_states};
use crate::rack_view::{self, RackView};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, MeterView, NumField, Slide, SlideOutput};
use crate::{native_view, pads_view, params};

pub const DEFAULT_HEIGHT: f32 = 60.0 * theme::GRID;
pub const MIN_HEIGHT: f32 = 44.0 * theme::GRID;
pub const MAX_HEIGHT: f32 = 120.0 * theme::GRID;
pub const TITLE: f32 = 7.0 * theme::GRID;
/// Width of a folded device.
const FOLDED: f32 = 7.0 * theme::GRID;
const MIN_CARD: f32 = 60.0 * theme::GRID;
/// Room for the button that adds a device.
const ADD: f32 = 28.0 * theme::GRID;
const METER: f32 = 3.0 * theme::GRID;
pub const CELL: egui::Vec2 = vec2(30.0 * theme::GRID, 9.0 * theme::GRID);
pub const SIDE: f32 = 40.0 * theme::GRID;
const PAD_MENU: f32 = 5.0 * theme::GRID;
pub const GAP: f32 = theme::GRID;
/// Peak fall of the meters, in dB per second.
const FALL: f32 = 24.0;
/// Gain of a side-chain source, in dB.
const SIDE_GAIN: f32 = 24.0;

/// State of the view: not part of the document, not undoable.
#[derive(Debug, Clone)]
pub struct DeviceViewState {
    pub open: bool,
    pub height: f32,
    pub folded: HashSet<DeviceId>,
    /// Devices that hide their parameters.
    pub compact: HashSet<DeviceId>,
    pub selected: Vec<DeviceId>,
    /// Shown when the selection is on no track.
    track: Option<TrackId>,
    clipboard: Vec<Arc<Device>>,
    drag: Option<DeviceId>,
    /// Parameter picked in the panel being configured.
    picked: Option<u32>,
    param_drag: Option<u32>,
    search: String,
    meters: HashMap<DeviceId, MeterView>,
    /// What the devices of Nova show of themselves.
    pub shows: HashMap<DeviceId, [f32; 4]>,
    /// The chord device that learns, and the keys held on it so far, the root first.
    pub learning: Option<(DeviceId, Vec<u8>)>,
    pub spectra: HashMap<DeviceId, Vec<f64>>,
    /// Equalizers: the side and the band whose controls are shown, and those whose handles
    /// are heard while they are held.
    pub bands: HashMap<DeviceId, (usize, usize)>,
    pub listening: HashSet<DeviceId>,
    input: MeterView,
    pub racks: RackView,
    /// Instruments: the page of controls that is shown.
    pub pages: HashMap<DeviceId, usize>,
    /// Samplers: what is seen of the sound, and what the mouse holds of it.
    pub looks: HashMap<DeviceId, crate::sampler_view::View>,
    pub sample_hold: Option<(DeviceId, crate::sampler_view::Hold)>,
    /// Where devices and chains can be dropped, as drawn in this frame.
    drops: Vec<Row>,
    pub lists: Vec<ChainList>,
    pub pads: Vec<crate::pads_view::Pad>,
}

/// A list of chains: the rack, where it is, and where each chain is.
pub type ChainList = (DeviceId, Rect, Vec<(DeviceId, Rect)>);

/// What is put there.
#[derive(Debug, Clone)]
pub enum New {
    Kind(DeviceKind),
    /// The device of a preset, with its files.
    Preset(Box<Project>),
}

/// Where devices go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    /// In front of a place of a chain.
    In(Home, usize),
    /// In a new chain of a rack.
    NewChain(DeviceId),
    /// On a pad, whether it has a chain or not.
    Pad(DeviceId, u8),
}

/// Devices drawn side by side.
#[derive(Debug, Clone)]
struct Row {
    spot: Spot,
    view: Rect,
    cards: Vec<(DeviceId, Rect)>,
}

impl Default for DeviceViewState {
    fn default() -> Self {
        DeviceViewState {
            open: false,
            height: DEFAULT_HEIGHT,
            folded: HashSet::new(),
            compact: HashSet::new(),
            selected: Vec::new(),
            track: None,
            clipboard: Vec::new(),
            drag: None,
            picked: None,
            param_drag: None,
            search: String::new(),
            meters: HashMap::new(),
            shows: HashMap::new(),
            learning: None,
            spectra: HashMap::new(),
            bands: HashMap::new(),
            listening: HashSet::new(),
            input: MeterView::default(),
            racks: RackView::default(),
            pages: HashMap::new(),
            looks: HashMap::new(),
            sample_hold: None,
            drops: Vec::new(),
            lists: Vec::new(),
            pads: Vec::new(),
        }
    }
}

impl DeviceViewState {
    pub fn meter(&self, id: DeviceId) -> MeterView {
        self.meters.get(&id).copied().unwrap_or_default()
    }

    pub fn level(&self, id: DeviceId) -> f32 {
        self.meter(id).peak.into_iter().fold(0.0, f32::max)
    }
}

/// The track whose devices are shown.
pub fn shown_track(nova: &Nova) -> Option<TrackId> {
    let p = nova.project();
    let selected = nova.arrange.selection.tracks(p).last().copied();
    selected.or(nova.device_view.track).filter(|t| p.track(*t).is_some())
}

/// Every device of the shown track, in order.
fn all_devices(nova: &Nova) -> Vec<DeviceId> {
    let track = shown_track(nova).and_then(|t| nova.project().track(t));
    track.map_or(Vec::new(), |t| t.devices().iter().map(|d| d.id).collect())
}

/// Where a new device goes: after the last selected one, else at the end of the selected
/// chain, else at the end of the track.
fn insertion(nova: &Nova, track: TrackId) -> Spot {
    let p = nova.project();
    let last = all_devices(nova).into_iter().rfind(|d| nova.device_view.selected.contains(d));
    if let Some((home, i)) = last.and_then(|d| edit::home_of(p, d)) {
        return Spot::In(home, i + 1);
    }
    let chain = nova.device_view.racks.chains.last().filter(|c| edit::track_of(p, **c) == Some(track));
    Spot::In(chain.map_or(Home::Track(track), |c| Home::Chain(*c)), usize::MAX)
}

/// Selected devices that are on the shown track, in order, without those inside another.
fn selected(nova: &Nova) -> Vec<DeviceId> {
    let p = nova.project();
    let ids: Vec<DeviceId> = all_devices(nova).into_iter().filter(|d| nova.device_view.selected.contains(d)).collect();
    let inside = |d: DeviceId| {
        ids.iter().any(|o| find_device(p, *o).and_then(|(_, o)| o.rack()).is_some_and(|r: &Rack| r.holds(d)))
    };
    ids.iter().copied().filter(|d| !inside(*d)).collect()
}

/// Selected chains of the shown track.
fn selected_chains(nova: &Nova) -> Vec<DeviceId> {
    let (p, track) = (nova.project(), shown_track(nova));
    let all = nova.device_view.racks.chains.iter().copied();
    all.filter(|c| track.is_some() && edit::track_of(p, *c) == track).collect()
}

/// The first chain of a pad, and whether it was made for that.
fn pad_chain(p: &mut Project, rack: DeviceId, note: u8) -> Option<(DeviceId, bool)> {
    let there = find_device(p, rack)?.1.rack()?.pad(note).next().map(|c| c.id);
    match there {
        Some(c) => Some((c, false)),
        None => Some((drum_edit::add_to_pad(p, rack, note)?, true)),
    }
}

/// Puts devices somewhere, moved or copied. Empty: refused.
fn place(p: &mut Project, ids: &[DeviceId], spot: Spot, copy: bool) -> Vec<DeviceId> {
    match spot {
        Spot::In(home, i) => edit::place_devices(p, ids, home, i, copy),
        Spot::Pad(r, note) => {
            let Some((chain, new)) = pad_chain(p, r, note) else { return Vec::new() };
            let placed = edit::place_devices(p, ids, Home::Chain(chain), usize::MAX, copy);
            if placed.is_empty() && new {
                rack_edit::delete_chains(p, &[chain]);
            }
            placed
        }
        Spot::NewChain(r) => {
            let chain = rack_edit::chain_of(p, ids, r, copy);
            let l = chain.and_then(|c| edit::devices_at(p, Home::Chain(c)));
            l.map_or(Vec::new(), |l| l.iter().map(|d| d.id).collect())
        }
    }
}

/// Commands on the chains that are selected. `false`: not one of them.
fn run_chains(nova: &mut Nova, action: Action, ids: &[DeviceId]) -> bool {
    match action {
        Action::Delete => {
            nova.history.edit(s::DELETE_CHAIN, |p| rack_edit::delete_chains(p, ids));
            nova.device_view.racks.chains.clear();
        }
        Action::Copy | Action::Cut => {
            let p = nova.plugins.rack.stamp(nova.project());
            let find = |id: &DeviceId| edit::rack_of(&p, *id)?.rack()?.chain(*id).cloned();
            nova.device_view.racks.clipboard = ids.iter().filter_map(find).collect();
            nova.device_view.clipboard.clear();
            if action == Action::Cut {
                return run_chains(nova, Action::Delete, ids);
            }
        }
        Action::Duplicate => {
            let new = edit_with_states(nova, s::DUPLICATE_CHAIN, |p| rack_edit::duplicate_chains(p, ids));
            nova.device_view.racks.chains = new;
        }
        Action::SelectAll => {
            if let Some(r) = ids.last().and_then(|c| edit::rack_of(nova.project(), *c)).and_then(|d| d.rack()) {
                nova.device_view.racks.chains = r.chains.iter().map(|c| c.id).collect();
            }
        }
        Action::Rename => {
            let c = ids.last().and_then(|c| edit::rack_of(nova.project(), *c)?.rack()?.chain(*c));
            if let Some(name) = c.map(|c| rack_view::chain_name(nova.project(), c)) {
                nova.device_view.racks.rename(rack_view::Named::Chain(ids[ids.len() - 1]), name);
            }
        }
        _ => return false,
    }
    true
}

/// Puts devices in a rack.
pub fn group(nova: &mut Nova, ids: &[DeviceId], drum: bool) {
    let mut new = None;
    nova.history.edit(s::GROUP_DEVICES, |p| new = rack_edit::group(p, ids, drum));
    if let Some(r) = new {
        nova.device_view.selected = vec![r];
    }
}

pub fn ungroup(nova: &mut Nova, ids: &[DeviceId]) {
    let mut left = Vec::new();
    nova.history.edit(s::UNGROUP_DEVICES, |p| left = ids.iter().flat_map(|r| rack_edit::ungroup(p, *r)).collect());
    if !left.is_empty() {
        nova.device_view.selected = left;
    }
}

/// Commands that act on devices when the view has the keyboard. `false`: not one of them.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    let ids = selected(nova);
    let track = shown_track(nova);
    let chains = selected_chains(nova);
    if ids.is_empty() && !chains.is_empty() && run_chains(nova, action, &chains) {
        return true;
    }
    match action {
        Action::Delete => {
            // A picked parameter goes first.
            if let (Some(id), Some(k)) = (nova.plugins.configure, nova.device_view.picked.take()) {
                let left = plugins::panel(nova, id).into_iter().filter(|x| *x != k).collect();
                let which = ParamId::Device(id, k);
                let automated = track.filter(|t| !automation::envelope(nova, nova.project(), *t, which).is_empty());
                if let Some(t) = automated {
                    // Its automation goes with it.
                    let answers = &[s::REMOVE, s::CANCEL];
                    crate::ask::question(nova, s::REMOVE_AUTOMATED, answers, move |nova, answer| {
                        if answer != 0 {
                            return;
                        }
                        nova.history.edit(s::UNDO_CONFIGURE, |p| {
                            nova_core::automation::set_envelope(p, t, which, Default::default());
                            if let Some(plugin) = device_mut(p, id).and_then(|d| d.plugin_mut()) {
                                plugin.panel = Some(left);
                            }
                        });
                    });
                } else {
                    set_panel(nova, id, left);
                }
            } else {
                delete(nova, &ids);
            }
        }
        Action::Copy | Action::Cut => {
            if !ids.is_empty() {
                let p = nova.plugins.rack.stamp(nova.project());
                let all = p.all_tracks().flat_map(|t| t.devices());
                nova.device_view.racks.clipboard.clear();
                nova.device_view.clipboard = all.filter(|d| ids.contains(&d.id)).cloned().collect();
                if action == Action::Cut {
                    delete(nova, &ids);
                }
            }
        }
        Action::Paste => {
            let Some(track) = track else { return true };
            let copied = nova.device_view.racks.clipboard.clone();
            if !copied.is_empty() {
                // In the selected rack, or in that of the selected chain.
                let p = nova.project();
                let is_rack = |id: &&DeviceId| find_device(p, **id).is_some_and(|(_, d)| d.rack().is_some());
                let of_chain = || chains.last().and_then(|c| edit::rack_of(p, *c)).map(|d| d.id);
                let Some(to) = ids.iter().find(is_rack).copied().or_else(of_chain) else { return true };
                let mut new = Vec::new();
                nova.history.edit(s::PASTE_CHAIN, |p| new = rack_edit::paste_chains(p, &copied, to));
                match new.last() {
                    Some(c) => {
                        rack_view::show_chain(nova, to, *c);
                        nova.device_view.racks.chains = new;
                    }
                    None => nova.view.message = s::DEVICE_REFUSED.to_owned(),
                }
                return true;
            }
            let (devices, spot) = (nova.device_view.clipboard.clone(), insertion(nova, track));
            if let Spot::In(home, at) = spot {
                let mut new = Vec::new();
                nova.history.edit(s::UNDO_COPY_DEVICE, |p| new = edit::paste_devices(p, &devices, home, at));
                nova.device_view.selected = new;
            }
        }
        Action::Duplicate => {
            if let Some(track) = track.filter(|_| !ids.is_empty()) {
                let at = insertion(nova, track);
                let new = edit_with_states(nova, s::UNDO_COPY_DEVICE, |p| place(p, &ids, at, true));
                nova.device_view.selected = new;
            }
        }
        Action::SelectAll => {
            // Those beside the selected one.
            let p = nova.project();
            let home = ids.last().and_then(|d| edit::home_of(p, *d)).map(|h| h.0).or(track.map(Home::Track));
            let l = home.and_then(|h| edit::devices_at(p, h));
            nova.device_view.selected = l.map_or(Vec::new(), |l| l.iter().map(|d| d.id).collect());
        }
        Action::TogglePad | Action::PadsUp | Action::PadsDown | Action::PadRowUp | Action::PadRowDown => {
            // The Drum Rack that is selected, or that of the selected chain or device, else the
            // first of the track.
            let p = nova.project();
            let is_drum = |d: &Arc<Device>| d.rack().is_some_and(|r| r.kind == RackKind::Drum);
            let picked = ids.iter().chain(&chains).last().copied();
            let all = track.and_then(|t| p.track(t)).map_or(Vec::new(), |t| t.devices());
            let near = |d: &&Arc<Device>| picked.is_some_and(|x| x == d.id || d.rack().is_some_and(|r| r.holds(x)));
            let drums: Vec<_> = all.into_iter().filter(|d| is_drum(d)).collect();
            let Some(d) = drums.iter().copied().rfind(near).or(drums.first().copied()).cloned() else { return false };
            match action {
                Action::TogglePad => pads_view::toggle(nova, &d),
                _ => {
                    let up = matches!(action, Action::PadsUp | Action::PadRowUp);
                    pads_view::shift(nova, d.id, up, matches!(action, Action::PadRowUp | Action::PadRowDown));
                }
            }
        }
        Action::HotSwap => {
            if let Some(id) = ids.last() {
                crate::browser::hot_swap(nova, *id);
            }
        }
        Action::GroupTracks => group(nova, &ids, false),
        Action::UngroupTracks => ungroup(nova, &ids),
        Action::Rename => {
            let rack = ids.last().and_then(|d| find_device(nova.project(), *d)).filter(|(_, d)| d.rack().is_some());
            if let Some((id, name)) = rack.map(|(_, d)| (d.id, name(d))) {
                nova.device_view.racks.rename(rack_view::Named::Rack(id), name);
            }
        }
        _ => return false,
    }
    true
}

fn delete(nova: &mut Nova, ids: &[DeviceId]) {
    if !ids.is_empty() {
        nova.history.edit(s::UNDO_DELETE_DEVICE, |p| edit::delete_devices(p, ids));
        nova.device_view.selected.clear();
    }
}

/// Adds a plug-in to the shown track.
pub fn add_plugin(nova: &mut Nova, id: &PluginId, instrument: bool) {
    add_device(nova, DeviceKind::Plugin(Box::new(Plugin::new(id.clone(), instrument))));
}

pub fn add_native(nova: &mut Nova, model: Model) {
    add_device(nova, DeviceKind::Native(Box::new(Native::new(model))));
}

pub fn add_device(nova: &mut Nova, kind: DeviceKind) {
    add_new(nova, &New::Kind(kind));
}

/// On the shown track, after what is selected.
pub fn add_new(nova: &mut Nova, new: &New) -> Option<DeviceId> {
    let spot = insertion(nova, shown_track(nova)?);
    add_at(nova, spot, new)
}

/// The track a place is on.
fn track_at(p: &Project, spot: Spot) -> Option<TrackId> {
    match spot {
        Spot::In(Home::Track(t), _) => Some(t),
        Spot::In(Home::Chain(c), _) | Spot::NewChain(c) | Spot::Pad(c, _) => edit::track_of(p, c),
    }
}

/// Adds a device somewhere, and selects it.
pub fn add_at(nova: &mut Nova, spot: Spot, what: &New) -> Option<DeviceId> {
    let track = track_at(nova.project(), spot)?;
    let first = match what {
        New::Kind(k) => k,
        New::Preset(p) => &p.tracks.first()?.chain.first()?.kind,
    };
    let (instrument, window) = (first.role() == Kind::Instrument, matches!(first, DeviceKind::Plugin(_)));
    let put = |p: &mut Project, home: Home, at: usize| match what {
        New::Kind(k) => edit::insert_device(p, home, at, k.clone()),
        New::Preset(q) => {
            let devices = nova_core::import::devices(p, q);
            edit::paste_devices(p, &devices, home, at).first().copied()
        }
    };
    let mut new = None;
    let alone = nova.mixer.exclusive_arm;
    nova.history.edit(s::UNDO_ADD_DEVICE, |p| {
        // An instrument on an empty MIDI track: ready to be played.
        let empty = |t: &&Arc<nova_core::arrangement::Track>| {
            t.kind == TrackKind::Midi && t.chain.is_empty() && t.clips.is_empty()
        };
        let arm = alone && instrument && p.track(track).as_ref().is_some_and(empty);
        new = match spot {
            Spot::In(home, at) => put(p, home, at),
            Spot::Pad(r, note) => pad_chain(p, r, note).and_then(|(c, made)| {
                let new = put(p, Home::Chain(c), usize::MAX);
                if new.is_none() && made {
                    rack_edit::delete_chains(p, &[c]);
                }
                new
            }),
            Spot::NewChain(r) => rack_edit::add_chain(p, r, false).and_then(|c| {
                let new = put(p, Home::Chain(c), 0);
                if new.is_none() {
                    rack_edit::delete_chains(p, &[c]);
                }
                new
            }),
        };
        if arm {
            crate::strip::arm_only(p, track);
        }
    });
    if let Some(new) = new {
        nova.device_view.selected = vec![new];
        nova.device_view.racks.chains.clear();
        if window && nova.plugins.prefs.auto_open {
            nova.plugins.want_window(new, false);
        }
    }
    new
}

/// Where a device would go at a point of the window, with the line or the frame that shows it.
pub fn spot_at(nova: &Nova, ui: &Ui, pos: egui::Pos2) -> Option<Spot> {
    match drop_at(nova, ui, pos, false)? {
        Drop::Devices(spot) => Some(spot),
        Drop::Chains(..) => None,
    }
}

fn edit_plugin(nova: &mut Nova, id: DeviceId, label: &'static str, f: impl FnOnce(&mut Plugin)) {
    nova.history.edit(label, |p| {
        if let Some(plugin) = device_mut(p, id).and_then(|d| d.plugin_mut()) {
            f(plugin);
        }
    });
}

fn set_panel(nova: &mut Nova, id: DeviceId, panel: Vec<u32>) {
    edit_plugin(nova, id, s::UNDO_CONFIGURE, |p| p.panel = Some(panel));
}

/// Moves controls of a device or a chain.
pub fn set_parameters(nova: &mut Nova, id: DeviceId, values: &[(u32, f64)]) {
    automation::control(nova, s::UNDO_PARAMETER, |p| {
        if let Some(d) = device_mut(p, id) {
            values.iter().for_each(|(k, v)| d.set_value(*k, Some(*v)));
        } else if let Some(c) = edit::chain_mut(p, id) {
            values.iter().for_each(|(k, v)| c.set_value(*k, *v));
        }
    });
}

/// Switches between the two versions of a device's settings.
pub fn compare(nova: &mut Nova, id: DeviceId) {
    let Some(now) = settings(nova, id) else { return };
    edit_versions(nova, id, s::UNDO_COMPARE, |current, other, on_b| {
        *current = other.take().unwrap_or_else(|| now.clone());
        *other = Some(now);
        *on_b = !*on_b;
    });
}

pub fn copy_to_other(nova: &mut Nova, id: DeviceId) {
    let Some(now) = settings(nova, id) else { return };
    edit_versions(nova, id, s::COPY_TO_OTHER, |_, other, _| *other = Some(now));
}

/// What a device is set to now.
fn settings(nova: &Nova, id: DeviceId) -> Option<Settings> {
    match &find_device(nova.project(), id)?.1.kind {
        DeviceKind::Plugin(p) => Some(nova.plugins.rack.capture(id, &p.now)),
        DeviceKind::Native(n) => Some(n.now.clone()),
        _ => None,
    }
}

fn edit_versions(
    nova: &mut Nova,
    id: DeviceId,
    label: &'static str,
    f: impl FnOnce(&mut Settings, &mut Option<Settings>, &mut bool),
) {
    nova.history.edit(label, |p| match device_mut(p, id).map(|d| &mut d.kind) {
        Some(DeviceKind::Plugin(p)) => f(&mut p.now, &mut p.other, &mut p.on_b),
        Some(DeviceKind::Native(n)) => f(&mut n.now, &mut n.other, &mut n.on_b),
        _ => {}
    });
}

pub fn load_preset(nova: &mut Nova, id: DeviceId, path: &Path) {
    let Some(i) = nova.plugins.rack.get_mut(id) else { return };
    match i.import_preset(path) {
        Ok(()) => plugins::take_state(nova, id, s::UNDO_LOAD_PRESET),
        Err(e) => nova.view.message = format!("{}: {e}", path.display()),
    }
}

pub fn save_preset(nova: &mut Nova, id: DeviceId, path: &Path) {
    let Some(i) = nova.plugins.rack.get(id) else { return };
    nova.view.message = match i.export_preset(path) {
        Ok(()) => s::saved(&path.display().to_string()),
        Err(e) => format!("{}: {e}", path.display()),
    };
}

fn plugin_of(p: &Project, id: DeviceId) -> Option<&Plugin> {
    find_device(p, id)?.1.plugin()
}

/// Levels along the chain, once per frame.
fn read_meters(nova: &mut Nova, track: TrackId, dt: f32) {
    let k = 10f32.powf(-FALL * dt / 20.0);
    let v = &mut nova.device_view;
    let fall = |m: &mut MeterView, peak: [f32; 2]| {
        m.peak = [0, 1].map(|c| peak[c].max(m.peak[c] * k));
        m.rms = m.peak;
    };
    let chain = nova.compiler.state().and_then(|s| s.chain(track));
    fall(&mut v.input, chain.map_or([0.0; 2], |c| c.input.take().peak));
    let all: Vec<_> = chain.iter().flat_map(|c| &c.devices).map(|(id, m)| (*id, m.take())).collect();
    v.shows = all.iter().map(|(id, l)| (*id, l.shows)).collect();
    let chains = chain.iter().flat_map(|c| &c.chains).map(|(id, m)| (*id, m.take().peak));
    let levels: HashMap<DeviceId, [f32; 2]> = all.iter().map(|(id, l)| (*id, l.peak)).chain(chains).collect();
    v.meters.retain(|id, _| levels.contains_key(id));
    for (id, peak) in levels {
        fall(v.meters.entry(id).or_default(), peak);
    }
}

pub fn show(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let rect = ui.max_rect();
    crate::info::area(ui, rect, s::INFO_DEVICES);
    if crate::widgets::pressed_in(ui, rect) {
        nova.view.focus = Context::Device;
    }
    crate::clip_view::resize_edge(ui, rect, &mut nova.device_view.height, (MIN_HEIGHT, MAX_HEIGHT));
    let message = |ui: &Ui, text: &str| {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, theme::body(theme::SIZE_BODY), th.text3);
    };
    let Some(track) = shown_track(nova) else { return message(ui, s::NO_TRACK) };
    if nova.device_view.track != Some(track) {
        nova.device_view.track = Some(track);
        nova.device_view.input = MeterView::default();
    }
    read_meters(nova, track, ui.input(|i| i.stable_dt));
    let project = automation::shown(nova);
    let Some(t) = project.track(track) else { return };
    let color = if t.kind == TrackKind::Main { th.accent } else { theme::track_color(t.color) };
    if t.chain.is_empty() {
        message(ui, s::NO_DEVICE);
    }

    let inner = rect.shrink2(vec2(2.0 * GAP, 2.0 * GAP));
    let h = inner.height() - ui.spacing().scroll.bar_width;
    nova.device_view.drops.clear();
    nova.device_view.lists.clear();
    nova.device_view.pads.clear();
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    if t.frozen.is_some() {
        // They are shown, and rest.
        child.disable();
        if nova.view.focus == Context::Device {
            nova.view.focus = Context::Arrangement;
        }
        ui.interact(rect, ui.scope_id().with("frozen"), Sense::hover()).on_hover_text(s::TRACK_IS_FROZEN);
    }
    egui::ScrollArea::horizontal().id_salt(("devices", track)).auto_shrink(false).show(&mut child, |ui| {
        let spot = Spot::In(Home::Track(track), usize::MAX);
        row_ui(nova, ui, h, &project, (spot, "", &t.chain), color);
    });
    if let Some(r) = nova.device_view.drops.iter_mut().find(|r| r.spot == Spot::In(Home::Track(track), usize::MAX)) {
        r.view = rect;
    }
    move_devices(nova, ui);
    drop_files(nova, ui, rect);
}

/// Files dropped from the system between devices become samplers.
fn drop_files(nova: &mut Nova, ui: &Ui, area: Rect) {
    let paths = crate::sampler_view::dropped(ui, area);
    let (false, Some(pos)) = (paths.is_empty(), ui.input(|i| i.pointer.hover_pos())) else { return };
    if let Some((rack, note, _)) = nova.device_view.pads.iter().find(|p| p.2.contains(pos)).copied() {
        let layered = ui.input(pads_view::layering);
        return pads_view::drop_files(nova, rack, note, &paths, layered);
    }
    // The waveforms took theirs.
    if nova.device_view.lists.iter().any(|l| l.1.contains(pos)) || !on_card(nova, pos) {
        let Some(Drop::Devices(spot)) = drop_at(nova, ui, pos, false) else { return };
        for path in paths {
            let before = nova.device_view.selected.clone();
            add_at(nova, spot, &New::Kind(DeviceKind::Native(Box::new(Native::new(Model::Sampler)))));
            let new = nova.device_view.selected.first().copied().filter(|_| nova.device_view.selected != before);
            match new.map(|id| crate::sampler_view::load(nova, id, &path)) {
                Some(Err(e)) => nova.view.message = e,
                None => nova.view.message = s::NOT_ON_AUDIO.to_owned(),
                Some(Ok(())) => {}
            }
        }
    }
}

fn on_card(nova: &Nova, pos: egui::Pos2) -> bool {
    let cards = nova.device_view.drops.iter().flat_map(|r| &r.cards);
    let mut on = cards.filter(|(_, r)| r.contains(pos)).map(|c| c.0);
    on.any(|id| {
        let d = find_device(nova.project(), id);
        d.and_then(|(_, d)| d.native()).is_some_and(|n| n.model == Model::Sampler)
    })
}

/// Width of devices side by side, with what adds one.
pub fn row_width(nova: &Nova, devices: &[Arc<Device>], h: f32) -> f32 {
    devices.iter().map(|d| width(nova, d, h) + METER + 2.0 * GAP).sum::<f32>() + ADD
}

/// Devices side by side, with a meter after each. `spot` is their end, `name` that of their
/// chain; empty for a track.
pub fn row_ui(
    nova: &mut Nova,
    ui: &mut Ui,
    h: f32,
    p: &Project,
    (spot, chain, devices): (Spot, &str, &[Arc<Device>]),
    color: egui::Color32,
) {
    let mut cards: Vec<(DeviceId, Rect)> = Vec::new();
    ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
    let top = chain.is_empty();
    let row = ui.horizontal_top(|ui| {
        if top && !devices.is_empty() {
            meter(ui, h, nova.device_view.input, s::CHAIN_INPUT);
        }
        // Without a level of its own, a device that is off shows what it lets through.
        let mut level = nova.device_view.input;
        for d in devices {
            let w = width(nova, d, h);
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            if ui.is_rect_visible(r) {
                let mut card = ui.new_child(
                    UiBuilder::new().max_rect(r).id_salt(d.id).layout(egui::Layout::top_down(egui::Align::Min)),
                );
                card.set_clip_rect(ui.clip_rect().intersect(r.expand(1.0)));
                card_ui(nova, &mut card, r, p, d, color);
            }
            cards.push((d.id, r));
            level = nova.device_view.meters.get(&d.id).copied().unwrap_or(level);
            meter(ui, h, level, &s::of(s::LEVEL, &name(d)));
        }
        add_button(nova, ui, spot, chain);
    });
    let view = Rect::from_min_size(ui.min_rect().min, vec2(row.response.rect.width(), h));
    nova.device_view.drops.push(Row { spot, view, cards });
}

/// On its card, a sampler has the name of what it plays.
fn title(p: &Project, d: &Device) -> String {
    d.native().and_then(|n| crate::sampler_view::sample_name(p, n)).unwrap_or_else(|| name(d))
}

pub fn name(d: &Device) -> String {
    params::device_name(d)
}

fn meter(ui: &mut Ui, h: f32, m: MeterView, name: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(METER, h), Sense::hover());
    let peak = m.peak[0].max(m.peak[1]);
    let text = if peak > 0.0 { format!("{:.1} dB", 20.0 * peak.log10()) } else { s::MINUS_INF.to_owned() };
    resp.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Meter, true, name);
        w.current_text_value = Some(text.clone());
        w
    });
    widgets::vertical_meter(ui, r.shrink2(vec2(theme::GRID / 2.0, 0.0)), &m, false);
    resp.on_hover_text(text);
}

/// Rows of parameters that fit under the title.
pub fn rows(h: f32) -> usize {
    (((h - TITLE - 2.0 * GAP) / CELL.y).floor() as usize).max(1)
}

fn width(nova: &Nova, d: &Device, h: f32) -> f32 {
    if nova.device_view.folded.contains(&d.id) { FOLDED } else { open_width(nova, d, h) + 2.0 * GAP }
}

fn open_width(nova: &Nova, d: &Device, h: f32) -> f32 {
    if let Some(n) = d.native() {
        return if nova.device_view.compact.contains(&d.id) {
            MIN_CARD
        } else {
            native_view::width(nova, d.id, n, h).max(MIN_CARD)
        };
    }
    if let Some(r) = d.rack() {
        return rack_view::width(nova, d, r, h).max(MIN_CARD);
    }
    let Some(i) = nova.plugins.rack.get(d.id) else { return MIN_CARD };
    let side = if i.side_input() { SIDE + GAP } else { 0.0 };
    if nova.device_view.compact.contains(&d.id) {
        return (side + 2.0 * GAP).max(MIN_CARD);
    }
    let columns = plugins::panel(nova, d.id).len().div_ceil(rows(h));
    let pad = h - TITLE - 2.0 * GAP - PAD_MENU + GAP;
    (side + pad + columns.max(1) as f32 * CELL.x + 2.0 * GAP).max(MIN_CARD)
}

fn card_ui(nova: &mut Nova, ui: &mut Ui, r: Rect, p: &Project, d: &Arc<Device>, color: egui::Color32) {
    let th = Theme::current(ui.ctx());
    let label = title(p, d);
    let selected = nova.device_view.selected.contains(&d.id);
    let folded = nova.device_view.folded.contains(&d.id);
    let edge = if selected { theme::mix(color, th.raised, 0.35) } else { th.line };
    ui.painter().rect(r, theme::RADIUS_DEVICE, th.raised, Stroke::new(1.0, edge), StrokeKind::Inside);
    let title = if folded { r } else { Rect::from_min_size(r.min, vec2(r.width(), TITLE)) };

    // Behind the buttons: selection, folding, dragging.
    let back = ui.interact(title, ui.scope_id().with("title"), Sense::click_and_drag());
    back.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
    if back.clicked() || back.drag_started() {
        let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        nova.device_view.racks.chains.clear();
        let v = &mut nova.device_view.selected;
        if !selected {
            if !more {
                v.clear();
            }
            v.push(d.id);
        } else if back.clicked() {
            if more {
                v.retain(|x| *x != d.id);
            } else {
                *v = vec![d.id];
            }
        }
    }
    if back.double_clicked() && !nova.device_view.folded.remove(&d.id) {
        nova.device_view.folded.insert(d.id);
    }
    if back.drag_started_by(egui::PointerButton::Primary) {
        nova.device_view.drag = Some(d.id);
    }
    title_menu(nova, &back, d.id);

    let activator = |nova: &mut Nova, ui: &mut Ui| {
        let what = s::of(s::DEVICE_ACTIVATOR, &label);
        let r = widgets::switch(ui, d.on, &what, color, s::DEVICE_ACTIVATOR);
        let id = d.id;
        if let Some((track, _)) = find_device(p, id) {
            automation::attach(nova, ui, &r, track, ParamId::DeviceOn(id));
        }
        if r.clicked() {
            automation::control(nova, s::UNDO_DEVICE_ACTIVATOR, |p| {
                if let Some(d) = device_mut(p, id) {
                    d.on = !d.on;
                }
            });
        }
    };
    let text = if d.on { th.text } else { th.text3 };
    if folded {
        ui.scope_builder(UiBuilder::new().max_rect(r), |ui| activator(nova, ui));
        // The name reads from bottom to top.
        let galley = ui.painter().layout_no_wrap(label.clone(), theme::strong(theme::SIZE_BODY), text);
        let clip = Rect::from_min_max(pos2(r.left(), r.top() + TITLE), r.max);
        let at = pos2(r.center().x - galley.size().y / 2.0, r.bottom() - 2.0 * GAP);
        let shape = egui::epaint::TextShape::new(at, galley, text).with_angle(-std::f32::consts::FRAC_PI_2);
        ui.painter_at(clip).add(shape);
        return;
    }

    ui.painter()
        .line_segment([pos2(r.left(), title.bottom()), pos2(r.right(), title.bottom())], Stroke::new(1.0, th.line));
    let bar = title.shrink2(vec2(theme::GRID, (TITLE - theme::CONTROL_HEIGHT) / 2.0));
    let mut right = bar.right();
    ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = theme::GRID / 2.0;
            title_buttons(nova, ui, d);
            right = ui.min_rect().left();
        });
    });
    let mut left = bar.left();
    ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = theme::GRID / 2.0;
            activator(nova, ui);
            // A rack can be wider than the view: its buttons are where it starts.
            if let Some(r) = d.rack() {
                rack_view::title_buttons(nova, ui, d.id, r, &label);
            }
            left = ui.min_rect().right();
        });
    });
    let space = Rect::from_min_max(pos2(left + GAP, bar.top()), pos2(right - GAP, bar.bottom()));
    if !rack_view::title_field(nova, ui, space, d.id) {
        let mut job = egui::text::LayoutJob::simple_singleline(label.clone(), theme::strong(theme::SIZE_BODY), text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(space.width().max(0.0));
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(space.left_center() - vec2(0.0, galley.size().y / 2.0), galley, text);
    }

    let body = Rect::from_min_max(pos2(r.left(), title.bottom()), r.max).shrink2(vec2(2.0 * GAP, GAP));
    body_ui(nova, ui, body, p, d, color);
}

fn title_menu(nova: &mut Nova, back: &egui::Response, id: DeviceId) {
    if back.secondary_clicked() && !nova.device_view.selected.contains(&id) {
        nova.device_view.selected = vec![id];
    }
    let p = nova.project();
    let is_rack = find_device(p, id).is_some_and(|(_, d)| d.rack().is_some());
    let can_ungroup = rack_edit::can_ungroup(p, id);
    back.context_menu(|ui| {
        for (label, action) in [
            (s::CUT, Action::Cut),
            (s::COPY, Action::Copy),
            (s::PASTE, Action::Paste),
            (s::DUPLICATE, Action::Duplicate),
            (s::DELETE, Action::Delete),
            (s::GROUP_DEVICES, Action::GroupTracks),
        ]
        .into_iter()
        .chain(is_rack.then_some((s::RENAME, Action::Rename)))
        .chain(can_ungroup.then_some((s::UNGROUP_DEVICES, Action::UngroupTracks)))
        {
            let shortcut = nova.keymap.shortcut(action).unwrap_or_default();
            if ui.add(egui::Button::new(label).shortcut_text(shortcut)).clicked() {
                nova.device_view.picked = None;
                run(nova, action);
                ui.close();
            }
        }
        ui.separator();
        let swap = nova.keymap.shortcut(Action::HotSwap).unwrap_or_default();
        if ui.add(egui::Button::new(s::HOT_SWAP).shortcut_text(swap)).clicked() {
            crate::browser::hot_swap(nova, id);
            ui.close();
        }
        if nova.places.library.is_some() && ui.button(s::SAVE_TO_LIBRARY).clicked() {
            let name = find_device(nova.project(), id).map(|(_, d)| name(d)).unwrap_or_default();
            nova.browser.naming = Some(crate::browser::Naming::Preset(id, name));
            ui.close();
        }
        let drums = selected(nova);
        let role = |d: &DeviceId| find_device(nova.project(), *d).map(|(_, d)| d.kind.role());
        if drums.iter().any(|d| role(d) == Some(Kind::Instrument)) && ui.button(s::GROUP_TO_DRUM_RACK).clicked() {
            group(nova, &drums, true);
            ui.close();
        }
        let mpe = plugin_of(nova.project(), id).filter(|p| p.instrument && p.id.format == PluginFormat::Vst3);
        if let Some(mut on) = mpe.map(|p| p.mpe)
            && ui.checkbox(&mut on, s::MPE_MODE).changed()
        {
            edit_plugin(nova, id, s::UNDO_MPE, |p| p.mpe = on);
            ui.close();
        }
    });
}

/// From right to left.
fn title_buttons(nova: &mut Nova, ui: &mut Ui, d: &Device) {
    let th = Theme::current(ui.ctx());
    let id = d.id;
    let label = name(d);
    let of = |what: &str| s::of(what, &label);
    let has_editor = nova.plugins.rack.get(id).is_some_and(|i| i.has_editor());
    let on_b = match &d.kind {
        // Nothing to set on a plug-in that is not there.
        DeviceKind::Plugin(_) if nova.plugins.rack.get(id).is_none() => return,
        DeviceKind::Plugin(p) => {
            plugin_presets(nova, ui, id, p);
            p.on_b
        }
        DeviceKind::Native(n) => n.on_b,
        // Those of a rack are on the left.
        DeviceKind::Rack(_) | DeviceKind::Probe(_) => return,
    };

    let side = if on_b { "B" } else { "A" };
    let r = widgets::toggle(ui, on_b, side, &of(s::COMPARE), th.accent, s::COMPARE_TIP);
    if r.clicked() {
        compare(nova, id);
    }
    r.context_menu(|ui| {
        if ui.button(s::COPY_TO_OTHER).clicked() {
            copy_to_other(nova, id);
            ui.close();
        }
    });

    if has_editor {
        let on = nova.plugins.configure == Some(id);
        if widgets::toggle(ui, on, icon::GEAR, &of(s::CONFIGURE), th.accent, s::CONFIGURE_TIP).clicked() {
            nova.plugins.configure = (!on).then_some(id);
            nova.device_view.picked = None;
            if !on {
                nova.device_view.compact.remove(&id);
                nova.plugins.want_window(id, false);
            }
        }
    }
    let on = !nova.device_view.compact.contains(&id);
    let name = of(s::SHOW_PARAMETERS);
    if widgets::toggle(ui, on, icon::SLIDERS_HORIZONTAL, &name, th.accent, s::SHOW_PARAMETERS).clicked()
        && !nova.device_view.compact.remove(&id)
    {
        nova.device_view.compact.insert(id);
    }
    if has_editor {
        let on = nova.plugins.window_open(id);
        if widgets::toggle(ui, on, icon::APP_WINDOW, &of(s::PLUGIN_WINDOW), th.accent, s::PLUGIN_WINDOW).clicked() {
            let more = ui.input(|i| i.modifiers.command);
            nova.plugins.toggle_window(id, more);
        }
    }
}

fn plugin_presets(nova: &mut Nova, ui: &mut Ui, id: DeviceId, plugin: &Plugin) {
    let of = |what: &str| s::of(what, &plugin.id.name);
    let r = widgets::icon_button(ui, icon::FLOPPY_DISK, &of(s::PRESETS), None, s::PRESETS);
    egui::Popup::menu(&r).show(|ui| {
        let vst3 = plugin.id.format == PluginFormat::Vst3;
        let filter: &'static [&'static str] = if vst3 { &["vstpreset"] } else { &["fxp", "fxb"] };
        if ui.button(s::LOAD_PRESET).clicked() {
            let dialog = rfd::AsyncFileDialog::new().add_filter(s::PRESETS, filter);
            crate::ask::path(nova, crate::ask::Kind::Open, dialog, move |nova, path| load_preset(nova, id, &path));
            ui.close();
        }
        if ui.button(s::SAVE_PRESET).clicked() {
            let suggested = format!("{}.{}", plugin.id.name, filter[0]);
            let dialog = rfd::AsyncFileDialog::new().add_filter(s::PRESETS, filter).set_file_name(suggested);
            let ext = filter[0];
            crate::ask::path(nova, crate::ask::Kind::Save, dialog, move |nova, mut path| {
                if path.extension().is_none() {
                    path.set_extension(ext);
                }
                save_preset(nova, id, &path);
            });
            ui.close();
        }
    });
}

fn body_ui(nova: &mut Nova, ui: &mut Ui, mut body: Rect, p: &Project, d: &Arc<Device>, color: egui::Color32) {
    let th = Theme::current(ui.ctx());
    if let Some(n) = d.native() {
        if nova.device_view.compact.contains(&d.id) {
            return;
        }
        if n.model.side_input() {
            side_area(nova, ui, &mut body, p, d);
        }
        native_view::body(nova, ui, body, p, d, color);
    }
    if d.rack().is_some() {
        rack_view::body(nova, ui, body, p, d, color);
    }
    let Some(plugin) = d.plugin() else { return };
    let notice = match (nova.plugins.rack.trouble(d.id), nova.plugins.rack.get(d.id)) {
        (Some(Trouble::Missing), _) => Some((s::PLUGIN_MISSING.to_owned(), false)),
        (Some(Trouble::Failed(why)), None) => Some((s::plugin_failed(why), false)),
        (_, Some(i)) if i.faulty() => Some((s::PLUGIN_FAULTY.to_owned(), true)),
        (_, None) => return,
        _ => None,
    };
    if let Some((text, restart)) = notice {
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(text).color(th.text2)).wrap());
            let vendor = format!("{} · {}", plugin.id.vendor, plugin.id.format.name());
            ui.label(egui::RichText::new(vendor).font(theme::body(theme::SIZE_SMALL)).color(th.text3));
            if restart
                && ui.button(s::RESTART).clicked()
                && let Some(i) = nova.plugins.rack.get_mut(d.id)
            {
                i.clear_fault();
            }
        });
        return;
    }
    if nova.plugins.rack.get(d.id).is_some_and(|i| i.side_input()) {
        side_area(nova, ui, &mut body, p, d);
    }
    if nova.device_view.compact.contains(&d.id) {
        return;
    }
    let side = body.height() - PAD_MENU;
    let area = Rect::from_min_size(body.min, vec2(side, body.height()));
    xy_ui(nova, ui, area, p, (d.id, plugin), color);
    body.min.x += side + GAP;
    params_ui(nova, ui, body, p, (d.id, plugin), color);
}

/// The side-chain at the left of a card, and what is left for the rest.
fn side_area(nova: &mut Nova, ui: &mut Ui, body: &mut Rect, p: &Project, d: &Arc<Device>) {
    let th = Theme::current(ui.ctx());
    let area = Rect::from_min_size(body.min, vec2(SIDE, body.height()));
    sidechain_ui(nova, ui, area, p, d);
    body.min.x += SIDE + GAP;
    let x = body.left() - GAP / 2.0;
    ui.painter().line_segment([pos2(x, body.top()), pos2(x, body.bottom())], Stroke::new(1.0, th.line));
}

/// Many plug-ins write numbers with six decimals, more than the panel has room for.
pub(crate) fn short(text: String) -> String {
    let long = text.split_once('.').is_some_and(|(_, d)| d.len() > 2);
    let Some(v) = text.trim().parse::<f64>().ok().filter(|v| long && v.is_finite()) else { return text };
    let decimals = match v.abs() {
        100.0.. => 1,
        1.0.. => 2,
        _ => 4,
    };
    let text = format!("{v:.decimals$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// The parameters of the panel, from top to bottom then left to right.
fn params_ui(
    nova: &mut Nova,
    ui: &mut Ui,
    area: Rect,
    p: &Project,
    (id, plugin): (DeviceId, &Plugin),
    color: egui::Color32,
) {
    let th = Theme::current(ui.ctx());
    let panel = plugins::panel(nova, id);
    let configuring = nova.plugins.configure == Some(id);
    if configuring {
        ui.painter().rect_stroke(area, theme::RADIUS, Stroke::new(1.0, th.accent), StrokeKind::Inside);
    }
    if panel.is_empty() {
        let text = if configuring { s::CONFIGURE_NOW } else { s::CONFIGURE_EMPTY };
        ui.scope_builder(UiBuilder::new().max_rect(area.shrink(GAP)), |ui| {
            let text = egui::RichText::new(text).font(theme::body(theme::SIZE_SMALL)).color(th.text3);
            ui.add(egui::Label::new(text).wrap());
        });
        return;
    }
    let per_column = rows(area.height() + TITLE + 2.0 * GAP);
    let cell = |k: usize| {
        let at = vec2((k / per_column) as f32 * CELL.x, (k % per_column) as f32 * CELL.y);
        Rect::from_min_size(area.min + at, CELL).shrink2(vec2(GAP / 2.0, 1.0))
    };
    let track = find_device(nova.project(), id).map(|(t, _)| t);
    for (k, param) in panel.iter().enumerate() {
        let Some(instance) = nova.plugins.rack.get(id) else { return };
        let Some(info) = instance.params().iter().find(|p| p.id == *param).cloned() else { continue };
        let value = params::heard(nova, p, id, *param);
        let mut text = short(instance.text(*param, value));
        if !info.unit.is_empty() && !text.ends_with(&info.unit) {
            text = format!("{text} {}", info.unit);
        }
        let r = cell(k);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("param", *param)));
        if configuring {
            configure_cell(nova, &mut ui, r, id, &info.name, *param, &panel, &cell);
            continue;
        }
        let which = ParamId::Device(id, *param);
        // What a macro moves can only be moved by it.
        let free = track.and_then(|t| p.track(t)).is_none_or(|t| t.mapped(which).is_none());
        let slide = Slide {
            label: &info.name,
            pos: value as f32,
            default: info.default as f32,
            text,
            enabled: !info.read_only && free,
        };
        let mut out = slide.cell(&mut ui, r.size(), color, &info.name);
        if let (Some(pos), true) = (&mut out.pos, info.steps > 0) {
            *pos = (*pos * info.steps as f32).round() / info.steps as f32;
        }
        gesture(nova, &out, s::UNDO_PARAMETER, |nova, pos| set_parameters(nova, id, &[(*param, pos as f64)]));
        if let Some(track) = track {
            automation::mark(nova, &ui, &out.response, track, which);
        }
        out.response.context_menu(|ui| {
            if let (Some(track), true) = (track, info.automatable && !info.read_only) {
                automation::menu_items(nova, ui, track, which);
                ui.separator();
            }
            for (axis, text) in [s::AXIS_X, s::AXIS_Y].into_iter().enumerate() {
                if ui.radio(plugin.xy[axis] == Some(*param), text).clicked() {
                    edit_plugin(nova, id, s::UNDO_CONFIGURE, |p| p.xy[axis] = Some(*param));
                    ui.close();
                }
            }
        });
        if info.automatable && !info.read_only {
            rack_view::pick(nova, &mut ui, r, which, &info.name);
        }
    }
}

/// While the panel is being chosen, its parameters are picked, moved and removed.
#[allow(clippy::too_many_arguments)]
fn configure_cell(
    nova: &mut Nova,
    ui: &mut Ui,
    r: Rect,
    id: DeviceId,
    name: &str,
    param: u32,
    panel: &[u32],
    cell: &dyn Fn(usize) -> Rect,
) {
    let th = Theme::current(ui.ctx());
    let resp = ui.interact(r, ui.scope_id().with("configure"), Sense::click_and_drag());
    let picked = nova.device_view.picked == Some(param);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, picked, name));
    let edge = if picked { th.accent } else { th.line };
    ui.painter().rect(r, theme::RADIUS, th.panel, Stroke::new(1.0, edge), StrokeKind::Inside);
    let at = r.left_center() + vec2(GAP, 0.0);
    let font = theme::body(theme::SIZE_SMALL);
    ui.painter_at(r.shrink(1.0)).text(at, Align2::LEFT_CENTER, name, font, th.text);
    if resp.clicked() || resp.drag_started() {
        nova.device_view.picked = Some(param);
    }
    if resp.drag_started() {
        nova.device_view.param_drag = Some(param);
    }
    if nova.device_view.param_drag == Some(param)
        && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
    {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let to = (0..panel.len()).find(|k| cell(*k).expand(GAP).contains(pos));
        if let Some(k) = to {
            let c = cell(k);
            ui.ctx().debug_painter().rect_stroke(c, theme::RADIUS, Stroke::new(2.0, th.accent), StrokeKind::Inside);
        }
        if ui.input(|i| i.pointer.any_released()) {
            nova.device_view.param_drag = None;
            if let Some(k) = to {
                let mut v = panel.to_vec();
                v.retain(|x| *x != param);
                v.insert(k.min(v.len()), param);
                set_panel(nova, id, v);
            }
        }
    }
}

/// Undo step of a drag.
pub fn gesture(nova: &mut Nova, out: &SlideOutput, label: &'static str, apply: impl FnOnce(&mut Nova, f32)) {
    if out.began {
        nova.history.begin_gesture(label);
    }
    if let Some(pos) = out.pos {
        apply(nova, pos);
    }
    if out.ended {
        nova.history.end_gesture();
    }
}

fn xy_ui(
    nova: &mut Nova,
    ui: &mut Ui,
    area: Rect,
    p: &Project,
    (id, plugin): (DeviceId, &Plugin),
    color: egui::Color32,
) {
    let th = Theme::current(ui.ctx());
    let pad = Rect::from_min_size(area.min, vec2(area.width(), area.height() - PAD_MENU)).shrink(1.0);
    let resp = ui.interact(pad, ui.scope_id().with("xy"), Sense::click_and_drag());
    let label = s::of(s::XY_PAD, &plugin.id.name);
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, &label));
    ui.painter().rect(pad, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let value = |k: Option<u32>| k.map(|k| params::heard(nova, p, id, k) as f32);
    let (x, y) = (value(plugin.xy[0]), value(plugin.xy[1]));
    let inner = pad.shrink(theme::GRID);
    let at = pos2(
        egui::lerp(inner.x_range(), x.unwrap_or(0.5).clamp(0.0, 1.0)),
        egui::lerp(inner.bottom()..=inner.top(), y.unwrap_or(0.5).clamp(0.0, 1.0)),
    );
    if x.is_some() {
        ui.painter().line_segment([pos2(at.x, inner.top()), pos2(at.x, inner.bottom())], Stroke::new(1.0, th.text3));
    }
    if y.is_some() {
        ui.painter().line_segment([pos2(inner.left(), at.y), pos2(inner.right(), at.y)], Stroke::new(1.0, th.text3));
    }
    if x.is_some() || y.is_some() {
        ui.painter().circle_filled(at, theme::GRID, color);
        if resp.drag_started() {
            nova.history.begin_gesture(s::UNDO_PARAMETER);
        }
        if (resp.dragged() || resp.clicked())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let px = ((pos.x - inner.left()) / inner.width()).clamp(0.0, 1.0) as f64;
            let py = ((inner.bottom() - pos.y) / inner.height()).clamp(0.0, 1.0) as f64;
            let moved: Vec<_> = plugin.xy.into_iter().zip([px, py]).filter_map(|(k, v)| Some((k?, v))).collect();
            set_parameters(nova, id, &moved);
        }
        if resp.drag_stopped() {
            nova.history.end_gesture();
        }
    }
    let Some(instance) = nova.plugins.rack.get(id) else { return };
    let params = instance.params().to_vec();
    let line = Rect::from_min_max(pos2(area.left(), pad.bottom() + GAP), area.max);
    ui.scope_builder(UiBuilder::new().max_rect(line), |ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.horizontal_top(|ui| {
            for (axis, name) in [s::AXIS_X, s::AXIS_Y].into_iter().enumerate() {
                let current = plugin.xy[axis];
                let chosen = params.iter().find(|p| Some(p.id) == current);
                let text = chosen.map_or(["X", "Y"][axis], |p| &p.name);
                let w = (area.width() - GAP) / 2.0;
                widgets::menu_button(ui, text, &s::of(name, &plugin.id.name), w, |ui| {
                    egui::ScrollArea::vertical().max_height(80.0 * theme::GRID).show(ui, |ui| {
                        let none = [(None, s::NO_PARAMETER)];
                        let all = params.iter().filter(|p| !p.read_only).map(|p| (Some(p.id), p.name.as_str()));
                        for (k, name) in none.into_iter().chain(all) {
                            if ui.radio(current == k, name).clicked() {
                                edit_plugin(nova, id, s::UNDO_CONFIGURE, |p| p.xy[axis] = k);
                                ui.close();
                            }
                        }
                    });
                });
            }
        });
    });
}

fn sidechain_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, p: &Project, d: &Arc<Device>) {
    let th = Theme::current(ui.ctx());
    let home = find_device(p, d.id).map(|(t, _)| t);
    let dev = name(d);
    let side = d.sidechain;
    let set = |nova: &mut Nova, new: Option<SideChain>| {
        nova.history.edit(s::UNDO_SIDECHAIN, |p| {
            mixer::try_edit(p, |p| {
                if let Some(d) = device_mut(p, d.id) {
                    d.sidechain = new;
                }
            });
        });
    };
    let mut ui = ui.new_child(UiBuilder::new().max_rect(area));
    let ui = &mut ui;
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    ui.label(egui::RichText::new(s::SIDECHAIN).font(theme::body(theme::SIZE_SMALL)).color(th.text2));
    let w = area.width();
    let source = side.and_then(|c| p.track(c.track)).map_or(s::NO_INPUT, |t| &t.name);
    widgets::menu_button(ui, source, &s::of(s::SIDECHAIN_SOURCE, &dev), w, |ui| {
        if ui.radio(side.is_none(), s::NO_INPUT).clicked() {
            set(nova, None);
            ui.close();
        }
        for t in p.all_tracks().filter(|t| Some(t.id) != home && t.kind != TrackKind::Main) {
            // An output of the other track says nothing of this one.
            let kept = side.map(|c| c.tap).filter(|t| !matches!(t, Tap::Aux { .. }));
            let tap = kept.unwrap_or(Tap::PostFx);
            let new = Some(SideChain { track: t.id, tap, ..side.unwrap_or(SideChain::new(t.id, tap)) });
            let ok = mixer::allowed(p, |p| {
                if let Some(d) = device_mut(p, d.id) {
                    d.sidechain = new;
                }
            });
            let on = side.is_some_and(|c| c.track == t.id);
            let r = ui.add_enabled(ok, egui::RadioButton::new(on, &t.name));
            if r.on_disabled_hover_text(s::ROUTE_LOOPS).clicked() {
                set(nova, new);
                ui.close();
            }
        }
    });
    let Some(side) = side else { return };
    let extra = p.track(side.track).map_or(Vec::new(), |t| crate::strip::extra_taps(nova, t));
    let now = crate::strip::tap_text(p, side.tap);
    widgets::menu_button(ui, &now, &s::of(s::SIDECHAIN_TAP, &dev), w, |ui| {
        let own = [Tap::PreFx, Tap::PostFx, Tap::PostMixer].into_iter();
        for tap in own.chain(extra.into_iter().flat_map(|x| x.1)) {
            if ui.radio(side.tap == tap, crate::strip::tap_text(p, tap)).clicked() {
                set(nova, Some(SideChain { tap, ..side }));
                ui.close();
            }
        }
    });
    let gain = side.gain_db as f64;
    let (lo, hi) = (-SIDE_GAIN as f64, SIDE_GAIN as f64);
    let (gain_name, mix_name) = (s::of(s::SIDECHAIN_GAIN, &dev), s::of(s::SIDECHAIN_MIX, &dev));
    let fields = [
        (s::GAIN, NumField::new(&gain_name, gain, lo, hi).default_value(0.0).step(0.5).decimals(1).chars(5), s::DB),
        (s::MIX, NumField::new(&mix_name, side.mix as f64 * 100.0, 0.0, 100.0).default_value(100.0).chars(5), "%"),
    ];
    for (k, (text, field, unit)) in fields.into_iter().enumerate() {
        ui.horizontal(|ui| {
            let small = |t: &str| egui::RichText::new(t).font(theme::body(theme::SIZE_SMALL)).color(th.text2);
            ui.add_sized(vec2(8.0 * theme::GRID, theme::CONTROL_HEIGHT), egui::Label::new(small(text)));
            let out = field.show(ui);
            ui.label(small(unit));
            if out.began {
                nova.history.begin_gesture(s::UNDO_SIDECHAIN);
            }
            if let Some(v) = out.value {
                let new = match k {
                    0 => SideChain { gain_db: v as f32, ..side },
                    _ => SideChain { mix: v as f32 / 100.0, ..side },
                };
                set(nova, Some(new));
            }
            if out.ended {
                nova.history.end_gesture();
            }
        });
    }
    let name = s::of(s::SIDECHAIN_MUTE, &dev);
    if widgets::small_toggle(ui, side.muted, s::MUTE, &name, th.accent, s::SIDECHAIN_MUTE).clicked() {
        set(nova, Some(SideChain { muted: !side.muted, ..side }));
    }
}

/// Something that can be added to a chain.
#[derive(Debug, Clone)]
enum Offer {
    Native(Model),
    Rack(RackKind),
    Plugin(PluginId, bool),
}

/// The button at the end of the chain: the devices of Nova, then every plug-in that is
/// installed, with a search field.
fn add_button(nova: &mut Nova, ui: &mut Ui, spot: Spot, chain: &str) {
    let r = ui.button(format!("{} {}", icon::PLUS, s::ADD_DEVICE));
    let name = if chain.is_empty() { s::ADD_DEVICE.to_owned() } else { s::to(s::ADD_DEVICE, chain) };
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if r.clicked() {
        nova.device_view.search.clear();
    }
    let close = egui::PopupCloseBehavior::CloseOnClickOutside;
    egui::Popup::menu(&r).close_behavior(close).show(|ui| {
        ui.set_min_width(80.0 * theme::GRID);
        let field = egui::TextEdit::singleline(&mut nova.device_view.search)
            .hint_text(s::SEARCH_DEVICES)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(f32::INFINITY);
        let field = ui.add(field);
        field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, s::SEARCH_DEVICES));
        if r.clicked() {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let found = offers(nova, spot);
        let mut chosen = found.first().filter(|_| enter).map(|f| f.0.clone());
        if found.is_empty() {
            ui.label(s::NO_PLUGIN_FOUND);
        }
        let line = theme::CONTROL_HEIGHT;
        egui::ScrollArea::vertical().max_height(80.0 * theme::GRID).show_rows(ui, line, found.len(), |ui, range| {
            let th = Theme::current(ui.ctx());
            for (offer, label, about) in &found[range] {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), line), Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                if resp.hovered() {
                    ui.painter().rect_filled(row, theme::RADIUS, th.lane);
                }
                let (name, info) = (theme::body(theme::SIZE_BODY), theme::body(theme::SIZE_SMALL));
                let at = row.left_center() + vec2(theme::GRID, 0.0);
                ui.painter().text(at, Align2::LEFT_CENTER, label, name, th.text);
                let at = row.right_center() - vec2(theme::GRID, 0.0);
                ui.painter().text(at, Align2::RIGHT_CENTER, about, info, th.text3);
                if resp.clicked() {
                    chosen = Some(offer.clone());
                }
            }
        });
        if let Some(o) = chosen {
            let kind = match o {
                Offer::Native(m) => DeviceKind::Native(Box::new(Native::new(m))),
                Offer::Rack(k) => DeviceKind::Rack(Box::new(Rack::new(k))),
                Offer::Plugin(id, instrument) => DeviceKind::Plugin(Box::new(Plugin::new(id, instrument))),
            };
            // On a track, after what is selected there.
            let after = track_at(nova.project(), spot).map(|t| insertion(nova, t));
            let spot = match (spot, after) {
                (Spot::In(home, _), Some(Spot::In(h, i))) if home == h => Spot::In(home, i),
                _ => spot,
            };
            add_at(nova, spot, &New::Kind(kind));
            ui.close();
        }
    });
}

/// What a place takes and the search keeps: the name, and what it is.
fn offers(nova: &Nova, spot: Spot) -> Vec<(Offer, String, String)> {
    let words: Vec<String> = nova.device_view.search.split_whitespace().map(str::to_lowercase).collect();
    let keep = |text: String| words.iter().all(|w| text.to_lowercase().contains(w));
    let p = nova.project();
    let takes = |role: Kind| match spot {
        Spot::In(home, _) => edit::accepts(p, home, role),
        Spot::NewChain(r) | Spot::Pad(r, _) => {
            find_device(p, r).and_then(|(_, d)| d.rack()).is_some_and(|r| r.kind.takes(role))
        }
    };
    let about = |role: Kind| match role {
        Kind::Midi => s::ROLE_MIDI,
        Kind::Instrument => s::ROLE_INSTRUMENT,
        Kind::Audio => s::ROLE_AUDIO,
    };
    let own = Model::ALL.into_iter().filter(|m| takes(m.role()));
    let own = own.map(|m| (Offer::Native(m), s::native(m.name()).to_owned(), about(m.role()).to_owned()));
    let racks =
        [RackKind::Audio, RackKind::Drum, RackKind::Instrument, RackKind::Midi].into_iter().filter(|k| takes(k.role()));
    let racks = racks.map(|k| (Offer::Rack(k), params::rack_kind(k).to_owned(), s::ROLE_RACK.to_owned()));
    let own = own.chain(racks).filter(|(_, name, kind)| keep(format!("{name} {kind}")));
    let role = |instrument: bool| if instrument { Kind::Instrument } else { Kind::Audio };
    let plugins = nova.plugins.catalog.entries().into_iter().filter(|e| takes(role(e.instrument)));
    let plugins = plugins
        .filter(|e| keep(format!("{} {} {} {}", e.id.name, e.id.vendor, e.id.format.name(), e.categories.join(" "))));
    let plugins = plugins.map(|e| {
        let about = format!("{} · {}", e.id.vendor, e.id.format.name());
        (Offer::Plugin(e.id.clone(), e.instrument), e.id.name.clone(), about)
    });
    own.chain(plugins).collect()
}

/// Where the mouse would drop something.
enum Drop {
    Devices(Spot),
    /// Between the chains of a rack.
    Chains(DeviceId, usize),
}

/// With the line or the frame that shows it. `chains`: chains are dragged, not devices.
fn drop_at(nova: &Nova, ui: &Ui, pos: egui::Pos2, chains: bool) -> Option<Drop> {
    let th = Theme::current(ui.ctx());
    let line = Stroke::new(2.0, th.accent);
    let v = &nova.device_view;
    if let Some((rack, note, r)) = v.pads.iter().find(|p| p.2.contains(pos)) {
        ui.painter().rect_stroke(*r, theme::RADIUS, line, StrokeKind::Inside);
        return Some(Drop::Devices(Spot::Pad(*rack, *note)));
    }
    // The innermost of what is under the mouse.
    let list = v.lists.iter().filter(|l| l.1.contains(pos)).min_by(|a, b| a.1.area().total_cmp(&b.1.area()));
    let row = v.drops.iter().filter(|r| r.view.contains(pos)).min_by(|a, b| a.view.area().total_cmp(&b.view.area()));
    let list = list.filter(|l| row.is_none_or(|r| l.1.area() < r.view.area()));
    if let Some((rack, area, all)) = list {
        if chains {
            let k = all.iter().position(|(_, r)| pos.y < r.center().y).unwrap_or(all.len());
            let y = all.get(k).map(|r| r.1.top()).or(all.last().map(|r| r.1.bottom())).unwrap_or(area.top());
            ui.painter().line_segment([pos2(area.left(), y), pos2(area.right(), y)], line);
            return Some(Drop::Chains(*rack, k));
        }
        // On a chain, at its end; below them, in a new one.
        let on = all.iter().find(|(_, r)| r.contains(pos));
        let frame = on.map_or(*area, |c| c.1);
        ui.painter().rect_stroke(frame, 0.0, line, StrokeKind::Inside);
        return Some(Drop::Devices(match on {
            Some((c, _)) => Spot::In(Home::Chain(*c), usize::MAX),
            None => Spot::NewChain(*rack),
        }));
    }
    if let Some(Row { spot, view, cards }) = row {
        let k = cards.iter().position(|(_, r)| pos.x < r.center().x).unwrap_or(cards.len());
        let x = match cards.get(k) {
            Some((_, r)) => r.left() - METER / 2.0 - GAP,
            None => cards.last().map_or(view.left() + 1.0, |(_, r)| r.right() + METER / 2.0 + GAP),
        };
        ui.painter().line_segment([pos2(x, view.top()), pos2(x, view.bottom())], line);
        return Some(Drop::Devices(match spot {
            Spot::In(home, _) => Spot::In(*home, k),
            new => *new,
        }));
    }
    nova.arrange.track_under(pos).map(|(t, r)| {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("device-drop"));
        ui.ctx().layer_painter(layer).rect_stroke(r, 0.0, line, StrokeKind::Inside);
        Drop::Devices(Spot::In(Home::Track(t), usize::MAX))
    })
}

/// Devices dragged by their title and chains by their name: elsewhere in the view, or onto the
/// header or strip of a track.
fn move_devices(nova: &mut Nova, ui: &mut Ui) {
    let (device, mut chain) = (nova.device_view.drag, nova.device_view.racks.drag);
    let pad = nova.device_view.racks.pad_drag;
    if pad.is_some() {
        // The chains of the pad are selected with it.
        chain = nova.device_view.racks.chains.first().copied();
    }
    if device.is_none() && chain.is_none() {
        return;
    }
    let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let copy = ui.input(|i| if cfg!(target_os = "macos") { i.modifiers.alt } else { i.modifiers.ctrl });
    let copy = copy && device.is_some();
    ui.ctx().set_cursor_icon(if copy { CursorIcon::Copy } else { CursorIcon::Grabbing });
    let target = drop_at(nova, ui, pos, chain.is_some());
    if !ui.input(|i| i.pointer.any_released()) {
        return;
    }
    (nova.device_view.drag, nova.device_view.racks.drag) = (None, None);
    nova.device_view.racks.pad_drag = None;
    let Some(target) = target else { return };
    if let (Some((rack, from)), Drop::Devices(Spot::Pad(r, to))) = (pad, &target)
        && rack == *r
    {
        let layered = ui.input(pads_view::layering);
        return pads_view::drop_pad(nova, rack, from, *to, layered);
    }
    let refused = |nova: &mut Nova| nova.view.message = s::ROUTE_LOOPS.to_owned();
    if let Some(chain) = chain {
        let mut ids = nova.device_view.racks.chains.clone();
        if !ids.contains(&chain) {
            ids = vec![chain];
        }
        let mut to = None;
        nova.history.edit(s::MOVE_CHAIN, |p| {
            to = match target {
                Drop::Chains(rack, i) => rack_edit::move_chains(p, &ids, rack, i).then_some(rack),
                Drop::Devices(Spot::In(home, i)) => rack_edit::move_chains_out(p, &ids, home, i),
                Drop::Devices(Spot::NewChain(rack)) => rack_edit::move_chains(p, &ids, rack, 0).then_some(rack),
                Drop::Devices(Spot::Pad(rack, note)) => {
                    let there = edit::rack_of(p, chain).is_some_and(|d| d.id == rack);
                    let moved = there || rack_edit::move_chains(p, &ids, rack, usize::MAX);
                    for id in ids.iter().filter(|_| moved) {
                        if let Some(c) = edit::chain_mut(p, *id) {
                            c.receive = Some(note);
                        }
                    }
                    moved.then_some(rack)
                }
            };
        });
        match to {
            Some(rack) => nova.device_view.racks.open(rack, chain),
            None => refused(nova),
        }
        return;
    }
    let (Some(id), Drop::Devices(spot)) = (device, target) else { return };
    let mut ids = selected(nova);
    if !ids.contains(&id) {
        ids = vec![id];
    }
    let placed = if copy {
        edit_with_states(nova, s::UNDO_COPY_DEVICE, |p| place(p, &ids, spot, true))
    } else {
        let mut placed = Vec::new();
        nova.history.edit(s::UNDO_MOVE_DEVICE, |p| placed = place(p, &ids, spot, false));
        placed
    };
    if placed.is_empty() {
        refused(nova);
    } else {
        // The chain they went to is shown.
        if let Some((Home::Chain(c), _)) = edit::home_of(nova.project(), placed[0])
            && let Some(r) = edit::rack_of(nova.project(), c).map(|d| d.id)
        {
            nova.device_view.racks.open(r, c);
        }
        nova.device_view.selected = placed;
    }
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn long_numbers_are_shortened_and_the_rest_is_kept() {
        for (from, to) in [
            ("24.000000", "24"),
            ("7600.000000", "7600"),
            ("-3.456789", "-3.46"),
            ("0.001234", "0.0012"),
            ("-0.000001", "0"),
            ("0.25", "0.25"),
            ("12.500 kHz", "12.500 kHz"),
            ("Hall 1.000", "Hall 1.000"),
        ] {
            assert_eq!(short(from.into()), to);
        }
    }
}
