//! Automation as the interface handles it (`docs/spec/06-automation.md`): which envelopes are
//! shown and where, controls that are automated, recording. The lanes themselves are in
//! [`crate::automation_lane`].

use std::collections::{HashMap, HashSet};

use egui::{Response, Ui, pos2, vec2};
use nova_core::arrangement::{DeviceKind, Track, TrackId, TrackKind};
use nova_core::automation::{self as core, Envelope, Move, ParamId, Point};
use nova_core::mixer::{MAX_SEND_DB, MAX_VOLUME_DB, Pan, level_at, level_pos};
use nova_core::project::{MAIN, Project, TickRange};
use nova_core::time::Ticks;

use crate::app::Nova;
use crate::automation_lane::{Drag, Menu, Of, Row};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets;

/// How far a recorded envelope may pass from the moves of the control.
const TOLERANCE: f64 = 0.005;
pub const LANE_HEIGHT: f32 = 12.0 * theme::GRID;
pub const MIN_LANE_HEIGHT: f32 = 6.0 * theme::GRID;
/// Seconds after which a held key was meant to last as long as it was held.
const HELD: f64 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lane {
    pub param: ParamId,
    pub height: f32,
}

/// One control being recorded.
#[derive(Debug, Clone)]
struct Take {
    /// As it is now.
    now: Move,
    stepped: bool,
    base: Option<f64>,
    /// Places and values, one list each time playback jumps.
    passes: Vec<Vec<Point>>,
}

/// Envelopes copied without clips.
#[derive(Debug, Clone, Default)]
pub struct Copied {
    pub len: Ticks,
    pub lanes: Vec<(Of, Vec<Point>)>,
}

#[derive(Debug, Default)]
pub struct AutomationUi {
    /// Automation Mode: the envelopes are shown.
    pub on: bool,
    /// Automation Arm: recording writes the moves of the controls.
    pub arm: bool,
    pub only_automated: bool,
    /// What the row of each track shows; nothing said: its volume.
    main: HashMap<TrackId, Option<ParamId>>,
    lanes: HashMap<TrackId, Vec<Lane>>,
    hidden: HashSet<TrackId>,
    takes: Vec<Take>,
    version: u64,
    pub(crate) drag: Option<Drag>,
    pub(crate) menu: Option<Menu>,
    pub(crate) copied: Option<Copied>,
    /// A lane header being moved.
    pub(crate) moving: Option<(TrackId, usize)>,
    /// Those of the Clip View.
    pub clip: crate::clip_envelope::ClipEnvelopeUi,
    /// Envelopes drawn in the last frame.
    pub rows: Vec<Row>,
    /// When the key of Draw Mode went down.
    pub(crate) draw_key: Option<f64>,
}

impl AutomationUi {
    pub fn main_param(&self, t: TrackId) -> Option<ParamId> {
        self.main.get(&t).copied().unwrap_or(Some(ParamId::Volume))
    }

    pub fn set_main(&mut self, t: TrackId, id: Option<ParamId>) {
        self.main.insert(t, id);
    }

    /// Lanes under a track, as they are shown.
    pub fn lanes(&self, t: TrackId) -> &[Lane] {
        let shown = self.on && !self.hidden.contains(&t);
        self.lanes.get(&t).filter(|_| shown).map_or(&[], |v| v)
    }

    pub fn lanes_height(&self, t: TrackId) -> f32 {
        self.lanes(t).iter().map(|l| l.height).sum()
    }

    pub fn lanes_mut(&mut self, t: TrackId) -> &mut Vec<Lane> {
        self.lanes.entry(t).or_default()
    }

    pub fn add_lane(&mut self, t: TrackId, param: ParamId) {
        self.hidden.remove(&t);
        self.lanes_mut(t).push(Lane { param, height: LANE_HEIGHT });
    }

    /// Forgets what is recorded and where lanes were: another project is opened.
    pub fn close_project(&mut self) {
        let (on, arm) = (self.on, self.arm);
        *self = AutomationUi { on, arm, version: self.version + 1, ..Default::default() };
    }

    /// Controls held while they are recorded.
    pub fn held(&self) -> Vec<Move> {
        self.takes.iter().map(|t| t.now).collect()
    }

