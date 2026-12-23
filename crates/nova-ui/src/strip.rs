//! Controls of a mixer strip, shared by the track headers and the Mixer
//! (`docs/spec/07-mixer-routing.md`).
//!
//! A change made on a selected track applies to the whole selection, levels and pans by the
//! same amount.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Ui, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{DeviceId, DeviceKind, Track, TrackId, TrackKind};
use nova_core::automation::ParamId;
use nova_core::edit::track_mut;
use nova_core::mixer::{
    self, Input, MAX_DELAY_MS, MAX_DELAY_SAMPLES, MAX_SEND_DB, MAX_VOLUME_DB, MIN_DB, MidiSource, MidiTarget, Monitor,
    Output, Pan, Tap, TrackDelay,
};
use nova_core::plugin::PluginFormat;
use nova_core::project::Project;

use crate::app::Nova;
use crate::arrange::Selection;
use crate::automation;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, MeterView, NumField, Slide, SlideOutput};

/// State of the Mixer and of the meters; not part of the document.
#[derive(Debug, Clone)]
pub struct MixerView {
    pub open: bool,
    pub height: f32,
    pub io: bool,
    pub sends: bool,
    pub returns: bool,
    pub delay: bool,
    pub load: bool,
    /// A click on Solo or Arm releases the other tracks.
    pub exclusive_solo: bool,
    pub exclusive_arm: bool,
    pub meters: HashMap<TrackId, MeterView>,
    /// For each return, the tracks it reaches: they cannot send to it.
    pub(crate) reached: Vec<(TrackId, Vec<TrackId>)>,
    pub(crate) reached_revision: Option<u64>,
}

impl Default for MixerView {
    fn default() -> Self {
        MixerView {
            open: false,
            height: crate::mixer_view::DEFAULT_HEIGHT,
            io: true,
            sends: true,
            returns: true,
            delay: false,
            load: false,
            exclusive_solo: true,
            exclusive_arm: true,
            meters: HashMap::new(),
            reached: Vec::new(),
            reached_revision: None,
        }
    }
}

/// Peak fall of the meters, in dB per second.
const FALL: f32 = 24.0;

impl MixerView {
    pub fn meter(&self, id: TrackId) -> MeterView {
        self.meters.get(&id).copied().unwrap_or_default()
    }

    fn can_send(&self, from: TrackId, to: TrackId) -> bool {
        from != to && !self.reached.iter().any(|(r, down)| *r == to && down.contains(&from))
    }
}

/// Reads the levels from the engine. Once per frame.
pub fn update(nova: &mut Nova, dt: f32) {
    let k = 10f32.powf(-FALL * dt / 20.0);
    if let Some(state) = nova.compiler.state() {
        for (id, m) in state.meters() {
            let l = m.take();
            let v = nova.mixer.meters.entry(*id).or_default();
            v.peak = [0, 1].map(|c| l.peak[c].max(v.peak[c] * k));
            v.rms = l.rms;
            v.highest = v.highest.max(l.peak[0]).max(l.peak[1]);
            v.load = l.load;
            v.velocity = l.velocity;
        }
    }
    // A track that only gives notes shows how hard they are played.
    let silent = |t: &&Arc<Track>| t.kind == TrackKind::Midi && t.instrument().is_none();
    for t in nova.history.project().tracks.iter().filter(silent) {
        if let Some(v) = nova.mixer.meters.get_mut(&t.id).filter(|v| v.velocity > 0) {
            v.peak = [v.peak[0].max(v.velocity as f32 / 127.0); 2];
        }
    }
    let revision = nova.history.revision();
    if nova.mixer.reached_revision != Some(revision) {
        nova.mixer.reached_revision = Some(revision);
        let p = nova.project();
        let edges = mixer::edges(p);
        let reached = p.returns.iter().map(|r| (r.id, mixer::downstream(&edges, r.id))).collect();
        nova.mixer.reached = reached;
    }
}

/// Position of a level on a fader or send knob: finer near the top.
pub fn level_pos(db: f32, max: f32) -> f32 {
    ((db - MIN_DB) / (max - MIN_DB)).clamp(0.0, 1.0).powi(2)
}

fn level_at(pos: f32, max: f32) -> f32 {
    let db = MIN_DB + pos.clamp(0.0, 1.0).sqrt() * (max - MIN_DB);
    ((db * 10.0).round() / 10.0).clamp(MIN_DB, max)
}

pub fn level_text(db: f32) -> String {
    if db <= MIN_DB { s::MINUS_INF.to_owned() } else { format!("{db:.1}") }
}

pub fn pan_text(x: f32) -> String {
    let n = (x * 50.0).round() as i32;
    match n {
        0 => "C".to_owned(),
        n if n < 0 => format!("{}L", -n),
        n => format!("{n}R"),
    }
}

/// Tracks a control of `id` acts on.
fn targets(nova: &Nova, id: TrackId) -> Vec<TrackId> {
    match &nova.arrange.selection {
        Selection::Tracks(v) if v.contains(&id) => v.clone(),
        _ => vec![id],
    }
}

