//! The Device View (`docs/spec/08-devices.md` §1, `docs/spec/09-plugins.md`): the chain
//! of the selected track, from left to right, with a meter between devices.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use egui::{Align2, CursorIcon, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Device, DeviceId, DeviceKind, SideChain, TrackId, TrackKind};
use nova_core::automation::ParamId;
use nova_core::edit::{self, device_mut, find_device};
use nova_core::mixer::{self, Tap};
use nova_core::native::{Model, Native, Role as Kind};
use nova_core::plugin::{Plugin, PluginFormat, PluginId, Settings};
use nova_core::project::Project;
use nova_plugins::rack::Trouble;

use crate::app::Nova;
use crate::automation;
use crate::keymap::{Action, Context};
use crate::plugins::{self, edit_with_states};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, MeterView, NumField, Slide, SlideOutput};
use crate::{native_view, params};

pub const DEFAULT_HEIGHT: f32 = 60.0 * theme::GRID;
pub const MIN_HEIGHT: f32 = 44.0 * theme::GRID;
pub const MAX_HEIGHT: f32 = 120.0 * theme::GRID;
pub const TITLE: f32 = 7.0 * theme::GRID;
/// Width of a folded device.
const FOLDED: f32 = 7.0 * theme::GRID;
const MIN_CARD: f32 = 60.0 * theme::GRID;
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
        }
    }
}

/// The track whose devices are shown.
pub fn shown_track(nova: &Nova) -> Option<TrackId> {
    let p = nova.project();
    let selected = nova.arrange.selection.tracks(p).last().copied();
    selected.or(nova.device_view.track).filter(|t| p.track(*t).is_some())
}

/// Where a new device goes: after the last selected one, else at the end.
fn insertion(nova: &Nova, track: TrackId) -> usize {
    let chain = nova.project().track(track).map(|t| t.chain.as_slice()).unwrap_or_default();
    chain.iter().rposition(|d| nova.device_view.selected.contains(&d.id)).map_or(chain.len(), |i| i + 1)
}

/// Selected devices that are on the shown track, in the order of the chain.
fn selected(nova: &Nova) -> Vec<DeviceId> {
    let track = shown_track(nova).and_then(|t| nova.project().track(t));
    let chain = track.map(|t| t.chain.as_slice()).unwrap_or_default();
    chain.iter().map(|d| d.id).filter(|d| nova.device_view.selected.contains(d)).collect()
}

