//! The card of a rack (`docs/spec/08-devices.md` §3): macros and their variations, the list of
//! chains with their mixers or their zones, and the devices of the chain that is shown.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{
    Align2, CursorIcon, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Device, DeviceId, TrackId};
use nova_core::automation::ParamId;
use nova_core::edit::{self, Home, find_device};
use nova_core::mixer::{MAX_VOLUME_DB, MIN_DB, level_at, level_pos};
use nova_core::project::Project;
use nova_core::rack::{self, Chain, MACROS, Rack, RackKind, SELECTOR, Zone};
use nova_core::rack_edit;

use crate::app::Nova;
use crate::device_view::{self, CELL, GAP, TITLE, gesture, rows, set_parameters};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, NumField, Slide};
use crate::{automation, pads_view, params};

const NAME: f32 = 28.0 * theme::GRID;
const FIELD: f32 = 12.0 * theme::GRID;
const BUTTON: f32 = 5.0 * theme::GRID;
/// Width of the list of chains, and of that of the variations.
const LIST: f32 = NAME + 2.0 * FIELD + 3.0 * BUTTON + 8.0 * theme::GRID;
const VARIATIONS: f32 = 34.0 * theme::GRID;
const MAPS: f32 = 76.0 * theme::GRID;
const ROW: f32 = theme::CONTROL_HEIGHT + theme::GRID / 2.0;
/// How near an edge of a zone is caught.
const REACH: f32 = 5.0;

/// The values a zone is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Zones {
    Key,
    Velocity,
    Select,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    /// Those of a Drum Rack.
    Pads,
    Macros,
    Variations,
    Chains,
    Devices,
}

/// What the rows of a Drum Rack show instead of the mixer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Rows {
    Notes,
    Sends,
}

/// Something of a rack that has a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Rack(DeviceId),
    Chain(DeviceId),
    Macro(DeviceId, usize),
    Variation(DeviceId, usize),
}

/// State of the racks: not part of the document.
#[derive(Debug, Clone, Default)]
pub struct RackView {
    /// Panels that are not as they are at first: only the variations are hidden then.
    turned: HashSet<(DeviceId, Panel)>,
    /// What the list of chains shows instead of the mixer.
    zones: HashMap<DeviceId, Zones>,
    rows: HashMap<DeviceId, Rows>,
    /// The lowest pad shown, and the last one picked.
    pub base: HashMap<DeviceId, u8>,
    pub pad: HashMap<DeviceId, u8>,
    pub pad_drag: Option<(DeviceId, u8)>,
    /// Racks whose shown chain follows what sounds.
    auto: HashSet<DeviceId>,
    /// The chain shown by each rack.
    open: HashMap<DeviceId, DeviceId>,
    /// Chains selected.
    pub chains: Vec<DeviceId>,
    pub clipboard: Vec<Chain>,
    /// The rack whose macros are being mapped, and the parameter picked.
    pub mapping: Option<(DeviceId, Option<ParamId>)>,
    pub drag: Option<DeviceId>,
    renaming: Option<(Named, String)>,
}

impl RackView {
    pub fn shows(&self, id: DeviceId, panel: Panel) -> bool {
        self.turned.contains(&(id, panel)) == (panel == Panel::Variations)
    }

    pub fn turn(&mut self, id: DeviceId, panel: Panel) {
        if !self.turned.remove(&(id, panel)) {
            self.turned.insert((id, panel));
        }
    }

    pub fn open(&mut self, rack: DeviceId, chain: DeviceId) {
        self.open.insert(rack, chain);
    }

    /// The chain whose devices are shown.
    pub fn shown<'a>(&self, id: DeviceId, r: &'a Rack) -> Option<&'a Chain> {
        self.open.get(&id).and_then(|c| r.chain(*c)).or(r.chains.first())
    }

    pub fn rename(&mut self, what: Named, text: String) {
        self.renaming = Some((what, text));
    }
}

fn edit_rack(nova: &mut Nova, id: DeviceId, label: &'static str, f: impl FnOnce(&mut Rack)) {
    nova.history.edit(label, |p| {
        if let Some(r) = edit::device_mut(p, id).and_then(|d| d.rack_mut()) {
            f(r);
        }
    });
}

fn edit_chains(nova: &mut Nova, ids: &[DeviceId], label: &'static str, f: impl Fn(&mut Chain)) {
    nova.history.edit(label, |p| {
        for id in ids {
            if let Some(c) = edit::chain_mut(p, *id) {
                f(c);
            }
        }
    });
}

/// A chain without a name has that of its first device.
pub fn chain_name(p: &Project, c: &Chain) -> String {
    if !c.name_is_auto {
        return c.name.clone();
    }
    // What a sampler plays says more than its own name.
    let sample = c.devices.iter().find_map(|d| crate::sampler_view::sample_name(p, d.native()?));
    sample.or(c.devices.first().map(|d| params::device_name(d))).unwrap_or_else(|| s::CHAIN.to_owned())
}

pub fn width(nova: &Nova, d: &Device, r: &Rack, h: f32) -> f32 {
    let v = &nova.device_view.racks;
    let mut w = 2.0 * GAP;
    if r.kind == RackKind::Drum && v.shows(d.id, Panel::Pads) {
        w += pads_view::WIDTH + GAP;
    }
    if v.shows(d.id, Panel::Macros) {
        w += usize::from(r.shown).div_ceil(rows(h)) as f32 * CELL.x + GAP;
    }
    if v.shows(d.id, Panel::Variations) {
        w += VARIATIONS + GAP;
    }
    if v.mapping.is_some_and(|m| m.0 == d.id) {
        w += MAPS + GAP;
    }
    if v.shows(d.id, Panel::Chains) {
        w += list_width(v, d.id, r) + GAP;
    }
    if v.shows(d.id, Panel::Devices) {
        let devices = v.shown(d.id, r).map(|c| &c.devices[..]).unwrap_or_default();
        w += device_view::row_width(nova, devices, h - TITLE - 2.0 * GAP) + GAP;
    }
    w
}

/// Wider when there are more sends than fit.
fn list_width(v: &RackView, id: DeviceId, r: &Rack) -> f32 {
    let sends = if v.rows.get(&id) == Some(&Rows::Sends) { r.returns.len() } else { 0 };
    LIST + sends.saturating_sub(3) as f32 * (FIELD + GAP)
}

