//! The Sample Editor (`docs/spec/04-audio-warp.md` §3 and §5): the file of an audio clip, its
//! loop, its warp markers and its transients.

use egui::{Align2, Color32, CursorIcon, Modifiers, Pos2, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use nova_core::arrangement::{Placement, PlacementId};
use nova_core::edit::{self, Edge};
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_core::warp::{Warp, WarpMap};
use nova_engine::auto_warp::{File, From};

use crate::app::Nova;
use crate::clip_view::{ClipViewState, clip_meter};
use crate::commands::{self, SampleEdit};
use crate::keymap::Action;
use crate::strings as s;
use crate::theme::{self, Theme};

const RULER_HEIGHT: f32 = 5.0 * theme::GRID;
/// Start, end and loop, under the ruler.
const STRIP_HEIGHT: f32 = 3.0 * theme::GRID;
const GRAB: f32 = 1.25 * theme::GRID;
const FLAG: f32 = 2.0 * theme::GRID;
/// Height of a warp marker's handle.
const HANDLE: f32 = 3.0 * theme::GRID;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Drag {
    /// The start or the end of the clip.
    Edge(PlacementId, Edge),
    Ruler {
        grab_y: f32,
        zoom0: f64,
        anchor: f64,
    },
    /// The loop: its start, its end or all of it (`None`), from its place at first.
    Brace {
        part: Option<Edge>,
        grab: Ticks,
        first: TickRange,
    },
    /// Warp markers in time, or with `slide` the sound under them.
    Markers {
        base: WarpMap,
        frames: Vec<i64>,
        held: i64,
        grab: Ticks,
        slide: bool,
    },
    /// A transient that moves in the file.
    Transient {
        from: i64,
        base: Box<Project>,
    },
    Select {
        from: Ticks,
    },
}

/// The file on the screen. A warped clip is in its own time, so that its grid is even; others
/// are in the frames of their file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Axis<'a> {
    scroll: f64,
    per_px: f64,
    pub map: Option<&'a WarpMap>,
    pub r: Rect,
}

impl<'a> Axis<'a> {
    pub fn new(v: &ClipViewState, c: &'a Placement, r: Rect) -> Axis<'a> {
        Axis { scroll: v.unit_of(r, r.left()), per_px: v.units_per_px(), map: c.clip.warp.as_ref().map(|w| &w.map), r }
    }

    pub fn unit(map: Option<&WarpMap>, frame: f64) -> f64 {
        map.map_or(frame, |m| m.time(frame))
    }

    fn x(&self, unit: f64) -> f32 {
        self.r.left() + ((unit - self.scroll) / self.per_px) as f32
    }

    fn unit_at(&self, x: f32) -> f64 {
        self.scroll + f64::from(x - self.r.left()) * self.per_px
    }

    pub fn x_of_frame(&self, frame: f64) -> f32 {
        self.x(Self::unit(self.map, frame))
    }

    pub fn frame_at(&self, x: f32) -> f64 {
        let u = self.unit_at(x);
        self.map.map_or(u, |m| m.frame_at(Ticks(u.round() as i64)))
    }

    /// Of a warped clip's time.
    pub fn x_of(&self, t: Ticks) -> f32 {
        self.x(t.0 as f64)
    }

    pub fn t_at(&self, x: f32) -> Ticks {
        Ticks(self.unit_at(x).round() as i64)
    }
}

/// What is under the pointer in the upper half of the waveform.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Marker(i64),
    Transient(i64),
}

/// Where the sounds of a warped clip start, with its own changes.
fn sounds(nova: &Nova, c: &Placement) -> Vec<i64> {
    let Some((asset, _)) = c.clip.audio() else { return Vec::new() };
    let (Some(a), Some(w)) = (nova.media.analysis(asset), &c.clip.warp) else { return Vec::new() };
    w.transients.apply(&a.transients)
}

/// Clips that share what is done to the first: warped, selected, with a file as long.
fn targets(nova: &Nova, first: &Placement) -> Vec<PlacementId> {
    let p = nova.project();
    let len = |c: &Placement| {
        c.clip.warp.as_ref()?;
        p.assets.get(&c.clip.audio()?.0).map(|a| (a.frames, a.rate))
    };
    let ids = commands::clips_in_selection(nova).into_iter();
    ids.filter(|id| edit::find(p, *id).is_some_and(|(_, c)| len(c).is_some() && len(c) == len(first))).collect()
}

fn set_map(nova: &mut Nova, ids: &[PlacementId], map: &WarpMap) {
    nova.history.edit(s::UNDO_WARP_MARKERS, |p| ids.iter().for_each(|id| edit::set_markers(p, *id, map.clone())));
}

/// The first selected clip, when it is warped.
fn warped(nova: &Nova) -> Option<(Placement, Warp)> {
    let id = *commands::clips_in_selection(nova).first()?;
    let c = edit::find(nova.project(), id)?.1.clone();
    let w = c.clip.warp.clone()?;
    Some((c, w))
}

