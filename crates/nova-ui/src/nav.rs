//! Finding one's way in the arrangement (`docs/spec/02-transport.md`, `03-arrangement.md`):
//! overview, scrub area with locators, time signature row, Follow.

use egui::{CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::edit;
use nova_core::project::{Project, TickRange};
use nova_core::time::{PPQ, Signature, Ticks};
use nova_engine::realtime::Command;

use crate::app::Nova;
use crate::arrange::{MAX_PX_PER_QUARTER, MIN_PX_PER_QUARTER};
use crate::grid::magnets;
use crate::keymap::Action;
use crate::remote::spot;
use crate::strings as s;
use crate::theme::{self, Theme};
use nova_core::remote::{Button, To};

pub const OVERVIEW_HEIGHT: f32 = 6.0 * theme::GRID;
pub const SIGNATURE_HEIGHT: f32 = 4.0 * theme::GRID;
const FLAG: f32 = 2.5 * theme::GRID;
const EDIT_WIDTH: f32 = 30.0 * theme::GRID;

/// What the keyboard acts on in the ruler area, besides the selection in the lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mark {
    #[default]
    None,
    Locator(u64),
    /// The change at this position.
    Signature(Ticks),
    LoopBrace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkText {
    LocatorName(u64),
    LocatorNote(u64),
    Signature(Ticks),
}

/// Follow: scrolls with playback until the user edits, scrolls or clicks the ruler; resumes
/// after a stop, a restart or a click in the scrub area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Follow {
    pub on: bool,
    pub paused: bool,
    was_playing: bool,
    revision: u64,
}

impl Default for Follow {
    fn default() -> Self {
        Follow { on: true, paused: false, was_playing: false, revision: 0 }
    }
}

/// Scrolls by pages so the playback position stays in view.
pub fn follow(nova: &mut Nova, lanes: Rect) {
    let rev = nova.history.revision();
    let playing = nova.status.playing;
    let f = &mut nova.arrange.follow;
    if !playing || !f.was_playing {
        f.paused = false;
    } else if rev != f.revision {
        f.paused = true;
    }
    f.was_playing = playing;
    f.revision = rev;
    if !(f.on && playing && !f.paused) {
        return;
    }
    let q = nova.status.position.as_quarters();
    let page = (lanes.width() / nova.arrange.px_per_quarter) as f64;
    if q < nova.arrange.scroll || q >= nova.arrange.scroll + page {
        nova.arrange.scroll = q;
    }
}

/// Moves playback to `to`: at the next quantization boundary while playing, else at once
/// (moving the insert marker).
pub fn jump(nova: &mut Nova, to: Ticks) {
    if !nova.status.playing {
        nova.locate(to);
        return;
    }
    let p = nova.project();
    let pos = nova.status.position;
    let cmd = match p.quantization.around(&p.meter, pos) {
        Some((_, mut at)) => {
            // Inside the loop, playback never gets past its end.
            if p.loop_on && pos < p.loop_brace.end() {
                at = at.min(p.loop_brace.end());
            }
            Command::Jump { at, to }
        }
        None => Command::Locate(to),
    };
    nova.audio.send(cmd);
}

pub fn to_locator(nova: &mut Nova, forward: bool) {
    let to = edit::next_locator(nova.project(), nova.shown_position(), forward);
    jump(nova, to);
}

/// Where "Set" puts a locator: at playback, or at the insert marker.
pub fn set_locator(nova: &mut Nova) {
    let at = nova.shown_position();
    let mut id = 0;
    nova.history.edit(s::UNDO_ADD_LOCATOR, |p| id = edit::add_locator(p, at));
    nova.arrange.mark = Mark::Locator(id);
}

fn delete_mark(nova: &mut Nova) {
    match nova.arrange.mark {
        Mark::Locator(id) => nova.history.edit(s::UNDO_DELETE_LOCATOR, |p| p.locators.retain(|l| l.id != id)),
        Mark::Signature(at) => nova.history.edit(s::UNDO_DELETE_SIGNATURE, |p| edit::delete_signature(p, at)),
        _ => return,
    }
    nova.arrange.mark = Mark::None;
}

fn begin_text(nova: &mut Nova, what: MarkText) {
    let p = nova.project();
    let locator = |id: u64| p.locators.iter().find(|l| l.id == id);
    let text = match what {
        MarkText::LocatorName(id) => locator(id).map(|l| l.name.clone()),
        MarkText::LocatorNote(id) => locator(id).map(|l| l.note.clone()),
        MarkText::Signature(at) => Some(signature_text(p.meter.signature_at(at))),
    };
    nova.arrange.mark_text = text.map(|t| (what, t));
}