    /// Changes with what is held.
    pub fn version(&self) -> u64 {
        self.version
    }
}

/// Whether what is done to a control is written now.
fn writing(nova: &Nova) -> bool {
    let st = &nova.status;
    let (a, b) = nova.project().punch_range();
    let inside = a.is_none_or(|a| st.position >= a) && b.is_none_or(|b| st.position < b);
    nova.automation.arm && st.recording && st.playing && st.count_in.is_none() && inside
}

/// The project with its controls as they are now: where automation puts them, or held.
pub fn shown(nova: &Nova) -> Project {
    core::heard(nova.project(), nova.shown_position(), &nova.automation.held())
}

/// The tempo as it is now.
pub fn tempo(nova: &Nova) -> f64 {
    let held = nova.automation.takes.iter().find(|t| t.now.param == ParamId::Tempo);
    held.map_or_else(|| nova.project().tempo.bpm_at(nova.shown_position()), |t| t.now.value)
}

/// Applies what the user does to a control, seen as [`shown`]. An automated control is taken
/// out of its automation, or recorded.
pub fn control(nova: &mut Nova, label: &'static str, f: impl FnOnce(&mut Project)) {
    let (t, recording) = (nova.shown_position(), writing(nova));
    let held = nova.automation.held();
    let mut moves = Vec::new();
    nova.history.edit(label, |p| moves = core::touch(p, t, recording, &held, f));
    for m in moves {
        let ui = &mut nova.automation;
        ui.version += 1;
        if let Some(take) = ui.takes.iter_mut().find(|x| (x.now.track, x.now.param) == (m.track, m.param)) {
            take.now = m;
            continue;
        }
        let base = m.param.device().and_then(|d| match m.param {
            ParamId::Device(_, k) => nova.plugins.rack.base(d, k),
            _ => None,
        });
        let stepped = steps(nova, m.param).is_some();
        nova.automation.takes.push(Take { now: m, stepped, base, passes: vec![vec![Point::new(t, m.value)]] });
    }
}

/// Once per frame, after the status was read: follows what is held.
pub fn update(nova: &mut Nova) {
    if nova.automation.takes.is_empty() {
        return;
    }
    let at = nova.status.position;
    let on = writing(nova);
    let ends = !on || !nova.history.in_gesture();
    for take in &mut nova.automation.takes {
        let v = Point::new(at, take.now.value);
        let Some(pass) = take.passes.last_mut() else { continue };
        let Some(last) = pass.last().copied() else { continue };
        if at < last.at {
            // Playback jumped back.
            if on {
                take.passes.push(vec![v]);
            }
        } else if !take.stepped {
            // Nothing is said of a control that stays where it is.
            let still = pass.len() > 1 && last.value == v.value && pass[pass.len() - 2].value == v.value;
            if still {
                pass.pop();
            }
            pass.push(v);
        } else if last.value != v.value {
            pass.push(v);
        }
    }
    if ends {
        finish(nova);
    }
}

/// Writes in the document what was recorded, as one step.
fn finish(nova: &mut Nova) {
    let takes = std::mem::take(&mut nova.automation.takes);
    nova.automation.version += 1;
    nova.history.edit(s::UNDO_RECORD_AUTOMATION, |p| write(p, &takes, TOLERANCE));
}

fn write(p: &mut Project, takes: &[Take], tolerance: f64) {
    for take in takes {
        for pass in take.passes.iter().filter(|v| !v.is_empty()) {
            let (start, end) = (pass[0].at, pass[pass.len() - 1].at);
            let value = |v: f64| if take.now.param == ParamId::Tempo { core::tempo_pos(p, v) } else { v };
            let points: Vec<Point> = pass.iter().map(|q| Point::new(q.at - start, value(q.value))).collect();
            let r = TickRange::new(start, end);
            let (stepped, base) = (take.stepped, take.base);
            let to = core::Target { track: take.now.track, param: take.now.param, stepped, base };
            core::write_take(p, to, r, &points, tolerance);
        }
    }
}

/// The document with what is being recorded, to be drawn.
pub fn preview(nova: &Nova) -> Project {
    let mut p = nova.recorder.preview().map_or_else(|| nova.project().clone(), |p| (**p).clone());
    write(&mut p, &nova.automation.takes, 0.0);
    p
}