fn edit(nova: &mut Nova, id: TrackId, label: &'static str, f: impl Fn(&mut Track)) {
    let ids = targets(nova, id);
    automation::control(nova, label, |p| {
        for id in ids {
            if let Some(t) = track_mut(p, id) {
                f(t);
            }
        }
    });
}

/// Undo step of a drag.
fn gesture(nova: &mut Nova, out: &SlideOutput, label: &'static str, apply: impl FnOnce(&mut Nova, f32)) {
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

fn set_volume(nova: &mut Nova, t: &Track, db: f32) {
    let d = db - t.mixer.volume_db;
    edit(nova, t.id, s::VOLUME, |t| {
        t.mixer.volume_db = (t.mixer.volume_db + d).clamp(MIN_DB, MAX_VOLUME_DB);
    });
}

pub fn volume_field(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    let db = t.mixer.volume_db;
    let out = NumField::new(&s::of(s::VOLUME, &t.name), db as f64, MIN_DB as f64, MAX_VOLUME_DB as f64)
        .default_value(0.0)
        .step(0.5)
        .decimals(1)
        .chars(4)
        .text(level_text(db))
        .show(ui);
    automation::attach(nova, ui, &out.response, t.id, ParamId::Volume);
    if out.began {
        nova.history.begin_gesture(s::VOLUME);
    }
    if let Some(v) = out.value {
        set_volume(nova, t, v as f32);
    }
    if out.ended {
        nova.history.end_gesture();
    }
}

/// Levels written beside a fader.
const MARKS: [(f32, &str); 6] = [(6.0, "+6"), (0.0, "0"), (-6.0, "-6"), (-12.0, "-12"), (-24.0, "-24"), (-48.0, "-48")];

pub fn fader(nova: &mut Nova, ui: &mut Ui, t: &Track, size: egui::Vec2) {
    let db = t.mixer.volume_db;
    let label = s::of(s::FADER, &t.name);
    let slide = Slide {
        label: &label,
        pos: level_pos(db, MAX_VOLUME_DB),
        default: level_pos(0.0, MAX_VOLUME_DB),
        text: format!("{} dB", level_text(db)),
        enabled: true,
    };
    let th = Theme::current(ui.ctx());
    let color = if t.kind == TrackKind::Main { th.text2 } else { theme::track_color(t.color) };
    let marks = MARKS.map(|(db, text)| (level_pos(db, MAX_VOLUME_DB), text));
    let out = slide.fader(ui, size, &nova.mixer.meter(t.id), clips(t), color, &marks);
    automation::attach(nova, ui, &out.response, t.id, ParamId::Volume);
    gesture(nova, &out, s::VOLUME, |nova, pos| set_volume(nova, t, level_at(pos, MAX_VOLUME_DB)));
}

/// Only what leaves through the device clips.
pub fn clips(t: &Track) -> bool {
    t.kind == TrackKind::Main || matches!(t.routing.output, Output::External { .. })
}

pub fn pan(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    let split = matches!(t.mixer.pan, Pan::Split { .. });
    let knobs: Vec<(&str, f32, f32)> = match t.mixer.pan {
        Pan::Stereo(x) => vec![(s::PAN, x, 0.0)],
        Pan::Split { left, right } => vec![(s::PAN_LEFT, left, -1.0), (s::PAN_RIGHT, right, 1.0)],
    };
    for (i, (name, x, default)) in knobs.into_iter().enumerate() {
        let th = Theme::current(ui.ctx());
        let pos = |x: f32| (x + 1.0) / 2.0;
        let label = s::of(name, &t.name);
        let slide = Slide { label: &label, pos: pos(x), default: pos(default), text: pan_text(x), enabled: true };
        let color = if t.kind == TrackKind::Main { th.accent } else { theme::track_color(t.color) };
        let out = slide.knob(ui, true, color);
        gesture(nova, &out, s::PAN, |nova, pos| {
            let to = ((pos * 2.0 - 1.0) * 50.0).round() / 50.0;
            edit(nova, t.id, s::PAN, |t| {
                let add = |v: &mut f32| *v = (*v + to - x).clamp(-1.0, 1.0);
                match (&mut t.mixer.pan, i) {
                    (Pan::Stereo(v), _) if !split => add(v),
                    (Pan::Split { left, .. }, 0) if split => add(left),
                    (Pan::Split { right, .. }, 1) if split => add(right),
                    _ => {}
                }
            });
        });
        let id = match (split, i) {
            (false, _) => ParamId::Pan,
            (true, 0) => ParamId::PanLeft,
            _ => ParamId::PanRight,
        };
        automation::mark(nova, ui, &out.response, t.id, id);
        out.response.context_menu(|ui| {
            automation::menu_items(nova, ui, t.id, id);
            ui.separator();
            for (name, on, value) in [(s::PAN_STEREO, !split, Pan::default()), (s::PAN_SPLIT, split, Pan::SPLIT)] {
                if ui.radio(on, name).clicked() && !on {
                    edit(nova, t.id, s::PAN_MODE, |t| t.mixer.pan = value);
                    ui.close();
                }
            }
        });
    }
}

/// Send of a track to the return at `k`.
pub fn send(nova: &mut Nova, ui: &mut Ui, t: &Track, k: usize, ret: &Track) {
    let level = t.mixer.sends.get(&ret.id).copied();
    let is_return = t.kind == TrackKind::Return;
    let possible = nova.mixer.can_send(t.id, ret.id);
    let enabled = possible && (!is_return || level.is_some());
    let db = level.unwrap_or(MIN_DB);
    let label = s::of(&s::send(&s::return_letter(k)), &t.name);
    let text = if !possible {
        s::SEND_LOOPS.to_owned()
    } else if enabled {
        format!("{} dB", level_text(db))
    } else {
        s::SEND_DISABLED.to_owned()
    };
    let slide = Slide { label: &label, pos: level_pos(db, MAX_SEND_DB), default: 0.0, text, enabled };
    let out = slide.knob(ui, false, theme::track_color(ret.color));
    gesture(nova, &out, s::SEND, |nova, pos| {
        let d = level_at(pos, MAX_SEND_DB) - db;
        let ids = targets(nova, t.id);
        automation::control(nova, s::SEND, |p| {
            for id in ids {
                // Another selected track may not be allowed to send there.
                mixer::try_edit(p, |p| {
                    let Some(t) = track_mut(p, id) else { return };
                    let is_return = t.kind == TrackKind::Return;
                    let old = t.mixer.sends.get(&ret.id).copied();
                    if t.kind == TrackKind::Main || is_return && old.is_none() {
                        return;
                    }
                    let to = (old.unwrap_or(MIN_DB) + d).clamp(MIN_DB, MAX_SEND_DB);
                    if to <= MIN_DB && !is_return {
                        t.mixer.sends.remove(&ret.id);
                    } else {
                        t.mixer.sends.insert(ret.id, to);
                    }
                });
            }
        });
    });
    let id = ParamId::Send(ret.id);
    if enabled {
        automation::mark(nova, ui, &out.response, t.id, id);
    }
    if possible {
        out.response.context_menu(|ui| {
            if enabled {
                automation::menu_items(nova, ui, t.id, id);
            }
            if !is_return {
                return;
            }
            if enabled {
                ui.separator();
            }
            let name = if level.is_some() { s::DISABLE_SEND } else { s::ENABLE_SEND };
            if ui.button(name).clicked() {
                nova.history.edit(name, |p| {
                    if let Some(t) = track_mut(p, t.id)
                        && t.mixer.sends.remove(&ret.id).is_none()
                    {
                        t.mixer.sends.insert(ret.id, MIN_DB);
                    }
                });
                ui.close();
            }
            if ui.button(s::ENABLE_ALL_SENDS).clicked() {
                let ids: Vec<TrackId> = nova.project().returns.iter().map(|r| r.id).collect();
                nova.history.edit(s::ENABLE_ALL_SENDS, |p| {
                    for to in ids {
                        // Those that would loop stay disabled.
                        mixer::try_edit(p, |p| {
                            if let Some(t) = track_mut(p, t.id).filter(|t| t.id != to) {
                                t.mixer.sends.entry(to).or_insert(MIN_DB);
                            }
                        });
                    }
                });
                ui.close();
            }
        });
    }
}

pub fn pre_post(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    let th = Theme::current(ui.ctx());
    let name = s::of(s::PRE_SEND, &t.name);
    let text = if t.pre_send { s::PRE } else { s::POST };
    let r = widgets::small_toggle(ui, t.pre_send, text, &name, th.accent, s::PRE_SEND_TIP);
    if r.clicked() {
        nova.history.edit(s::PRE_SEND, |p| {
            if let Some(t) = track_mut(p, t.id) {
                t.pre_send = !t.pre_send;
            }
        });
    }
}

/// Track number, return letter, or nothing for Main.
pub fn tag(p: &Project, t: &Track) -> String {
    match t.kind {
        TrackKind::Main => String::new(),
        TrackKind::Return => s::return_letter(p.returns.iter().position(|r| r.id == t.id).unwrap_or(0)),
        _ => (p.track_index(t.id).unwrap_or(0) + 1).to_string(),
    }
}

/// Activator, solo and arm.
pub fn switches(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    if t.kind == TrackKind::Main {
        return;
    }
    let th = Theme::current(ui.ctx());
    let label = tag(nova.project(), t);
    // In its colour, or blue while the track only passes its input on.
    let lit = if t.routing.monitor == Monitor::In { th.modulation } else { theme::track_color(t.color) };
    let name = s::of(s::TRACK_ACTIVATOR, &t.name);
    let r = widgets::bold_toggle(ui, t.active, &label, &name, lit, s::TRACK_ACTIVATOR);
    automation::attach(nova, ui, &r, t.id, ParamId::TrackOn);
    if r.clicked() {
        let on = !t.active;
        edit(nova, t.id, s::UNDO_TRACK_ACTIVATOR, |t| t.active = on);
    }
    let name = s::of(s::SOLO, &t.name);
    let r = widgets::bold_toggle(ui, t.mixer.solo, "S", &name, th.solo, s::SOLO);
    if r.clicked() {
        let more = ui.input(|i| i.modifiers.command);
        solo(nova, &targets(nova, t.id), !t.mixer.solo, more);
    }
    crate::remote::spot(nova, ui, &r, nova_core::remote::To::Solo(t.id));
    r.context_menu(|ui| {
        ui.checkbox(&mut nova.mixer.exclusive_solo, s::EXCLUSIVE_SOLO);
        ui.checkbox(&mut nova.view.solo_in_place, s::SOLO_IN_PLACE);
    });
    let fed = || nova.project().tracks.iter().any(|o| o.routing.output == Output::Track(t.id));
    let takes = t.kind == TrackKind::Midi || t.kind == TrackKind::Audio && (t.routing.input != Input::None || fed());
    if takes && t.frozen.is_none() {
        let name = s::of(s::ARM, &t.name);
        let r = widgets::bold_toggle(ui, t.mixer.arm, icon::RECORD, &name, th.rec, s::ARM);
        if r.clicked() {
            let more = ui.input(|i| i.modifiers.command);
            arm(nova, &targets(nova, t.id), !t.mixer.arm, more);
        }
        crate::remote::spot(nova, ui, &r, nova_core::remote::To::Arm(t.id));
    }
}

/// `more`: keep the other tracks as they are (Ctrl or Cmd held).
pub fn solo(nova: &mut Nova, ids: &[TrackId], on: bool, more: bool) {
    let alone = nova.mixer.exclusive_solo && !more;
    nova.history.edit(s::SOLO, |p| {
        set_flag(p, ids, on, alone, |t| &mut t.mixer.solo, |t| t.mixer.solo, |t| t.kind != TrackKind::Main)
    });
}

pub fn arm(nova: &mut Nova, ids: &[TrackId], on: bool, more: bool) {
    let ids = &nova_core::links::all_lanes(nova.project(), ids)[..];
    let alone = nova.mixer.exclusive_arm && !more;
    nova.history.edit(s::ARM, |p| {
        set_flag(p, ids, on, alone, |t| &mut t.mixer.arm, |t| t.mixer.arm, |t| t.kind.has_clips() && t.frozen.is_none())
    });
    // An armed track is selected, to be edited after the take.
    if on && !ids.is_empty() {
        nova.arrange.selection = Selection::Tracks(ids.to_vec());
    }
}

/// Arms one track, and no other.
pub fn arm_only(p: &mut Project, id: TrackId) {
    set_flag(p, &[id], true, true, |t| &mut t.mixer.arm, |t| t.mixer.arm, |t| t.kind.has_clips() && t.frozen.is_none());
}

fn set_flag(
    p: &mut Project,
    ids: &[TrackId],
    on: bool,
    alone: bool,
    flag: impl Fn(&mut Track) -> &mut bool,
    get: impl Fn(&Track) -> bool,
    has: impl Fn(&Track) -> bool,
) {
    for t in p.all_tracks_mut().filter(|t| has(t)) {
        let want = if ids.contains(&t.id) { on } else { get(t) && !(alone && on) };
        if get(t) != want {
            *flag(Arc::make_mut(t)) = want;
        }
    }
}

pub fn tap_name(tap: Tap) -> &'static str {
    match tap {
        Tap::PreFx => s::PRE_FX,
        Tap::PostFx => s::POST_FX,
        Tap::PostMixer => s::POST_MIXER,
        Tap::Aux { .. } => s::PLUGIN_OUTPUT,
    }
}

