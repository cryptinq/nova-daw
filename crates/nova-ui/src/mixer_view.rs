//! The Mixer: one strip per track, returns and Main on the right.

use egui::{Align2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use nova_core::arrangement::{Track, TrackKind};

use crate::app::Nova;
use crate::arrange;
use crate::strings as s;
use crate::strip;
use crate::theme::{self, Theme};
use crate::widgets;

pub const DEFAULT_HEIGHT: f32 = 84.0 * theme::GRID;
pub const MIN_HEIGHT: f32 = 50.0 * theme::GRID;
pub const MAX_HEIGHT: f32 = 160.0 * theme::GRID;
const STRIP: f32 = 26.0 * theme::GRID;
const NAME: f32 = 6.0 * theme::GRID;
const TOOLS: f32 = 7.0 * theme::GRID;
const PEAK: f32 = 9.0 * theme::GRID;
const MIN_FADER: f32 = 12.0 * theme::GRID;
const GAP: f32 = theme::GRID / 2.0;

pub fn show(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let rect = ui.max_rect();
    crate::info::area(ui, rect, s::INFO_MIXER);
    crate::clip_view::resize_edge(ui, rect, &mut nova.mixer.height, (MIN_HEIGHT, MAX_HEIGHT));
    let tools = Rect::from_min_size(rect.min, vec2(TOOLS, rect.height()));
    sections(nova, ui, tools);

    // What is heard, wherever automation puts it.
    let p = crate::automation::shown(nova);
    let mut fixed: Vec<_> = if nova.mixer.returns { p.returns.clone() } else { Vec::new() };
    fixed.push(p.main.clone());
    // The strips on the right leave at least one for the tracks.
    let right_w = (fixed.len() as f32 * STRIP).min((rect.width() - TOOLS - STRIP).max(STRIP));
    let left = Rect::from_min_max(pos2(tools.right(), rect.top() + 1.0), pos2(rect.right() - right_w, rect.bottom()));
    let right = Rect::from_min_max(pos2(left.right(), left.top()), rect.max);
    let shown: Vec<_> = p.tracks.iter().filter(|t| !nova.arrange.is_hidden(&p, t)).cloned().collect();
    for (area, tracks, id) in [(left, &shown, "mixer-tracks"), (right, &fixed, "mixer-returns")] {
        let mut child = ui.new_child(UiBuilder::new().max_rect(area));
        egui::ScrollArea::horizontal().id_salt(id).auto_shrink(false).show_viewport(&mut child, |ui, view| {
            let (all, _) = ui.allocate_exact_size(vec2(tracks.len() as f32 * STRIP, area.height()), Sense::hover());
            for (i, t) in tracks.iter().enumerate() {
                let x = i as f32 * STRIP;
                if x + STRIP < view.left() || x > view.right() {
                    continue;
                }
                let r = Rect::from_min_size(all.min + vec2(x, 0.0), vec2(STRIP, area.height()));
                strip_ui(nova, ui, r, t);
            }
        });
    }
    ui.painter().vline(right.left(), right.shrink(2.0 * theme::GRID).y_range(), Stroke::new(1.0, th.line));
}

/// Buttons that show or hide the sections.
fn sections(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r.shrink(GAP)));
    ui.spacing_mut().item_spacing.y = GAP;
    let m = &mut nova.mixer;
    for (flag, text, name) in [
        (&mut m.io, "I/O", s::SHOW_IO),
        (&mut m.sends, "S", s::SHOW_SENDS),
        (&mut m.returns, "R", s::SHOW_RETURNS),
        (&mut m.delay, "D", s::SHOW_DELAY),
        (&mut m.load, "C", s::SHOW_LOAD),
    ] {
        if widgets::small_toggle(&mut ui, *flag, text, name, th.accent, name).clicked() {
            *flag = !*flag;
        }
    }
}