fn signature_text(sig: Signature) -> String {
    format!("{}/{}", sig.numerator, sig.denominator)
}

fn parse_signature(text: &str) -> Option<Signature> {
    let (n, d) = text.split_once('/')?;
    Signature::new(n.trim().parse().ok()?, d.trim().parse().ok()?)
}

/// Adds a signature change at the insert marker, off the grid if the marker is, and lets the
/// user type it.
pub fn insert_signature(nova: &mut Nova) {
    let at = nova.view.insert;
    let sig = nova.project().meter.signature_at(at);
    nova.history.edit(s::UNDO_ADD_SIGNATURE, |p| edit::set_signature(p, at, sig));
    nova.arrange.mark = Mark::Signature(at);
    begin_text(nova, MarkText::Signature(at));
}

/// Keyboard commands on the selected mark. `false` when the command is for something else.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    let p = nova.project().clone();
    let (grid, px) = (nova.arrange.grid, nova.arrange.px_per_quarter);
    let forward = matches!(action, Action::Right | Action::NextEdge);
    match (nova.arrange.mark, action) {
        (Mark::Locator(_) | Mark::Signature(_), Action::Delete) => delete_mark(nova),
        (Mark::Locator(id), Action::Rename) => begin_text(nova, MarkText::LocatorName(id)),
        (Mark::Locator(id), Action::Left | Action::Right) => {
            let Some(l) = p.locators.iter().find(|l| l.id == id) else { return false };
            let to = grid.step_from(&p.meter, px, l.at, forward);
            nova.history.edit(s::UNDO_MOVE_LOCATOR, |p| edit::move_locator(p, id, to));
        }
        (Mark::LoopBrace, Action::Left | Action::Right) => {
            let start = grid.step_from(&p.meter, px, p.loop_brace.start, forward);
            nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace.start = start);
        }
        (Mark::LoopBrace, Action::Up | Action::Down) => {
            let len = p.loop_brace.len;
            let d = if action == Action::Up { len } else { Ticks(-len.0) };
            nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace.start = (p.loop_brace.start + d).max(Ticks::ZERO));
        }
        (Mark::LoopBrace, Action::PrevEdge | Action::NextEdge) => {
            let end = grid.step_from(&p.meter, px, p.loop_brace.end(), forward);
            if end > p.loop_brace.start {
                nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace = TickRange::new(p.loop_brace.start, end));
            }
        }
        (Mark::LoopBrace, Action::DoubleLength) => {
            nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace.len = Ticks(p.loop_brace.len.0 * 2));
        }
        (Mark::LoopBrace, Action::HalveLength) => {
            nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace.len = Ticks((p.loop_brace.len.0 / 2).max(1)));
        }
        _ => return false,
    }
    true
}

/// The song in small, with the visible part framed. Horizontal drag scrolls, vertical drag
/// zooms, double-click shows everything.
pub fn overview_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 0.0, th.panel);
    let r = r.shrink2(vec2(theme::GRID, 3.0));
    painter.rect_filled(r, theme::RADIUS_CLIP, th.lane);
    let p = nova.project().clone();
    let page = (r.width() / nova.arrange.px_per_quarter) as f64;
    let end = p.content_end().as_quarters().max(16.0).max(nova.arrange.scroll + page);
    let x_of = |q: f64| r.left() + (q / end) as f32 * r.width();
    let row = (r.height() - theme::GRID) / p.tracks.len().max(1) as f32;
    for (i, t) in p.tracks.iter().enumerate() {
        let y = r.top() + theme::GRID / 2.0 + i as f32 * row;
        for c in &t.clips {
            let on = t.active && c.clip.active;
            let (color, _, _) = crate::arrange::clip_colors(&th, c.clip.color, on, false);
            let (a, b) = (x_of(c.start.as_quarters()), x_of(c.end().as_quarters()));
            // Thin rows keep at least one pixel.
            let bar = Rect::from_min_max(pos2(a, y), pos2(b.max(a + 1.0), y + (row - 1.0).max(1.0)));
            painter.rect_filled(bar, 1.0, color);
        }
    }
    let view = Rect::from_min_max(
        pos2(x_of(nova.arrange.scroll), r.top()),
        pos2(x_of(nova.arrange.scroll + page).min(r.right()), r.bottom()),
    );
    painter.rect(
        view,
        theme::RADIUS_CLIP,
        th.text.gamma_multiply(0.06),
        Stroke::new(1.0, th.hover),
        StrokeKind::Inside,
    );
    if nova.status.playing {
        let x = x_of(nova.status.position.as_quarters());
        painter.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, th.play));
    }

    let resp = ui.interact(r, ui.scope_id().with("overview"), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::Grab).on_hover_text(s::OVERVIEW);
    if resp.double_clicked() {
        crate::commands::run(nova, Action::FitWidth);
    } else if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let st = &mut nova.arrange;
        let zoom = 1.01f32.powf(resp.drag_delta().y);
        st.px_per_quarter = (st.px_per_quarter * zoom).clamp(MIN_PX_PER_QUARTER, MAX_PX_PER_QUARTER);
        let q = ((pos.x - r.left()) / r.width()) as f64 * end;
        st.scroll = (q - (r.width() / st.px_per_quarter) as f64 / 2.0).max(0.0);
        st.follow.paused = true;
    }
}