/// Name of an output of a device, or of a chain.
fn extra_name(p: &Project, id: DeviceId, bus: u8) -> String {
    let edit = nova_core::edit::find_device(p, id).map(|(_, d)| crate::params::device_name(d));
    if let Some(name) = edit {
        return s::plugin_output(&name, bus as usize);
    }
    let rack = nova_core::edit::rack_of(p, id);
    let chain = rack.and_then(|d| Some((d, d.rack()?, d.rack()?.chain(id)?)));
    let Some((d, r, c)) = chain else { return s::PLUGIN_OUTPUT.to_owned() };
    let place = if bus == 1 { s::POST_FX } else { s::POST_MIXER };
    format!("{} · {} · {place}", crate::params::device_name(d), crate::rack_view::row_name(p, r, c))
}

/// Text of a place where a track is taken from.
pub fn tap_text(p: &Project, tap: Tap) -> String {
    match tap {
        Tap::Aux { device, bus } => extra_name(p, device, bus),
        tap => tap_name(tap).to_owned(),
    }
}

/// Places where a track can be taken from, in its devices and its racks: a menu for each rack.
pub fn extra_taps(nova: &Nova, src: &Track) -> Vec<(Option<String>, Vec<Tap>)> {
    let hosted = nova.plugins.rack.hosted();
    let mut out = Vec::new();
    for d in src.devices() {
        let n = hosted.get(&d.id).map_or(0, |h| h.extra_outputs()).min(u8::MAX as usize) as u8;
        if n > 0 {
            out.push((None, (1..=n).map(|bus| Tap::Aux { device: d.id, bus }).collect()));
        }
        if let Some(r) = d.rack().filter(|r| r.kind != nova_core::rack::RackKind::Midi) {
            let of = |c: &nova_core::rack::Chain| [1, 2].map(|bus| Tap::Aux { device: c.id, bus });
            out.push((Some(crate::params::device_name(d)), r.all_chains().flat_map(of).collect()));
        }
    }
    out
}