pub fn title_buttons(nova: &mut Nova, ui: &mut Ui, id: DeviceId, r: &Rack, label: &str) {
    let th = Theme::current(ui.ctx());
    let of = |what: &str| s::of(what, label);
    let pads = (r.kind == RackKind::Drum).then_some((Panel::Pads, icon::GRID_FOUR, s::SHOW_PADS));
    for (panel, glyph, what) in pads.into_iter().chain([
        (Panel::Macros, icon::SLIDERS_HORIZONTAL, s::SHOW_MACROS),
        (Panel::Variations, icon::CAMERA, s::SHOW_VARIATIONS),
        (Panel::Chains, icon::LIST, s::SHOW_CHAINS),
        (Panel::Devices, icon::SQUARES_FOUR, s::SHOW_DEVICES),
    ]) {
        let on = nova.device_view.racks.shows(id, panel);
        if widgets::toggle(ui, on, glyph, &of(what), th.accent, what).clicked() {
            nova.device_view.racks.turn(id, panel);
        }
    }
    let mapping = nova.device_view.racks.mapping.is_some_and(|m| m.0 == id);
    if widgets::small_toggle(ui, mapping, s::MAP, &of(s::MAP), th.play, s::MAP_TIP).clicked() {
        nova.device_view.racks.mapping = (!mapping).then_some((id, None));
    }
    if widgets::icon_button(ui, icon::DICE_FIVE, &of(s::RANDOMIZE_MACROS), None, s::RANDOMIZE_MACROS).clicked() {
        let mut dice = seed();
        let draw = move || {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice >> 11) as f64 / (1u64 << 53) as f64
        };
        automation::control(nova, s::RANDOMIZE_MACROS, |p| rack_edit::randomize(p, id, draw));
    }
    let shown = r.shown;
    if shown < MACROS as u8 && widgets::icon_button(ui, icon::PLUS, &of(s::MORE_MACROS), None, s::MORE_MACROS).clicked()
    {
        edit_rack(nova, id, s::MORE_MACROS, |r| r.shown = shown + 1);
    }
    // One that moves something stays.
    let used = r.maps.iter().any(|m| m.index + 1 == shown);
    if shown > 1
        && !used
        && widgets::icon_button(ui, icon::MINUS, &of(s::FEWER_MACROS), None, s::FEWER_MACROS).clicked()
    {
        edit_rack(nova, id, s::FEWER_MACROS, |r| r.shown = shown - 1);
    }
}

fn seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish() | 1
}

pub fn body(nova: &mut Nova, ui: &mut Ui, body: Rect, p: &Project, d: &Arc<Device>, color: egui::Color32) {
    let Some(r) = d.rack() else { return };
    let Some(track) = edit::track_of(p, d.id) else { return };
    let th = Theme::current(ui.ctx());
    if nova.device_view.racks.auto.contains(&d.id) {
        follow_sound(nova, d.id, r);
    }
    let mut left = body.left();
    let mut take = |ui: &Ui, w: f32| {
        let area = Rect::from_min_size(pos2(left, body.top()), vec2(w, body.height()));
        left += w + GAP;
        let x = left - GAP / 2.0;
        ui.painter().line_segment([pos2(x, body.top()), pos2(x, body.bottom())], Stroke::new(1.0, th.line));
        area
    };
    let shows = |nova: &Nova, panel| nova.device_view.racks.shows(d.id, panel);
    if r.kind == RackKind::Drum && shows(nova, Panel::Pads) {
        let area = take(ui, pads_view::WIDTH);
        pads_view::show(nova, ui, area, p, (d.id, r));
    }
    if shows(nova, Panel::Macros) {
        let per_column = rows(body.height() + TITLE + 2.0 * GAP);
        let area = take(ui, usize::from(r.shown).div_ceil(per_column) as f32 * CELL.x);
        for k in 0..usize::from(r.shown) {
            let at = vec2((k / per_column) as f32 * CELL.x, (k % per_column) as f32 * CELL.y);
            let at = Rect::from_min_size(area.min + at, CELL).shrink2(vec2(GAP / 2.0, 1.0));
            macro_ui(nova, ui, at, p, (track, d.id, r, k), color);
        }
    }
    if shows(nova, Panel::Variations) {
        let area = take(ui, VARIATIONS);
        variations_ui(nova, ui, area, d.id, r);
    }
    if nova.device_view.racks.mapping.is_some_and(|m| m.0 == d.id) {
        let area = take(ui, MAPS);
        maps_ui(nova, ui, area, p, d.id, r);
    }
    if shows(nova, Panel::Chains) {
        let area = take(ui, list_width(&nova.device_view.racks, d.id, r));
        chains_ui(nova, ui, area, p, track, (d.id, r));
    }
    if shows(nova, Panel::Devices) {
        let area = body.with_min_x(left);
        let shown = nova.device_view.racks.shown(d.id, r);
        let (spot, devices) = match shown {
            Some(c) => (device_view::Spot::In(Home::Chain(c.id), usize::MAX), &c.devices[..]),
            None => (device_view::Spot::NewChain(d.id), &[][..]),
        };
        let name = shown.map_or_else(|| s::CHAIN.to_owned(), |c| row_name(p, r, c));
        let color = shown.map_or(color, |c| theme::track_color(c.color));
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("devices"), |ui| {
            device_view::row_ui(nova, ui, area.height(), p, (spot, &name, devices), color);
        });
    }
}

/// A return without a name has its letter.
pub fn row_name(p: &Project, r: &Rack, c: &Chain) -> String {
    let k = r.returns.iter().position(|x| x.id == c.id).filter(|_| c.name_is_auto);
    k.map_or_else(|| chain_name(p, c), s::return_chain)
}

/// Shows the chain that sounds, when the one shown does not.
fn follow_sound(nova: &mut Nova, id: DeviceId, r: &Rack) {
    let loud = |c: &&Chain| nova.device_view.level(c.id) > 1e-3;
    let shown = nova.device_view.racks.shown(id, r);
    if shown.is_some_and(|c| loud(&c)) {
        return;
    }
    if let Some(c) = r.chains.iter().find(loud) {
        nova.device_view.racks.open(id, c.id);
    }
}

// ---- Macros ----