/// Above the track headers: locator buttons and Follow.
pub fn corner_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    ui.painter().rect_filled(r, 0.0, th.panel);
    ui.painter().line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, th.line));
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(r.shrink2(vec2(theme::GRID * 2.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    ui.spacing_mut().item_spacing.x = theme::GRID;
    let button = |ui: &mut Ui, text: &str, tip: &str| {
        ui.add(egui::Button::new(text).min_size(vec2(0.0, theme::CONTROL_HEIGHT))).on_hover_text(tip)
    };
    let r = crate::widgets::icon_button(&mut ui, icon::CARET_LEFT, s::PREV_LOCATOR, None, s::PREV_LOCATOR);
    if r.clicked() {
        to_locator(nova, false);
    }
    spot(nova, &ui, &r, To::Button(Button::PreviousLocator));
    if matches!(nova.arrange.mark, Mark::Locator(_)) {
        if button(&mut ui, s::DELETE, s::DELETE_LOCATOR).clicked() {
            delete_mark(nova);
        }
    } else {
        let r = button(&mut ui, s::SET, s::SET_LOCATOR);
        if r.clicked() {
            set_locator(nova);
        }
        spot(nova, &ui, &r, To::Button(Button::SetLocator));
    }
    let r = crate::widgets::icon_button(&mut ui, icon::CARET_RIGHT, s::NEXT_LOCATOR, None, s::NEXT_LOCATOR);
    if r.clicked() {
        to_locator(nova, true);
    }
    spot(nova, &ui, &r, To::Button(Button::NextLocator));
    let tip = match nova.keymap.shortcut(Action::Follow) {
        Some(k) => format!("{} ({k})", s::FOLLOW_TIP),
        None => s::FOLLOW_TIP.to_owned(),
    };
    // Dimmed while paused: it comes back by itself.
    let color = if nova.arrange.follow.paused { theme::mix(th.accent, th.panel, 0.5) } else { th.accent };
    let on = nova.arrange.follow.on;
    let r = crate::widgets::toggle(&mut ui, on, icon::CROSSHAIR, s::FOLLOW, color, &tip);
    if r.clicked() {
        nova.act(Action::Follow, 0.0);
    }
    spot(nova, &ui, &r, To::Button(Button::Follow));
    crate::automation::view_buttons(nova, &mut ui);
}

/// Below the track headers: height of the waveforms on screen.
pub fn wave_zoom_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    ui.painter().rect_filled(r, 0.0, th.panel);
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(r.shrink2(vec2(theme::GRID * 2.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    ui.label(egui::RichText::new(icon::WAVEFORM).font(theme::icons(14.0)).color(th.text2));
    ui.spacing_mut().slider_width = ui.available_width();
    ui.spacing_mut().interact_size.y = 3.0 * theme::GRID;
    let z = &mut nova.arrange.wave_zoom;
    let r = ui.add(egui::Slider::new(z, 1.0..=32.0).logarithmic(true).show_value(false));
    let value = *z as f64;
    r.widget_info(|| egui::WidgetInfo::slider(true, value, s::WAVE_ZOOM));
    if r.on_hover_text(s::WAVE_ZOOM).double_clicked() {
        nova.arrange.wave_zoom = 1.0;
    }
}

/// Scrub area: a click plays from there, at the next quantization boundary while playing;
/// holding repeats a slice as long as the quantization. Locators sit in it.
pub fn scrub_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 0.0, th.panel);
    painter.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, th.line));
    let p = nova.project().clone();
    // Incomplete bars are hatched.
    for c in &p.meter.changes {
        let Some((range, _)) = edit::incomplete_bar(&p.meter, c.at) else { continue };
        let (x0, x1) = (nova.arrange.x_of(r, range.start), nova.arrange.x_of(r, range.end()));
        let bar = painter.with_clip_rect(Rect::from_x_y_ranges(x0..=x1, r.y_range()).intersect(r));
        let mut x = x0.max(r.left()) - r.height();
        while x < x1.min(r.right()) {
            bar.line_segment([pos2(x, r.bottom()), pos2(x + r.height(), r.top())], Stroke::new(1.0, th.text3));
            x += theme::GRID * 1.5;
        }
    }

    let resp = ui.interact(r, ui.scope_id().with("scrub"), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(s::SCRUB_AREA);
    let held = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    if held && !nova.arrange.scrubbing {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = nova.arrange.grid.snap(&p.meter, nova.arrange.px_per_quarter, nova.arrange.t_of(r, pos.x));
            nova.arrange.scrubbing = true;
            nova.arrange.follow.paused = false;
            if nova.status.playing {
                jump(nova, t);
            } else {
                nova.view.insert = t;
                nova.audio.send(Command::Play(t));
            }
            if let Some((a, b)) = p.quantization.around(&p.meter, t) {
                nova.audio.send(Command::Slice(Some((t, t + (b - a)))));
            }
        }
    } else if !held && nova.arrange.scrubbing {
        nova.arrange.scrubbing = false;
        nova.audio.send(Command::Slice(None));
    }
    resp.context_menu(|ui| {
        if ui.button(s::ADD_LOCATOR).clicked() {
            set_locator(nova);
            ui.close();
        }
        if ui.button(s::ADD_SIGNATURE).clicked() {
            insert_signature(nova);
            ui.close();
        }
    });
    locators(nova, ui, r, &p);
}