/// Values a stepped parameter has besides the first.
pub fn steps(nova: &Nova, id: ParamId) -> Option<u32> {
    match id {
        ParamId::Device(d, k) => {
            let info = nova.plugins.rack.get(d)?.params().iter().find(|p| p.id == k)?;
            Some(info.steps).filter(|n| *n > 0)
        }
        id => id.is_switch().then_some(1),
    }
}

/// Where a control is when nothing automates it.
pub fn base(nova: &Nova, p: &Project, track: TrackId, id: ParamId) -> f64 {
    let own = match id {
        ParamId::Tempo => Some(core::tempo_pos(p, p.tempo.bpm)),
        _ => p.track(track).and_then(|t| core::value(t, id)),
    };
    let device = || match id {
        ParamId::Device(d, k) => nova.plugins.rack.base(d, k),
        _ => None,
    };
    own.or_else(device).unwrap_or(0.0).clamp(0.0, 1.0)
}

/// The envelope a parameter has, or would start from.
pub fn envelope(nova: &Nova, p: &Project, track: TrackId, id: ParamId) -> Envelope {
    core::envelope(p, track, id)
        .unwrap_or_else(|| Envelope { points: Default::default(), stepped: steps(nova, id).is_some() })
}

/// Name of a parameter.
pub fn name(nova: &Nova, p: &Project, id: ParamId) -> String {
    match id {
        ParamId::Volume => s::TRACK_VOLUME.to_owned(),
        ParamId::Pan => s::TRACK_PAN.to_owned(),
        ParamId::PanLeft => s::PAN_LEFT.to_owned(),
        ParamId::PanRight => s::PAN_RIGHT.to_owned(),
        ParamId::Send(r) => s::send(&s::return_letter(p.returns.iter().position(|t| t.id == r).unwrap_or(0))),
        ParamId::TrackOn => s::TRACK_ACTIVATOR.to_owned(),
        ParamId::DeviceOn(_) => s::DEVICE_ACTIVATOR.to_owned(),
        ParamId::Device(d, k) => {
            let info = nova.plugins.rack.get(d).and_then(|i| i.params().iter().find(|p| p.id == k));
            info.map_or_else(|| s::parameter(k), |i| i.name.clone())
        }
        ParamId::Tempo => s::SONG_TEMPO.to_owned(),
    }
}

/// A value as the control writes it.
pub fn text(nova: &Nova, p: &Project, id: ParamId, v: f64) -> String {
    match id {
        ParamId::Volume => format!("{} dB", crate::strip::level_text(level_at(v, MAX_VOLUME_DB))),
        ParamId::Send(_) => format!("{} dB", crate::strip::level_text(level_at(v, MAX_SEND_DB))),
        ParamId::Pan | ParamId::PanLeft | ParamId::PanRight => crate::strip::pan_text((v * 2.0 - 1.0) as f32),
        ParamId::TrackOn | ParamId::DeviceOn(_) => if v >= 0.5 { s::ON } else { s::OFF }.to_owned(),
        ParamId::Tempo => format!("{:.2} BPM", core::tempo_at(p, v)),
        ParamId::Device(d, k) => {
            let Some(i) = nova.plugins.rack.get(d) else { return format!("{:.1} %", v * 100.0) };
            let unit = i.params().iter().find(|p| p.id == k).map_or("", |p| &p.unit);
            let text = crate::device_view::short(i.text(k, v));
            if unit.is_empty() || text.ends_with(unit) { text } else { format!("{text} {unit}") }
        }
    }
}

pub(crate) fn number(text: &str) -> Option<f64> {
    let t = text.trim().replace(',', ".");
    let end = t.char_indices().find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || *i == 0 && "+-".contains(*c)));
    t[..end.map_or(t.len(), |e| e.0)].parse().ok()
}