fn macro_ui(
    nova: &mut Nova,
    ui: &mut Ui,
    r: Rect,
    p: &Project,
    (track, id, rack, k): (TrackId, DeviceId, &Rack, usize),
    color: egui::Color32,
) {
    let th = Theme::current(ui.ctx());
    let Some(m) = rack.macros.get(k) else { return };
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("macro", id, k)));
    let ui = &mut ui;
    let name = params::macro_name(nova, p, rack, k);
    if rename_field(nova, ui, r, Named::Macro(id, k)) {
        return;
    }
    let which = ParamId::Device(id, k as u32);
    let v = params::heard(nova, p, id, k as u32);
    let mut of = rack.maps.iter().filter(|x| usize::from(x.index) == k);
    // Alone, a parameter tells its value.
    let text = match (of.next(), of.next()) {
        (Some(rack::Mapping { target: ParamId::Device(d, q), .. }), None) => {
            let x = rack.maps.iter().find(|x| usize::from(x.index) == k).map_or(v, |x| x.value(v));
            params::text(nova, p, *d, *q, x)
        }
        _ => params::text(nova, p, id, k as u32, v),
    };
    let label = s::macro_label(k + 1, &name);
    let free = p.track(track).is_none_or(|t| t.mapped(which).is_none());
    let slide = Slide { label: &label, pos: v as f32, default: 0.0, text, enabled: free };
    let used = rack.maps.iter().any(|x| usize::from(x.index) == k);
    let color = m.color.map_or(if used { color } else { th.text3 }, theme::track_color);
    let out = slide.cell(ui, r.size(), color, &name);
    gesture(nova, &out, s::UNDO_MACRO, |nova, pos| set_parameters(nova, id, &[(k as u32, f64::from(pos))]));
    automation::mark(nova, ui, &out.response, track, which);
    if let Some((_, picked)) = nova.device_view.racks.mapping.filter(|m| m.0 == id) {
        // The parameter picked goes here, or leaves.
        let resp = ui.interact(r, ui.scope_id().with("map"), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, s::map_macro(k + 1)));
        let hot = resp.hovered() && picked.is_some();
        ui.painter().rect_stroke(
            r,
            theme::RADIUS,
            Stroke::new(1.0, if hot { th.play } else { th.line }),
            StrokeKind::Inside,
        );
        if let (true, Some(target)) = (resp.clicked(), picked) {
            let there = rack.mapping(target).is_some_and(|m| usize::from(m.index) == k);
            nova.history.edit(s::UNDO_MAP, |p| {
                rack_edit::unmap(p, id, target);
                if !there {
                    rack_edit::map(p, id, k as u8, target);
                }
            });
        }
        return;
    }
    let (no_random, no_variation, own_color) = (m.no_random, m.no_variation, m.color);
    out.response.context_menu(|ui| {
        if ui.button(s::RENAME).clicked() {
            nova.device_view.racks.rename(Named::Macro(id, k), name.clone());
            ui.close();
        }
        if let Some(c) = widgets::color_grid(ui, own_color) {
            edit_rack(nova, id, s::UNDO_COLOR, |r| r.macros[k].color = Some(c));
            ui.close();
        }
        let mut on = no_random;
        if ui.checkbox(&mut on, s::NO_RANDOM).changed() {
            edit_rack(nova, id, s::NO_RANDOM, |r| r.macros[k].no_random = on);
        }
        let mut on = no_variation;
        if ui.checkbox(&mut on, s::NO_VARIATION).changed() {
            edit_rack(nova, id, s::NO_VARIATION, |r| r.macros[k].no_variation = on);
        }
        ui.separator();
        automation::menu_items(nova, ui, track, which);
    });
}

/// While macros are being mapped, the parameters of the rack are picked rather than moved.
/// Drawn over the control.
pub fn pick(nova: &mut Nova, ui: &mut Ui, r: Rect, which: ParamId, name: &str) {
    let Some((id, picked)) = nova.device_view.racks.mapping else { return };
    let Some(rack) = find_device(nova.history.project(), id).and_then(|(_, d)| d.rack()) else {
        nova.device_view.racks.mapping = None;
        return;
    };
    if !which.device().is_some_and(|d| rack.holds(d)) {
        return;
    }
    let th = Theme::current(ui.ctx());
    let mapped = rack.mapping(which).is_some();
    let resp = ui.interact(r, ui.scope_id().with(("pick", which)), Sense::click_and_drag());
    let on = picked == Some(which);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, s::map_parameter(name)));
    let fill = th.play.gamma_multiply(if on { 0.45 } else { 0.18 });
    let edge = if on || mapped { th.play } else { th.play.gamma_multiply(0.4) };
    ui.painter().rect(r, theme::RADIUS, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    if resp.clicked() || resp.drag_started() {
        nova.device_view.racks.mapping = Some((id, Some(which)));
    }
}

/// Items to map a parameter to a macro of the racks around it.
pub fn map_items(nova: &mut Nova, ui: &mut Ui, which: ParamId) {
    let Some(d) = which.device() else { return };
    let p = nova.project();
    let Some(t) = edit::track_of(p, d).and_then(|t| p.track(t)) else { return };
    if let Some((id, _)) = t.mapped(which) {
        if ui.button(s::UNMAP).clicked() {
            nova.history.edit(s::UNDO_MAP, |p| rack_edit::unmap(p, id, which));
            ui.close();
        }
        return;
    }
    // The nearest rack.
    let mut around = t.devices().into_iter().filter(|x| x.id != d && x.rack().is_some_and(|r| r.holds(d)));
    let Some((id, r)) = around.next_back().and_then(|x| Some((x.id, x.rack()?))) else { return };
    let names: Vec<String> =
        (0..usize::from(r.shown)).map(|k| s::macro_label(k + 1, &params::macro_name(nova, p, r, k))).collect();
    ui.menu_button(s::MAP_TO, |ui| {
        for (k, name) in names.iter().enumerate() {
            if ui.button(name).clicked() {
                nova.history.edit(s::UNDO_MAP, |p| rack_edit::map(p, id, k as u8, which));
                ui.close();
            }
        }
    });
}

