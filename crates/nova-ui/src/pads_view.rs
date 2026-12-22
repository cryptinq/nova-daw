//! The pads of a Drum Rack (`docs/spec/08-devices.md` §3): sixteen at a time out of 128, one
//! for each note.

use egui::{Align2, CursorIcon, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Device, DeviceId, TrackId};
use nova_core::drum_edit::{self, page_of};
use nova_core::edit;
use nova_core::project::Project;
use nova_core::rack::{Chain, FIRST_PAD, Rack, RackKind};

use crate::app::Nova;
use crate::device_view::GAP;
use crate::keymap::Action;
use crate::rack_view::{self, chain_name};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets;

const OVERVIEW: f32 = 6.0 * theme::GRID;
const PAD: f32 = 17.0 * theme::GRID;
/// Width of the panel.
pub const WIDTH: f32 = OVERVIEW + GAP + 4.0 * PAD;
/// Lowest pad of the highest view.
const LAST: u8 = 112;

/// A pad as drawn: its rack, its note, its place.
pub type Pad = (DeviceId, u8, Rect);

/// What a pad says it plays.
fn pad_name(p: &Project, r: &Rack, note: u8) -> Option<String> {
    let mut on = r.pad(note);
    let first = on.next()?;
    Some(if on.next().is_some() { s::MULTI.to_owned() } else { chain_name(p, first) })
}

/// The first Drum Rack of a track.
pub fn drum_rack(p: &Project, track: TrackId) -> Option<&Rack> {
    let all = p.track(track)?.devices();
    all.into_iter().filter_map(|d| d.rack()).find(|r| r.kind == RackKind::Drum)
}

/// The names of the pads of a track's Drum Rack, by note.
pub fn names(p: &Project, track: TrackId) -> Option<Vec<Option<String>>> {
    let r = drum_rack(p, track)?;
    Some((0..128).map(|n| pad_name(p, r, n)).collect())
}

/// The note to send to a track for a pad of one of its racks to be played: that of the pad,
/// unless the rack is itself on a pad.
fn note_for(p: &Project, rack: DeviceId, note: u8) -> u8 {
    let mut note = note;
    let mut at = rack;
    while let Some((edit::Home::Chain(c), _)) = edit::home_of(p, at) {
        let Some(d) = edit::rack_of(p, c) else { break };
        let chain = d.rack().filter(|r| r.kind == RackKind::Drum).and_then(|r| r.chain(c));
        note = chain.and_then(|c| c.receive).unwrap_or(note);
        at = d.id;
    }
    note
}

/// Plays a pad while the mouse is held.
pub fn audition(nova: &mut Nova, rack: DeviceId, note: u8) {
    let p = nova.project();
    let Some(track) = edit::track_of(p, rack) else { return };
    let note = note_for(p, rack, note);
    crate::live::audition(nova, track, note, 100);
}

/// Shows and selects what is on a pad.
fn pick(nova: &mut Nova, id: DeviceId, r: &Rack, note: u8) {
    let all: Vec<DeviceId> = r.pad(note).map(|c| c.id).collect();
    if let Some(c) = all.first() {
        rack_view::show_chain(nova, id, *c);
    } else {
        nova.device_view.selected.clear();
    }
    nova.device_view.racks.chains = all;
    nova.device_view.racks.pad.insert(id, note);
}

pub fn show(nova: &mut Nova, ui: &mut Ui, area: Rect, p: &Project, (id, r): (DeviceId, &Rack)) {
    let base = nova.device_view.racks.base.get(&id).copied().unwrap_or(FIRST_PAD).min(LAST);
    let strip = area.with_max_x(area.left() + OVERVIEW);
    overview(nova, ui, strip, (id, r), base);
    let grid = area.with_min_x(strip.right() + GAP);
    let size = vec2(grid.width() / 4.0, grid.height() / 4.0);
    for k in 0..16u8 {
        let at = grid.min + vec2(f32::from(k % 4) * size.x, f32::from(3 - k / 4) * size.y);
        let at = Rect::from_min_size(at, size).shrink(1.0);
        nova.device_view.pads.push((id, base + k, at));
        pad_ui(nova, ui, at, p, (id, r), base + k);
    }
}