/// Applies a route to the selection; refused choices are greyed beforehand.
fn set_route(nova: &mut Nova, id: TrackId, label: &'static str, f: impl Fn(&mut Track)) {
    let ids = targets(nova, id);
    nova.history.edit(label, |p| {
        for id in ids {
            mixer::try_edit(p, |p| {
                if let Some(t) = track_mut(p, id) {
                    f(t);
                }
            });
        }
    });
}

fn route_allowed(p: &Project, id: TrackId, f: impl Fn(&mut Track)) -> bool {
    mixer::allowed(p, |p| {
        if let Some(t) = track_mut(p, id) {
            f(t);
        }
    })
}

/// Text of a port that may be absent.
fn port_text(name: &str, present: &[String]) -> String {
    if present.iter().any(|p| p == name) { name.to_owned() } else { s::port_missing(name) }
}

fn channels(ui: &mut Ui, now: Option<u8>, all: bool, mut pick: impl FnMut(Option<u8>)) {
    for c in all.then_some(None).into_iter().chain((0..16).map(Some)) {
        let text = c.map_or(s::ALL_CHANNELS.to_owned(), s::channel);
        if ui.radio(now == c, text).clicked() {
            pick(c);
            ui.close();
        }
    }
}

/// Whether the instrument of a track can play notes for the others: only VST3 plug-ins are listened to.
fn makes_notes(t: &Track) -> bool {
    // In a rack too.
    t.devices()
        .iter()
        .any(|d| matches!(&d.kind, DeviceKind::Plugin(p) if p.instrument && p.id.format == PluginFormat::Vst3))
}