/// Frames of new markers: this one and with `around` the transients on both sides.
fn add_markers(map: &WarpMap, frames: &[i64], around: bool, sounds: &[i64]) -> WarpMap {
    let mut all = frames.to_vec();
    if around {
        for f in frames {
            all.extend(sounds.iter().rev().find(|t| *t < f));
            all.extend(sounds.iter().find(|t| *t > f));
        }
    }
    all.iter().fold(map.clone(), |m, f| m.with_marker(*f).unwrap_or(m))
}

/// Commands on markers, transients and the selection of the editor.
pub(crate) fn run(nova: &mut Nova, action: Action) -> bool {
    let Some((c, w)) = warped(nova) else { return false };
    let ids = targets(nova, &c);
    let found = sounds(nova, &c);
    let snap = crate::clip_envelope::snap(nova, c.id);
    let v = &nova.clip_view;
    let (cursor, range, picks) = (v.cursor, v.range, v.picks.clone());
    let frame = |t: Ticks| w.map.frame_at(t).round() as i64;
    let inside: Vec<i64> = match range {
        Some(r) => found.iter().copied().filter(|f| (frame(r.start)..frame(r.end())).contains(f)).collect(),
        None => Vec::new(),
    };
    match action {
        Action::InsertSilence => {
            let new = match range {
                Some(_) if !inside.is_empty() => inside,
                Some(r) => vec![frame(r.start), frame(r.end())],
                None => vec![frame(cursor)],
            };
            set_map(nova, &ids, &add_markers(&w.map, &new, false, &found));
            nova.clip_view.picks = new;
        }
        Action::InsertTransient => {
            let new = range.map_or(vec![frame(cursor)], |r| vec![frame(r.start), frame(r.end())]);
            change_transients(nova, &ids, |t, found| new.iter().for_each(|f| t.add(*f, found)));
        }
        Action::DeleteTransient => {
            let near = |f: &i64| (w.map.time_at(*f as f64) - cursor).0.abs() <= Ticks::beat(64).0;
            let old = if range.is_some() { inside } else { found.into_iter().filter(near).collect() };
            change_transients(nova, &ids, |t, found| old.iter().for_each(|f| t.remove(*f, found)));
        }
        Action::Delete => {
            if let Some(map) = w.map.without(&picks).filter(|_| !picks.is_empty()) {
                set_map(nova, &ids, &map);
            }
            nova.clip_view.picks.clear();
        }
        Action::Deselect => {
            nova.clip_view.picks.clear();
            nova.clip_view.range = None;
        }
        Action::Left | Action::Right if !picks.is_empty() => {
            let forward = action == Action::Right;
            let first = w.map.markers().iter().find(|m| picks.contains(&m.frame)).map_or(cursor, |m| m.at);
            set_map(nova, &ids, &w.map.moved(&picks, snap.next(first, forward) - first));
        }
        Action::Left | Action::Right => {
            nova.clip_view.cursor = snap.next(range.map_or(cursor, |r| r.start), action == Action::Right);
            nova.clip_view.range = None;
        }
        Action::ExtendLeft | Action::ExtendRight => {
            // The end that is not the insert marker moves.
            let r = range.unwrap_or(TickRange { start: cursor, len: Ticks::ZERO });
            let other = if r.start == cursor { r.end() } else { r.start };
            let to = TickRange::new(cursor, snap.next(other, action == Action::ExtendRight));
            nova.clip_view.range = Some(to).filter(|r| !r.is_empty());
        }
        Action::SelectAll => {
            let r = w.window();
            let all = if r.looped { r.brace } else { TickRange { start: w.start, len: c.len } };
            (nova.clip_view.range, nova.clip_view.cursor) = (Some(all), all.start);
        }
        Action::LoopSelection => {
            let Some(brace) = range else { return true };
            nova.history.edit(s::UNDO_CLIP_LOOP, |p| {
                edit::set_window(p, c.id, nova_core::notes::Window { brace, looped: true, ..w.window() });
            });
        }
        Action::Quantize => {
            // The sounds of the selection, or all.
            let sounds = if range.is_some() { inside } else { found };
            if sounds.is_empty() {
                nova.view.message = s::NO_TRANSIENTS.to_owned();
                return true;
            }
            let bar = crate::clip_view::clip_meter(nova.project(), &c).signature_at(cursor).bar_len();
            let (step, amount) = crate::note_tools::audio_quantization(nova, bar);
            let near = |t: Ticks| match step {
                Some(q) => Ticks((t.0 + q.0 / 2).div_euclid(q.0) * q.0),
                None => snap.near(t),
            };
            let map = w.map.quantized(&sounds, near, amount);
            nova.history.edit(s::UNDO_QUANTIZE_AUDIO, |p| {
                ids.iter().for_each(|id| edit::set_markers(p, *id, map.clone()));
            });
            nova.clip_view.picks.clear();
        }
        Action::QuantizeSettings => nova.automation.clip.audio = crate::clip_envelope::AudioTab::Quantize,
        _ => return false,
    }
    true
}

