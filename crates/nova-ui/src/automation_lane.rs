//! Envelopes in the arrangement: drawing and editing them with the mouse, their commands and
//! the headers of their lanes.

use egui::{CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape as Mark, Stroke, StrokeKind, Ui};
use egui::{pos2, vec2};
use nova_core::arrangement::{Track, TrackId, TrackKind};
use nova_core::automation::{self as core, Envelope, MAX_CURVE, ParamId, Point, Shape};
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;

use crate::app::Nova;
use crate::arrange::{ArrangeState, FOLDED_HEIGHT, MAX_TRACK_HEIGHT, Selection, TITLE_HEIGHT};
use crate::automation::{self, Copied, MIN_LANE_HEIGHT};
use crate::keymap::Action;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets;

const POINT: f32 = 0.75 * theme::GRID;
/// Distance at which the pointer holds a point, or the line.
const GRAB: f32 = 1.5 * theme::GRID;
const HANDLE: f32 = 2.0 * theme::GRID;
/// Shift makes moves of the value this many times finer.
const FINE: f32 = 8.0;
/// Error allowed when a free drawing or a selection is simplified.
const TOLERANCE: f64 = 0.01;
/// Straight pieces a bend is drawn with.
const PIECES: usize = 16;

/// An envelope on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub track: TrackId,
    pub param: ParamId,
    pub rect: Rect,
    /// From the lowest value to the highest.
    pub band: Rect,
    /// Over the clips of the track, not in a lane under it.
    pub own: bool,
}

impl Row {
    pub fn y(&self, v: f64) -> f32 {
        self.band.bottom() - v as f32 * self.band.height()
    }

    fn value(&self, y: f32) -> f64 {
        f64::from((self.band.bottom() - y) / self.band.height()).clamp(0.0, 1.0)
    }
}

/// A corner or a side of the frame around a time selection: -1, 0 or 1 across and up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Handle {
    pub x: i8,
    pub y: i8,
}

const HANDLES: [Handle; 8] = [
    Handle { x: -1, y: 1 },
    Handle { x: 1, y: 1 },
    Handle { x: -1, y: -1 },
    Handle { x: 1, y: -1 },
    Handle { x: 0, y: 1 },
    Handle { x: 0, y: -1 },
    Handle { x: -1, y: 0 },
    Handle { x: 1, y: 0 },
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Handle(Handle),
    Point(usize),
    /// Between the point before this one and this one.
    Segment(usize),
    /// The dashed line of a parameter without envelope.
    Line,
    Nothing,
}

#[derive(Debug, Clone)]
enum Kind {
    /// Points, and the one the pointer holds. `flat`: only their value changes.
    Points {
        ids: Vec<usize>,
        lead: usize,
        flat: bool,
    },
    /// What a time selection covers goes up and down.
    Level(TickRange),
    Bend(usize),
    Handle(Handle, TickRange),
    /// The control itself, that nothing automates.
    Control(f64),
    /// Where the pencil was.
    Draw {
        last: (Ticks, f64),
        free: bool,
    },
    Select(Ticks),
}

#[derive(Debug, Clone)]
pub struct Drag {
    row: Row,
    base: Envelope,
    grab: Pos2,
    kind: Kind,
}

/// What the context menu was opened on.
#[derive(Debug, Clone)]
pub struct Menu {
    row: Row,
    at: Ticks,
    point: Option<usize>,
    text: String,
}

/// The envelopes shown for tracks drawn at (track, top, height).
pub fn rows(nova: &Nova, tracks: &[(&Track, f32, f32)], area: Rect) -> Vec<Row> {
    if !nova.automation.on {
        return Vec::new();
    }
    let mut out = Vec::new();
    for &(t, top, h) in tracks {
        let lane = |top: f32, h: f32, title: f32, param, own| {
            let rect = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), top + h));
            let band = Rect::from_min_max(rect.min + vec2(0.0, title + theme::GRID), rect.max - vec2(0.0, theme::GRID));
            Row { track: t.id, param, rect, band, own }
        };
        let title = if t.kind.has_clips() { TITLE_HEIGHT } else { 0.0 };
        if let Some(param) = nova.automation.main_param(t.id).filter(|_| title == 0.0 || h > FOLDED_HEIGHT) {
            out.push(lane(top, h, title, param, true));
        }
        let mut y = top + h;
        for l in nova.automation.lanes(t.id) {
            out.push(lane(y, l.height, 0.0, l.param, false));
            y += l.height;
        }
    }
    out
}

/// The time selected on an envelope.
fn selected(nova: &Nova, row: &Row) -> Option<TickRange> {
    match &nova.arrange.selection {
        Selection::Range { range, tracks } if row.own && tracks.contains(&row.track) => Some(*range),
        Selection::Envelope { range, lanes } if lanes.contains(&(row.track, row.param)) => Some(*range),
        _ => None,
    }
}

fn set_range(nova: &mut Nova, new: TickRange) {
    if let Selection::Range { range, .. } | Selection::Envelope { range, .. } = &mut nova.arrange.selection {
        *range = new;
    }
    nova.view.insert = new.start;
}

/// Frame of the transformation handles.
fn frame(st: &ArrangeState, area: Rect, row: &Row, r: TickRange) -> Rect {
    Rect::from_min_max(pos2(st.x_of(area, r.start), row.band.top()), pos2(st.x_of(area, r.end()), row.band.bottom()))
}