fn strip_ui(nova: &mut Nova, ui: &mut Ui, r: Rect, t: &Track) {
    let th = Theme::current(ui.ctx());
    let selected = matches!(&nova.arrange.selection, arrange::Selection::Tracks(v) if v.contains(&t.id));
    let painter = ui.painter().clone();
    let color = if t.kind == TrackKind::Main { th.text2 } else { theme::track_color(t.color) };
    let whole = r;
    let r = r.shrink2(vec2(1.0, GAP));
    let radius = theme::RADIUS;
    let tint = if selected { 0.2 } else { 0.07 };
    painter.rect_filled(r, radius, theme::mix(th.raised, color, tint));
    if selected {
        painter.rect_stroke(r, radius, Stroke::new(1.0, color), StrokeKind::Inside);
    }
    nova.arrange.add_area(t.id, whole.intersect(ui.clip_rect()));
    let back = ui.interact(r, ui.scope_id().with(("strip", t.id)), Sense::click());
    if back.clicked() {
        arrange::select_track(nova, t.id, ui.input(|i| i.modifiers));
    }
    arrange::track_menu(nova, &back, t);

    let name = Rect::from_min_size(r.min, vec2(r.width(), NAME));
    painter.rect_filled(name, egui::CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 }, color);
    let at = name.left_center() + vec2(1.5 * theme::GRID, 0.0);
    let font = theme::strong(theme::SIZE_BODY);
    painter.with_clip_rect(name.shrink(1.0)).text(at, Align2::LEFT_CENTER, &t.name, font, th.ink(color));

    let inner = Rect::from_min_max(pos2(r.left(), name.bottom()), r.max).shrink2(vec2(theme::GRID, theme::GRID));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner));
    ui.set_clip_rect(r.intersect(ui.clip_rect()));
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    let w = inner.width();
    let p = nova.project().clone();

    if nova.mixer.io {
        // Empty lines keep the sections of all strips aligned.
        let line = |ui: &mut Ui| ui.allocate_exact_size(vec2(w, theme::CONTROL_HEIGHT - theme::GRID), Sense::hover());
        if t.kind.has_clips() {
            strip::input_menu(nova, &mut ui, t, w);
            // `horizontal` alone would make the line as tall as a full control.
            ui.scope(|ui| {
                ui.spacing_mut().interact_size.y = theme::CONTROL_HEIGHT - theme::GRID;
                ui.horizontal(|ui| strip::monitor(nova, ui, t));
            });
        } else {
            line(&mut ui);
            line(&mut ui);
        }
        strip::output_menu(nova, &mut ui, t, w);
    }
    if nova.mixer.sends && !p.returns.is_empty() {
        let per_row = (w / (theme::CONTROL_HEIGHT + GAP)).floor().max(1.0) as usize;
        for (row, returns) in p.returns.chunks(per_row).enumerate() {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::CONTROL_HEIGHT);
                if t.kind == TrackKind::Main {
                    return;
                }
                for (i, ret) in returns.iter().enumerate() {
                    strip::send(nova, ui, t, row * per_row + i, ret);
                }
            });
        }
    }
    // From the bottom: optional lines, switches, then the fader takes the rest.
    let mut below = 3.0 * (theme::CONTROL_HEIGHT + GAP);
    if nova.mixer.delay {
        below += theme::CONTROL_HEIGHT + GAP;
    }
    if nova.mixer.load {
        below += 2.0 * theme::GRID + GAP;
    }
    let left = inner.bottom() - ui.cursor().top();
    let height = (left - below).max(MIN_FADER);
    ui.horizontal(|ui| {
        ui.set_min_height(theme::CONTROL_HEIGHT);
        strip::pan(nova, ui, t);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| strip::volume_field(nova, ui, t));
    });
    ui.horizontal(|ui| {
        ui.set_min_height(theme::CONTROL_HEIGHT - theme::GRID);
        if t.kind == TrackKind::Return {
            strip::pre_post(nova, ui, t);
        }
        let room = ui.available_width();
        ui.add_space((room - PEAK).max(0.0));
        strip::peak(nova, ui, t, PEAK);
    });
    strip::fader(nova, &mut ui, t, vec2(w, height));
    ui.horizontal(|ui| {
        ui.set_min_height(theme::CONTROL_HEIGHT);
        strip::switches(nova, ui, t);
    });
    if nova.mixer.delay {
        ui.horizontal(|ui| strip::delay(nova, ui, t));
    }
    if nova.mixer.load {
        strip::load(nova, &mut ui, t, w);
    }
}