/// Reads a value the user typed.
pub fn parse(nova: &Nova, p: &Project, id: ParamId, typed: &str) -> Option<f64> {
    let low = typed.trim().to_lowercase();
    let level = |max: f32| {
        if low.starts_with("-inf") { Some(0.0) } else { number(&low).map(|v| level_pos(v as f32, max)) }
    };
    let v = match id {
        ParamId::Volume => level(MAX_VOLUME_DB)?,
        ParamId::Send(_) => level(MAX_SEND_DB)?,
        ParamId::Pan | ParamId::PanLeft | ParamId::PanRight => {
            let n = if low == "c" { 0.0 } else { number(&low)? };
            let n = if low.ends_with('l') { -n.abs() } else { n };
            (n / 50.0 + 1.0) / 2.0
        }
        ParamId::TrackOn | ParamId::DeviceOn(_) => match low.as_str() {
            "on" => 1.0,
            "off" => 0.0,
            _ => number(&low)?,
        },
        ParamId::Tempo => core::tempo_pos(p, number(&low)?),
        ParamId::Device(d, k) => {
            // Plug-ins only write their values: the one that reads closest is the one meant.
            let Some(i) = nova.plugins.rack.get(d) else { return number(&low).map(|v| (v / 100.0).clamp(0.0, 1.0)) };
            let n = steps(nova, id).unwrap_or(2_000).min(2_000);
            let all = (0..=n).map(|x| f64::from(x) / f64::from(n));
            let same = |v: &f64| i.text(k, *v).trim().to_lowercase() == low;
            if let Some(v) = all.clone().find(same) {
                return Some(v);
            }
            let want = number(&low)?;
            let off = |v: f64| number(&i.text(k, v)).map(|x| (x - want).abs());
            all.filter_map(|v| Some((v, off(v)?))).min_by(|a, b| a.1.total_cmp(&b.1))?.0
        }
    };
    Some(v.clamp(0.0, 1.0))
}

/// The mixer or a device, with its parameters.
pub(crate) struct Group {
    pub name: String,
    /// `None`: the mixer.
    pub device: Option<nova_core::arrangement::DeviceId>,
    pub params: Vec<ParamId>,
}

pub(crate) fn groups(nova: &Nova, p: &Project, t: &Track) -> Vec<Group> {
    let mut mixer = vec![ParamId::Volume];
    match t.mixer.pan {
        Pan::Stereo(_) => mixer.push(ParamId::Pan),
        Pan::Split { .. } => mixer.extend([ParamId::PanLeft, ParamId::PanRight]),
    }
    if t.kind == TrackKind::Main {
        mixer.push(ParamId::Tempo);
    } else {
        mixer.push(ParamId::TrackOn);
        // A return only has the sends that were enabled.
        let there = |r: &TrackId| t.kind != TrackKind::Return || t.mixer.sends.contains_key(r);
        mixer.extend(p.returns.iter().map(|r| r.id).filter(there).map(ParamId::Send));
    }
    let mut out = vec![Group { name: s::MIXER.to_owned(), device: None, params: mixer }];
    for d in &t.chain {
        let mut params = vec![ParamId::DeviceOn(d.id)];
        if let Some(i) = nova.plugins.rack.get(d.id) {
            params.extend(
                i.params().iter().filter(|p| !p.read_only && p.automatable).map(|p| ParamId::Device(d.id, p.id)),
            );
        }
        // Those of a plug-in that is not there are known by their envelopes.
        let more = t.automation.keys().filter(|k| k.device() == Some(d.id) && !params.contains(k)).copied();
        let more: Vec<ParamId> = more.collect();
        params.extend(more);
        let DeviceKind::Plugin(plugin) = &d.kind else { continue };
        out.push(Group { name: plugin.id.name.clone(), device: Some(d.id), params });
    }
    out
}

fn is_automated(p: &Project, t: &Track, id: ParamId) -> bool {
    match id {
        ParamId::Tempo => !p.tempo.shown_points().is_empty(),
        _ => t.automation.contains_key(&id),
    }
}

/// Every automated parameter of a track.
pub fn automated(p: &Project, t: &Track) -> Vec<ParamId> {
    let tempo = (t.kind == TrackKind::Main && !p.tempo.shown_points().is_empty()).then_some(ParamId::Tempo);
    t.automation.keys().copied().chain(tempo).collect()
}