fn handle_at(f: Rect, h: Handle) -> Pos2 {
    f.center() + vec2(f32::from(h.x) * f.width() / 2.0, -f32::from(h.y) * f.height() / 2.0)
}

fn hit(nova: &Nova, area: Rect, row: &Row, e: &Envelope, base: f64, pos: Pos2) -> Hit {
    let st = &nova.arrange;
    if !e.is_empty()
        && let Some(r) = selected(nova, row).filter(|r| !r.is_empty())
    {
        let f = frame(st, area, row, r);
        if let Some(h) = HANDLES.into_iter().find(|h| handle_at(f, *h).distance(pos) <= GRAB) {
            return Hit::Handle(h);
        }
    }
    let at = |q: &Point| pos2(st.x_of(area, q.at), row.y(q.value)).distance(pos);
    let near = e.points.iter().enumerate().map(|(i, q)| (i, at(q))).min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, _)) = near.filter(|n| n.1 <= GRAB) {
        return Hit::Point(i);
    }
    if e.is_empty() {
        return if (pos.y - row.y(base)).abs() <= GRAB { Hit::Line } else { Hit::Nothing };
    }
    // A steep line is as easy to hold as a flat one.
    let ys = [-GRAB, -GRAB / 2.0, 0.0, GRAB / 2.0, GRAB].map(|d| row.y(e.value_at(st.t_of(area, pos.x + d))));
    let (lo, hi) = ys.iter().fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(*y), b.max(*y)));
    if pos.y >= lo - GRAB && pos.y <= hi + GRAB {
        let t = st.t_of(area, pos.x);
        return Hit::Segment(e.points.partition_point(|q| q.at <= t));
    }
    Hit::Nothing
}

pub fn draw(nova: &Nova, painter: &Painter, p: &Project, area: Rect, rows: &[Row], hover: Option<Pos2>) {
    let th = Theme::current(painter.ctx());
    let st = &nova.arrange;
    for row in rows.iter().filter(|r| r.rect.intersects(area)) {
        if row.own {
            // The clips step back.
            painter.rect_filled(row.band.expand2(vec2(0.0, theme::GRID)), 0.0, th.lane.gamma_multiply(0.45));
        } else {
            painter.rect_filled(row.rect, 0.0, th.text3.gamma_multiply(0.06));
            let y = row.rect.bottom();
            painter.line_segment([pos2(area.left(), y), pos2(area.right(), y)], Stroke::new(1.0, th.line));
        }
        if let (Selection::Envelope { .. }, Some(r)) = (&st.selection, selected(nova, row)) {
            let (a, b) = (st.x_of(area, r.start), st.x_of(area, r.end()));
            let rr = Rect::from_min_max(pos2(a, row.rect.top()), pos2(b.max(a + 1.0), row.rect.bottom()));
            painter.rect_filled(rr, 0.0, th.accent.gamma_multiply(0.18));
            if r.is_empty() && !nova.status.playing {
                painter.line_segment([rr.left_top(), rr.left_bottom()], Stroke::new(1.0, th.text));
            }
        }
        let hovered = hover.filter(|h| row.rect.contains(*h));
        let base = automation::base(nova, p, row.track, row.param);
        let e = automation::envelope(nova, p, row.track, row.param);
        if e.is_empty() {
            let y = row.y(base);
            let line = [pos2(area.left(), y), pos2(area.right(), y)];
            let stroke = Stroke::new(1.0, th.automation.gamma_multiply(0.8));
            painter.extend(Mark::dashed_line(&line, stroke, 1.5 * theme::GRID, theme::GRID));
        } else {
            let on = !core::is_suspended(p, row.track, row.param);
            let color = if on { th.automation } else { th.text3 };
            painter.add(Mark::line(line(st, area, row, &e), Stroke::new(1.5, color)));
            for q in e.points.iter() {
                let at = pos2(st.x_of(area, q.at), row.y(q.value));
                if (area.left() - POINT..=area.right() + POINT).contains(&at.x) {
                    painter.circle(at, POINT, th.lane, Stroke::new(1.5, color));
                }
            }
        }
        let held = nova.automation.drag.as_ref().filter(|d| d.row.rect == row.rect);
        if let Some(pos) = hovered.or(held.and(hover)) {
            let what = hit(nova, area, row, &e, base, pos);
            if let Some(r) = selected(nova, row).filter(|r| !r.is_empty() && !e.is_empty() && !nova.notes.draw) {
                let f = frame(st, area, row, r);
                for h in HANDLES {
                    let color = if what == Hit::Handle(h) { th.accent } else { th.text };
                    let square = Rect::from_center_size(handle_at(f, h), vec2(HANDLE, HANDLE));
                    painter.rect(square, 1.0, th.lane, Stroke::new(1.0, color), StrokeKind::Inside);
                }
            }
            let t = st.t_of(area, pos.x);
            let value = match (what, held.map(|d| &d.kind)) {
                (_, Some(Kind::Select(_))) | (Hit::Nothing | Hit::Handle(_), None) => None,
                (_, Some(Kind::Draw { .. })) => Some(row.value(pos.y)),
                (Hit::Point(i), _) => {
                    let at = pos2(st.x_of(area, e.points[i].at), row.y(e.points[i].value));
                    painter.circle(at, POINT + 1.0, th.automation, Stroke::new(1.5, th.text));
                    Some(e.points[i].value)
                }
                _ if e.is_empty() => Some(base),
                _ => Some(e.value_at(t)),
            };
            if let Some(v) = value {
                let text = automation::text(nova, p, row.param, v);
                let text = painter.layout_no_wrap(text, theme::mono(theme::SIZE_SMALL), th.text);
                let size = text.size() + vec2(2.0 * theme::GRID, theme::GRID);
                let x = (pos.x + 3.0 * theme::GRID).min(area.right() - size.x);
                let y = (pos.y - size.y - 2.0 * theme::GRID).max(area.top());
                let r = Rect::from_min_size(pos2(x, y), size);
                painter.rect(r, theme::RADIUS, th.raised, Stroke::new(1.0, th.line), StrokeKind::Inside);
                painter.galley(r.min + vec2(theme::GRID, theme::GRID / 2.0), text, th.text);
            }
        }
    }
}