/// What each macro moves, and how far.
fn maps_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, p: &Project, id: DeviceId, r: &Rack) {
    let th = Theme::current(ui.ctx());
    ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("maps"), |ui| {
        if r.maps.is_empty() {
            let text = egui::RichText::new(s::NO_MAPS).font(theme::body(theme::SIZE_SMALL)).color(th.text3);
            ui.add(egui::Label::new(text).wrap());
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP / 2.0, GAP / 2.0);
            let mut maps: Vec<_> = r.maps.clone();
            maps.sort_by_key(|m| m.index);
            for m in maps {
                let name = automation::name(nova, p, m.target);
                ui.push_id(m.target, |ui| {
                    ui.horizontal(|ui| {
                        text_at(ui, &format!("{} {name}", m.index + 1), 36.0 * theme::GRID, th.text);
                        for (what, v, top) in [(s::MAP_MIN, m.min, false), (s::MAP_MAX, m.max, true)] {
                            let out = NumField::new(&s::of(what, &name), v * 127.0, 0.0, 127.0)
                                .default_value(if top { 127.0 } else { 0.0 })
                                .decimals(1)
                                .chars(5)
                                .show(ui);
                            if out.began {
                                nova.history.begin_gesture(s::UNDO_MAP);
                            }
                            if let Some(x) = out.value {
                                edit_rack(nova, id, s::UNDO_MAP, |r| {
                                    if let Some(m) = r.maps.iter_mut().find(|x| x.target == m.target) {
                                        *if top { &mut m.max } else { &mut m.min } = x / 127.0;
                                    }
                                });
                            }
                            if out.ended {
                                nova.history.end_gesture();
                            }
                            if let ParamId::Device(d, k) = m.target {
                                out.response.on_hover_text(format!("{what}: {}", params::text(nova, p, d, k, v)));
                            }
                        }
                        if widgets::icon_button(ui, icon::X, &s::of(s::UNMAP, &name), None, s::UNMAP).clicked() {
                            nova.history.edit(s::UNDO_MAP, |p| rack_edit::unmap(p, id, m.target));
                        }
                    });
                });
            }
        });
    });
}

fn variations_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, id: DeviceId, r: &Rack) {
    let th = Theme::current(ui.ctx());
    ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("variations"), |ui| {
        let new = ui.button(format!("{} {}", icon::PLUS, s::NEW_VARIATION));
        new.widget_info(|| WidgetInfo::labeled(Role::Button, true, s::NEW_VARIATION));
        if new.clicked() {
            nova.history.edit(s::NEW_VARIATION, |p| rack_edit::store_variation(p, id, None, s::variation));
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = GAP / 2.0;
            for (i, v) in r.variations.iter().enumerate() {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                if rename_field(nova, ui, row, Named::Variation(id, i)) {
                    continue;
                }
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, s::recall(&v.name)));
                // Whether the macros are where it puts them.
                let of = r.macros.iter().zip(&v.values);
                let here = of.clone().all(|(m, v)| m.no_variation || (m.value - v).abs() < 1e-6);
                let fill = if resp.hovered() { th.lane } else { th.raised };
                ui.painter().rect(row, theme::RADIUS, fill, Stroke::new(1.0, th.line), StrokeKind::Inside);
                let ink = if here { th.accent } else { th.text };
                paint_text(ui, row.shrink2(vec2(theme::GRID, 0.0)), &format!("{} {}", icon::PLAY, v.name), ink);
                if resp.clicked() {
                    automation::control(nova, s::UNDO_RECALL, |p| rack_edit::recall_variation(p, id, i));
                }
                resp.context_menu(|ui| {
                    if ui.button(s::OVERWRITE_VARIATION).clicked() {
                        nova.history.edit(s::OVERWRITE_VARIATION, |p| {
                            rack_edit::store_variation(p, id, Some(i), s::variation);
                        });
                        ui.close();
                    }
                    if ui.button(s::RENAME).clicked() {
                        nova.device_view.racks.rename(Named::Variation(id, i), v.name.clone());
                        ui.close();
                    }
                    if ui.button(s::DUPLICATE).clicked() {
                        edit_rack(nova, id, s::NEW_VARIATION, |r| r.variations.insert(i + 1, r.variations[i].clone()));
                        ui.close();
                    }
                    if ui.button(s::DELETE).clicked() {
                        edit_rack(nova, id, s::DELETE_VARIATION, |r| {
                            r.variations.remove(i);
                        });
                        ui.close();
                    }
                });
            }
        });
    });
}

// ---- Chains ----

fn chains_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, p: &Project, track: TrackId, (id, r): (DeviceId, &Rack)) {
    let th = Theme::current(ui.ctx());
    let label = p
        .track(track)
        .and_then(|t| t.item(id))
        .and_then(|i| i.device())
        .map_or(String::new(), |d| params::device_name(d));
    let head = area.with_max_y(area.top() + ROW);
    ui.scope_builder(UiBuilder::new().max_rect(head).id_salt("head"), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP / 2.0;
            let zones = nova.device_view.racks.zones.get(&id).copied();
            let mut kinds = vec![(Zones::Select, s::ZONE_CHAIN, s::CHAIN_ZONES)];
            if r.kind == RackKind::Drum {
                kinds.clear();
                rows_toggles(nova, ui, id, r, &label);
            }
            if r.kind == RackKind::Midi || r.kind == RackKind::Instrument {
                kinds.insert(0, (Zones::Velocity, s::ZONE_VEL, s::VELOCITY_ZONES));
                kinds.insert(0, (Zones::Key, s::ZONE_KEY, s::KEY_ZONES));
            }
            for (z, text, name) in kinds {
                let on = zones == Some(z);
                if widgets::small_toggle(ui, on, text, &s::of(name, &label), th.accent, name).clicked() {
                    if on {
                        nova.device_view.racks.zones.remove(&id);
                    } else {
                        nova.device_view.racks.zones.insert(id, z);
                    }
                }
            }
            let auto = nova.device_view.racks.auto.contains(&id);
            let name = s::of(s::AUTO_SELECT, &label);
            if r.kind != RackKind::Midi
                && widgets::small_toggle(ui, auto, s::AUTO, &name, th.accent, s::AUTO_SELECT_TIP).clicked()
                && !nova.device_view.racks.auto.remove(&id)
            {
                nova.device_view.racks.auto.insert(id);
            }
            if widgets::icon_button(ui, icon::PLUS, &s::of(s::CREATE_CHAIN, &label), None, s::CREATE_CHAIN).clicked() {
                let mut new = None;
                nova.history.edit(s::CREATE_CHAIN, |p| new = rack_edit::add_chain(p, id, false));
                if let Some(c) = new {
                    show_chain(nova, id, c);
                }
            }
        });
    });
    let mut list = area.with_min_y(head.bottom());
    if r.kind == RackKind::Drum {
        // Under the others, as many as fit in half of the room.
        let h = ((r.returns.len() + 1) as f32 * ROW).min(list.height() / 2.0);
        let returns = list.with_min_y(list.bottom() - h);
        list.max.y = returns.top();
        returns_ui(nova, ui, returns, p, track, (id, r));
    }
    let zones = nova.device_view.racks.zones.get(&id).copied().filter(|_| !r.chains.is_empty());
    if let Some(z) = zones {
        let ruler = list.with_max_y(list.top() + ROW * 0.7).with_min_x(list.left() + NAME);
        ruler_ui(nova, ui, ruler, p, track, id, z);
        list.min.y = ruler.bottom();
    }
    nova.device_view.lists.push((id, list, Vec::new()));
    ui.scope_builder(UiBuilder::new().max_rect(list).id_salt("list"), |ui| {
        if r.chains.is_empty() {
            let text = egui::RichText::new(s::NO_CHAIN).font(theme::body(theme::SIZE_SMALL)).color(th.text3);
            ui.add(egui::Label::new(text).wrap());
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for c in &r.chains {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                if let Some(l) = nova.device_view.lists.iter_mut().find(|l| l.0 == id) {
                    l.2.push((c.id, row));
                }
                if ui.is_rect_visible(row) {
                    let mut ui = ui.new_child(UiBuilder::new().max_rect(row).id_salt(c.id));
                    chain_ui(nova, &mut ui, row, p, (track, id, r, c), zones);
                }
            }
        });
    });
}