fn change_transients(nova: &mut Nova, ids: &[PlacementId], f: impl Fn(&mut nova_core::warp::TransientEdits, &[i64])) {
    let found: Vec<(PlacementId, Vec<i64>)> = ids
        .iter()
        .map(|id| {
            let asset = edit::find(nova.project(), *id).and_then(|(_, c)| c.clip.audio()).map(|a| a.0);
            (*id, asset.and_then(|a| nova.media.analysis(a)).map(|a| a.transients.clone()).unwrap_or_default())
        })
        .collect();
    nova.history.edit(s::UNDO_TRANSIENTS, |p| {
        for (id, found) in &found {
            edit::edit_transients(p, *id, |t| f(t, found));
        }
    });
}

/// Song time where a warped clip first plays this place of its own time.
fn song_time(c: &Placement, w: &Warp, t: Ticks) -> Option<Ticks> {
    w.window().pieces(c.len).find(|p| t >= p.from && t < p.from + p.len).map(|p| c.start + p.at + (t - p.from))
}

pub(crate) fn show(nova: &mut Nova, ui: &mut Ui, r: Rect, p: &Project, c: &Placement) {
    let th = Theme::current(ui.ctx());
    let ruler = Rect::from_min_max(r.min, pos2(r.right(), r.top() + RULER_HEIGHT));
    let strip = Rect::from_min_size(ruler.left_bottom(), vec2(r.width(), STRIP_HEIGHT));
    let wave = Rect::from_min_max(strip.left_bottom(), r.max);
    let painter = ui.painter_at(r);
    painter.rect_filled(ruler, 0.0, th.raised);
    painter.rect_filled(strip, 0.0, th.panel);
    painter.rect_filled(wave, 0.0, th.lane);
    let Some((asset, _)) = c.clip.audio() else { return };
    let Some(info) = p.assets.get(&asset) else { return };
    let file_frames = info.frames as f64;

    nova.clip_view.wave = wave;
    let enveloped = crate::clip_envelope::shown(nova).is_some();
    ruler_input(nova, ui, ruler, c, file_frames);
    strip_input(nova, ui, strip, p, c);
    let resp = ui.interact(wave, ui.scope_id().with("clip-wave"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::GenericContainer, true, s::SAMPLE_EDITOR));
    wheel(nova, ui, &resp, c, file_frames);
    if enveloped {
        crate::clip_envelope::edit(nova, ui, &resp, wave);
    } else if c.clip.warp.is_some() {
        crate::info::area(ui, wave, s::INFO_SAMPLE);
        wave_input(nova, ui, &resp, wave, c);
    } else {
        edge_input(nova, ui, &resp, wave, p, c);
    }
    // The clip after this frame's input.
    let now = nova.project().clone();
    let Some((_, c)) = edit::find(&now, c.id) else { return };
    let ax = Axis::new(&nova.clip_view, c, r);

    for (x, label) in ruler_lines(&now, c, &ax, f64::from(info.rate), file_frames) {
        painter.line_segment([pos2(x, ruler.top()), pos2(x, ruler.bottom())], Stroke::new(1.0, th.text3));
        painter.line_segment([pos2(x, wave.top()), pos2(x, wave.bottom())], Stroke::new(1.0, th.line));
        let at = pos2(x + theme::GRID, ruler.center().y);
        painter.text(at, Align2::LEFT_CENTER, label, theme::mono(theme::SIZE_SMALL), th.text2);
    }
    if let Some(sel) = nova.clip_view.range.filter(|_| c.clip.warp.is_some() && !enveloped) {
        let sel = Rect::from_x_y_ranges(ax.x_of(sel.start)..=ax.x_of(sel.end()), wave.y_range());
        painter.rect_filled(sel, 0.0, th.accent.gamma_multiply(0.2));
    }
    draw_wave(nova, &painter, wave, c, &ax, file_frames);
    draw_bounds(&now, &painter, (strip, wave), c, &ax, &th);
    if let Some(w) = c.clip.warp.as_ref().filter(|_| !enveloped) {
        draw_markers(nova, ui, wave, c, w, &ax);
    }
    crate::clip_envelope::draw(nova, ui, wave);
    let at = nova.status.position;
    if nova.status.playing && at >= c.start && at <= c.end() {
        let x = match &c.clip.warp {
            Some(w) => ax.x_of(w.window().at(at - c.start)),
            None => ax.x_of_frame(edit::frame_at(&now, c, at)),
        };
        painter.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, th.play));
    }
}

/// The whole file, straight between its markers.
fn draw_wave(nova: &Nova, painter: &egui::Painter, wave: Rect, c: &Placement, ax: &Axis, file_frames: f64) {
    let th = Theme::current(painter.ctx());
    let (_, _, color) = crate::arrange::clip_colors(&th, c.clip.color, c.clip.active, false);
    let Some((asset, _)) = c.clip.audio() else { return };
    let Some(peaks) = nova.media.peaks(asset) else {
        let msg = crate::missing::text(nova, asset);
        painter.text(wave.center(), Align2::CENTER_CENTER, msg, theme::body(theme::SIZE_BODY), th.text2);
        return;
    };
    let marks = ax.map.map_or(&[][..], WarpMap::markers).iter().map(|m| m.frame as f64);
    let inner = marks.filter(|f| *f > 0.0 && *f < file_frames);
    let mut from = 0.0;
    for to in inner.chain([file_frames]) {
        let part = Rect::from_x_y_ranges(ax.x_of_frame(from)..=ax.x_of_frame(to), wave.y_range());
        let seen = part.intersect(wave);
        if seen.width() > 0.0 {
            let step = (to - from) / f64::from(part.width()).max(1e-6);
            let light = theme::mix(color, th.lift, 0.25);
            let painter = painter.with_clip_rect(seen);
            crate::arrange::cpu_waveform(&painter, peaks, part, part, seen, from, step, c.clip.gain(), color, light);
        }
        from = to;
    }
}