/// The visible part of an envelope.
fn line(st: &ArrangeState, area: Rect, row: &Row, e: &Envelope) -> Vec<Pos2> {
    let (from, to) = (st.t_of(area, area.left()), st.t_of(area, area.right()));
    let first = e.points.partition_point(|q| q.at <= from);
    let last = e.points.partition_point(|q| q.at < to);
    let mut out = vec![pos2(area.left(), row.y(e.value_at(from)))];
    let mut before = (from, first.checked_sub(1).map_or(0.0, |i| e.points[i].curve));
    for i in first..=last {
        let (t, v) = e.points.get(i).filter(|_| i < last).map_or((to, e.value_before(to)), |q| (q.at, q.value));
        let x = st.x_of(area, t);
        if e.stepped {
            out.push(pos2(x, out.last().map_or(0.0, |o| o.y)));
        } else if before.1 != 0.0 {
            let n = PIECES as i64;
            let middle = (1..n).map(|k| before.0 + Ticks((t - before.0).0 * k / n));
            out.extend(middle.map(|t| pos2(st.x_of(area, t), row.y(e.value_at(t)))));
        }
        out.push(pos2(x, row.y(v)));
        before = (t, e.points.get(i).map_or(0.0, |q| q.curve));
    }
    out
}

/// To the nearest value the parameter can have.
fn rounded(nova: &Nova, id: ParamId, mut e: Envelope) -> Envelope {
    if let Some(n) = automation::steps(nova, id) {
        let n = f64::from(n);
        let points = e.points.iter().map(|q| Point { value: (q.value * n).round() / n, ..*q });
        e = Envelope::new(points.collect(), true);
    }
    e
}

fn put(nova: &mut Nova, label: &'static str, track: TrackId, id: ParamId, e: Envelope) {
    let e = rounded(nova, id, e);
    nova.history.edit(label, |p| core::set_envelope(p, track, id, e));
}

/// The envelope of a parameter, or the start of one where its control is.
fn started(nova: &Nova, track: TrackId, id: ParamId) -> Envelope {
    let p = nova.project();
    let e = automation::envelope(nova, p, track, id);
    if e.is_empty() {
        Envelope::new(vec![Point::new(Ticks::ZERO, automation::base(nova, p, track, id))], e.stepped)
    } else {
        e
    }
}

fn transform(base: &Envelope, r: TickRange, h: Handle, dt: Ticks, dv: f64, mirror: bool) -> (Envelope, TickRange) {
    let mut e = base.clone();
    let len = r.len.0 as f64;
    match (h.x, h.y) {
        (0, y) => {
            let k = 1.0 + dv * f64::from(y);
            e.transform(r, |t, v| {
                let v = match (mirror, y) {
                    (true, _) => 0.5 + (v - 0.5) * (2.0 * k - 1.0),
                    (_, 1) => v * k,
                    _ => 1.0 - (1.0 - v) * k,
                };
                (t, v)
            });
            (e, r)
        }
        (x, 0) => {
            let end = |x: i8| if x < 0 { Ticks::ZERO } else { r.len };
            let moved = end(x) + dt;
            let other = if mirror { end(-x) - dt } else { end(-x) };
            let (a, b) = if x < 0 { (moved, other) } else { (other, moved) };
            // Something is left of it.
            let b = if a == b { b + Ticks(1) } else { b };
            let scale = (b - a).0 as f64 / len;
            e.transform(r, |t, v| (a + Ticks((t.0 as f64 * scale).round() as i64), v));
            let (a, b) = (r.start + a, r.start + b);
            (e, TickRange::new(a.min(b).max(Ticks::ZERO), a.max(b)))
        }
        (x, _) => {
            e.transform(r, |t, v| {
                let k = t.0 as f64 / len;
                let k = if x < 0 { 1.0 - k } else { k };
                (t, v + dv * if mirror { 2.0 * k - 1.0 } else { k })
            });
            (e, r)
        }
    }
}