/// What the rows of a Drum Rack show.
fn rows_toggles(nova: &mut Nova, ui: &mut Ui, id: DeviceId, r: &Rack, label: &str) {
    let th = Theme::current(ui.ctx());
    let now = nova.device_view.racks.rows.get(&id).copied();
    let sends = (!r.returns.is_empty()).then_some((Rows::Sends, s::CHAIN_SENDS, s::CHAIN_SENDS_TIP));
    for (what, text, tip) in [(Rows::Notes, s::CHAIN_IO, s::CHAIN_IO_TIP)].into_iter().chain(sends) {
        let on = now == Some(what);
        if widgets::small_toggle(ui, on, text, &s::of(tip, label), th.accent, tip).clicked() {
            if on {
                nova.device_view.racks.rows.remove(&id);
            } else {
                nova.device_view.racks.rows.insert(id, what);
            }
        }
    }
}

fn returns_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, p: &Project, track: TrackId, (id, r): (DeviceId, &Rack)) {
    let th = Theme::current(ui.ctx());
    ui.painter().line_segment([area.left_top(), area.right_top()], Stroke::new(1.0, th.line));
    ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("returns"), |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.set_height(ROW);
                text_at(ui, s::RETURN_CHAINS, NAME, th.text2);
                let more = r.returns.len() < rack::MAX_RETURNS;
                if more && widgets::icon_button(ui, icon::PLUS, s::CREATE_RETURN, None, s::CREATE_RETURN).clicked() {
                    let mut new = None;
                    nova.history.edit(s::CREATE_RETURN, |p| new = rack_edit::add_chain(p, id, true));
                    if let Some(c) = new {
                        show_chain(nova, id, c);
                    }
                }
            });
            for c in &r.returns {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let mut ui = ui.new_child(UiBuilder::new().max_rect(row).id_salt(c.id));
                chain_ui(nova, &mut ui, row, p, (track, id, r, c), None);
            }
        });
    });
}

/// The notes of a drum chain: what plays it, what it plays, what it cuts.
fn notes_ui(nova: &mut Nova, ui: &mut Ui, (id, c, name): (DeviceId, &Chain, &str)) {
    let one = c.receive.is_some();
    let fields =
        [(s::RECEIVE, c.receive.map_or(-1.0, f64::from), -1.0, true), (s::PLAY_NOTE, f64::from(c.play), 0.0, one)];
    for (k, (what, v, min, on)) in fields.into_iter().enumerate() {
        let text = if v < 0.0 { s::ALL_NOTES.to_owned() } else { s::key_name(v as u8) };
        let first = if k == 0 { v } else { 60.0 };
        let out = NumField::new(&s::of(what, name), v, min, 127.0)
            .default_value(first)
            .text(text)
            .chars(5)
            .enabled(on)
            .show(ui);
        if out.began {
            nova.history.begin_gesture(s::UNDO_CHAIN_IO);
        }
        if let Some(x) = out.value.map(f64::round) {
            let ids = affected(nova, c.id);
            edit_chains(nova, &ids, s::UNDO_CHAIN_IO, |c| {
                if k == 1 {
                    c.play = x as u8;
                } else {
                    c.receive = (x >= 0.0).then_some(x as u8);
                }
            });
        }
        if out.ended {
            nova.history.end_gesture();
        }
        let gm = s::percussion(v.max(0.0) as u8).filter(|_| v >= 0.0).unwrap_or_default();
        out.response.on_hover_text(format!("{what} {gm}"));
    }
    let text = c.choke.map_or_else(|| "–".to_owned(), |g| (g + 1).to_string());
    ui.add_enabled_ui(one, |ui| {
        widgets::menu_button(ui, &text, &s::of(s::CHOKE, name), FIELD, |ui| {
            for g in std::iter::once(None).chain((0..rack::CHOKE_GROUPS).map(Some)) {
                let text = g.map_or_else(|| s::NO_CHOKE.to_owned(), |g| (g + 1).to_string());
                if ui.selectable_label(c.choke == g, text).clicked() {
                    let ids = affected(nova, c.id);
                    edit_chains(nova, &ids, s::UNDO_CHAIN_IO, |c| c.choke = g);
                    ui.close();
                }
            }
        });
    });
    let play = widgets::icon_button(ui, icon::PLAY, &s::of(s::PREVIEW_PAD, name), None, s::PREVIEW_PAD);
    if play.is_pointer_button_down_on() {
        pads_view::audition(nova, id, c.receive.unwrap_or(rack::FIRST_PAD));
    }
}

