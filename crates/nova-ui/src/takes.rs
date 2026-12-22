//! Take lanes in the Arrangement (`docs/spec/10-enregistrement.md` §5): their headers, commands
//! and menus. The parts that the main lane plays are drawn in the colour of the track.

use std::sync::Arc;

use egui::{Rect, Sense, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Placement, Track, TrackId};
use nova_core::comp::{self, Used};
use nova_core::edit;
use nova_core::links;
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;

use crate::app::Nova;
use crate::arrange::{FOLDED_HEIGHT, MAX_TRACK_HEIGHT, Selection, name_field};
use crate::keymap::Action;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets;

/// A clip of a take lane cut where the main lane starts or stops playing it, with the marks of
/// its colour: each piece, and the time it covers.
pub(crate) fn pieces(
    p: &Project,
    c: &Placement,
    color: u8,
    unused: u8,
    used: &[Used],
) -> Vec<(Placement, Ticks, Ticks)> {
    let mut mine: Vec<TickRange> = used.iter().filter(|u| u.clip == c.id).map(|u| u.range).collect();
    mine.sort_by_key(|r| r.start);
    let mut cuts = vec![c.start, c.end()];
    cuts.extend(mine.iter().flat_map(|r| [r.start, r.end()]));
    cuts.sort_unstable();
    cuts.dedup();
    let piece = |w: &[Ticks]| {
        let (a, b) = (w[0], w[1]);
        let mut part = if a > c.start { edit::trim_start(p, c, a) } else { c.clone() };
        if b < c.end() {
            part = edit::trim_end(&part, b);
        }
        let clip = Arc::make_mut(&mut part.clip);
        let on = mine.iter().any(|r| r.start <= a && b <= r.end());
        clip.color = if on { color } else { color | unused };
        if a > c.start {
            clip.name.clear();
        }
        (part, a, b)
    };
    cuts.windows(2).map(piece).collect()
}

/// The button of a track that has take lanes.
pub(crate) fn toggle(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    if t.lanes.is_empty() {
        return;
    }
    let on = nova.arrange.shows_takes(t.id);
    let name = s::of(s::SHOW_TAKE_LANES, &t.name);
    let accent = Theme::current(ui.ctx()).accent;
    if widgets::toggle(ui, on, icon::ROWS, &name, accent, s::SHOW_TAKE_LANES).clicked() {
        show(nova, &[t.id], !on);
    }
}

/// They are not seen in Automation Mode, which ends.
fn show(nova: &mut Nova, tracks: &[TrackId], on: bool) {
    for t in tracks {
        if on {
            nova.arrange.takes.insert(*t);
        } else {
            nova.arrange.takes.remove(t);
        }
    }
    if on {
        nova.automation.on = false;
    }
}

/// Header of a take lane.
pub(crate) fn header(nova: &mut Nova, ui: &mut Ui, t: &Track, k: usize, row: Rect, area: Rect) {
    let th = Theme::current(ui.ctx());
    let lane = &t.lanes[k];
    let (id, vis) = (lane.id, row.intersect(area));
    let painter = ui.painter_at(area);
    let selected = nova.arrange.selection.lanes(nova.project()).contains(&id);
    painter.rect_filled(row, 0.0, if selected { th.raised } else { th.lane });
    painter.line_segment([row.left_bottom(), row.right_bottom()], Stroke::new(1.0, th.line));
    let bar = Rect::from_min_size(row.min, vec2(theme::GRID / 2.0, row.height()));
    painter.rect_filled(bar, 0.0, theme::track_color(t.color));
    let back = ui.interact(vis, ui.scope_id().with(("take", id)), Sense::click_and_drag());
    if back.clicked() {
        select(nova, id, ui.input(|i| i.modifiers));
    }
    if back.drag_started_by(egui::PointerButton::Primary) {
        nova.arrange.drag_take(id);
    }
    menu(nova, &back, t, id);

    let line = Rect::from_min_max(row.min + vec2(4.0 * theme::GRID, 0.0), pos2(row.right(), row.top() + FOLDED_HEIGHT));
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(layout));
    ui.set_clip_rect(vis);
    ui.add_space(theme::GRID);
    let on = t.audition == Some(id);
    let name = s::of(s::AUDITION_TAKE, &lane.name);
    if widgets::toggle(&mut ui, on, icon::SPEAKER_HIGH, &name, th.solo, s::AUDITION_TAKE).clicked() {
        audition(nova, &[id], !on);
    }
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let r = name_field(nova, ui, id, &lane.name, |nova, name| {
            nova.history.edit(s::UNDO_RENAME_TAKE, |p| {
                links::lanes(p, id).into_iter().for_each(|l| comp::rename(p, l, name.clone()));
            });
        });
        if let Some(r) = r {
            if r.clicked() {
                select(nova, id, ui.input(|i| i.modifiers));
            }
            menu(nova, &r, t, id);
        }
    });

    let grip = Rect::from_min_max(pos2(row.left(), row.bottom() - theme::GRID), row.max).intersect(area);
    let g = ui.interact(grip, ui.scope_id().with(("take-grip", id)), Sense::drag());
    let g = g.on_hover_cursor(egui::CursorIcon::ResizeVertical);
    if g.dragged() {
        let h = nova.arrange.take_height(id) + g.drag_delta().y;
        nova.arrange.heights.insert(id, h.clamp(FOLDED_HEIGHT, MAX_TRACK_HEIGHT));
    }
}