/// Steps as wide as the grid, or a free line, between two places of the pencil.
fn pencil(nova: &Nova, e: &mut Envelope, from: (Ticks, f64), to: (Ticks, f64), free: bool) {
    let (a, b) = if from.0 <= to.0 { (from, to) } else { (to, from) };
    if free {
        if a.0 < b.0 {
            let r = TickRange::new(a.0, b.0);
            e.write(r, &[Point::new(Ticks::ZERO, a.1), Point::new(r.len, b.1)]);
        }
        return;
    }
    let p = nova.project();
    let (grid, px) = (nova.arrange.grid, nova.arrange.px_per_quarter);
    let mut start = cell(nova, a.0);
    while start <= b.0 {
        let end = grid.step_from(&p.meter, px, start, true);
        // The value the line had in the middle of the step; the pointer's own at its end.
        let middle = start + Ticks((end - start).0 / 2);
        let v = if to.0 >= start && to.0 < end {
            to.1
        } else {
            let k = (middle - a.0).0 as f64 / ((b.0 - a.0).0 as f64).max(1.0);
            a.1 + (b.1 - a.1) * k.clamp(0.0, 1.0)
        };
        let r = TickRange::new(start, end);
        let last = (!e.stepped).then_some(Point::new(r.len, v));
        e.write(r, &[Point::new(Ticks::ZERO, v)].into_iter().chain(last).collect::<Vec<_>>());
        if end <= start {
            break;
        }
        start = end;
    }
}

/// Start of the step of the grid at `t`.
fn cell(nova: &Nova, t: Ticks) -> Ticks {
    let (p, st) = (nova.project(), &nova.arrange);
    let near = st.grid.snap(&p.meter, st.px_per_quarter, t);
    if near > t { st.grid.step_from(&p.meter, st.px_per_quarter, near, false) } else { near }
}

/// What the mouse does to envelopes. `false`: it is somewhere else, or on what is behind.
pub fn input(nova: &mut Nova, ui: &mut Ui, resp: &Response, area: Rect, rows: &[Row]) -> bool {
    if resp.secondary_clicked() {
        nova.automation.menu = None;
    }
    let mods = ui.input(|i| i.modifiers);
    if nova.automation.drag.is_some() {
        if let Some(pos) = resp.interact_pointer_pos() {
            drag(nova, area, rows, pos, mods);
        }
        if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
            end(nova);
        }
        return true;
    }
    let started_at = resp.drag_started_by(egui::PointerButton::Primary);
    let origin = started_at.then(|| ui.input(|i| i.pointer.press_origin())).flatten();
    let Some(pos) = origin.or(resp.interact_pointer_pos()).or(resp.hover_pos()) else { return false };
    let Some(row) = rows.iter().find(|r| r.rect.contains(pos)).copied() else { return false };
    if row.own && pos.y < row.band.top() - theme::GRID || mods.command && mods.alt {
        return false;
    }
    // Held, F gives the fades back.
    if row.own && nova.keymap.is_down(ui.ctx(), Action::ShowFades) {
        return false;
    }
    // Lanes have nothing behind them.
    let alone = !row.own || !nova.project().track(row.track).is_some_and(|t| t.kind.has_clips());
    let (track, id) = (row.track, row.param);
    let e = automation::envelope(nova, nova.project(), track, id);
    let what = hit(nova, area, &row, &e, automation::base(nova, nova.project(), track, id), pos);
    let t = nova.arrange.t_of(area, pos.x).max(Ticks::ZERO);
    let at = nova.arrange.snap(nova.project(), t, mods.alt, &[]);
    let pencil_on = nova.notes.draw;
    ui.ctx().set_cursor_icon(match what {
        _ if pencil_on => CursorIcon::Crosshair,
        Hit::Handle(Handle { x: 0, .. }) => CursorIcon::ResizeVertical,
        Hit::Handle(Handle { y: 0, .. }) => CursorIcon::ResizeHorizontal,
        Hit::Handle(_) => CursorIcon::Move,
        Hit::Point(_) => CursorIcon::PointingHand,
        Hit::Segment(_) | Hit::Line => CursorIcon::ResizeVertical,
        Hit::Nothing => CursorIcon::Text,
    });

    if resp.secondary_clicked() {
        let point = if let Hit::Point(i) = what { Some(i) } else { None };
        let shown = match (what, point) {
            (_, Some(i)) => e.points[i].value,
            (Hit::Segment(_), _) => e.value_at(at),
            _ => row.value(pos.y),
        };
        let text = automation::text(nova, nova.project(), id, shown);
        nova.automation.menu = Some(Menu { row, at, point, text });
        let inside = selected(nova, &row).is_some_and(|r| r.start <= t && t <= r.end());
        if !inside {
            select(nova, &row, alone, TickRange { start: at, len: Ticks::ZERO });
        }
        return true;
    }
    if origin.is_some() {
        let inside = selected(nova, &row).filter(|r| r.start <= t && t <= r.end() && !r.is_empty());
        let mut base = e.clone();
        let label = if pencil_on { s::UNDO_DRAW_AUTOMATION } else { s::UNDO_AUTOMATION };
        let kind = match what {
            _ if pencil_on => {
                base = started(nova, track, id);
                Kind::Draw { last: (t, row.value(pos.y)), free: nova.arrange.grid.snap == mods.alt }
            }
            Hit::Handle(h) => match selected(nova, &row) {
                Some(r) => Kind::Handle(h, r),
                None => return true,
            },
            Hit::Point(i) => {
                let ids = match inside {
                    Some(r) => between(&e, r),
                    None => vec![i],
                };
                Kind::Points { ids, lead: i, flat: false }
            }
            Hit::Segment(i) if mods.alt && i > 0 && i < e.points.len() && !e.stepped => Kind::Bend(i - 1),
            Hit::Segment(i) => match inside {
                Some(r) => Kind::Level(r),
                // Of steps, a level is one point.
                None => {
                    let ends = [i.checked_sub(1), (i < e.points.len() && !(e.stepped && i > 0)).then_some(i)];
                    let ids: Vec<usize> = ends.into_iter().flatten().collect();
                    Kind::Points { lead: ids[0], ids, flat: true }
                }
            },
            Hit::Line => Kind::Control(automation::base(nova, nova.project(), track, id)),
            Hit::Nothing if alone => Kind::Select(at),
            Hit::Nothing => return false,
        };
        if !matches!(kind, Kind::Select(_)) {
            nova.history.begin_gesture(label);
        }
        nova.automation.drag = Some(Drag { row, base, grab: pos, kind });
        if let Some(now) = resp.interact_pointer_pos() {
            drag(nova, area, rows, now, mods);
        }
        return true;
    }
    if resp.double_clicked() {
        match what {
            Hit::Segment(i) if mods.alt && i > 0 => {
                let mut e = e;
                e.set_curve(i - 1, 0.0);
                put(nova, s::UNDO_AUTOMATION, track, id, e);
            }
            Hit::Nothing if !pencil_on => {
                let mut e = started(nova, track, id);
                e.insert(at, row.value(pos.y));
                put(nova, s::UNDO_ADD_POINT, track, id, e);
            }
            _ => {}
        }
        return true;
    }
    if resp.clicked() {
        match what {
            _ if pencil_on => {
                let mut e = started(nova, track, id);
                let v = (t, row.value(pos.y));
                if nova.arrange.grid.snap == mods.alt {
                    e.insert(t, v.1);
                } else {
                    pencil(nova, &mut e, v, v, false);
                }
                put(nova, s::UNDO_DRAW_AUTOMATION, track, id, e);
            }
            Hit::Point(i) => {
                let mut e = e;
                e.remove(i);
                put(nova, s::UNDO_DELETE_POINT, track, id, e);
            }
            // Alt is the first half of the double-click that straightens.
            Hit::Segment(_) | Hit::Line if !mods.alt => {
                let mut e = started(nova, track, id);
                let v = e.value_at(at);
                e.insert(at, v);
                put(nova, s::UNDO_ADD_POINT, track, id, e);
            }
            Hit::Nothing if alone => {
                let from = selected(nova, &row).filter(|_| mods.shift);
                let r = from.map_or(TickRange { start: at, len: Ticks::ZERO }, |r| {
                    TickRange::new(r.start.min(at), r.end().max(at))
                });
                select(nova, &row, alone, r);
            }
            Hit::Nothing => return false,
            _ => {}
        }
        return true;
    }
    what != Hit::Nothing || alone || pencil_on
}