/// Start, end and loop; what the clip does not play is dimmed.
fn draw_bounds(
    p: &Project,
    painter: &egui::Painter,
    (strip, wave): (Rect, Rect),
    c: &Placement,
    ax: &Axis,
    th: &Theme,
) {
    let region = edit::source_region(p, c);
    let (x0, x1) = (ax.x_of_frame(region.0 as f64), ax.x_of_frame(region.1 as f64));
    let dim = th.lane.gamma_multiply(0.7);
    painter.rect_filled(Rect::from_min_max(wave.min, pos2(x0.max(wave.left()), wave.bottom())), 0.0, dim);
    painter.rect_filled(Rect::from_min_max(pos2(x1.min(wave.right()), wave.top()), wave.max), 0.0, dim);
    let looped = c.clip.warp.as_ref().filter(|w| w.looped);
    if let Some(w) = looped {
        let bar = Rect::from_x_y_ranges(
            ax.x_of(w.brace.start)..=ax.x_of(w.brace.end()),
            strip.top() + 1.0..=strip.top() + theme::GRID,
        );
        painter.rect_filled(bar, theme::RADIUS / 2, th.text3);
        for x in [bar.left(), bar.right()] {
            painter.line_segment([pos2(x, strip.top()), pos2(x, wave.bottom())], Stroke::new(1.0, th.text3));
        }
    }
    let start = looped.map_or(x0, |w| ax.x_of(w.start));
    let end = if looped.is_none() { Some((x1, -1.0f32)) } else { None };
    for (x, dir) in [(start, 1.0f32)].into_iter().chain(end) {
        painter.line_segment([pos2(x, strip.top()), pos2(x, wave.bottom())], Stroke::new(1.0, th.accent));
        let y = strip.bottom() - FLAG;
        let flag = vec![pos2(x, y), pos2(x + dir * FLAG, y + FLAG / 2.0), pos2(x, y + FLAG)];
        painter.add(egui::Shape::convex_polygon(flag, th.accent, Stroke::NONE));
    }
}

fn draw_markers(nova: &Nova, ui: &Ui, wave: Rect, c: &Placement, w: &Warp, ax: &Axis) {
    let th = Theme::current(ui.ctx());
    let painter = ui.painter_at(wave);
    let sounds = sounds(nova, c);
    // Too close to one another, they would hide the sound.
    let room = |i: usize| i == 0 || ax.x_of_frame(sounds[i] as f64) - ax.x_of_frame(sounds[i - 1] as f64) >= 2.0;
    for (i, f) in sounds.iter().enumerate() {
        let x = ax.x_of_frame(*f as f64);
        if wave.x_range().contains(x) && room(i) {
            painter.line_segment([pos2(x, wave.top()), pos2(x, wave.top() + HANDLE)], Stroke::new(1.0, th.text3));
        }
    }
    let handle = |x: f32, fill: Color32, line: Color32| {
        let (y0, y1) = (wave.top(), wave.top() + HANDLE);
        let shape = vec![
            pos2(x - GRAB, y0),
            pos2(x + GRAB, y0),
            pos2(x + GRAB, y1 - GRAB),
            pos2(x, y1),
            pos2(x - GRAB, y1 - GRAB),
        ];
        painter.line_segment([pos2(x, y1), pos2(x, wave.bottom())], Stroke::new(1.0, line.gamma_multiply(0.6)));
        painter.add(egui::Shape::convex_polygon(shape, fill, Stroke::new(1.0, line)));
    };
    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| wave.contains(*p))
        && nova.clip_view.drag.is_none()
        && let Some(Hit::Transient(f)) = hit(ax, w, &sounds, wave, pos)
    {
        handle(ax.x_of_frame(f as f64), th.raised, th.text2);
    }
    for m in w.map.markers() {
        let picked = nova.clip_view.picks.contains(&m.frame);
        handle(ax.x_of(m.at), if picked { th.text } else { th.accent }, th.accent);
    }
    if nova.clip_view.range.is_none() {
        let x = ax.x_of(nova.clip_view.cursor);
        painter.line_segment([pos2(x, wave.center().y), pos2(x, wave.bottom())], Stroke::new(1.0, th.text));
    }
}

/// The nearest marker or, without one, the nearest transient.
fn hit(ax: &Axis, w: &Warp, sounds: &[i64], wave: Rect, pos: Pos2) -> Option<Hit> {
    if pos.y > wave.center().y {
        return None;
    }
    let near = |all: &mut dyn Iterator<Item = i64>| {
        let away = |f: &i64| (ax.x_of_frame(*f as f64) - pos.x).abs();
        all.min_by(|a, b| away(a).total_cmp(&away(b))).filter(|f| away(f) <= GRAB)
    };
    near(&mut w.map.markers().iter().map(|m| m.frame))
        .map(Hit::Marker)
        .or_else(|| near(&mut sounds.iter().copied()).map(Hit::Transient))
}