/// Where a MIDI track takes its notes: a port, the computer keyboard or another track, and
/// the channel.
fn midi_input_menu(nova: &mut Nova, ui: &mut Ui, t: &Track, width: f32) {
    let p = nova.project().clone();
    let (ports, _) = nova.audio.midi_ports();
    let name_of = |src: &MidiSource| match src {
        MidiSource::None => s::NO_INPUT.to_owned(),
        MidiSource::All => s::ALL_INS.to_owned(),
        MidiSource::Computer => s::COMPUTER_KEYBOARD.to_owned(),
        MidiSource::Port(name) => port_text(name, &ports),
        MidiSource::Track(id) => p.track(*id).map_or(String::new(), |t| t.name.clone()),
        MidiSource::Plugin(id) => p.track(*id).map_or(String::new(), |t| match t.instrument() {
            Some(i) => format!("{} · {}", t.name, crate::params::device_name(&t.chain[i])),
            None => t.name.clone(),
        }),
    };
    let mut text = name_of(&t.midi.input);
    if let Some(c) = t.midi.channel {
        text = format!("{text} · {}", s::channel(c));
    }
    widgets::menu_button(ui, &text, &s::of(s::INPUT, &t.name), width, |ui| {
        let mut sources = vec![MidiSource::None, MidiSource::All, MidiSource::Computer];
        sources.extend(ports.iter().cloned().map(MidiSource::Port));
        if matches!(&t.midi.input, MidiSource::Port(n) if !ports.contains(n)) {
            sources.push(t.midi.input.clone());
        }
        let first_track = sources.len();
        let others = p.tracks.iter().filter(|o| o.id != t.id && o.kind == TrackKind::Midi);
        for o in others {
            sources.push(MidiSource::Track(o.id));
            // What the plug-in itself plays, besides what it is given.
            if makes_notes(o) || t.midi.input == MidiSource::Plugin(o.id) {
                sources.push(MidiSource::Plugin(o.id));
            }
        }
        for (i, src) in sources.into_iter().enumerate() {
            if i == first_track {
                ui.separator();
            }
            let ok = route_allowed(&p, t.id, |t| {
                t.midi.input = src.clone();
                t.routing.monitor = Monitor::In;
            });
            let r = ui.add_enabled(ok, egui::RadioButton::new(t.midi.input == src, name_of(&src)));
            if r.on_disabled_hover_text(s::ROUTE_LOOPS).clicked() {
                set_route(nova, t.id, s::UNDO_INPUT, |t| t.midi.input = src.clone());
                ui.close();
            }
        }
        ui.separator();
        ui.menu_button(s::CHANNEL, |ui| {
            channels(ui, t.midi.channel, true, |c| set_route(nova, t.id, s::UNDO_INPUT, |t| t.midi.channel = c));
        });
    });
}