fn between(e: &Envelope, r: TickRange) -> Vec<usize> {
    e.points.iter().enumerate().filter(|(_, q)| q.at >= r.start && q.at <= r.end()).map(|(i, _)| i).collect()
}

fn select(nova: &mut Nova, row: &Row, alone: bool, range: TickRange) {
    nova.arrange.selection = if alone {
        Selection::Envelope { range, lanes: vec![(row.track, row.param)] }
    } else {
        Selection::Range { range, tracks: vec![row.track] }
    };
    nova.view.insert = range.start;
}

fn drag(nova: &mut Nova, area: Rect, rows: &[Row], pos: Pos2, mods: egui::Modifiers) {
    let Some(Drag { row, base, grab, kind }) = nova.automation.drag.clone() else { return };
    let (track, id) = (row.track, row.param);
    let free = mods.alt;
    let moved = pos - grab;
    let dv = f64::from(-moved.y / row.band.height() / if mods.shift { FINE } else { 1.0 });
    let t = nova.arrange.t_of(area, pos.x).max(Ticks::ZERO);
    let t0 = nova.arrange.t_of(area, grab.x);
    // How far a place moves when it follows the pointer and lands on the grid.
    let step = |nova: &Nova, from: Ticks| nova.arrange.snap(nova.project(), from + (t - t0), free, &[]) - from;
    let mut e = base.clone();
    match kind {
        Kind::Points { ids, lead, flat } => {
            // With Shift, along one axis only.
            let across = mods.shift && moved.x.abs() > moved.y.abs();
            let still = flat || mods.shift && !across || moved.x.abs() < 1.0;
            let dt = if still { Ticks::ZERO } else { step(nova, base.points[lead].at) };
            e.move_points(&ids, dt, if across && !flat { 0.0 } else { dv });
        }
        Kind::Level(r) => e.transform(r, |t, v| (t, v + dv)),
        Kind::Bend(i) => {
            let rise = base.points[i + 1].value - base.points[i].value;
            let d = f64::from(moved.y / row.band.height()) * MAX_CURVE * rise.signum();
            e.set_curve(i, base.points[i].curve + d);
        }
        Kind::Handle(h, r) => {
            let from = if h.x < 0 { r.start } else { r.end() };
            let dt = if h.y == 0 { step(nova, from) } else { Ticks::ZERO };
            let (new, range) = transform(&base, r, h, dt, dv, mods.alt);
            e = new;
            set_range(nova, range);
        }
        Kind::Control(v0) => {
            let n = automation::steps(nova, id).map(f64::from);
            let v = (v0 + dv).clamp(0.0, 1.0);
            let v = n.map_or(v, |n| (v * n).round() / n);
            automation::control(nova, s::UNDO_AUTOMATION, |p| {
                if id == ParamId::Tempo {
                    p.tempo.bpm = core::tempo_at(p, v);
                } else if let Some(t) = nova_core::edit::track_mut(p, track) {
                    core::set_value(t, id, Some(v));
                }
            });
            return;
        }
        Kind::Draw { last, free } => {
            let now = (t, row.value(pos.y));
            pencil(nova, &mut e, last, now, free);
            if let Some(d) = &mut nova.automation.drag {
                (d.base, d.kind) = (e.clone(), Kind::Draw { last: now, free });
            }
        }
        Kind::Select(from) => {
            let to = nova.arrange.snap(nova.project(), t, free, &[]);
            let (a, b) = (grab.y.min(pos.y), grab.y.max(pos.y));
            let over = rows.iter().filter(|r| r.own == row.own || !r.own);
            let lanes = over.filter(|r| r.rect.top() <= b && r.rect.bottom() > a).map(|r| (r.track, r.param)).collect();
            nova.arrange.selection = Selection::Envelope { range: TickRange::new(from, to), lanes };
            nova.view.insert = from.min(to);
            return;
        }
    }
    put(nova, s::UNDO_AUTOMATION, track, id, e);
}