/// All the pads in small, and those that are shown.
fn overview(nova: &mut Nova, ui: &mut Ui, r: Rect, (id, rack): (DeviceId, &Rack), base: u8) {
    let th = Theme::current(ui.ctx());
    let resp = ui.interact(r, ui.scope_id().with(("pads", id)), Sense::click_and_drag());
    resp.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Slider, true, s::PAD_OVERVIEW);
        w.value = Some(f64::from(base));
        w.current_text_value = Some(format!("{} – {}", s::key_name(base), s::key_name(base + 15)));
        w
    });
    let cell = vec2(r.width() / 4.0, r.height() / 32.0);
    let paint = ui.painter_at(r);
    paint.rect_filled(r, 0.0, th.lane);
    for n in 0..128u8 {
        let Some(c) = rack.pad(n).next() else { continue };
        let at = pos2(r.left() + f32::from(n % 4) * cell.x, r.bottom() - f32::from(n / 4 + 1) * cell.y);
        paint.rect_filled(Rect::from_min_size(at, cell).shrink(0.5), 0.0, theme::track_color(c.color));
    }
    let top = r.bottom() - f32::from(base / 4 + 4) * cell.y;
    let shown = Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), 4.0 * cell.y));
    paint.rect_stroke(shown, 0.0, Stroke::new(1.0, th.accent), StrokeKind::Inside);
    if (resp.clicked() || resp.dragged())
        && let Some(at) = resp.interact_pointer_pos()
    {
        let row = ((r.bottom() - at.y) / cell.y).floor().clamp(0.0, 31.0) as u8;
        let by_row = ui.input(layering);
        let to = if by_row { (row * 4).saturating_sub(4) } else { page_of(row * 4) };
        nova.device_view.racks.base.insert(id, to.min(LAST));
    }
    resp.on_hover_text(s::PAD_OVERVIEW_TIP);
}

/// The modifier that layers sounds and moves the view row by row.
pub fn layering(i: &egui::InputState) -> bool {
    if cfg!(target_os = "macos") { i.modifiers.command } else { i.modifiers.alt }
}

/// Shows other pads: sixteen up or down, or four.
pub fn shift(nova: &mut Nova, id: DeviceId, up: bool, by_row: bool) {
    let base = nova.device_view.racks.base.entry(id).or_insert(FIRST_PAD);
    let by = if by_row { 4 } else { 16 };
    *base = if up { base.saturating_add(by).min(LAST) } else { base.saturating_sub(by) };
}