/// Where the notes of a track without an instrument go.
fn midi_output_menu(nova: &mut Nova, ui: &mut Ui, t: &Track, width: f32) {
    let p = nova.project().clone();
    let (_, ports) = nova.audio.midi_ports();
    let track_name = |id: TrackId| p.track(id).map_or(String::new(), |t| t.name.clone());
    let device_name = |track: TrackId, device: DeviceId| {
        let d = p.track(track).and_then(|t| t.chain.iter().find(|d| d.id == device));
        d.map_or(String::new(), |d| crate::params::device_name(d))
    };
    let text = match &t.midi.output {
        MidiTarget::None => s::NO_OUTPUT.to_owned(),
        MidiTarget::Port { name, channel } => format!("{} · {}", port_text(name, &ports), s::channel(*channel)),
        MidiTarget::Track(id) => s::track_in(&track_name(*id)),
        MidiTarget::Device { track, device, channel } => {
            format!("{} · {}", device_name(*track, *device), s::channel(*channel))
        }
    };
    let set = |nova: &mut Nova, to: MidiTarget| {
        set_route(nova, t.id, s::UNDO_OUTPUT, |t| t.midi.output = to.clone());
    };
    widgets::menu_button(ui, &text, &s::of(s::OUTPUT, &t.name), width, |ui| {
        if ui.radio(t.midi.output == MidiTarget::None, s::NO_OUTPUT).clicked() {
            set(nova, MidiTarget::None);
            ui.close();
        }
        for port in &ports {
            let now = match &t.midi.output {
                MidiTarget::Port { name, channel } if name == port => Some(*channel),
                _ => None,
            };
            ui.menu_button(port, |ui| {
                channels(ui, now, false, |c| {
                    set(nova, MidiTarget::Port { name: port.clone(), channel: c.unwrap_or(0) });
                });
            });
        }
        ui.separator();
        for o in p.tracks.iter().filter(|o| o.id != t.id && o.kind == TrackKind::Midi) {
            // Checked as if that track listened.
            let ok = mixer::allowed(&p, |p| {
                if let Some(t) = track_mut(p, t.id) {
                    t.midi.output = MidiTarget::Track(o.id);
                }
                if let Some(o) = track_mut(p, o.id) {
                    o.routing.monitor = Monitor::In;
                }
            });
            ui.add_enabled_ui(ok, |ui| {
                ui.menu_button(&o.name, |ui| {
                    if ui.radio(t.midi.output == MidiTarget::Track(o.id), s::TRACK_IN).clicked() {
                        set(nova, MidiTarget::Track(o.id));
                        ui.close();
                    }
                    let Some(d) = o.instrument().map(|i| &o.chain[i]) else { return };
                    let now = match t.midi.output {
                        MidiTarget::Device { device, channel, .. } if device == d.id => Some(channel),
                        _ => None,
                    };
                    ui.menu_button(device_name(o.id, d.id), |ui| {
                        channels(ui, now, false, |c| {
                            set(nova, MidiTarget::Device { track: o.id, device: d.id, channel: c.unwrap_or(0) });
                        });
                    });
                });
            });
        }
    });
}

pub fn input_menu(nova: &mut Nova, ui: &mut Ui, t: &Track, width: f32) {
    if t.kind == TrackKind::Midi {
        return midi_input_menu(nova, ui, t, width);
    }
    let p = nova.project().clone();
    let text = match t.routing.input {
        Input::None => s::NO_INPUT.to_owned(),
        Input::External { first, stereo } => input_text(first, stereo),
        Input::Main => s::RESAMPLING.to_owned(),
        Input::Track { tap: tap @ Tap::Aux { .. }, .. } => tap_text(&p, tap),
        Input::Track { track, tap } => {
            format!("{} · {}", p.track(track).map_or("", |t| &t.name), tap_name(tap))
        }
    };
    widgets::menu_button(ui, &text, &s::of(s::INPUT, &t.name), width, |ui| {
        if ui.radio(t.routing.input == Input::None, s::NO_INPUT).clicked() {
            set_route(nova, t.id, s::UNDO_INPUT, |t| {
                t.routing.input = Input::None;
                t.mixer.arm = false;
            });
            ui.close();
        }
        ui.separator();
        let channels = nova.audio.device().and_then(|d| d.input).map_or(0, |i| i.channels);
        let peaks: Vec<f32> = (0..channels).map(|c| nova.audio.input_peak(c as usize)).collect();
        let pairs = (0..channels / 2).map(|k| (k * 2, true));
        let mut choices: Vec<(u16, bool)> = pairs.chain((0..channels).map(|c| (c, false))).collect();
        // The one in use stays when its device is gone.
        if let Input::External { first, stereo } = t.routing.input
            && !choices.contains(&(first, stereo))
        {
            choices.push((first, stereo));
        }
        for (first, stereo) in choices {
            let input = Input::External { first, stereo };
            let r = ui.radio(t.routing.input == input, input_text(first, stereo));
            let of = first as usize..first as usize + if stereo { 2 } else { 1 };
            input_level(ui, &r, peaks.get(of).unwrap_or_default());
            if r.clicked() {
                set_route(nova, t.id, s::UNDO_INPUT, |t| t.routing.input = input);
                ui.close();
            }
        }
        if ui.radio(t.routing.input == Input::Main, s::RESAMPLING).clicked() {
            set_route(nova, t.id, s::UNDO_INPUT, |t| t.routing.input = Input::Main);
            ui.close();
        }
        ui.separator();
        for src in p.all_tracks().filter(|o| o.id != t.id && o.kind != TrackKind::Main) {
            ui.menu_button(&src.name, |ui| {
                let taps = [Tap::PreFx, Tap::PostFx, Tap::PostMixer];
                let extra = extra_taps(nova, src);
                let mut item = |ui: &mut Ui, tap: Tap| {
                    let input = Input::Track { track: src.id, tap };
                    // Checked as if the input were heard, whatever the monitoring now.
                    let ok = route_allowed(&p, t.id, |t| {
                        t.routing.input = input;
                        t.routing.monitor = Monitor::In;
                    });
                    let text = tap_text(&p, tap);
                    let r = ui.add_enabled(ok, egui::RadioButton::new(t.routing.input == input, text));
                    if r.on_disabled_hover_text(s::ROUTE_LOOPS).clicked() {
                        set_route(nova, t.id, s::UNDO_INPUT, |t| t.routing.input = input);
                        ui.close();
                    }
                };
                taps.into_iter().for_each(|tap| item(ui, tap));
                for (rack, taps) in extra {
                    match rack {
                        None => taps.into_iter().for_each(|tap| item(ui, tap)),
                        Some(name) if !taps.is_empty() => {
                            ui.menu_button(name, |ui| taps.into_iter().for_each(|tap| item(ui, tap)));
                        }
                        Some(_) => {}
                    }
                }
            });
        }
    });
}