/// Lets only these chains be heard, or more of them.
pub fn solo(nova: &mut Nova, id: DeviceId, ids: &[DeviceId], on: bool, more: bool) {
    edit_rack(nova, id, s::CHAIN_SOLO, |r| {
        for x in &mut r.chains {
            x.solo = if ids.contains(&x.id) { on } else { x.solo && more };
        }
    });
}

pub fn rename_chain(nova: &mut Nova, c: &Chain, name: String) {
    nova.device_view.racks.rename(Named::Chain(c.id), name);
}

/// Shows a chain and selects it.
pub fn show_chain(nova: &mut Nova, rack: DeviceId, chain: DeviceId) {
    let v = &mut nova.device_view;
    v.racks.open(rack, chain);
    v.racks.chains = vec![chain];
    v.selected.clear();
}

fn chain_ui(
    nova: &mut Nova,
    ui: &mut Ui,
    row: Rect,
    p: &Project,
    (track, id, r, c): (TrackId, DeviceId, &Rack, &Chain),
    zones: Option<Zones>,
) {
    let th = Theme::current(ui.ctx());
    let name = row_name(p, r, c);
    let back_of = r.returns.iter().any(|x| x.id == c.id);
    let selected = nova.device_view.racks.chains.contains(&c.id);
    let shown = nova.device_view.racks.shown(id, r).is_some_and(|x| x.id == c.id);
    let back = ui.interact(row, ui.scope_id().with("chain"), Sense::click_and_drag());
    back.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, s::chain(&name)));
    let fill = if selected || shown { th.lane } else { th.raised };
    ui.painter().rect_filled(row, theme::RADIUS_CLIP, fill);
    if selected {
        ui.painter().rect_stroke(row, theme::RADIUS_CLIP, Stroke::new(1.0, th.accent), StrokeKind::Inside);
    }
    if back.clicked() || back.drag_started() {
        let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        if !(more || selected && back.drag_started()) {
            show_chain(nova, id, c.id);
        } else if !selected {
            nova.device_view.racks.open(id, c.id);
            nova.device_view.racks.chains.push(c.id);
        } else if back.clicked() {
            nova.device_view.racks.chains.retain(|x| *x != c.id);
        }
    }
    if back.double_clicked() {
        nova.device_view.racks.rename(Named::Chain(c.id), name.clone());
    }
    if back.drag_started_by(egui::PointerButton::Primary) && !back_of {
        nova.device_view.racks.drag = Some(c.id);
    }
    chain_menu(nova, &back, id, c, &name);

    let bar = Rect::from_min_size(row.min, vec2(theme::GRID, row.height()));
    ui.painter().rect_filled(bar.shrink2(vec2(0.0, 2.0)), 2.0, theme::track_color(c.color));
    let at = Rect::from_min_max(pos2(bar.right() + theme::GRID, row.top()), pos2(row.left() + NAME, row.bottom()));
    if !rename_field(nova, ui, at, Named::Chain(c.id)) {
        let heard = c.on && r.hears(c);
        paint_text(ui, at, &name, if heard { th.text } else { th.text3 });
    }
    let rest = row.with_min_x(row.left() + NAME);
    if let Some(z) = zones {
        zone_ui(nova, ui, rest.shrink2(vec2(0.0, 2.0)), (z, c, &name));
        return;
    }
    let what = nova.device_view.racks.rows.get(&id).copied().filter(|_| r.kind == RackKind::Drum && !back_of);
    if let Some(what) = what {
        ui.scope_builder(UiBuilder::new().max_rect(rest).id_salt("rows"), |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = GAP / 2.0;
                match what {
                    Rows::Notes => notes_ui(nova, ui, (id, c, &name)),
                    Rows::Sends => {
                        for k in 0..c.sends.len() {
                            let label = s::of(&s::send_to(k), &name);
                            mixer_field(nova, ui, p, track, (c.id, rack::SEND + k as u32), &label);
                        }
                    }
                }
            });
        });
        return;
    }
    ui.scope_builder(UiBuilder::new().max_rect(rest).id_salt("mixer"), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP / 2.0;
            if r.kind != RackKind::Midi {
                for (k, what) in [(rack::VOLUME, s::CHAIN_VOLUME), (rack::PAN, s::CHAIN_PAN)] {
                    mixer_field(nova, ui, p, track, (c.id, k), &s::of(what, &name));
                }
            }
            let ids = affected(nova, c.id);
            let on = c.on;
            let what = s::of(s::CHAIN_ACTIVATOR, &name);
            let power = widgets::toggle(ui, on, icon::POWER, &what, theme::track_color(c.color), s::CHAIN_ACTIVATOR);
            automation::attach(nova, ui, &power, track, ParamId::DeviceOn(c.id));
            if power.clicked() {
                automation::control(nova, s::CHAIN_ACTIVATOR, |p| {
                    for id in &ids {
                        if let Some(c) = edit::chain_mut(p, *id) {
                            c.on = !on;
                        }
                    }
                });
            }
            let on = c.solo;
            let what = s::of(s::CHAIN_SOLO, &name);
            if !back_of && widgets::small_toggle(ui, on, "S", &what, th.solo, s::CHAIN_SOLO).clicked() {
                // Alone, unless more are asked for.
                let more = ui.input(|i| i.modifiers.command);
                solo(nova, id, &ids, !on, more);
            }
            if r.kind != RackKind::Midi {
                let level = nova.device_view.meter(c.id);
                let (m, _) = ui.allocate_exact_size(vec2(2.0 * theme::GRID, ROW - theme::GRID), Sense::hover());
                widgets::vertical_meter(ui, m, &level, false);
            }
        });
    });
}

/// The chains a change is for: those selected when this one is, else this one.
fn affected(nova: &Nova, id: DeviceId) -> Vec<DeviceId> {
    let all = &nova.device_view.racks.chains;
    if all.contains(&id) { all.clone() } else { vec![id] }
}