fn pad_ui(nova: &mut Nova, ui: &mut Ui, at: Rect, p: &Project, (id, r): (DeviceId, &Rack), note: u8) {
    let th = Theme::current(ui.ctx());
    let on: Vec<&Chain> = r.pad(note).collect();
    let ids: Vec<DeviceId> = on.iter().map(|c| c.id).collect();
    let name = pad_name(p, r, note);
    let selected = nova.device_view.racks.pad.get(&id) == Some(&note)
        || on.iter().any(|c| nova.device_view.racks.chains.contains(&c.id));
    let label = s::pad(&s::key_name(note), name.as_deref());
    let resp = ui.interact(at, ui.scope_id().with(("pad", id, note)), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
    let level = ids.iter().map(|c| nova.device_view.level(*c)).fold(0.0f32, f32::max);
    let paint = ui.painter_at(at);
    let color = on.first().map_or(th.panel, |c| theme::mix(th.lane, theme::track_color(c.color), 0.25));
    let fill = theme::mix(color, th.play, (level.sqrt() * 0.7).min(0.7));
    let edge = if selected { th.accent } else { th.line };
    paint.rect(at, theme::RADIUS, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let heard = on.iter().any(|c| c.on && r.hears(c));
    let text = at.shrink2(vec2(theme::GRID, 0.0)).with_max_y(at.top() + (at.height() / 2.0).max(4.0 * theme::GRID));
    match &name {
        Some(n) => rack_view::paint_text(ui, text, n, if heard { th.text } else { th.text3 }),
        None => {
            let font = theme::body(theme::SIZE_SMALL);
            paint.text(at.center(), Align2::CENTER_CENTER, s::key_name(note), font, th.text3);
        }
    }

    if resp.clicked() || resp.drag_started() || resp.secondary_clicked() {
        pick(nova, id, r, note);
    }
    if resp.drag_started_by(egui::PointerButton::Primary) && !on.is_empty() {
        nova.device_view.racks.pad_drag = Some((id, note));
    }
    if resp.hovered() && !on.is_empty() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if resp.double_clicked() && on.len() == 1 {
        rack_view::rename_chain(nova, on[0], name.clone().unwrap_or_default());
    }
    match &on[..] {
        [] => {}
        [c] => rack_view::chain_menu(nova, &resp, id, c, name.as_deref().unwrap_or_default()),
        _ => {
            resp.context_menu(|ui| {
                let shortcut = nova.keymap.shortcut(Action::Delete).unwrap_or_default();
                if ui.add(egui::Button::new(s::DELETE).shortcut_text(shortcut)).clicked() {
                    crate::device_view::run(nova, Action::Delete);
                    ui.close();
                }
            });
        }
    }
    let gm = s::percussion(note).map_or(String::new(), |n| format!(" · {n}"));
    resp.on_hover_text(format!("{} ({note}){gm}", s::key_name(note)));

    // Room for the buttons under the name.
    if on.is_empty() || at.height() < 8.0 * theme::GRID {
        return;
    }
    let bar = Rect::from_min_max(pos2(at.left(), at.bottom() - 4.5 * theme::GRID), at.max).shrink2(vec2(2.0, 1.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(bar).id_salt(("pad", id, note)));
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = theme::GRID / 2.0;
        let muted = on.iter().all(|c| !c.on);
        let of = |what: &str| s::of(what, &label);
        if widgets::small_toggle(ui, muted, "M", &of(s::PAD_MUTE), th.accent, s::PAD_MUTE).clicked() {
            crate::automation::control(nova, s::CHAIN_ACTIVATOR, |p| {
                for id in &ids {
                    if let Some(c) = edit::chain_mut(p, *id) {
                        c.on = muted;
                    }
                }
            });
        }
        let play = widgets::small_toggle(ui, false, icon::PLAY, &of(s::PREVIEW_PAD), th.play, s::PREVIEW_PAD);
        if play.is_pointer_button_down_on() {
            audition(nova, id, note);
        }
        let solo = on.iter().all(|c| c.solo);
        if widgets::small_toggle(ui, solo, "S", &of(s::CHAIN_SOLO), th.solo, s::CHAIN_SOLO).clicked() {
            let more = ui.input(|i| i.modifiers.command);
            rack_view::solo(nova, id, &ids, !solo, more);
        }
    });
}

/// A pad dropped on another one of its rack.
pub fn drop_pad(nova: &mut Nova, id: DeviceId, from: u8, to: u8, layered: bool) {
    if from == to {
        return;
    }
    let label = if layered { s::UNDO_LAYER_PADS } else { s::UNDO_SWAP_PADS };
    nova.history.edit(label, |p| {
        if layered {
            drum_edit::layer_pads(p, id, from, to);
        } else {
            drum_edit::swap_pads(p, id, from, to);
        }
    });
    let d = edit::find_device(nova.project(), id).map(|(_, d)| d.clone());
    if let Some(r) = d.as_ref().and_then(|d| d.rack()) {
        pick(nova, id, r, to);
    }
}

/// `D`: from the rack to its last pad, and back.
pub fn toggle(nova: &mut Nova, d: &Device) {
    let Some(r) = d.rack() else { return };
    if nova.device_view.selected.contains(&d.id) {
        let shown = nova.device_view.racks.shown(d.id, r).and_then(|c| c.receive);
        if let Some(n) = nova.device_view.racks.pad.get(&d.id).copied().or(shown) {
            pick(nova, d.id, r, n);
        }
    } else {
        nova.device_view.racks.chains.clear();
        nova.device_view.selected = vec![d.id];
    }
}

/// Files dropped on a pad, and those above it.
pub fn drop_files(nova: &mut Nova, id: DeviceId, note: u8, paths: &[std::path::PathBuf], layered: bool) {
    let mut assets = Vec::new();
    for path in paths {
        match crate::media::probe_asset(path) {
            Ok(a) => assets.push(a),
            Err(e) => nova.view.message = e,
        }
    }
    if assets.is_empty() {
        return;
    }
    nova.history.edit(s::UNDO_LOAD_SAMPLE, |p| {
        let sounds: Vec<_> =
            assets.into_iter().map(|a| (a.frames, edit::add_asset(p, a))).map(|(f, a)| (a, f)).collect();
        drum_edit::sounds_on_pads(p, id, note, &sounds, layered);
    });
    let d = edit::find_device(nova.project(), id).map(|(_, d)| d.clone());
    if let Some(r) = d.as_ref().and_then(|d| d.rack()) {
        pick(nova, id, r, note);
    }
}