pub fn monitor(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    let th = Theme::current(ui.ctx());
    ui.spacing_mut().item_spacing.x = 1.0;
    for (m, text) in [(Monitor::In, s::MONITOR_IN), (Monitor::Auto, s::MONITOR_AUTO), (Monitor::Off, s::MONITOR_OFF)] {
        let on = t.routing.monitor == m;
        let name = s::of(&s::monitor(text), &t.name);
        let color = if m == Monitor::In { th.modulation } else { th.text };
        let r = widgets::small_toggle(ui, on, text, &name, color, &s::monitor(text));
        if t.kind == TrackKind::Audio && m != Monitor::Off {
            r.context_menu(|ui| {
                let mut keep = t.routing.keep_latency;
                if ui.checkbox(&mut keep, s::KEEP_LATENCY).changed() {
                    set_route(nova, t.id, s::UNDO_KEEP_LATENCY, |t| t.routing.keep_latency = keep);
                    ui.close();
                }
            });
        }
        if r.clicked() && !on {
            if route_allowed(nova.project(), t.id, |t| t.routing.monitor = m) {
                set_route(nova, t.id, s::UNDO_MONITOR, |t| t.routing.monitor = m);
            } else {
                nova.view.message = s::ROUTE_LOOPS.to_owned();
            }
        }
    }
}

fn input_text(first: u16, stereo: bool) -> String {
    if stereo { s::input_pair(first + 1) } else { s::input_mono(first + 1) }
}

/// Levels of the channels of an input, in its line of the menu.
fn input_level(ui: &Ui, r: &egui::Response, peaks: &[f32]) {
    let th = Theme::current(ui.ctx());
    for (i, p) in peaks.iter().enumerate() {
        let y = r.rect.center().y + (i as f32 - (peaks.len() - 1) as f32 / 2.0) * theme::GRID;
        let right = ui.max_rect().right();
        let whole = egui::Rect::from_min_max(
            egui::pos2(right - 10.0 * theme::GRID, y - theme::GRID / 4.0),
            egui::pos2(right, y + theme::GRID / 4.0),
        );
        ui.painter().rect_filled(whole, 0.0, th.lane);
        let pos = level_pos(20.0 * p.max(1e-9).log10(), 0.0).clamp(0.0, 1.0);
        let lit = whole.with_max_x(whole.left() + pos * whole.width());
        ui.painter().rect_filled(lit, 0.0, if *p >= 1.0 { th.rec } else { th.play });
    }
}

fn external_text(first: u16, stereo: bool) -> String {
    if stereo { s::external_pair(first + 1) } else { s::external_mono(first + 1) }
}

pub fn output_menu(nova: &mut Nova, ui: &mut Ui, t: &Track, width: f32) {
    if t.kind == TrackKind::Midi && t.instrument().is_none() {
        return midi_output_menu(nova, ui, t, width);
    }
    let p = nova.project().clone();
    let is_main = t.kind == TrackKind::Main;
    let name_of = |id: TrackId| p.track(id).map_or(String::new(), |t| t.name.clone());
    let home = name_of(t.parent.unwrap_or(p.main.id));
    let text = match t.routing.output {
        Output::Default if is_main => external_text(0, true),
        Output::Default => home.clone(),
        Output::Main => name_of(p.main.id),
        Output::Track(id) => name_of(id),
        Output::External { first, stereo } => external_text(first, stereo),
        Output::SendsOnly => s::SENDS_ONLY.to_owned(),
    };
    let channels = nova.audio.device().map_or(2, |d| d.channels);
    widgets::menu_button(ui, &text, &s::of(s::OUTPUT, &t.name), width, |ui| {
        let choice = |ui: &mut Ui, nova: &mut Nova, text: &str, out: Output| {
            let ok = route_allowed(&p, t.id, |t| t.routing.output = out);
            let r = ui.add_enabled(ok, egui::RadioButton::new(t.routing.output == out, text));
            if r.on_disabled_hover_text(s::ROUTE_LOOPS).clicked() {
                set_route(nova, t.id, s::UNDO_OUTPUT, |t| t.routing.output = out);
                ui.close();
            }
        };
        if !is_main {
            choice(ui, nova, &home, Output::Default);
            if t.parent.is_some() {
                choice(ui, nova, &name_of(p.main.id), Output::Main);
            }
            choice(ui, nova, s::SENDS_ONLY, Output::SendsOnly);
            ui.separator();
            for o in p.tracks.iter().filter(|o| o.id != t.id && o.kind == TrackKind::Audio) {
                choice(ui, nova, &s::track_in(&o.name), Output::Track(o.id));
            }
            ui.separator();
        } else {
            choice(ui, nova, &external_text(0, true), Output::Default);
        }
        // Pairs, then single channels.
        for first in (0..channels / 2).map(|k| k * 2).filter(|f| !is_main || *f > 0) {
            choice(ui, nova, &external_text(first, true), Output::External { first, stereo: true });
        }
        for first in 0..channels {
            choice(ui, nova, &external_text(first, false), Output::External { first, stereo: false });
        }
    });
}