fn locators(nova: &mut Nova, ui: &mut Ui, r: Rect, p: &Project) {
    let th = Theme::current(ui.ctx());
    let painter = ui.painter_at(r);
    for (i, l) in p.locators.iter().enumerate() {
        let x = nova.arrange.x_of(r, l.at);
        // The name stops at the next locator.
        let next = p.locators.get(i + 1).map_or(f32::MAX, |n| nova.arrange.x_of(r, n.at));
        let galley = painter.layout_no_wrap(l.name.clone(), theme::body(theme::SIZE_SMALL), th.text);
        let w = (FLAG + theme::GRID * 2.0 + galley.size().x).min(next - x).max(theme::GRID);
        let hit = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
        if hit.right() < r.left() || hit.left() > r.right() {
            continue;
        }
        let selected = nova.arrange.mark == Mark::Locator(l.id);
        let color = if selected { th.accent } else { th.text2 };
        let mid = r.center().y;
        let flag = vec![pos2(x, mid - FLAG / 2.0), pos2(x + FLAG, mid), pos2(x, mid + FLAG / 2.0)];
        painter.add(egui::Shape::convex_polygon(flag, color, Stroke::NONE));
        let text_at = pos2(x + FLAG + theme::GRID, mid - galley.size().y / 2.0);
        painter.with_clip_rect(hit.intersect(r)).galley(text_at, galley, th.text);

        let resp = ui.interact(hit.intersect(r), ui.scope_id().with(("locator", l.id)), Sense::click_and_drag());
        let name = l.name.clone();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s::locator(&name)));
        if resp.drag_started() {
            nova.arrange.mark = Mark::Locator(l.id);
            nova.history.begin_gesture(s::UNDO_MOVE_LOCATOR);
        }
        if resp.dragged()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let free = ui.input(|i| i.modifiers.alt);
            let to = nova.arrange.snap(p, nova.arrange.t_of(r, pos.x), free, &magnets(p, &[]));
            let id = l.id;
            nova.history.edit(s::UNDO_MOVE_LOCATOR, |p| edit::move_locator(p, id, to));
        }
        if resp.drag_stopped() {
            nova.history.end_gesture();
        }
        if resp.double_clicked() && !nova.status.playing {
            nova.audio.send(Command::Play(l.at));
        } else if resp.clicked() {
            nova.arrange.mark = Mark::Locator(l.id);
            jump(nova, l.at);
        }
        resp.context_menu(|ui| {
            nova.arrange.mark = Mark::Locator(l.id);
            if ui.button(s::RENAME).clicked() {
                begin_text(nova, MarkText::LocatorName(l.id));
                ui.close();
            }
            if ui.button(s::EDIT_INFO_TEXT).clicked() {
                begin_text(nova, MarkText::LocatorNote(l.id));
                ui.close();
            }
            if ui.button(s::DELETE).clicked() {
                delete_mark(nova);
                ui.close();
            }
            ui.separator();
            // Up to the next locator, or to the end of the song.
            let end = edit::next_locator(p, l.at, true);
            if ui.add_enabled(end > l.at, egui::Button::new(s::LOOP_TO_NEXT)).clicked() {
                nova.history.edit(s::UNDO_LOOP, |p| {
                    p.loop_brace = TickRange::new(l.at, end);
                    p.loop_on = true;
                });
                ui.close();
            }
            if ui.button(s::SET_SONG_START).clicked() {
                nova.history.edit(s::UNDO_SONG_START, |p| p.song_start = l.at);
                ui.close();
            }
        });
        if !l.note.is_empty() {
            resp.on_hover_text(&l.note);
        }
    }
    if let Some((MarkText::LocatorName(id) | MarkText::LocatorNote(id), _)) = nova.arrange.mark_text
        && let Some(l) = p.locators.iter().find(|l| l.id == id)
    {
        let x = nova.arrange.x_of(r, l.at);
        text_ui(nova, ui, r, x);
    }
}