fn mixer_field(nova: &mut Nova, ui: &mut Ui, p: &Project, track: TrackId, (id, k): (DeviceId, u32), name: &str) {
    let v = params::heard(nova, p, id, k);
    let volume = k != rack::PAN;
    let max = if k == rack::VOLUME { MAX_VOLUME_DB } else { rack::MAX_SEND_DB };
    let field = if volume {
        NumField::new(name, f64::from(level_at(v, max)), f64::from(MIN_DB), f64::from(max))
            .default_value(0.0)
            .step(0.5)
            .decimals(1)
            .text(crate::strip::level_text(level_at(v, max)))
    } else {
        NumField::new(name, (v * 2.0 - 1.0) * 50.0, -50.0, 50.0)
            .default_value(0.0)
            .text(crate::strip::pan_text((v * 2.0 - 1.0) as f32))
    };
    let which = ParamId::Device(id, k);
    let free = p.track(track).is_none_or(|t| t.mapped(which).is_none());
    let out = field.chars(5).enabled(free).show(ui);
    automation::attach(nova, ui, &out.response, track, which);
    if out.began {
        nova.history.begin_gesture(s::UNDO_PARAMETER);
    }
    if let Some(x) = out.value {
        let pos = if volume { level_pos(x as f32, max) } else { (x / 50.0 + 1.0) / 2.0 };
        let all: Vec<DeviceId> = affected(nova, id);
        automation::control(nova, s::UNDO_PARAMETER, |p| {
            for id in all {
                if let Some(c) = edit::chain_mut(p, id) {
                    c.set_value(k, pos);
                }
            }
        });
    }
    if out.ended {
        nova.history.end_gesture();
    }
    pick(nova, ui, out.response.rect, which, name);
}

pub fn chain_menu(nova: &mut Nova, back: &egui::Response, rack: DeviceId, c: &Chain, name: &str) {
    use crate::keymap::Action;
    if back.secondary_clicked() && !nova.device_view.racks.chains.contains(&c.id) {
        show_chain(nova, rack, c.id);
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
                nova.device_view.selected.clear();
                device_view::run(nova, action);
                ui.close();
            }
        }
        ui.separator();
        if ui.button(s::RENAME).clicked() {
            nova.device_view.racks.rename(Named::Chain(c.id), name.to_owned());
            ui.close();
        }
        if let Some(color) = widgets::color_grid(ui, Some(c.color)) {
            let ids = affected(nova, c.id);
            edit_chains(nova, &ids, s::UNDO_COLOR, |c| c.color = color);
            ui.close();
        }
        let owner = edit::rack_of(nova.project(), c.id).and_then(|d| d.rack());
        if owner.is_some_and(|r| r.kind == RackKind::Drum) {
            return;
        }
        for (label, each) in [(s::SPREAD_EQUALLY, None), (s::SPREAD_ONE, Some(1))] {
            if ui.button(label).clicked() {
                // All of them, unless several are selected.
                let picked = affected(nova, c.id);
                let p = nova.history.project();
                let all: Vec<DeviceId> = edit::rack_of(p, c.id)
                    .and_then(|d| d.rack())
                    .map_or(Vec::new(), |r| r.chains.iter().map(|c| c.id).collect());
                let ids: Vec<DeviceId> =
                    all.iter().copied().filter(|c| picked.len() < 2 || picked.contains(c)).collect();
                nova.history.edit(s::UNDO_ZONE, |p| rack_edit::spread_select(p, &ids, each));
                ui.close();
            }
        }
    });
}

// ---- Zones ----

fn zone_of(c: &mut Chain, z: Zones) -> &mut Zone {
    match z {
        Zones::Key => &mut c.key,
        Zones::Velocity => &mut c.velocity,
        Zones::Select => &mut c.select,
    }
}

/// What a zone says in words.
fn zone_text(z: Zones, v: Zone) -> String {
    match z {
        Zones::Key => format!("{} – {}", s::key_name(v.lo), s::key_name(v.hi)),
        _ => format!("{} – {}", v.lo, v.hi),
    }
}

/// The selector, moved by hand, or marks for the keys and the velocities.
fn ruler_ui(nova: &mut Nova, ui: &mut Ui, r: Rect, p: &Project, track: TrackId, id: DeviceId, z: Zones) {
    let th = Theme::current(ui.ctx());
    let x = |v: f32| r.left() + r.width() * v / 128.0;
    let paint = ui.painter_at(r);
    paint.rect_filled(r, 0.0, th.lane);
    if z != Zones::Select {
        for v in (0..128).step_by(if z == Zones::Key { 24 } else { 32 }) {
            let text = if z == Zones::Key { s::key_name(v as u8) } else { v.to_string() };
            let at = pos2(x(v as f32), r.center().y);
            paint.text(at, Align2::LEFT_CENTER, text, theme::mono(theme::SIZE_SMALL - 2.0), th.text3);
        }
        return;
    }
    let which = ParamId::Device(id, SELECTOR);
    let v = params::heard(nova, p, id, SELECTOR);
    let resp = ui.interact(r, ui.scope_id().with("selector"), Sense::click_and_drag());
    resp.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Slider, true, s::CHAIN_SELECTOR);
        w.value = Some((v * 127.0).round());
        w
    });
    let at = x((v * 127.0).round() as f32 + 0.5);
    let half = (r.width() / 256.0).max(1.5);
    let color = if p.track(track).is_some_and(|t| t.mapped(which).is_some()) { th.text3 } else { th.accent };
    paint.rect_filled(Rect::from_x_y_ranges(at - half..=at + half, r.y_range()), 0.0, color);
    automation::mark(nova, ui, &resp, track, which);
    if resp.drag_started() {
        nova.history.begin_gesture(s::UNDO_SELECTOR);
    }
    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let to = (f64::from((pos.x - r.left()) / r.width()) * 128.0).floor().clamp(0.0, 127.0);
        set_parameters(nova, id, &[(SELECTOR, to / 127.0)]);
    }
    if resp.drag_stopped() {
        nova.history.end_gesture();
    }
    resp.context_menu(|ui| automation::menu_items(nova, ui, track, which));
    pick(nova, ui, r, which, s::CHAIN_SELECTOR);
}

/// What the mouse holds of a zone.
#[derive(Debug, Clone, Copy)]
struct Hold {
    part: Part,
    zone: Zone,
    x: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Low,
    High,
    FadeLow,
    FadeHigh,
    All,
}