fn wave_input(nova: &mut Nova, ui: &mut Ui, resp: &egui::Response, wave: Rect, c: &Placement) {
    let Some(w) = c.clip.warp.clone() else { return };
    let found = sounds(nova, c);
    let mods = ui.input(|i| i.modifiers);
    let origin = ui.input(|i| i.pointer.press_origin());
    let snap = crate::clip_envelope::snap(nova, c.id);
    if resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let ax = Axis::new(&nova.clip_view, c, wave);
        nova.clip_view.spot = match hit(&ax, &w, &found, wave, pos) {
            Some(Hit::Marker(f) | Hit::Transient(f)) => f,
            None => ax.frame_at(pos.x).round() as i64,
        };
    }
    resp.context_menu(|ui| menu(nova, ui, c, &w));

    let ax = Axis::new(&nova.clip_view, c, wave);
    let under = |pos: Pos2| hit(&ax, &w, &found, wave, pos);
    let moving = matches!(nova.clip_view.drag, Some(Drag::Markers { .. } | Drag::Transient { .. }));
    if moving || resp.hover_pos().is_some_and(|p| under(p).is_some()) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let Some(pos) = resp.interact_pointer_pos() else { return };
    let ids = targets(nova, c);
    if resp.double_clicked() {
        let map = match under(pos) {
            Some(Hit::Marker(f)) => w.map.without(&[f]),
            Some(Hit::Transient(f)) => Some(add_markers(&w.map, &[f], mods.command, &found)),
            None if pos.y <= wave.center().y => {
                Some(add_markers(&w.map, &[ax.frame_at(pos.x).round() as i64], mods.command, &found))
            }
            None => None,
        };
        nova.clip_view.picks.clear();
        if let Some(map) = map {
            set_map(nova, &ids, &map);
        }
    } else if resp.clicked() {
        match (under(pos), mods.command) {
            (Some(Hit::Marker(f)), true) => {
                let picks = &mut nova.clip_view.picks;
                if picks.contains(&f) { picks.retain(|x| *x != f) } else { picks.push(f) }
            }
            (Some(Hit::Marker(f)), false) => nova.clip_view.picks = vec![f],
            _ => {
                let t = snap.snap(ax.t_at(pos.x), mods.alt);
                (nova.clip_view.cursor, nova.clip_view.range) = (t, None);
                nova.clip_view.picks.clear();
            }
        }
    }
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(from) = origin
    {
        let grab = ax.t_at(from.x);
        let drag = match under(from) {
            Some(Hit::Transient(f)) if mods.shift => {
                nova.history.begin_gesture(s::UNDO_TRANSIENTS);
                Drag::Transient { from: f, base: Box::new(nova.project().clone()) }
            }
            Some(Hit::Marker(f) | Hit::Transient(f)) => {
                nova.history.begin_gesture(s::UNDO_WARP_MARKERS);
                let new = !w.map.markers().iter().any(|m| m.frame == f);
                let base = if new { add_markers(&w.map, &[f], mods.command, &found) } else { w.map.clone() };
                if new || !nova.clip_view.picks.contains(&f) {
                    nova.clip_view.picks = vec![f];
                }
                let frames = nova.clip_view.picks.clone();
                Drag::Markers { base, frames, held: f, grab, slide: mods.shift }
            }
            None => {
                nova.clip_view.picks.clear();
                Drag::Select { from: snap.snap(grab, mods.alt) }
            }
        };
        nova.clip_view.drag = Some(drag);
    }
    if resp.dragged() {
        drag_wave(nova, &ids, c, wave, pos, mods);
    }
    if resp.drag_stopped() {
        nova.history.end_gesture();
        nova.clip_view.drag = None;
    }
}

fn drag_wave(nova: &mut Nova, ids: &[PlacementId], c: &Placement, wave: Rect, pos: Pos2, mods: Modifiers) {
    let snap = crate::clip_envelope::snap(nova, c.id);
    let t = nova.clip_view.unit_of(wave, pos.x).round() as i64;
    let t = Ticks(t);
    match nova.clip_view.drag.clone() {
        Some(Drag::Markers { base, frames, held, grab, slide }) => {
            let Some(at) = base.markers().iter().find(|m| m.frame == held).map(|m| m.at) else { return };
            if slide {
                // The sound follows the pointer, the marker stays.
                let by = (held as f64 - base.frame_at(at + (t - grab))).round() as i64;
                let map = base.slid(&frames, by);
                let i = base.markers().iter().position(|m| m.frame == held).unwrap_or(0);
                let by = map.markers()[i].frame - held;
                nova.clip_view.picks = frames.iter().map(|f| f + by).collect();
                set_map(nova, ids, &map);
            } else {
                let to = snap.snap(at + (t - grab), mods.alt);
                set_map(nova, ids, &base.moved(&frames, to - at));
            }
        }
        Some(Drag::Transient { from, base }) => {
            let Some(w) = &c.clip.warp else { return };
            let to = w.map.frame_at(t).round() as i64;
            let ids = ids.to_vec();
            nova.history.edit(s::UNDO_TRANSIENTS, |p| *p = *base);
            change_transients(nova, &ids, |t, found| {
                t.remove(from, found);
                t.add(to, found);
            });
        }
        Some(Drag::Select { from }) => {
            let r = TickRange::new(from, snap.snap(t, mods.alt));
            nova.clip_view.cursor = r.start;
            nova.clip_view.range = Some(r).filter(|r| !r.is_empty());
        }
        _ => {}
    }
}

