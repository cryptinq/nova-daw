//! What the cards of Nova's own devices show: every parameter, in the order of its table.

use std::sync::Arc;

use egui::{Rect, Sense, Ui, UiBuilder, pos2, vec2};
use nova_core::arrangement::{Device, DeviceId, TrackId};
use nova_core::automation::ParamId;
use nova_core::edit::device_mut;
use nova_core::native::{Native, Scale};
use nova_core::project::Project;

use crate::app::Nova;
use crate::automation;
use crate::device_view::{CELL, GAP, gesture, rows, set_parameters};
use crate::params;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, Slide};

pub fn width(n: &Native, h: f32) -> f32 {
    n.model.specs().len().div_ceil(rows(h)) as f32 * CELL.x + 2.0 * GAP
}

pub fn body(nova: &mut Nova, ui: &mut Ui, body: Rect, p: &Project, d: &Arc<Device>, color: egui::Color32) {
    let Some(n) = d.native() else { return };
    let Some(track) = nova_core::edit::track_of(p, d.id) else { return };
    let per_column = rows(body.height() + theme::GRID * 7.0 + 2.0 * GAP);
    for k in 0..n.model.specs().len() {
        let at = vec2((k / per_column) as f32 * CELL.x, (k % per_column) as f32 * CELL.y);
        let r = Rect::from_min_size(body.min + at, CELL).shrink2(vec2(GAP / 2.0, 1.0));
        cell(nova, ui, r, p, (track, d.id, k as u32), color);
    }
}

/// One control: a switch, a list or a bar.
pub fn cell(
    nova: &mut Nova,
    ui: &mut Ui,
    r: Rect,
    p: &Project,
    (track, id, k): (TrackId, DeviceId, u32),
    color: egui::Color32,
) {
    let th = Theme::current(ui.ctx());
    let Some(n) = params::item(p, id).and_then(|i| i.device()).and_then(|d| d.native()) else { return };
    let Some(spec) = n.model.spec(k) else { return };
    let which = ParamId::Device(id, k);
    let name = s::native(spec.name);
    let v = params::heard(nova, p, id, k);
    // What a macro moves can only be moved by it.
    let free = p.track(track).is_none_or(|t| t.mapped(which).is_none());
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("native", id, k)));
    let ui = &mut ui;
    // Painted: the control beside it already tells its name.
    let label = |ui: &Ui, left: f32, right: f32, y: f32| {
        let font = theme::body(theme::SIZE_SMALL);
        let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), font, th.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(right - left);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(left, y - galley.size().y / 2.0), galley, th.text);
    };
    let response = match spec.scale {
        Scale::Switch => {
            let mut at = r;
            at.set_height(theme::CONTROL_HEIGHT);
            let out = ui.scope_builder(UiBuilder::new().max_rect(at), |ui| {
                ui.add_enabled_ui(free, |ui| {
                    let state = if v > 0.5 { s::ON } else { s::OFF };
                    ui.horizontal_centered(|ui| widgets::small_toggle(ui, v > 0.5, state, name, color, name)).inner
                })
                .inner
            });
            label(ui, out.inner.rect.right() + GAP, r.right(), out.inner.rect.center().y);
            if out.inner.clicked() {
                automation::control(nova, s::UNDO_PARAMETER, |p| {
                    if let Some(d) = device_mut(p, id) {
                        d.set_value(k, Some(if v > 0.5 { 0.0 } else { 1.0 }));
                    }
                });
            }
            out.inner
        }
        Scale::Choice(all) => {
            let half = r.width() * 0.5;
            label(ui, r.left(), r.left() + half - GAP, r.top() + r.height() * 0.45);
            let now = spec.plain(v) as usize;
            let at = Rect::from_min_max(pos2(r.left() + half, r.top() + theme::GRID / 2.0), r.max);
            let mut chosen = None;
            ui.scope_builder(UiBuilder::new().max_rect(at), |ui| {
                ui.add_enabled_ui(free, |ui| {
                    widgets::menu_button(ui, s::native(all[now]), name, at.width(), |ui| {
                        for (i, t) in all.iter().enumerate() {
                            if ui.radio(i == now, s::native(t)).clicked() {
                                chosen = Some(i);
                                ui.close();
                            }
                        }
                    });
                });
            });
            if let Some(i) = chosen {
                set_parameters(nova, id, &[(k, spec.place(i as f64))]);
            }
            // The name carries the marks and the menu.
            ui.interact(r.with_max_x(at.left()), ui.scope_id().with("name"), Sense::click())
        }
        _ => {
            let text = params::text(nova, p, id, k, v);
            let slide = Slide { label: name, pos: v as f32, default: spec.start() as f32, text, enabled: free };
            let out = slide.bar(ui, r.size(), color);
            gesture(nova, &out, s::UNDO_PARAMETER, |nova, pos| set_parameters(nova, id, &[(k, f64::from(pos))]));
            out.response
        }
    };
    automation::mark(nova, ui, &response, track, which);
    response.context_menu(|ui| automation::menu_items(nova, ui, track, which));
}