/// Ends are dragged by their edges, the whole by its middle, fades by the strip above.
fn zone_ui(nova: &mut Nova, ui: &mut Ui, r: Rect, (z, c, name): (Zones, &Chain, &str)) {
    let th = Theme::current(ui.ctx());
    let mut own = c.clone();
    let v = *zone_of(&mut own, z);
    let x = |v: f32| r.left() + r.width() * v / 128.0;
    let (lo, hi) = (x(f32::from(v.lo)), x(f32::from(v.hi) + 1.0));
    let strip = r.top() + r.height() * 0.4;
    let resp = ui.interact(r, ui.scope_id().with(("zone", z)), Sense::click_and_drag());
    let what = match z {
        Zones::Key => s::KEY_ZONE,
        Zones::Velocity => s::VELOCITY_ZONE,
        Zones::Select => s::CHAIN_ZONE,
    };
    resp.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Slider, true, s::of(what, name));
        w.current_text_value = Some(zone_text(z, v));
        w
    });
    let part = |at: egui::Pos2| {
        let low = (at.x - lo).abs() < (at.x - hi).abs();
        if at.y < strip {
            if low { Part::FadeLow } else { Part::FadeHigh }
        } else if (at.x - lo).abs().min((at.x - hi).abs()) < REACH || at.x < lo || at.x > hi {
            if low { Part::Low } else { Part::High }
        } else {
            Part::All
        }
    };
    let key = resp.id.with("hold");
    if resp.drag_started()
        && let Some(at) = ui.input(|i| i.pointer.press_origin())
    {
        ui.data_mut(|d| d.insert_temp(key, Hold { part: part(at), zone: v, x: at.x }));
        nova.history.begin_gesture(s::UNDO_ZONE);
    }
    if let (Some(at), Some(h)) = (resp.interact_pointer_pos(), ui.data(|d| d.get_temp::<Hold>(key)))
        && resp.dragged()
    {
        let by = ((at.x - h.x) / r.width() * 128.0).round() as i32;
        let least = i32::from(z == Zones::Velocity);
        let (a, b) = (i32::from(h.zone.lo), i32::from(h.zone.hi));
        let mut to = h.zone;
        match h.part {
            Part::Low => to.lo = (a + by).clamp(least, b) as u8,
            Part::High => to.hi = (b + by).clamp(a, 127) as u8,
            Part::FadeLow => to.fade_lo = (i32::from(h.zone.fade_lo) + by).clamp(0, b - a) as u8,
            Part::FadeHigh => to.fade_hi = (i32::from(h.zone.fade_hi) - by).clamp(0, b - a) as u8,
            Part::All => {
                let by = by.clamp(least - a, 127 - b);
                (to.lo, to.hi) = ((a + by) as u8, (b + by) as u8);
            }
        }
        let to = to.tidy();
        let ids = affected(nova, c.id);
        edit_chains(nova, &ids, s::UNDO_ZONE, |c| *zone_of(c, z) = to);
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<Hold>(key));
        nova.history.end_gesture();
    }
    if let Some(at) = resp.hover_pos() {
        ui.ctx().set_cursor_icon(match part(at) {
            Part::All => CursorIcon::Grab,
            _ => CursorIcon::ResizeHorizontal,
        });
    }
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.lane);
    let color = theme::track_color(c.color);
    p.rect_filled(Rect::from_min_max(pos2(lo, strip), pos2(hi, r.bottom())), 0.0, color);
    let (from, to) = (x(f32::from(v.lo) + f32::from(v.fade_lo)), x(f32::from(v.hi) + 1.0 - f32::from(v.fade_hi)));
    let shape = [pos2(lo, strip), pos2(from, r.top()), pos2(to, r.top()), pos2(hi, strip)];
    p.add(egui::Shape::convex_polygon(shape.to_vec(), color.gamma_multiply(0.55), Stroke::NONE));
    resp.on_hover_text(zone_text(z, v));
}

// ---- Names ----

/// The field to rename something, over it. `false`: it is not being renamed.
fn rename_field(nova: &mut Nova, ui: &mut Ui, r: Rect, what: Named) -> bool {
    let Some((_, text)) = nova.device_view.racks.renaming.as_mut().filter(|n| n.0 == what) else { return false };
    let field = egui::TextEdit::singleline(text).font(theme::body(theme::SIZE_SMALL)).desired_width(r.width());
    let at = Rect::from_center_size(r.center(), vec2(r.width(), theme::CONTROL_HEIGHT));
    let out = ui.put(at, field);
    out.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, s::RENAME));
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if !out.has_focus() && !out.lost_focus() {
        out.request_focus();
    }
    if out.lost_focus() || enter || esc {
        let text = nova.device_view.racks.renaming.take().map(|n| n.1.trim().to_owned()).unwrap_or_default();
        if !esc {
            rename(nova, what, text);
        }
    }
    true
}

/// Without a name, it gets back the one it has by itself.
fn rename(nova: &mut Nova, what: Named, text: String) {
    let own = (!text.is_empty()).then_some(text.clone());
    match what {
        Named::Rack(id) => edit_rack(nova, id, s::UNDO_RENAME, |r| r.name = own),
        Named::Macro(id, k) => edit_rack(nova, id, s::UNDO_RENAME, |r| r.macros[k].name = own),
        Named::Variation(id, i) => {
            if let Some(n) = own {
                edit_rack(nova, id, s::UNDO_RENAME, |r| r.variations[i].name = n);
            }
        }
        Named::Chain(id) => edit_chains(nova, &[id], s::UNDO_RENAME, |c| {
            c.name_is_auto = text.is_empty();
            c.name.clone_from(&text);
        }),
    }
}

/// The name of a rack in its title, while it is changed.
pub fn title_field(nova: &mut Nova, ui: &mut Ui, r: Rect, id: DeviceId) -> bool {
    rename_field(nova, ui, r, Named::Rack(id))
}

pub fn paint_text(ui: &Ui, r: Rect, text: &str, color: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), theme::body(theme::SIZE_SMALL), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(r.left_center() - vec2(0.0, galley.size().y / 2.0), galley, color);
}

fn text_at(ui: &mut Ui, text: &str, width: f32, color: egui::Color32) {
    let (r, resp) = ui.allocate_exact_size(vec2(width, theme::CONTROL_HEIGHT), Sense::hover());
    paint_text(ui, r, text, color);
    resp.on_hover_text(text);
}