/// Commands that act on devices when the view has the keyboard. `false`: not one of them.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    let ids = selected(nova);
    let track = shown_track(nova);
    match action {
        Action::Delete => {
            // A picked parameter goes first.
            if let (Some(id), Some(k)) = (nova.plugins.configure, nova.device_view.picked.take()) {
                let left = plugins::panel(nova, id).into_iter().filter(|x| *x != k).collect();
                let which = ParamId::Device(id, k);
                let automated = track.filter(|t| !automation::envelope(nova, nova.project(), *t, which).is_empty());
                if let Some(t) = automated {
                    // Its automation goes with it.
                    let ask = rfd::MessageDialog::new()
                        .set_title("Nova")
                        .set_description(s::REMOVE_AUTOMATED)
                        .set_buttons(rfd::MessageButtons::YesNo);
                    if ask.show() == rfd::MessageDialogResult::Yes {
                        nova.history.edit(s::UNDO_CONFIGURE, |p| {
                            nova_core::automation::set_envelope(p, t, which, Default::default());
                            if let Some(plugin) = device_mut(p, id).and_then(|d| d.plugin_mut()) {
                                plugin.panel = Some(left);
                            }
                        });
                    }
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
                let all = p.all_tracks().flat_map(|t| &t.chain);
                nova.device_view.clipboard = all.filter(|d| ids.contains(&d.id)).cloned().collect();
                if action == Action::Cut {
                    delete(nova, &ids);
                }
            }
        }
        Action::Paste => {
            if let Some(track) = track {
                let (devices, at) = (nova.device_view.clipboard.clone(), insertion(nova, track));
                let mut new = Vec::new();
                nova.history.edit(s::UNDO_COPY_DEVICE, |p| new = edit::paste_devices(p, &devices, track, at));
                nova.device_view.selected = new;
            }
        }
        Action::Duplicate => {
            if let Some(track) = track.filter(|_| !ids.is_empty()) {
                let at = insertion(nova, track);
                let new =
                    edit_with_states(nova, s::UNDO_COPY_DEVICE, |p| edit::place_devices(p, &ids, track, at, true));
                nova.device_view.selected = new;
            }
        }
        Action::SelectAll => {
            let chain = track.and_then(|t| nova.project().track(t)).map(|t| t.chain.iter().map(|d| d.id).collect());
            nova.device_view.selected = chain.unwrap_or_default();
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
    let Some(track) = shown_track(nova) else { return };
    let at = insertion(nova, track);
    let (instrument, window) = (kind.is_instrument(), matches!(kind, DeviceKind::Plugin(_)));
    let mut new = None;
    let alone = nova.mixer.exclusive_arm;
    nova.history.edit(s::UNDO_ADD_DEVICE, |p| {
        // An instrument on an empty MIDI track: ready to be played.
        let empty = |t: &&Arc<nova_core::arrangement::Track>| {
            t.kind == TrackKind::Midi && t.chain.is_empty() && t.clips.is_empty()
        };
        let arm = alone && instrument && p.track(track).as_ref().is_some_and(empty);
        new = edit::insert_device(p, track, at, kind);
        if arm {
            crate::strip::arm_only(p, track);
        }
    });
    if let Some(new) = new {
        nova.device_view.selected = vec![new];
        if window && nova.plugins.prefs.auto_open {
            nova.plugins.want_window(new, false);
        }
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
    let levels: HashMap<DeviceId, [f32; 2]> = all.into_iter().map(|(id, l)| (id, l.peak)).collect();
    v.meters.retain(|id, _| levels.contains_key(id));
    for (id, peak) in levels {
        fall(v.meters.entry(id).or_default(), peak);
    }
}

pub fn show(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let rect = ui.max_rect();
    if crate::widgets::pressed_in(ui, rect) {
        nova.view.focus = Context::Device;
    }
    ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, th.line));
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
    let color = if t.kind == TrackKind::Main { th.text3 } else { theme::track_color(t.color) };
    if t.chain.is_empty() {
        message(ui, s::NO_DEVICE);
    }

    let inner = rect.shrink2(vec2(2.0 * GAP, 2.0 * GAP));
    let h = inner.height() - ui.spacing().scroll.bar_width;
    let mut cards: Vec<(DeviceId, Rect)> = Vec::new();
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    egui::ScrollArea::horizontal().id_salt(("devices", track)).auto_shrink(false).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
        ui.horizontal_top(|ui| {
            if !t.chain.is_empty() {
                meter(ui, h, nova.device_view.input, s::CHAIN_INPUT);
            }
            // Without a level of its own, a device that is off shows what it lets through.
            let mut level = nova.device_view.input;
            for d in &t.chain {
                let w = width(nova, d, h);
                let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                if ui.is_rect_visible(r) {
                    let mut card = ui.new_child(
                        UiBuilder::new().max_rect(r).id_salt(d.id).layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    card.set_clip_rect(ui.clip_rect().intersect(r.expand(1.0)));
                    card_ui(nova, &mut card, r, &project, d, color);
                }
                cards.push((d.id, r));
                level = nova.device_view.meters.get(&d.id).copied().unwrap_or(level);
                meter(ui, h, level, &s::of(s::LEVEL, &name(d)));
            }
            add_button(nova, ui);
        });
    });
    move_devices(nova, ui, rect, track, &cards);
}