fn select(nova: &mut Nova, id: TrackId, mods: egui::Modifiers) {
    let mut v = match &nova.arrange.selection {
        Selection::Takes(v) if mods.command || mods.shift => v.clone(),
        _ => Vec::new(),
    };
    let order = nova.arrange.lane_order(nova.project());
    let place = |l: TrackId| order.iter().position(|o| *o == l);
    if mods.shift
        && let Some((a, b)) = v.last().and_then(|l| place(*l)).zip(place(id))
    {
        let between = &order[a.min(b)..=a.max(b)];
        v.extend(between.iter().filter(|l| nova.project().track(**l).is_none()));
    } else if v.contains(&id) {
        v.retain(|x| *x != id);
    } else {
        v.push(id);
    }
    v.sort_by_key(|l| place(*l));
    v.dedup();
    nova.arrange.selection = if v.is_empty() { Selection::None } else { Selection::Takes(v) };
}

fn items(nova: &mut Nova, ui: &mut Ui, all: &[(&str, Action)]) {
    for (label, action) in all {
        let shortcut = nova.keymap.shortcut(*action).unwrap_or_default();
        if ui.add(egui::Button::new(*label).shortcut_text(shortcut)).clicked() {
            crate::commands::run(nova, *action);
            ui.close();
        }
    }
}

fn menu(nova: &mut Nova, r: &egui::Response, t: &Track, id: TrackId) {
    if r.secondary_clicked() && !nova.arrange.selection.lanes(nova.project()).contains(&id) {
        nova.arrange.selection = Selection::Takes(vec![id]);
    }
    r.context_menu(|ui| {
        let all = [
            (s::COPY_TO_MAIN, Action::CopyToMain),
            (s::AUDITION_TAKE, Action::AuditionTake),
            (s::RENAME, Action::Rename),
            (s::DUPLICATE_TAKE, Action::Duplicate),
            (s::DELETE_TAKE, Action::Delete),
        ];
        items(nova, ui, &all);
        ui.separator();
        track_items(nova, ui, t);
    });
}

/// What the menu of a track says about its take lanes.
pub(crate) fn track_items(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    let mut on = nova.arrange.shows_takes(t.id);
    if !t.lanes.is_empty() && ui.checkbox(&mut on, s::SHOW_TAKE_LANES).changed() {
        show(nova, &[t.id], on);
        ui.close();
    }
    items(nova, ui, &[(s::INSERT_TAKE_LANE, Action::InsertTakeLane)]);
    if t.lanes.is_empty() {
        return;
    }
    let all: Vec<TrackId> = t.lanes.iter().map(|l| l.id).collect();
    let unused = comp::unused(nova.project(), t.id);
    for (label, lanes) in [(s::DELETE_TAKES, all), (s::DELETE_UNUSED_TAKES, unused)] {
        if ui.add_enabled(!lanes.is_empty(), egui::Button::new(label)).clicked() {
            nova.history.edit(label, |p| {
                let lanes = links::all_lanes(p, &lanes);
                comp::delete_lanes(p, &lanes);
            });
            ui.close();
        }
    }
}

/// What the menu of clips says when they are on a take lane.
pub(crate) fn clip_items(nova: &mut Nova, ui: &mut Ui) {
    if on_takes(nova).is_empty() {
        return;
    }
    ui.separator();
    items(nova, ui, &[(s::COPY_TO_MAIN, Action::CopyToMain), (s::AUDITION_TAKE, Action::AuditionTake)]);
}

/// Take lanes in the selection.
fn on_takes(nova: &Nova) -> Vec<TrackId> {
    let p = nova.project();
    nova.arrange.selection.lanes(p).into_iter().filter(|l| p.track(*l).is_none()).collect()
}