/// Bars that a stretch of this many seconds lasts, at the tempo nearest to the song's.
fn bars_for(seconds: f64, song: nova_engine::auto_warp::Song) -> Option<u32> {
    let bpm = |n: u32| f64::from(n) * song.bar * 60.0 / seconds;
    let far = |n: u32| (bpm(n) / song.bpm).log2().abs();
    [1, 2, 4, 8, 16, 32].into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b))).filter(|n| far(*n) < 1.5)
}

fn menu(nova: &mut Nova, ui: &mut Ui, c: &Placement, w: &Warp) {
    let p = nova.project();
    let Some(asset) = c.clip.audio().and_then(|(a, _)| p.assets.get(&a)).cloned() else { return };
    let song = commands::song_at(p, c.start);
    let found = sounds(nova, c);
    let ids = targets(nova, c);
    let spot = nova.clip_view.spot;
    let on_marker = w.map.markers().iter().any(|m| m.frame == spot);
    let item = |ui: &mut Ui, on: bool, text: &str| {
        let hit = ui.add_enabled(on, egui::Button::new(text)).clicked();
        if hit {
            ui.close();
        }
        hit
    };
    if on_marker {
        if item(ui, w.map.markers().len() > 2, s::DELETE_WARP_MARKER)
            && let Some(map) = w.map.without(&[spot])
        {
            set_map(nova, &ids, &map);
        }
    } else if item(ui, true, s::INSERT_WARP_MARKER) {
        set_map(nova, &ids, &add_markers(&w.map, &[spot], false, &found));
    }
    if found.contains(&spot) {
        if item(ui, true, s::DELETE_TRANSIENT) {
            change_transients(nova, &ids, |t, found| t.remove(spot, found));
        }
    } else if item(ui, true, s::INSERT_TRANSIENT) {
        change_transients(nova, &ids, |t, found| t.add(spot, found));
    }
    if item(ui, !w.transients.is_empty(), s::RESET_TRANSIENTS) {
        change_transients(nova, &ids, |t, _| *t = Default::default());
    }
    ui.separator();
    if item(ui, true, s::SET_ZERO_HERE) {
        nova.history.edit(s::UNDO_WARP_MARKERS, |p| ids.iter().for_each(|id| edit::set_zero(p, *id, spot as f64)));
        nova.clip_view.shown = None;
    }
    let ways = [
        (s::WARP_FROM_HERE.to_owned(), From::Sound),
        (s::warp_from_here_at(song.bpm), From::NearSong),
        (s::WARP_FROM_HERE_STRAIGHT.to_owned(), From::Straight),
        (s::warp_bpm_from_here(song.bpm), From::SongTempo),
    ];
    let sounds = c.clip.audio().and_then(|(a, _)| nova.media.analysis(a)).cloned();
    for (text, way) in ways {
        if item(ui, sounds.is_some(), &text)
            && let Some(sounds) = &sounds
        {
            match (File { asset: &asset, sounds }).from_here(&w.map, spot as f64, song, way) {
                Some(map) => set_map(nova, &ids, &map),
                None => nova.view.message = s::NO_BEATS.to_owned(),
            }
        }
    }
    let part = nova.clip_view.range.map(|r| (w.map.frame_at(r.start), w.map.frame_at(r.end())));
    let (a, b) = part.unwrap_or((0.0, asset.frames as f64));
    let ends = (a.round().max(0.0) as i64, (b.round() as i64).min(asset.frames));
    if let Some(bars) = bars_for((ends.1 - ends.0) as f64 / f64::from(asset.rate), song)
        && item(ui, true, &s::warp_as_loop(part.is_some(), bars))
    {
        let len = Ticks::from_quarters(f64::from(bars) * song.bar);
        nova.history.edit(s::UNDO_WARP_MARKERS, |p| ids.iter().for_each(|id| edit::loop_frames(p, *id, ends, len)));
        nova.clip_view.shown = None;
        nova.clip_view.range = None;
    }
    ui.separator();
    if item(ui, !found.is_empty(), s::QUANTIZE) {
        run(nova, Action::Quantize);
    }
    for (text, kind) in [(s::CROP_SAMPLE, SampleEdit::Crop), (s::REVERSE, SampleEdit::Reverse)] {
        if item(ui, true, text) {
            crate::clip_view::report(nova, |n| commands::edit_samples(n, &[c.id], kind));
        }
    }
}