pub fn delay(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    if t.kind == TrackKind::Main {
        return;
    }
    let (value, max, decimals, unit) = match t.mixer.delay {
        TrackDelay::Ms(v) => (v as f64, MAX_DELAY_MS as f64, 1, s::MS),
        TrackDelay::Samples(v) => (v as f64, MAX_DELAY_SAMPLES as f64, 0, s::SAMPLES_SHORT),
    };
    let out = NumField::new(&s::of(s::TRACK_DELAY, &t.name), value, -max, max)
        .default_value(0.0)
        .decimals(decimals)
        .chars(6)
        .enabled(nova.view.compensation)
        .show(ui);
    if out.began {
        nova.history.begin_gesture(s::TRACK_DELAY);
    }
    if let Some(v) = out.value {
        edit(nova, t.id, s::TRACK_DELAY, |t| {
            t.mixer.delay = match t.mixer.delay {
                TrackDelay::Ms(_) => TrackDelay::Ms(v as f32),
                TrackDelay::Samples(_) => TrackDelay::Samples(v as i32),
            };
        });
    }
    if out.ended {
        nova.history.end_gesture();
    }
    let _ = out.response.on_hover_text(s::TRACK_DELAY);
    let r = widgets::small_toggle(ui, false, unit, &s::of(s::DELAY_UNIT, &t.name), egui::Color32::GRAY, s::DELAY_UNIT);
    if r.clicked() {
        // The same time in the other unit.
        let rate = nova.rate();
        edit(nova, t.id, s::DELAY_UNIT, |t| {
            t.mixer.delay = match t.mixer.delay {
                TrackDelay::Ms(_) => TrackDelay::Samples(t.mixer.delay.samples(rate) as i32),
                TrackDelay::Samples(n) => TrackDelay::Ms(n as f32 * 1_000.0 / rate as f32),
            };
        });
    }
}

/// Share of the processing time, in six segments.
pub fn load(nova: &Nova, ui: &mut Ui, t: &Track, width: f32) {
    let th = Theme::current(ui.ctx());
    let load = nova.mixer.meter(t.id).load;
    let (rect, r) = ui.allocate_exact_size(vec2(width, 2.0 * theme::GRID), egui::Sense::hover());
    let text = format!("{:.1} %", load * 100.0);
    let name = s::of(s::TRACK_LOAD, &t.name);
    r.widget_info(|| {
        let mut w = egui::WidgetInfo::labeled(egui::Role::Meter, true, &name);
        w.current_text_value = Some(text.clone());
        w
    });
    // Doubling steps: 1, 2, 4, 8, 16, 32 % of the time available.
    let lit = (0..6).filter(|i| load * 100.0 >= (1 << i) as f32).count();
    let w = (width - 5.0) / 6.0;
    for i in 0..6 {
        let x = rect.left() + i as f32 * (w + 1.0);
        let color = match i {
            _ if i >= lit => th.lane,
            5 => th.meter_clip,
            4 => th.meter_hot,
            _ => th.meter,
        };
        let seg = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(w, rect.height()));
        ui.painter().rect_filled(seg, 1.0, color);
    }
    r.on_hover_text(format!("{}: {text}", s::TRACK_LOAD));
}

/// Highest peak since the last click.
pub fn peak(nova: &mut Nova, ui: &mut Ui, t: &Track, width: f32) {
    let th = Theme::current(ui.ctx());
    let v = nova.mixer.meter(t.id).highest;
    let text = if v > 0.0 { format!("{:.1}", 20.0 * v.log10()) } else { s::MINUS_INF.to_owned() };
    let color = if v > 1.0 && clips(t) { th.meter_clip } else { th.text2 };
    let label = egui::RichText::new(&text).font(theme::mono(theme::SIZE_SMALL)).color(color);
    let r = ui.add_sized(vec2(width, 4.0 * theme::GRID), egui::Button::new(label).frame(false));
    let name = s::of(s::PEAK, &t.name);
    r.widget_info(|| {
        let mut w = egui::WidgetInfo::labeled(egui::Role::Button, true, &name);
        w.current_text_value = Some(text.clone());
        w
    });
    if r.on_hover_text(s::PEAK_TIP).clicked()
        && let Some(m) = nova.mixer.meters.get_mut(&t.id)
    {
        m.highest = 0.0;
    }
}