/// One lane per track: the last one.
fn audition(nova: &mut Nova, lanes: &[TrackId], on: bool) {
    nova.history.edit(s::AUDITION_TAKE, |p| {
        links::all_lanes(p, lanes).into_iter().for_each(|l| comp::audition(p, l, on));
    });
}

/// Commands that concern take lanes. `false`: not one of them.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    let p = nova.project().clone();
    let takes = on_takes(nova);
    let tracks: Vec<TrackId> = nova.arrange.selection.tracks(&p);
    let linked = |action| matches!(action, Action::InsertTakeLane | Action::Left | Action::ShowTakeLanes);
    let tracks = if linked(action) { links::all_lanes(&p, &tracks) } else { tracks };
    let tracks: Vec<TrackId> = tracks.into_iter().filter(|t| p.track(*t).is_some_and(|t| t.kind.has_clips())).collect();
    let span = nova.arrange.selection.span(&p);
    let headers = matches!(nova.arrange.selection, Selection::Takes(_));
    match action {
        Action::ShowTakeLanes => {
            let on = !tracks.iter().all(|t| nova.arrange.shows_takes(*t));
            show(nova, &tracks, on);
        }
        Action::InsertTakeLane => {
            let mut new = Vec::new();
            nova.history.edit(s::INSERT_TAKE_LANE, |p| {
                new = tracks.iter().filter_map(|t| comp::insert_lane(p, *t)).collect();
            });
            show(nova, &tracks, true);
            if !new.is_empty() {
                nova.arrange.selection = Selection::Takes(new);
            }
        }
        Action::AuditionTake => {
            let heard = |l: &TrackId| p.lane(*l).is_some_and(|(t, _)| t.audition == Some(*l));
            // The last one of each track counts.
            let mut last: Vec<TrackId> = Vec::new();
            for l in &takes {
                let owner = |l: TrackId| p.lane(l).map(|(t, _)| t.id);
                last.retain(|x| owner(*x) != owner(*l));
                last.push(*l);
            }
            if last.is_empty() {
                // From the main lane: back to it.
                last = tracks.iter().filter_map(|t| p.track(*t)?.audition).collect();
            }
            let on = !last.iter().all(heard);
            audition(nova, &last, on);
        }
        Action::CopyToMain => {
            if let Some((range, _)) = span {
                nova.history.edit(s::COPY_TO_MAIN, |p| {
                    links::all_lanes(p, &takes).into_iter().for_each(|l| {
                        comp::copy_to_main(p, l, range);
                    });
                });
            }
        }
        Action::HalveLength | Action::DoubleLength if headers => {
            nova.history.edit(s::UNDO_MOVE_TAKES, |p| comp::step_lanes(p, &takes, action == Action::DoubleLength));
        }
        Action::HalveLength | Action::DoubleLength => {
            if let Some((range, lanes)) = span.filter(|(r, _)| !r.is_empty()) {
                swap(nova, &p, range, &lanes, action == Action::HalveLength);
            }
        }
        Action::Left if headers => {
            show(nova, &tracks, false);
            nova.arrange.selection = Selection::Tracks(tracks);
        }
        Action::Rename if !takes.is_empty() => {
            let name = p.lane(takes[0]).and_then(|(t, _)| t.lanes.iter().find(|l| l.id == takes[0]));
            nova.arrange.renaming = name.map(|l| (l.id, l.name.clone()));
        }
        Action::Duplicate if headers => {
            let mut new = Vec::new();
            nova.history.edit(s::DUPLICATE_TAKE, |p| {
                new = takes.iter().filter_map(|l| comp::duplicate_lane(p, *l)).collect();
            });
            nova.arrange.selection = Selection::Takes(new);
        }
        Action::Delete if headers => {
            nova.history.edit(s::DELETE_TAKE, |p| {
                let takes = links::all_lanes(p, &takes);
                comp::delete_lanes(p, &takes);
            });
            nova.arrange.selection = Selection::None;
        }
        _ => return false,
    }
    true
}

/// The next or previous take in the main lane. A selection on a take lane goes with it.
fn swap(nova: &mut Nova, p: &Project, range: TickRange, lanes: &[TrackId], forward: bool) {
    let mut now = Vec::new();
    nova.history.edit(s::UNDO_COMP, |doc| {
        for l in lanes {
            let Some(track) = p.lane(*l).map(|(t, _)| t.id) else { continue };
            if track == *l {
                comp::swap(doc, track, range, forward);
                now.push(*l);
            } else {
                let next = comp::beside(doc, track, Some(*l), range, forward).unwrap_or(*l);
                comp::copy_to_main(doc, next, range);
                now.push(next);
            }
        }
    });
    nova.arrange.selection = Selection::Range { range, tracks: now };
}