/// Red while automation drives a parameter, grey when it is suspended.
fn dot(ui: &Ui, p: &Project, track: TrackId, id: ParamId) -> Option<egui::Color32> {
    let th = Theme::current(ui.ctx());
    let t = p.track(track)?;
    is_automated(p, t, id).then(|| if core::is_suspended(p, track, id) { th.text3 } else { th.automation })
}

fn select(nova: &mut Nova, track: TrackId, lane: Option<usize>, id: Option<ParamId>) {
    match (lane, id) {
        (None, id) => nova.automation.set_main(track, id),
        (Some(k), Some(id)) => {
            if let Some(l) = nova.automation.lanes_mut(track).get_mut(k) {
                l.param = id;
            }
        }
        _ => {}
    }
}

/// The two menus that choose what a lane shows: device, then parameter. `lane`: one under the
/// track, or its own row.
pub fn choosers(nova: &mut Nova, ui: &mut Ui, t: &Track, lane: Option<usize>, width: f32) {
    let p = nova.project().clone();
    let th = Theme::current(ui.ctx());
    let current = match lane {
        None => nova.automation.main_param(t.id),
        Some(k) => nova.automation.lanes(t.id).get(k).map(|l| l.param),
    };
    let all = groups(nova, &p, t);
    let only = nova.automation.only_automated;
    let here = |g: &Group| current.is_some_and(|c| c.device() == g.device);
    let of = |what: &str| match lane {
        None => s::of(what, &t.name),
        Some(k) => s::of(&format!("{what} {}", k + 2), &t.name),
    };
    // A coloured dot stands before those that have an envelope.
    let entry = |ui: &mut Ui, on: bool, text: &str, automated: bool| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(2.0 * theme::GRID, theme::GRID), egui::Sense::hover());
            if automated {
                ui.painter().circle_filled(r.center(), theme::GRID / 2.0, th.automation);
            }
            ui.radio(on, text).clicked()
        })
        .inner
    };
    let half = (width - ui.spacing().item_spacing.x) / 2.0;
    let text = all.iter().find(|g| here(g)).map_or(s::NONE, |g| &g.name);
    widgets::menu_button(ui, text, &of(s::AUTOMATED_DEVICE), half, |ui| {
        if ui.checkbox(&mut nova.automation.only_automated, s::ONLY_AUTOMATED).clicked() {
            ui.close();
        }
        ui.separator();
        if lane.is_none() && ui.radio(current.is_none(), s::NONE).clicked() {
            select(nova, t.id, lane, None);
            ui.close();
        }
        for g in &all {
            let first = g.params.iter().find(|x| is_automated(&p, t, **x));
            if only && first.is_none() {
                continue;
            }
            if entry(ui, here(g), &g.name, first.is_some()) {
                // The switch of a device comes first in its list; its parameters matter more.
                let usual = g.params.get(usize::from(g.device.is_some())).or(g.params.first());
                select(nova, t.id, lane, first.or(usual).copied());
                ui.close();
            }
        }
    });
    let Some(id) = current else { return };
    let text = name(nova, &p, id);
    let r = ui.scope(|ui| {
        widgets::menu_button(ui, &text, &of(s::AUTOMATED_PARAMETER), half, |ui| {
            egui::ScrollArea::vertical().max_height(80.0 * theme::GRID).show(ui, |ui| {
                let params = all.iter().filter(|g| here(g)).flat_map(|g| &g.params);
                for x in params.filter(|x| !only || is_automated(&p, t, **x) || **x == id) {
                    if entry(ui, *x == id, &name(nova, &p, *x), is_automated(&p, t, *x)) {
                        select(nova, t.id, lane, Some(*x));
                        ui.close();
                    }
                }
            });
        });
    });
    if let Some(color) = dot(ui, &p, t.id, id) {
        let at = r.response.rect.left_top() + vec2(theme::GRID / 2.0, theme::GRID / 2.0);
        ui.painter().circle_filled(at, theme::GRID / 2.0, color);
    }
}