/// Lines of the ruler with their labels: minutes and seconds of the file, or bars and beats of
/// a warped clip.
fn ruler_lines(p: &Project, c: &Placement, ax: &Axis, rate: f64, file_frames: f64) -> Vec<(f32, String)> {
    let min_px = 20.0 * f64::from(theme::GRID);
    let (first, last) = (ax.frame_at(ax.r.left()).max(0.0), ax.frame_at(ax.r.right()).min(file_frames));
    let mut out = Vec::new();
    if let Some(map) = ax.map {
        let meter = clip_meter(p, c);
        let sig = meter.signature_at(Ticks::ZERO);
        let bar = sig.bar_len();
        let step = [Ticks::beat(16), Ticks::beat(sig.denominator), bar]
            .into_iter()
            .chain((1..12).map(|k| Ticks(bar.0 << k)))
            .find(|t| t.0 as f64 / ax.per_px >= min_px)
            .unwrap_or(Ticks(bar.0 << 12));
        let end = map.time_at(last);
        let mut t = Ticks(map.time_at(first).0.div_euclid(step.0) * step.0);
        while t <= end {
            let bb = meter.to_bar_beat(t);
            let label = match step {
                x if x >= bar => bb.bar.to_string(),
                x if x == Ticks::beat(16) => bb.to_string(),
                _ => format!("{}.{}", bb.bar, bb.beat),
            };
            out.push((ax.x_of(t), label));
            t = t + step;
        }
        return out;
    }
    let px_per_sec = rate / ax.per_px;
    let step = [0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0, 30.0, 60.0, 300.0]
        .into_iter()
        .find(|x| x * px_per_sec >= min_px)
        .unwrap_or(600.0);
    let mut k = (first / rate / step).ceil();
    while k * step <= last / rate {
        let sec = k * step;
        let m = (sec / 60.0).floor();
        let rest = sec - m * 60.0;
        let label = match step {
            x if x >= 1.0 => format!("{m}:{rest:02.0}"),
            x if x >= 0.001 => format!("{m}:{rest:06.3}"),
            _ => format!("{m}:{rest:07.4}"),
        };
        out.push((ax.x_of_frame(sec * rate), label));
        k += 1.0;
    }
    out
}

/// Units at both ends of the file, and how many there are in a frame.
fn extent(c: &Placement, file_frames: f64) -> (f64, f64, f64) {
    let map = c.clip.warp.as_ref().map(|w| &w.map);
    let (a, b) = (Axis::unit(map, 0.0), Axis::unit(map, file_frames));
    (a, b, (b - a) / file_frames.max(1.0))
}