fn end(nova: &mut Nova) {
    let Some(d) = nova.automation.drag.take() else { return };
    if let Kind::Draw { free: true, .. } = d.kind {
        let mut e = d.base;
        let all = e.points.first().zip(e.points.last()).map(|(a, b)| TickRange::new(a.at, b.at));
        if let Some(r) = all {
            e.simplify(r, TOLERANCE / 2.0);
            put(nova, s::UNDO_DRAW_AUTOMATION, d.row.track, d.row.param, e);
        }
    }
    if !matches!(d.kind, Kind::Select(_)) {
        nova.history.end_gesture();
    }
}

/// Where a shape goes: the selected time, or a step of the grid at the insert marker.
fn shape_range(nova: &Nova, row: &Row) -> TickRange {
    if let Some(r) = selected(nova, row).filter(|r| !r.is_empty()) {
        return r;
    }
    let (st, from) = (&nova.arrange, nova.view.insert);
    let bar = nova.project().meter.signature_at(from).bar_len();
    TickRange { start: from, len: st.grid.step(st.px_per_quarter).ticks(bar, st.grid.triplet) }
}

fn shape_name(x: Shape) -> &'static str {
    match x {
        Shape::Sine => s::SHAPE_SINE,
        Shape::Triangle => s::SHAPE_TRIANGLE,
        Shape::Saw => s::SHAPE_SAW,
        Shape::InverseSaw => s::SHAPE_INVERSE_SAW,
        Shape::Square => s::SHAPE_SQUARE,
        Shape::RampUp => s::SHAPE_RAMP_UP,
        Shape::RampDown => s::SHAPE_RAMP_DOWN,
        Shape::FromTop => s::SHAPE_FROM_TOP,
        Shape::FromBottom => s::SHAPE_FROM_BOTTOM,
        Shape::Adsr => s::SHAPE_ADSR,
    }
}

/// The context menu of an envelope. `false`: it was not opened on one.
pub fn menu(nova: &mut Nova, ui: &mut Ui) -> bool {
    let Some(mut m) = nova.automation.menu.take() else { return false };
    let (track, id) = (m.row.track, m.row.param);
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(if m.point.is_some() { s::EDIT_VALUE } else { s::ADD_VALUE });
        let r = ui.add(egui::TextEdit::singleline(&mut m.text).desired_width(24.0 * theme::GRID));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, s::ENVELOPE_VALUE));
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(v) = automation::parse(nova, nova.project(), id, &m.text) {
                set_value(nova, &m, v);
            } else {
                nova.view.message = s::NOT_A_VALUE.to_owned();
            }
            close = true;
        }
    });
    if let Some(i) = m.point
        && ui.button(s::DELETE_POINT).clicked()
    {
        let mut e = started(nova, track, id);
        e.remove(i);
        put(nova, s::UNDO_DELETE_POINT, track, id, e);
        close = true;
    }
    let stepped = automation::steps(nova, id).is_some();
    ui.menu_button(s::INSERT_SHAPE, |ui| {
        for x in Shape::ALL.into_iter().filter(|x| !stepped || *x == Shape::Square) {
            if ui.button(shape_name(x)).clicked() {
                let mut e = started(nova, track, id);
                e.insert_shape(shape_range(nova, &m.row), x);
                put(nova, s::INSERT_SHAPE, track, id, e);
                close = true;
            }
        }
    });
    let e = automation::envelope(nova, nova.project(), track, id);
    let range = selected(nova, &m.row).filter(|r| !r.is_empty());
    if let Some(r) = range
        && !stepped
        && !e.is_empty()
        && ui.button(s::SIMPLIFY_ENVELOPE).clicked()
    {
        let mut e = e.clone();
        e.simplify(r, TOLERANCE);
        put(nova, s::SIMPLIFY_ENVELOPE, track, id, e);
        close = true;
    }
    if !e.is_empty() {
        let keys = nova.keymap.shortcut(Action::ClearEnvelope).unwrap_or_default();
        if ui.add(egui::Button::new(s::CLEAR_ENVELOPE).shortcut_text(keys)).clicked() {
            automation::delete(nova, track, id);
            close = true;
        }
        if core::is_suspended(nova.project(), track, id) && ui.button(s::RE_ENABLE_AUTOMATION).clicked() {
            automation::re_enable(nova, Some((track, id)));
            close = true;
        }
    }
    ui.separator();
    for (label, action) in [
        (s::CUT, Action::Cut),
        (s::COPY, Action::Copy),
        (s::PASTE, Action::Paste),
        (s::DUPLICATE, Action::Duplicate),
        (s::DELETE, Action::Delete),
    ] {
        let keys = nova.keymap.shortcut(action).unwrap_or_default();
        if ui.add(egui::Button::new(label).shortcut_text(keys)).clicked() {
            crate::commands::run(nova, action);
            close = true;
        }
    }
    if close {
        ui.close();
    }
    nova.automation.menu = Some(m);
    true
}