/// Bounds of the tempo shown in its lane.
pub fn tempo_range(nova: &mut Nova, ui: &mut Ui) {
    use nova_core::time::{MAX_BPM, MIN_BPM};
    let (lo, hi) = nova.project().tempo_range;
    for (label, v, a, b, default) in
        [(s::TEMPO_MIN, lo, MIN_BPM, hi - 1.0, 60.0), (s::TEMPO_MAX, hi, lo + 1.0, MAX_BPM, 200.0)]
    {
        let out = widgets::NumField::new(label, v, a, b).default_value(default).show(ui);
        if out.began {
            nova.history.begin_gesture(s::UNDO_TEMPO_RANGE);
        }
        if let Some(v) = out.value {
            let low = label == s::TEMPO_MIN;
            nova.history.edit(s::UNDO_TEMPO_RANGE, |p| if low { p.tempo_range.0 = v } else { p.tempo_range.1 = v });
        }
        if out.ended {
            nova.history.end_gesture();
        }
        out.response.on_hover_text(label);
    }
}

/// The buttons at the end of a track's own line: hide its lanes, add one.
pub fn lane_buttons(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    use egui_phosphor::regular as icon;
    let th = Theme::current(ui.ctx());
    let ui_state = &mut nova.automation;
    if ui_state.lanes.get(&t.id).is_some_and(|v| !v.is_empty()) {
        let open = !ui_state.hidden.contains(&t.id);
        let glyph = if open { icon::CARET_DOWN } else { icon::CARET_RIGHT };
        let r = widgets::toggle(ui, open, glyph, &s::of(s::SHOW_LANES, &t.name), th.accent, s::SHOW_LANES);
        if r.clicked() && !ui_state.hidden.remove(&t.id) {
            ui_state.hidden.insert(t.id);
        }
    }
    let r = widgets::small_toggle(ui, false, "+", &s::of(s::ADD_LANE, &t.name), th.accent, s::ADD_LANE_TIP);
    if r.clicked() {
        let mods = ui.input(|i| i.modifiers);
        let current = nova.automation.main_param(t.id);
        if mods.alt {
            for id in automated(nova.project(), t) {
                if !nova.automation.lanes.get(&t.id).is_some_and(|v| v.iter().any(|l| l.param == id)) {
                    nova.automation.add_lane(t.id, id);
                }
            }
            nova.automation.hidden.remove(&t.id);
        } else {
            nova.automation.add_lane(t.id, current.unwrap_or(ParamId::Volume));
            if !mods.command {
                // The envelope moves to its lane; the clips are clear again.
                nova.automation.set_main(t.id, None);
            }
        }
    }
}

pub fn show_automation(nova: &mut Nova, track: TrackId, id: ParamId, new_lane: bool) {
    // The tempo has its lane on Main, whatever track it was asked from.
    let track = if id == ParamId::Tempo { MAIN } else { track };
    nova.automation.on = true;
    if new_lane {
        nova.automation.add_lane(track, id);
    } else {
        nova.automation.set_main(track, Some(id));
    }
    nova.arrange.make_room(nova.history.project(), track);
}

pub fn re_enable(nova: &mut Nova, only: Option<(TrackId, ParamId)>) {
    nova.history.edit(s::RE_ENABLE_AUTOMATION, |p| core::re_enable(p, only));
}

pub fn delete(nova: &mut Nova, track: TrackId, id: ParamId) {
    nova.history.edit(s::UNDO_DELETE_AUTOMATION, |p| core::set_envelope(p, track, id, Envelope::default()));
}

/// The items every control that can be automated has in its context menu.
pub fn menu_items(nova: &mut Nova, ui: &mut Ui, track: TrackId, id: ParamId) {
    let mut done = false;
    if ui.button(s::SHOW_AUTOMATION).clicked() {
        show_automation(nova, track, id, false);
        done = true;
    }
    if ui.button(s::SHOW_AUTOMATION_LANE).clicked() {
        show_automation(nova, track, id, true);
        done = true;
    }
    let p = nova.project();
    let has = p.track(track).is_some_and(|t| is_automated(p, t, id));
    if core::is_suspended(p, track, id) && ui.button(s::RE_ENABLE_AUTOMATION).clicked() {
        re_enable(nova, Some((track, id)));
        done = true;
    }
    let led = id == ParamId::Tempo && !nova.project().tempo.led.is_empty();
    if led && ui.button(s::UNFOLLOW_TEMPO).clicked() {
        nova.history.edit(s::UNFOLLOW_TEMPO, nova_core::lead::unfollow);
        done = true;
    }
    if has && !led && ui.button(s::DELETE_AUTOMATION).clicked() {
        delete(nova, track, id);
        done = true;
    }
    if done {
        ui.close();
    }
}