fn name(d: &Device) -> String {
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
    if nova.device_view.folded.contains(&d.id) {
        return FOLDED;
    }
    if let Some(n) = d.native() {
        return if nova.device_view.compact.contains(&d.id) {
            MIN_CARD
        } else {
            native_view::width(n, h).max(MIN_CARD)
        };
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
    let label = name(d);
    let selected = nova.device_view.selected.contains(&d.id);
    let folded = nova.device_view.folded.contains(&d.id);
    let edge = if selected { th.accent } else { th.line };
    ui.painter().rect(r, theme::RADIUS_DEVICE, th.raised, Stroke::new(1.0, edge), StrokeKind::Inside);
    let title = if folded { r } else { Rect::from_min_size(r.min, vec2(r.width(), TITLE)) };

    // Behind the buttons: selection, folding, dragging.
    let back = ui.interact(title, ui.scope_id().with("title"), Sense::click_and_drag());
    back.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
    if back.clicked() || back.drag_started() {
        let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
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
        let r = widgets::toggle(ui, d.on, icon::POWER, &what, color, s::DEVICE_ACTIVATOR);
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
        let galley = ui.painter().layout_no_wrap(label.clone(), theme::body(theme::SIZE_BODY), text);
        let clip = Rect::from_min_max(pos2(r.left(), r.top() + TITLE), r.max);
        let at = pos2(r.center().x - galley.size().y / 2.0, r.bottom() - 2.0 * GAP);
        let shape = egui::epaint::TextShape::new(at, galley, text).with_angle(-std::f32::consts::FRAC_PI_2);
        ui.painter_at(clip).add(shape);
        return;
    }

    ui.painter()
        .line_segment([pos2(r.left(), title.bottom()), pos2(r.right(), title.bottom())], Stroke::new(1.0, th.line));
    let bar = title.shrink2(vec2(theme::GRID / 2.0, (TITLE - theme::CONTROL_HEIGHT) / 2.0));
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
        activator(nova, ui);
        left = ui.min_rect().right();
    });
    let space = Rect::from_min_max(pos2(left + GAP, bar.top()), pos2(right - GAP, bar.bottom()));
    let mut job = egui::text::LayoutJob::simple_singleline(label.clone(), theme::body(theme::SIZE_BODY), text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(space.width().max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(space.left_center() - vec2(0.0, galley.size().y / 2.0), galley, text);

    let body = Rect::from_min_max(pos2(r.left(), title.bottom()), r.max).shrink(GAP);
    body_ui(nova, ui, body, p, d, color);
}

fn title_menu(nova: &mut Nova, back: &egui::Response, id: DeviceId) {
    if back.secondary_clicked() && !nova.device_view.selected.contains(&id) {
        nova.device_view.selected = vec![id];
    }
    back.context_menu(|ui| {
        for (label, action) in [
            (s::CUT, Action::Cut),
            (s::COPY, Action::Copy),
            (s::PASTE, Action::Paste),
            (s::DUPLICATE, Action::Duplicate),
            (s::DELETE, Action::Delete),
        ] {
            let shortcut = nova.keymap.shortcut(action).unwrap_or_default();
            if ui.add(egui::Button::new(label).shortcut_text(shortcut)).clicked() {
                nova.device_view.picked = None;
                run(nova, action);
                ui.close();
            }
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
        _ => return,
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
        let filter: &[&str] = if vst3 { &["vstpreset"] } else { &["fxp", "fxb"] };
        if ui.button(s::LOAD_PRESET).clicked() {
            if let Some(path) = rfd::FileDialog::new().add_filter(s::PRESETS, filter).pick_file() {
                load_preset(nova, id, &path);
            }
            ui.close();
        }
        if ui.button(s::SAVE_PRESET).clicked() {
            let suggested = format!("{}.{}", plugin.id.name, filter[0]);
            let dialog = rfd::FileDialog::new().add_filter(s::PRESETS, filter).set_file_name(suggested);
            if let Some(mut path) = dialog.save_file() {
                if path.extension().is_none() {
                    path.set_extension(filter[0]);
                }
                save_preset(nova, id, &path);
            }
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
        let mut out = slide.bar(&mut ui, r.size(), color);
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
            let tap = side.map_or(Tap::PostFx, |c| c.tap);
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
    widgets::menu_button(ui, crate::strip::tap_name(side.tap), &s::of(s::SIDECHAIN_TAP, &dev), w, |ui| {
        for tap in [Tap::PreFx, Tap::PostFx, Tap::PostMixer] {
            if ui.radio(side.tap == tap, crate::strip::tap_name(tap)).clicked() {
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
    Plugin(PluginId, bool),
}

/// The button at the end of the chain: the devices of Nova, then every plug-in that is
/// installed, with a search field.
fn add_button(nova: &mut Nova, ui: &mut Ui) {
    let r = ui.button(format!("{} {}", icon::PLUS, s::ADD_DEVICE));
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, s::ADD_DEVICE));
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
        let found = offers(nova);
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
            match o {
                Offer::Native(m) => add_native(nova, m),
                Offer::Plugin(id, instrument) => add_plugin(nova, &id, instrument),
            }
            ui.close();
        }
    });
}

/// What the shown track takes and the search keeps: the name, and what it is.
fn offers(nova: &Nova) -> Vec<(Offer, String, String)> {
    let words: Vec<String> = nova.device_view.search.split_whitespace().map(str::to_lowercase).collect();
    let keep = |text: String| words.iter().all(|w| text.to_lowercase().contains(w));
    // Instruments and MIDI effects go on MIDI tracks only.
    let midi = shown_track(nova).and_then(|t| nova.project().track(t)).is_some_and(|t| t.kind == TrackKind::Midi);
    let own = Model::ALL.into_iter().filter(|m| midi || m.role() == Kind::Audio).map(|m| {
        let kind = match m.role() {
            Kind::Midi => s::ROLE_MIDI,
            Kind::Instrument => s::ROLE_INSTRUMENT,
            Kind::Audio => s::ROLE_AUDIO,
        };
        (Offer::Native(m), s::native(m.name()).to_owned(), kind.to_owned())
    });
    let own = own.filter(|(_, name, kind)| keep(format!("{name} {kind}")));
    let plugins = nova.plugins.catalog.entries().into_iter().filter(|e| midi || !e.instrument);
    let plugins = plugins
        .filter(|e| keep(format!("{} {} {} {}", e.id.name, e.id.vendor, e.id.format.name(), e.categories.join(" "))));
    let plugins = plugins.map(|e| {
        let about = format!("{} · {}", e.id.vendor, e.id.format.name());
        (Offer::Plugin(e.id.clone(), e.instrument), e.id.name.clone(), about)
    });
    own.chain(plugins).collect()
}

/// Devices dragged by their title: in this chain, or onto the header or strip of a track.
fn move_devices(nova: &mut Nova, ui: &mut Ui, view: Rect, track: TrackId, cards: &[(DeviceId, Rect)]) {
    let Some(id) = nova.device_view.drag else { return };
    let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let th = Theme::current(ui.ctx());
    let copy = ui.input(|i| if cfg!(target_os = "macos") { i.modifiers.alt } else { i.modifiers.ctrl });
    ui.ctx().set_cursor_icon(if copy { CursorIcon::Copy } else { CursorIcon::Grabbing });
    let target = if view.contains(pos) {
        let k = cards.iter().position(|(_, r)| pos.x < r.center().x).unwrap_or(cards.len());
        let x = match cards.get(k) {
            Some((_, r)) => r.left() - METER / 2.0 - GAP,
            None => cards.last().map_or(view.left(), |(_, r)| r.right() + METER / 2.0 + GAP),
        };
        ui.painter().line_segment([pos2(x, view.top()), pos2(x, view.bottom())], Stroke::new(2.0, th.accent));
        Some((track, k))
    } else {
        nova.arrange.track_under(pos).map(|(t, r)| {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("device-drop"));
            let painter = ui.ctx().layer_painter(layer);
            painter.rect_stroke(r, 0.0, Stroke::new(2.0, th.accent), StrokeKind::Inside);
            (t, usize::MAX)
        })
    };
    if ui.input(|i| i.pointer.any_released()) {
        nova.device_view.drag = None;
        let mut ids = selected(nova);
        if !ids.contains(&id) {
            ids = vec![id];
        }
        let Some((to, at)) = target else { return };
        let placed = if copy {
            edit_with_states(nova, s::UNDO_COPY_DEVICE, |p| edit::place_devices(p, &ids, to, at, true))
        } else {
            let mut placed = Vec::new();
            nova.history.edit(s::UNDO_MOVE_DEVICE, |p| placed = edit::place_devices(p, &ids, to, at, false));
            placed
        };
        if placed.is_empty() {
            nova.view.message = s::ROUTE_LOOPS.to_owned();
        } else {
            nova.device_view.selected = placed;
        }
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