/// Gives a point an exact value; the others selected with it move by as much.
fn set_value(nova: &mut Nova, m: &Menu, v: f64) {
    let (track, id) = (m.row.track, m.row.param);
    let mut e = started(nova, track, id);
    match m.point.and_then(|i| Some((i, *e.points.get(i)?))) {
        Some((i, q)) => {
            let around = selected(nova, &m.row).filter(|r| r.start <= q.at && q.at <= r.end() && !r.is_empty());
            let ids = around.map_or(vec![i], |r| between(&e, r));
            e.move_points(&ids, Ticks::ZERO, v - q.value);
            // Free of rounding on the one that was typed.
            put(nova, s::EDIT_VALUE, track, id, e);
        }
        None => {
            e.insert(m.at, v);
            put(nova, s::ADD_VALUE, track, id, e);
        }
    }
}

/// Envelopes that commands act on when no clip is meant.
fn targets(nova: &Nova) -> Vec<(TrackId, ParamId)> {
    match &nova.arrange.selection {
        Selection::Envelope { lanes, .. } => lanes.clone(),
        sel if nova.automation.on => {
            let tracks = sel.tracks(nova.project());
            tracks.into_iter().filter_map(|t| Some((t, nova.automation.main_param(t)?))).collect()
        }
        _ => Vec::new(),
    }
}

/// Commands that concern envelopes. `false`: not one of them.
pub fn run(nova: &mut Nova, action: Action, now: Option<f64>) -> bool {
    match action {
        Action::AutomationMode => nova.automation.on = !nova.automation.on,
        Action::DrawMode => {
            nova.notes.draw = !nova.notes.draw;
            nova.automation.draw_key = now;
        }
        Action::ClearEnvelope => {
            let all = targets(nova);
            nova.history.edit(s::CLEAR_ENVELOPE, |p| {
                all.iter().for_each(|(t, id)| core::set_envelope(p, *t, *id, Envelope::default()));
            });
        }
        Action::Paste if nova.automation.copied.is_some() => paste(nova),
        _ => return on_selection(nova, action),
    }
    true
}

fn paste(nova: &mut Nova) {
    let (lanes, Some(copied)) = (targets(nova), nova.automation.copied.clone()) else { return };
    let range = TickRange { start: nova.view.insert, len: copied.len };
    let mut new = Vec::new();
    for (k, (track, id)) in lanes.iter().enumerate() {
        // To the same parameter, or in order.
        let own = copied.lanes.iter().find(|l| l.0 == *id && lanes.len() > 1).or(copied.lanes.get(k));
        let Some((_, points)) = own else { continue };
        let mut e = started(nova, *track, *id);
        e.write(range, points);
        new.push((*track, *id, rounded(nova, *id, e)));
    }
    if new.is_empty() {
        return;
    }
    let written = new.iter().map(|n| (n.0, n.1)).collect();
    nova.history.edit(s::UNDO_PASTE, |p| new.into_iter().for_each(|(t, id, e)| core::set_envelope(p, t, id, e)));
    if matches!(nova.arrange.selection, Selection::Envelope { .. }) {
        nova.arrange.selection = Selection::Envelope { range, lanes: written };
    }
    nova.view.insert = range.end();
}