/// Marks a control that is automated, and in Automation Mode shows the envelope of the one
/// that is used.
pub fn mark(nova: &mut Nova, ui: &Ui, r: &Response, track: TrackId, id: ParamId) {
    if let Some(color) = dot(ui, nova.project(), track, id) {
        let at = pos2(r.rect.left() + theme::GRID / 2.0, r.rect.top() + theme::GRID / 2.0);
        ui.painter().circle_filled(at, theme::GRID / 2.0, color);
    }
    let clips = nova.project().track(track).map_or(&[][..], |t| &t.clips);
    let by = nova_core::clip_envelope::ClipParam::Track(id);
    if clips.iter().any(|c| c.clip.envelopes.get(by).is_some()) {
        let at = pos2(r.rect.right() - theme::GRID / 2.0, r.rect.top() + theme::GRID / 2.0);
        ui.painter().circle_filled(at, theme::GRID / 2.0, Theme::current(ui.ctx()).modulation);
    }
    let lane = nova.automation.lanes(track).iter().any(|l| l.param == id);
    if nova.automation.on && (r.clicked() || r.drag_started()) && !lane {
        nova.automation.set_main(track, Some(id));
    }
}

/// [`mark`], with the context menu.
pub fn attach(nova: &mut Nova, ui: &Ui, r: &Response, track: TrackId, id: ParamId) {
    mark(nova, ui, r, track, id);
    r.context_menu(|ui| menu_items(nova, ui, track, id));
}

/// Automation Mode and Lock Envelopes, above the headers.
pub fn view_buttons(nova: &mut Nova, ui: &mut Ui) {
    use egui_phosphor::regular as icon;
    let th = Theme::current(ui.ctx());
    let tip = match nova.keymap.shortcut(crate::keymap::Action::AutomationMode) {
        Some(k) => format!("{} ({k})", s::AUTOMATION_MODE),
        None => s::AUTOMATION_MODE.to_owned(),
    };
    if widgets::toggle(ui, nova.automation.on, icon::BEZIER_CURVE, s::AUTOMATION_MODE, th.automation, &tip).clicked() {
        nova.automation.on = !nova.automation.on;
    }
    let locked = nova.project().lock_envelopes;
    let glyph = if locked { icon::LOCK } else { icon::LOCK_OPEN };
    if widgets::toggle(ui, locked, glyph, s::LOCK_ENVELOPES, th.accent, s::LOCK_ENVELOPES_TIP).clicked() {
        nova.history.edit(s::LOCK_ENVELOPES, |p| p.lock_envelopes = !locked);
    }
}

/// Automation Arm and Re-Enable Automation, in the control bar.
pub fn control_buttons(nova: &mut Nova, ui: &mut Ui) {
    use egui_phosphor::regular as icon;
    let th = Theme::current(ui.ctx());
    let arm = nova.automation.arm;
    if widgets::toggle(ui, arm, icon::LINE_SEGMENTS, s::AUTOMATION_ARM, th.rec, s::AUTOMATION_ARM_TIP).clicked() {
        nova.automation.arm = !arm;
    }
    let lit = core::any_suspended(nova.project()).then_some(th.automation);
    let glyph = icon::ARROW_COUNTER_CLOCKWISE;
    if widgets::icon_button(ui, glyph, s::RE_ENABLE_AUTOMATION, lit, s::RE_ENABLE_TIP).clicked() && lit.is_some() {
        re_enable(nova, None);
    }
}

/// Draw Mode by its key: pressed, it stays; held while the mouse is used, it ends with it.
pub fn draw_key(nova: &mut Nova, ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    if let Some(since) = nova.automation.draw_key
        && !nova.keymap.is_down(ctx, crate::keymap::Action::DrawMode)
    {
        nova.automation.draw_key = None;
        if now - since > HELD {
            nova.notes.draw = !nova.notes.draw;
        }
    }
}