/// The row of signature changes, shown only when there are some after the start.
pub fn has_signature_row(p: &Project) -> bool {
    p.meter.changes.iter().any(|c| c.at > Ticks::ZERO)
}

pub fn signatures_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 0.0, th.panel);
    painter.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, th.line));
    let p = nova.project().clone();
    for c in &p.meter.changes {
        let x = nova.arrange.x_of(r, c.at);
        let text = signature_text(c.signature);
        let galley = painter.layout_no_wrap(text.clone(), theme::mono(theme::SIZE_SMALL), th.text);
        let hit = Rect::from_min_size(pos2(x, r.top()), vec2(galley.size().x + theme::GRID * 2.0, r.height()));
        if hit.right() < r.left() || hit.left() > r.right() {
            continue;
        }
        let selected = nova.arrange.mark == Mark::Signature(c.at);
        let color = if selected { th.accent } else { th.text3 };
        painter.line_segment([hit.left_top(), hit.left_bottom()], Stroke::new(1.0, color));
        let color = if selected { th.accent } else { th.text };
        painter.galley_with_override_text_color(
            pos2(x + theme::GRID, r.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        // The id follows the rank, so that a drag survives the change of position.
        let rank = p.meter.changes.iter().position(|o| o.at == c.at);
        let resp = ui.interact(hit.intersect(r), ui.scope_id().with(("signature", rank)), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s::signature_change(&text)));
        if resp.drag_started() {
            nova.history.begin_gesture(s::UNDO_MOVE_SIGNATURE);
        }
        if resp.dragged()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let free = ui.input(|i| i.modifiers.alt);
            let to = nova.arrange.snap(&p, nova.arrange.t_of(r, pos.x), free, &[]);
            // A change stays between its neighbours.
            let at = |i: Option<usize>| i.and_then(|i| p.meter.changes.get(i)).map(|c| c.at);
            let lo = at(rank.and_then(|r| r.checked_sub(1))).map_or(Ticks::ZERO, |t| t + Ticks(1));
            let hi = at(rank.map(|r| r + 1)).map_or(Ticks(i64::MAX), |t| t - Ticks(1));
            let to = to.clamp(lo, hi);
            nova.history.edit(s::UNDO_MOVE_SIGNATURE, |p| edit::move_signature(p, c.at, to));
            nova.arrange.mark = Mark::Signature(to);
        }
        if resp.drag_stopped() {
            nova.history.end_gesture();
        }
        if resp.double_clicked() {
            begin_text(nova, MarkText::Signature(c.at));
        } else if resp.clicked() {
            nova.arrange.mark = Mark::Signature(c.at);
        }
        resp.context_menu(|ui| {
            nova.arrange.mark = Mark::Signature(c.at);
            if ui.button(s::EDIT_SIGNATURE).clicked() {
                begin_text(nova, MarkText::Signature(c.at));
                ui.close();
            }
            if ui.button(s::DELETE).clicked() {
                delete_mark(nova);
                ui.close();
            }
            ui.separator();
            let incomplete = edit::incomplete_bar(&p.meter, c.at).is_some();
            if ui.add_enabled(incomplete, egui::Button::new(s::DELETE_BAR_TIME)).clicked() {
                nova.history.edit(s::DELETE_BAR_TIME, |p| edit::delete_incomplete_bar(p, c.at));
                nova.arrange.mark = Mark::None;
                ui.close();
            }
            if ui.add_enabled(incomplete, egui::Button::new(s::COMPLETE_BAR)).clicked() {
                nova.history.edit(s::COMPLETE_BAR, |p| edit::complete_bar(p, c.at));
                nova.arrange.mark = Mark::None;
                ui.close();
            }
        });
    }
    if let Some((MarkText::Signature(at), _)) = nova.arrange.mark_text {
        let x = nova.arrange.x_of(r, at);
        text_ui(nova, ui, r, x);
    }
}