fn on_selection(nova: &mut Nova, action: Action) -> bool {
    let Selection::Envelope { range, lanes } = nova.arrange.selection.clone() else { return false };
    let edit = |nova: &mut Nova, label, f: &dyn Fn(&mut Envelope)| {
        nova.history.edit(label, |p| {
            for (track, id) in &lanes {
                if let Some(mut e) = core::envelope(p, *track, *id) {
                    f(&mut e);
                    core::set_envelope(p, *track, *id, e);
                }
            }
        });
    };
    match action {
        Action::Delete => edit(nova, s::UNDO_DELETE, &|e| {
            if between(e, range).len() == e.points.len() { *e = Envelope::default() } else { e.clear(range) }
        }),
        Action::Copy | Action::Cut if !range.is_empty() => {
            let of = |(t, id): &(TrackId, ParamId)| (*id, started(nova, *t, *id).slice(range));
            nova.automation.copied = Some(Copied { len: range.len, lanes: lanes.iter().map(of).collect() });
            nova.arrange.clipboard = None;
            if action == Action::Cut {
                edit(nova, s::UNDO_CUT, &|e| e.clear(range));
            }
        }
        Action::Duplicate if !range.is_empty() => {
            let next = TickRange { start: range.end(), len: range.len };
            edit(nova, s::UNDO_DUPLICATE, &|e| {
                let points = e.slice(range);
                e.write(next, &points);
            });
            nova.arrange.selection = Selection::Envelope { range: next, lanes };
            nova.view.insert = next.start;
        }
        Action::SelectAll => set_range(nova, TickRange { start: Ticks::ZERO, len: nova.project().content_end() }),
        Action::Left | Action::Right | Action::ExtendLeft | Action::ExtendRight => {
            let forward = matches!(action, Action::Right | Action::ExtendRight);
            let (grid, px) = (nova.arrange.grid, nova.arrange.px_per_quarter);
            let step = |t| grid.step_from(&nova.project().meter, px, t, forward);
            let new = if matches!(action, Action::Left | Action::Right) {
                TickRange { start: step(nova.view.insert), len: Ticks::ZERO }
            } else {
                TickRange::new(range.start, step(range.end()).max(range.start))
            };
            set_range(nova, new);
        }
        // Those of clips have nothing to act on here.
        Action::Copy
        | Action::Cut
        | Action::Duplicate
        | Action::Paste
        | Action::Split
        | Action::Consolidate
        | Action::Reverse
        | Action::Deactivate
        | Action::Crop
        | Action::Fade => {}
        _ => return false,
    }
    true
}

/// Headers of the lanes under a track, from `top`.
pub fn headers(nova: &mut Nova, ui: &mut Ui, t: &Track, left: f32, top: f32, area: Rect, pinned: bool) {
    let th = Theme::current(ui.ctx());
    let mut y = top;
    let lanes = nova.automation.lanes(t.id).to_vec();
    let color = if t.kind == TrackKind::Main { th.text3 } else { theme::track_color(t.color) };
    let mut drop = None;
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for (k, lane) in lanes.iter().enumerate() {
        let row = Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + lane.height));
        y += lane.height;
        if !row.intersects(area) {
            continue;
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(row, 0.0, th.panel);
        painter.line_segment([row.left_bottom(), row.right_bottom()], Stroke::new(1.0, th.line));
        let bar = Rect::from_min_size(pos2(left + theme::GRID, row.top()), vec2(theme::GRID / 2.0, row.height()));
        painter.rect_filled(bar, 0.0, color);
        let back = ui.interact(row.intersect(area), ui.scope_id().with(("lane", t.id, k)), Sense::click_and_drag());
        if back.drag_started_by(egui::PointerButton::Primary) {
            nova.automation.moving = Some((t.id, k));
        }
        if nova.automation.moving.is_some_and(|m| m.0 == t.id) && pointer.is_some_and(|p| row.contains(p)) {
            drop = Some(k);
            painter.rect_stroke(row, 0.0, Stroke::new(2.0, th.accent), StrokeKind::Inside);
        }
        let inner = Rect::from_min_max(pos2(left + 2.5 * theme::GRID, row.top()), row.max - vec2(theme::GRID, 0.0));
        let line = |n: f32| {
            let at = inner.min + vec2(0.0, n * FOLDED_HEIGHT);
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(at, vec2(inner.width(), FOLDED_HEIGHT)))
                .layout(egui::Layout::left_to_right(egui::Align::Center))
                .id_salt(("lane-line", t.id, k, n as i32))
        };
        let mut first = ui.new_child(line(0.0));
        first.set_clip_rect(row.intersect(area));
        first.spacing_mut().item_spacing.x = theme::GRID / 2.0;
        automation::choosers(nova, &mut first, t, Some(k), inner.width() - 6.0 * theme::GRID);
        let name = s::of(&format!("{} {}", s::REMOVE_LANE, k + 2), &t.name);
        let r = widgets::small_toggle(&mut first, false, "-", &name, th.accent, s::REMOVE_LANE_TIP);
        if r.clicked() {
            let all = ui.input(|i| i.modifiers.alt);
            let v = nova.automation.lanes_mut(t.id);
            v.drain(k..if all { v.len() } else { k + 1 });
            return;
        }
        if lane.param == ParamId::Tempo && lane.height >= 2.0 * FOLDED_HEIGHT {
            automation::tempo_range(nova, &mut ui.new_child(line(1.0)));
        }
        let edge = if pinned { row.top() } else { row.bottom() - theme::GRID };
        let grip = Rect::from_min_size(pos2(row.left(), edge), vec2(row.width(), theme::GRID)).intersect(area);
        let g = ui.interact(grip, ui.scope_id().with(("lane-grip", t.id, k)), Sense::drag());
        let g = g.on_hover_cursor(CursorIcon::ResizeVertical);
        if g.dragged()
            && let Some(at) = g.interact_pointer_pos()
        {
            let h = if pinned { row.bottom() - at.y } else { at.y - row.top() };
            nova.automation.lanes_mut(t.id)[k].height = h.clamp(MIN_LANE_HEIGHT, MAX_TRACK_HEIGHT);
        }
    }
    if let Some((_, from)) = nova.automation.moving.filter(|m| m.0 == t.id)
        && ui.input(|i| i.pointer.any_released())
    {
        nova.automation.moving = None;
        let v = nova.automation.lanes_mut(t.id);
        if let Some(to) = drop.filter(|_| from < v.len()) {
            let lane = v.remove(from);
            v.insert(to, lane);
        }
    }
}