/// Ruler: vertical drag zooms, horizontal drag scrolls, a click plays from there.
fn ruler_input(nova: &mut Nova, ui: &mut Ui, r: Rect, c: &Placement, file_frames: f64) {
    let resp = ui.interact(r, ui.scope_id().with("clip-ruler"), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    let Some(pos) = resp.interact_pointer_pos() else { return };
    let v = &mut nova.clip_view;
    if resp.drag_started() {
        v.drag = Some(Drag::Ruler { grab_y: pos.y, zoom0: v.units_per_px(), anchor: v.unit_of(r, pos.x) });
    }
    if resp.dragged()
        && let Some(Drag::Ruler { grab_y, zoom0, anchor }) = v.drag
    {
        v.zoom_from(zoom0, r, pos.x, 1.01f64.powf(f64::from(pos.y - grab_y)), extent(c, file_frames));
        v.hold(r, pos.x, anchor);
    }
    if resp.drag_stopped() {
        v.drag = None;
    }
    if resp.clicked() {
        let ax = Axis::new(&nova.clip_view, c, r);
        let at = match &c.clip.warp {
            Some(w) => song_time(c, w, ax.t_at(pos.x)),
            None => Some(edit::tick_of_frame(nova.project(), c, ax.frame_at(pos.x))),
        };
        if let Some(t) = at.filter(|t| *t >= c.start && *t < c.end()) {
            nova.audio.send(nova_engine::realtime::Command::Play(t));
        }
    }
}

/// Wheel and pinch scroll and zoom.
fn wheel(nova: &mut Nova, ui: &Ui, resp: &egui::Response, c: &Placement, file_frames: f64) {
    let ext = extent(c, file_frames);
    let v = &mut nova.clip_view;
    if resp.hovered() {
        let (scroll, zoom, pos) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
        if zoom != 1.0
            && let Some(pos) = pos
        {
            v.zoom_from(v.units_per_px(), resp.rect, pos.x, f64::from(zoom), ext);
        } else {
            v.scroll_by(if scroll.x != 0.0 { scroll.x } else { scroll.y });
        }
    }
    v.keep_in(resp.rect, (ext.0, ext.1));
}

/// Moves an end of the clip to a place on the screen.
fn drag_edge(nova: &mut Nova, r: Rect, c: &Placement, edge: Edge, x: f32, free: bool) {
    let ax = Axis::new(&nova.clip_view, c, r);
    let Some(w) = &c.clip.warp else {
        let to = ax.frame_at(x).round() as i64;
        nova.history.edit(s::UNDO_CLIP_REGION, |p| edit::set_source_edge(p, c.id, edge, to));
        return;
    };
    let t = crate::clip_envelope::snap(nova, c.id).snap(ax.t_at(x), free);
    if w.looped {
        let t = t.min(w.brace.end() - Ticks(1));
        nova.history.edit(s::UNDO_CLIP_REGION, |p| edit::set_loop_start(p, c.id, t));
    } else {
        let (to, least) = (c.start + (t - w.start), Ticks::beat(64).min(c.len));
        nova.history.edit(s::UNDO_CLIP_REGION, |p| edit::resize(p, c.id, edge, to, least));
    }
}

/// The end of the clip within reach of `x`.
fn edge_at(p: &Project, c: &Placement, ax: &Axis, x: f32) -> Option<Edge> {
    let looped = c.clip.warp.as_ref().filter(|w| w.looped);
    let region = edit::source_region(p, c);
    let x0 = looped.map_or(ax.x_of_frame(region.0 as f64), |w| ax.x_of(w.start));
    let x1 = if looped.is_some() { f32::INFINITY } else { ax.x_of_frame(region.1 as f64) };
    // On a clip narrower than the grab zones, the side of the pointer decides.
    let (d0, d1) = ((x - x0).abs(), (x - x1).abs());
    if d0.min(d1) > GRAB {
        None
    } else if d0 < d1 || (d0 == d1 && x < x0) {
        Some(Edge::Start)
    } else {
        Some(Edge::End)
    }
}

/// The ends of an unwarped clip can be dragged from anywhere on the waveform.
fn edge_input(nova: &mut Nova, ui: &Ui, resp: &egui::Response, r: Rect, p: &Project, c: &Placement) {
    let ax = Axis::new(&nova.clip_view, c, r);
    let held = matches!(nova.clip_view.drag, Some(Drag::Edge(..)));
    if held || resp.hover_pos().is_some_and(|pos| edge_at(p, c, &ax, pos.x).is_some()) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let origin = ui.input(|i| i.pointer.press_origin());
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(edge) = origin.and_then(|o| edge_at(p, c, &ax, o.x))
    {
        nova.history.begin_gesture(s::UNDO_CLIP_REGION);
        nova.clip_view.drag = Some(Drag::Edge(c.id, edge));
    }
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some(Drag::Edge(id, edge)) = nova.clip_view.drag
        && id == c.id
    {
        drag_edge(nova, r, c, edge, pos.x, ui.input(|i| i.modifiers.alt));
    }
    if resp.drag_stopped() {
        nova.history.end_gesture();
        nova.clip_view.drag = None;
    }
}

/// Under the ruler: start and end, and the loop of a warped clip.
fn strip_input(nova: &mut Nova, ui: &mut Ui, r: Rect, p: &Project, c: &Placement) {
    let resp = ui.interact(r, ui.scope_id().with("clip-strip"), Sense::click_and_drag());
    let ax = Axis::new(&nova.clip_view, c, r);
    let looped = c.clip.warp.as_ref().filter(|w| w.looped);
    let part = |pos: Pos2| -> Option<Option<Edge>> {
        let b = looped?.brace;
        let (x0, x1) = (ax.x_of(b.start), ax.x_of(b.end()));
        // The flag of the start has the lower part.
        if pos.y > r.bottom() - FLAG && edge_at(p, c, &ax, pos.x).is_some() {
            return None;
        }
        if (pos.x - x0).abs() <= GRAB {
            Some(Some(Edge::Start))
        } else if (pos.x - x1).abs() <= GRAB {
            Some(Some(Edge::End))
        } else {
            (pos.x > x0 && pos.x < x1).then_some(None)
        }
    };
    let origin = ui.input(|i| i.pointer.press_origin());
    match resp.hover_pos().and_then(part) {
        Some(None) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
        Some(Some(_)) => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
        None => {}
    }
    let held = matches!(nova.clip_view.drag, Some(Drag::Brace { .. }));
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let (Some(o), Some(w)) = (origin, looped)
        && let Some(part) = part(o)
    {
        nova.history.begin_gesture(s::UNDO_CLIP_LOOP);
        nova.clip_view.drag = Some(Drag::Brace { part, grab: ax.t_at(o.x), first: w.brace });
    } else if !held {
        edge_input(nova, ui, &resp, r, p, c);
        return;
    }
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some(Drag::Brace { part, grab, first }) = nova.clip_view.drag.clone()
    {
        let t = Axis::new(&nova.clip_view, c, r).t_at(pos.x);
        let edge = if part == Some(Edge::End) { first.end() } else { first.start };
        let snap = crate::clip_envelope::snap(nova, c.id);
        let d = snap.snap(edge + (t - grab), ui.input(|i| i.modifiers.alt)) - edge;
        let brace = match part {
            None => TickRange { start: first.start + d, len: first.len },
            Some(Edge::Start) => TickRange::new((first.start + d).min(first.end() - Ticks::beat(32)), first.end()),
            Some(Edge::End) => TickRange { start: first.start, len: (first.len + d).max(Ticks::beat(32)) },
        };
        nova.history.edit(s::UNDO_CLIP_LOOP, |p| edit::set_brace(p, c.id, brace));
    }
    if resp.drag_stopped() {
        nova.history.end_gesture();
        nova.clip_view.drag = None;
    }
}