/// Text field over a mark. Enter or a click elsewhere validates, Escape cancels.
fn text_ui(nova: &mut Nova, ui: &mut Ui, r: Rect, x: f32) {
    let Some((what, mut text)) = nova.arrange.mark_text.take() else { return };
    let x = x.clamp(r.left(), (r.right() - EDIT_WIDTH).max(r.left()));
    let field = Rect::from_min_size(pos2(x, r.top()), vec2(EDIT_WIDTH, r.height()));
    let te = egui::TextEdit::singleline(&mut text)
        .id_salt("mark-text")
        .font(theme::body(theme::SIZE_SMALL))
        .margin(vec2(theme::GRID, 0.0));
    let te = ui.put(field, te);
    te.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, s::MARK_TEXT));
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if esc {
        return;
    }
    if !(te.lost_focus() || enter) {
        te.request_focus();
        nova.arrange.mark_text = Some((what, text));
        return;
    }
    let text = text.trim().to_owned();
    let on_locator = |p: &mut Project, id: u64, f: &dyn Fn(&mut nova_core::project::Locator)| {
        if let Some(l) = p.locators.iter_mut().find(|l| l.id == id) {
            f(l);
        }
    };
    match what {
        MarkText::LocatorName(id) if !text.is_empty() => {
            nova.history.edit(s::UNDO_RENAME_LOCATOR, |p| on_locator(p, id, &|l| l.name = text.clone()));
        }
        MarkText::LocatorName(_) => {}
        MarkText::LocatorNote(id) => {
            nova.history.edit(s::UNDO_LOCATOR_NOTE, |p| on_locator(p, id, &|l| l.note = text.clone()));
        }
        MarkText::Signature(at) => match parse_signature(&text) {
            Some(sig) => nova.history.edit(s::UNDO_SIGNATURE, |p| edit::set_signature(p, at, sig)),
            None => nova.view.message = s::BAD_SIGNATURE.to_owned(),
        },
    }
}

/// `+` and `-`: zoom around the selection, or around the insert marker.
pub fn zoom_around_selection(nova: &mut Nova, closer: bool) {
    let p = nova.project();
    let range = nova.arrange.selection.span(p).map(|(r, _)| r).filter(|r| !r.is_empty());
    let center = match (nova.arrange.mark, range) {
        (Mark::Locator(id), _) => p.locators.iter().find(|l| l.id == id).map(|l| l.at),
        (_, Some(r)) => Some(r.start + Ticks(r.len.0 / 2)),
        _ => None,
    }
    .unwrap_or(nova.view.insert);
    let lanes = nova.arrange.lanes();
    let x = lanes.left() + ((center.0 as f64 / PPQ as f64 - nova.arrange.scroll) as f32) * nova.arrange.px_per_quarter;
    // Out of view: bring it to the middle first.
    if !lanes.x_range().contains(x) {
        let half = (lanes.width() / 2.0 / nova.arrange.px_per_quarter) as f64;
        nova.arrange.scroll = (center.as_quarters() - half).max(0.0);
    }
    let x = nova.arrange.x_of(lanes, center);
    nova.arrange.zoom_at(lanes, x, if closer { 1.25 } else { 0.8 });
}

/// How a quantization reads in the control bar.
pub fn quantization_label(q: nova_core::project::Quantization) -> String {
    use nova_core::project::Quantization as Q;
    match q {
        Q::None => s::QUANTIZATION_NONE.to_owned(),
        Q::Bars(1) => s::ONE_BAR.to_owned(),
        Q::Bars(n) => s::bars(n),
        Q::Note { n, triplet } => format!("1/{n}{}", if triplet { "T" } else { "" }),
    }
}
