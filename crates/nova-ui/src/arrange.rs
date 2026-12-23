//! The Arrangement View (`docs/spec/03-arrangement.md`): ruler, lanes with clips, track
//! headers on the right. Every edit goes through the history; zoom and scroll do not.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use nova_core::arrangement::{Placement, PlacementId, Track, TrackId, TrackKind};
use nova_core::automation::ParamId;
use nova_core::comp;
use nova_core::edit::{self, Clipboard, Edge};
use nova_core::links;
use nova_core::project::{Project, TickRange};
use nova_core::time::{PPQ, Ticks};

use crate::app::Nova;
use crate::automation_lane as envelopes;
use crate::grid::{Grid, magnets};
use crate::keymap::Action;
use crate::nav;
use crate::strings as s;
use crate::theme::{self, Theme};

pub const HEADER_WIDTH: f32 = 58.0 * theme::GRID;
/// Shift of a header per group around it.
const INDENT: f32 = 2.0 * theme::GRID;
const HEADER_METER: f32 = 2.0 * theme::GRID;
pub const RULER_HEIGHT: f32 = 7.0 * theme::GRID;
const BRACE_HEIGHT: f32 = 1.5 * theme::GRID;
pub const SCRUB_HEIGHT: f32 = 4.0 * theme::GRID;
pub const TIME_RULER_HEIGHT: f32 = 5.0 * theme::GRID;
pub const TITLE_HEIGHT: f32 = 4.0 * theme::GRID;
pub const FOLDED_HEIGHT: f32 = 6.0 * theme::GRID;
const TAKE_HEIGHT: f32 = 10.0 * theme::GRID;
pub const DEFAULT_TRACK_HEIGHT: f32 = 18.0 * theme::GRID;
pub const MIN_UNFOLDED_HEIGHT: f32 = 10.0 * theme::GRID;
pub const MAX_TRACK_HEIGHT: f32 = 100.0 * theme::GRID;
/// Fade handles appear when the waveform band is at least this tall.
pub const FADE_HANDLE_MIN_HEIGHT: f32 = 10.0 * theme::GRID;
const EDGE_GRAB: f32 = 1.5 * theme::GRID;
const HANDLE: f32 = 2.0 * theme::GRID;
const MAGNET_PX: f32 = 2.0 * theme::GRID;
pub const MIN_PX_PER_QUARTER: f32 = 0.05;
pub const MAX_PX_PER_QUARTER: f32 = 4000.0;

/// Whatever is selected: always a time range on a set of lanes (`docs/spec/03-arrangement.md`,
/// « Modèle de sélection »). Clicking a clip's title selects the clip and its range.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Selection {
    #[default]
    None,
    Clips(Vec<PlacementId>),
    Range {
        range: TickRange,
        tracks: Vec<TrackId>,
    },
    Tracks(Vec<TrackId>),
    /// Take lanes, by their headers.
    Takes(Vec<TrackId>),
    /// Time on envelopes alone.
    Envelope {
        range: TickRange,
        lanes: Vec<(TrackId, ParamId)>,
    },
}

impl Selection {
    /// Time range and lanes covered: tracks for their main lane, or take lanes.
    pub fn span(&self, p: &Project) -> Option<(TickRange, Vec<TrackId>)> {
        match self {
            Selection::None => None,
            Selection::Range { range, tracks } => Some((*range, tracks.clone())),
            Selection::Envelope { range, lanes } => {
                let mut tracks: Vec<TrackId> = lanes.iter().map(|l| l.0).collect();
                tracks.dedup();
                Some((*range, tracks))
            }
            Selection::Clips(ids) => {
                let found: Vec<(TrackId, &Placement)> = ids.iter().filter_map(|id| edit::find(p, *id)).collect();
                let a = found.iter().map(|(_, c)| c.start).min()?;
                let b = found.iter().map(|(_, c)| c.end()).max()?;
                let mut tracks: Vec<TrackId> = found.iter().map(|(t, _)| *t).collect();
                tracks.dedup();
                Some((TickRange::new(a, b), tracks))
            }
            Selection::Tracks(t) | Selection::Takes(t) => {
                let end = p.content_end();
                Some((TickRange { start: Ticks::ZERO, len: end }, t.clone()))
            }
        }
    }

    /// Lanes covered.
    pub fn lanes(&self, p: &Project) -> Vec<TrackId> {
        self.span(p).map(|(_, t)| t).unwrap_or_default()
    }

    /// Tracks covered, by any of their lanes.
    pub fn tracks(&self, p: &Project) -> Vec<TrackId> {
        let mut out = self.lanes(p);
        for t in &mut out {
            *t = p.lane(*t).map_or(*t, |(t, _)| t.id);
        }
        let mut seen = HashSet::new();
        out.retain(|t| seen.insert(*t));
        out
    }

    pub fn has_clip(&self, id: PlacementId) -> bool {
        matches!(self, Selection::Clips(v) if v.contains(&id))
    }
}

#[derive(Debug, Clone)]
enum Drag {
    /// Moving or copying clips by their title bar. `base` is the document before the drag.
    Move {
        ids: Vec<PlacementId>,
        base: Arc<Project>,
        grab_t: Ticks,
        grab_lane: TrackId,
        anchor: Ticks,
        copy: bool,
    },
    Resize {
        id: PlacementId,
        edge: Edge,
        base: Arc<Project>,
        /// `Shift` on a warped clip: its audio follows the edge.
        stretch: bool,
    },
    Fade {
        id: PlacementId,
        fade_in: bool,
        base: Arc<Project>,
        curve: bool,
        grab_y: f32,
        curve0: f32,
    },
    Slide {
        id: PlacementId,
        base: Arc<Project>,
        grab_x: f32,
    },
    Select {
        anchor_t: Ticks,
        anchor_lane: TrackId,
    },
    Ruler {
        grab: Pos2,
        scroll0: f64,
        ppq0: f32,
        anchor_q: f64,
    },
    LoopBrace {
        part: BracePart,
        grab_t: Ticks,
        base: TickRange,
    },
    /// `Ctrl+Alt+drag`: moves the view.
    Pan,
    /// Track headers moved to another place in the list.
    Header(TrackId),
    /// A take lane moved among those of its track.
    Take(TrackId),
    /// The edge of a part of a take, `end` or start, that the main lane plays.
    Split {
        track: TrackId,
        lane: TrackId,
        at: Ticks,
        end: bool,
        base: Arc<Project>,
    },
    /// Draw Mode on a take lane: what is painted goes to the main lane.
    Comp {
        lane: TrackId,
        from: Ticks,
        base: Arc<Project>,
    },
    TrackHeight {
        track: TrackId,
        h0: f32,
        grab_y: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BracePart {
    Start,
    End,
    Body,
}

/// View state of the arrangement: not part of the document, not undoable.
#[derive(Debug, Clone)]
pub struct ArrangeState {
    pub px_per_quarter: f32,
    /// Left edge, in quarters.
    pub scroll: f64,
    pub scroll_y: f32,
    pub heights: HashMap<TrackId, f32>,
    pub folded: HashSet<TrackId>,
    /// Groups that hide their tracks.
    pub closed: HashSet<TrackId>,
    /// Tracks that show their take lanes.
    pub takes: HashSet<TrackId>,
    /// Automation Mode hides them.
    takes_hidden: bool,
    pub selection: Selection,
    pub grid: Grid,
    pub clipboard: Option<Clipboard>,
    /// Whole tracks, when they were copied last.
    pub copied_tracks: Vec<Track>,
    /// Waveform display gain; does not change the sound.
    pub wave_zoom: f32,
    pub renaming: Option<(TrackId, String)>,
    /// Selected locator, signature change or loop brace.
    pub mark: crate::nav::Mark,
    pub mark_text: Option<(crate::nav::MarkText, String)>,
    pub follow: crate::nav::Follow,
    /// The scrub area is held down.
    pub scrubbing: bool,
    zoom_back: Vec<(f32, f64)>,
    drag: Option<Drag>,
    /// Lanes area of the last frame, for keyboard commands that need the visible width.
    lanes_rect: Rect,
    /// Peaks as uploaded to the GPU, rebuilt when the media change.
    gpu_upload: Option<Arc<crate::wave_gpu::Upload>>,
    /// Where the headers and strips of the tracks were drawn, in the last frame and in this
    /// one: a device can be dropped on them.
    areas: [Vec<(TrackId, Rect)>; 2],
    /// Height of the automation lanes under each track that has some.
    under: HashMap<TrackId, f32>,
}

impl ArrangeState {
    pub fn is_moving_clips(&self) -> bool {
        matches!(self.drag, Some(Drag::Move { .. }))
    }
}

impl Default for ArrangeState {
    fn default() -> Self {
        ArrangeState {
            px_per_quarter: 24.0,
            scroll: 0.0,
            scroll_y: 0.0,
            heights: HashMap::new(),
            folded: HashSet::new(),
            closed: HashSet::new(),
            takes: HashSet::new(),
            takes_hidden: false,
            selection: Selection::None,
            grid: Grid::default(),
            clipboard: None,
            copied_tracks: Vec::new(),
            wave_zoom: 1.0,
            gpu_upload: None,
            areas: Default::default(),
            under: HashMap::new(),
            renaming: None,
            mark: Default::default(),
            mark_text: None,
            follow: Default::default(),
            scrubbing: false,
            zoom_back: Vec::new(),
            drag: None,
            lanes_rect: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0)),
        }
    }
}

/// The time-to-x mapping of the view, copied out so closures do not borrow the state.
#[derive(Debug, Clone, Copy)]
pub struct Xform {
    pub px_per_quarter: f32,
    pub scroll: f64,
}

impl Xform {
    fn x_of(&self, rect: Rect, t: Ticks) -> f32 {
        rect.left() + ((t.0 as f64 / PPQ as f64 - self.scroll) * self.px_per_quarter as f64) as f32
    }
}

impl ArrangeState {
    pub fn xform(&self) -> Xform {
        Xform { px_per_quarter: self.px_per_quarter, scroll: self.scroll }
    }

    pub fn track_height(&self, id: TrackId) -> f32 {
        if self.folded.contains(&id) { FOLDED_HEIGHT } else { *self.heights.get(&id).unwrap_or(&DEFAULT_TRACK_HEIGHT) }
    }

    pub(crate) fn shows_takes(&self, id: TrackId) -> bool {
        !self.takes_hidden && self.takes.contains(&id)
    }

    pub(crate) fn take_height(&self, id: TrackId) -> f32 {
        *self.heights.get(&id).unwrap_or(&TAKE_HEIGHT)
    }

    /// Lanes from top to bottom, those of closed groups too.
    pub(crate) fn lane_order(&self, p: &Project) -> Vec<TrackId> {
        let of = |t: &Arc<Track>| {
            let takes = if self.shows_takes(t.id) { &t.lanes[..] } else { &[] };
            std::iter::once(t.id).chain(takes.iter().map(|l| l.id)).collect::<Vec<_>>()
        };
        p.tracks.iter().flat_map(of).collect()
    }

    /// Returns and Main start low, at the bottom of the view.
    pub fn pinned_height(&self, id: TrackId) -> f32 {
        *self.heights.get(&id).unwrap_or(&FOLDED_HEIGHT)
    }

    /// Height of a track with the lanes under it.
    fn block(&self, id: TrackId, h: f32) -> f32 {
        h + self.under.get(&id).unwrap_or(&0.0)
    }

    /// Unfolds a track for its envelope to be seen.
    pub fn make_room(&mut self, p: &Project, id: TrackId) {
        self.folded.remove(&id);
        if p.returns.iter().chain([&p.main]).any(|t| t.id == id) {
            self.heights.entry(id).or_insert(DEFAULT_TRACK_HEIGHT);
        }
    }

    /// In a closed group.
    pub fn is_hidden(&self, p: &Project, t: &Track) -> bool {
        let mut parent = t.parent;
        while let Some(g) = parent {
            if self.closed.contains(&g) {
                return true;
            }
            parent = p.track(g).and_then(|t| t.parent);
        }
        false
    }

    pub fn x_of(&self, rect: Rect, t: Ticks) -> f32 {
        rect.left() + ((t.0 as f64 / PPQ as f64 - self.scroll) * self.px_per_quarter as f64) as f32
    }

    pub(crate) fn t_of(&self, rect: Rect, x: f32) -> Ticks {
        Ticks(((self.scroll + (x - rect.left()) as f64 / self.px_per_quarter as f64) * PPQ as f64).round() as i64)
    }

    /// Zooms keeping the position under `x` in place.
    pub fn zoom_at(&mut self, rect: Rect, x: f32, factor: f32) {
        let q = self.scroll + (x - rect.left()) as f64 / self.px_per_quarter as f64;
        self.px_per_quarter = (self.px_per_quarter * factor).clamp(MIN_PX_PER_QUARTER, MAX_PX_PER_QUARTER);
        self.scroll = (q - (x - rect.left()) as f64 / self.px_per_quarter as f64).max(0.0);
    }

    /// Shows `range` across the lanes, remembering the current zoom for `X`.
    pub fn zoom_to(&mut self, range: TickRange) {
        if range.is_empty() {
            return;
        }
        self.zoom_back.push((self.px_per_quarter, self.scroll));
        let w = self.lanes_rect.width().max(100.0);
        let q = range.len.as_quarters().max(1e-3);
        self.px_per_quarter =
            ((w * 0.95) as f64 / q).clamp(MIN_PX_PER_QUARTER as f64, MAX_PX_PER_QUARTER as f64) as f32;
        self.scroll = (range.start.as_quarters() - (w * 0.025 / self.px_per_quarter) as f64).max(0.0);
    }

    pub fn zoom_back(&mut self) {
        if let Some((z, s)) = self.zoom_back.pop() {
            self.px_per_quarter = z;
            self.scroll = s;
        }
    }

    /// Snaps to the grid and, closer than a few points, to clip edges and signature changes.
    /// `free` (Alt/Cmd held) inverts the grid's snap setting.
    pub(crate) fn snap(&self, p: &Project, t: Ticks, free: bool, magnet: &[Ticks]) -> Ticks {
        let on = self.grid.snap != free;
        if !on {
            return t.max(Ticks::ZERO);
        }
        let tol = Ticks((MAGNET_PX as f64 / self.px_per_quarter as f64 * PPQ as f64) as i64);
        let near = magnet.iter().copied().filter(|m| (m.0 - t.0).abs() <= tol.0).min_by_key(|m| (m.0 - t.0).abs());
        let g = self.grid.snap(&p.meter, self.px_per_quarter, t);
        match near {
            Some(m) if (m.0 - t.0).abs() < (g.0 - t.0).abs() => m,
            _ => g,
        }
    }
}

/// A row of the lanes area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Row {
    /// Place of the track in the list.
    pub track: usize,
    /// The track itself, or one of its take lanes.
    pub lane: TrackId,
    /// Which take lane.
    pub take: Option<usize>,
    pub top: f32,
    pub h: f32,
}

fn rows(st: &ArrangeState, p: &Project, top: f32) -> Vec<Row> {
    let mut y = top - st.scroll_y;
    let mut out = Vec::new();
    for (track, t) in p.tracks.iter().enumerate().filter(|(_, t)| !st.is_hidden(p, t)) {
        let h = st.track_height(t.id);
        out.push(Row { track, lane: t.id, take: None, top: y, h });
        y += st.block(t.id, h);
        for (i, l) in t.lanes.iter().enumerate().filter(|_| st.shows_takes(t.id)) {
            let h = st.take_height(l.id);
            out.push(Row { track, lane: l.id, take: Some(i), top: y, h });
            y += h;
        }
    }
    out
}

fn row_at(rows: &[Row], y: f32) -> Option<Row> {
    // Envelopes under a track are part of it.
    let k = rows.iter().rposition(|r| y >= r.top)?;
    (k + 1 < rows.len() || y < rows[k].top + rows[k].h).then(|| rows[k])
}

/// Nearest row for a y position, clamped to the list.
fn row_near(rows: &[Row], y: f32) -> TrackId {
    let near = match rows.first() {
        Some(f) if y < f.top => Some(f),
        _ => rows.last(),
    };
    row_at(rows, y).or(near.copied()).map_or(TrackId(0), |r| r.lane)
}

/// Marks the colour of a clip that the main lane does not play.
const UNUSED: u8 = 0x80;

pub fn clip_colors(th: &Theme, color: u8, active: bool, selected: bool) -> (Color32, Color32, Color32) {
    let base = match color & UNUSED {
        _ if !active => th.text3,
        0 => theme::track_color(color),
        _ => theme::mix(theme::track_color(color & !UNUSED), th.text3, 0.8),
    };
    // What is off steps back.
    let base = if active { base } else { theme::mix(base, th.lane, 0.45) };
    let body = if selected { theme::mix(base, Color32::WHITE, 0.6) } else { theme::mix(base, theme::INK, 0.1) };
    (base, body, theme::mix(base, theme::INK, th.wave))
}

/// Draws the whole view in `rect`.
pub fn show(nova: &mut Nova, ui: &mut Ui, rect: Rect) {
    let th = Theme::current(ui.ctx());
    let lanes_left = rect.left();
    let lanes_right = rect.right() - HEADER_WIDTH;
    let strip = |top: f32, h: f32| Rect::from_min_max(pos2(lanes_left, top), pos2(lanes_right, top + h));
    let overview = strip(rect.top(), nav::OVERVIEW_HEIGHT);
    let ruler = strip(overview.bottom(), RULER_HEIGHT);
    let sig_h = if nav::has_signature_row(nova.project()) { nav::SIGNATURE_HEIGHT } else { 0.0 };
    let signatures = strip(ruler.bottom(), sig_h);
    let scrub = strip(signatures.bottom(), SCRUB_HEIGHT);
    let time_ruler =
        Rect::from_min_max(pos2(lanes_left, rect.bottom() - TIME_RULER_HEIGHT), pos2(lanes_right, rect.bottom()));
    nova.arrange.takes_hidden = nova.automation.on;
    nova.arrange.under = nova.project().all_tracks().map(|t| (t.id, nova.automation.lanes_height(t.id))).collect();
    // Returns and Main stay at the bottom; the tracks keep at least half of the height.
    let all = nova.project().returns.iter().chain([&nova.project().main]);
    let pinned_h: f32 = all.map(|t| nova.arrange.block(t.id, nova.arrange.pinned_height(t.id))).sum();
    let pinned_h = pinned_h.min((time_ruler.top() - scrub.bottom()).max(0.0) / 2.0);
    let split = time_ruler.top() - pinned_h;
    let lanes = Rect::from_min_max(pos2(lanes_left, scrub.bottom()), pos2(lanes_right, split));
    let headers = Rect::from_min_max(pos2(lanes_right, lanes.top()), pos2(rect.right(), lanes.bottom()));
    let corner = Rect::from_min_max(pos2(lanes_right, rect.top()), pos2(rect.right(), lanes.top()));
    let bottom_corner = Rect::from_min_max(pos2(lanes_right, time_ruler.top()), rect.max);
    nova.arrange.lanes_rect = lanes;
    nav::follow(nova, lanes);
    let pinned = Rect::from_min_max(pos2(lanes_left, split), pos2(rect.right(), time_ruler.top()));
    // A press in the lanes or headers takes the keyboard back from the ruler area.
    if ui.input(|i| {
        i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| lanes.contains(p) || headers.contains(p))
    }) {
        nova.arrange.mark = nav::Mark::None;
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, th.window);
    painter.rect_filled(lanes, 0.0, th.lane);

    // Keep the vertical scroll inside the content.
    let p = nova.project();
    let content_h: f32 = rows(&nova.arrange, p, 0.0).iter().map(|r| nova.arrange.block(r.lane, r.h)).sum();
    let max_scroll = (content_h - lanes.height() + DEFAULT_TRACK_HEIGHT).max(0.0);
    nova.arrange.scroll_y = nova.arrange.scroll_y.clamp(0.0, max_scroll);

    for (r, about) in [
        (lanes, s::INFO_LANES),
        (ruler, s::INFO_RULER),
        (overview, s::INFO_OVERVIEW),
        (scrub, s::INFO_SCRUB),
        (headers, s::INFO_HEADERS),
        (time_ruler, s::INFO_TIME),
    ] {
        crate::info::area(ui, r, about);
    }
    lanes_ui(nova, ui, lanes);
    ruler_ui(nova, ui, ruler);
    nav::overview_ui(nova, ui, overview);
    if sig_h > 0.0 {
        nav::signatures_ui(nova, ui, signatures);
    }
    nav::scrub_ui(nova, ui, scrub);
    nav::corner_ui(nova, ui, corner);
    nav::wave_zoom_ui(nova, ui, bottom_corner);
    time_ruler_ui(nova, ui, time_ruler);
    headers_ui(nova, ui, headers);
    pinned_ui(nova, ui, pinned);
    drop_files(nova, ui, lanes);
}

fn ruler_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.panel);
    let st = &nova.arrange;
    let a = st.t_of(r, r.left());
    let b = st.t_of(r, r.right());
    let meter = &nova.project().meter;
    // Bar numbers: every bar if there is room, else every 2, 4, 8... bars.
    let bar_px = meter.signature_at(a.max(Ticks::ZERO)).bar_len().as_quarters() as f32 * st.px_per_quarter;
    let mut every = 1i64;
    while bar_px * (every as f32) < 10.0 * theme::GRID {
        every *= 2;
    }
    for (t, is_bar) in st.grid.lines(meter, st.px_per_quarter, a.max(Ticks::ZERO), b) {
        let x = st.x_of(r, t);
        let bar = meter.to_bar_beat(t).bar;
        let labelled = is_bar && (bar - 1) % every == 0;
        // Minor ticks stop above the loop brace.
        let base = r.bottom() - BRACE_HEIGHT;
        let h = (r.height() - BRACE_HEIGHT) * if labelled { 0.8 } else { 0.2 };
        p.line_segment(
            [pos2(x, base - h), pos2(x, base)],
            Stroke::new(1.0, if labelled { th.text3 } else { th.hover }),
        );
        if labelled {
            p.text(
                pos2(x + theme::GRID, r.top() + theme::GRID),
                Align2::LEFT_TOP,
                bar.to_string(),
                theme::mono(theme::SIZE_SMALL),
                th.text2,
            );
        }
    }
    // Loop brace.
    let lb = nova.project().loop_brace;
    let (x0, x1) = (st.x_of(r, lb.start), st.x_of(r, lb.end()));
    let brace = Rect::from_min_max(pos2(x0, r.bottom() - BRACE_HEIGHT), pos2(x1, r.bottom()));
    let col = if nova.project().loop_on { th.accent } else { th.hover };
    p.rect_filled(brace.shrink2(vec2(0.0, 1.0)), 2.0, col);
    if nova.arrange.mark == nav::Mark::LoopBrace {
        p.rect_stroke(brace, 1.0, Stroke::new(1.0, th.text), StrokeKind::Inside);
    }

    let resp = ui.interact(r, ui.scope_id().with("ruler"), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    let ptr = resp.interact_pointer_pos().or(resp.hover_pos());
    if resp.drag_started()
        && let Some(pos) = ptr
    {
        let t = nova.arrange.t_of(r, pos.x);
        let edge_tol = Ticks((EDGE_GRAB as f64 / nova.arrange.px_per_quarter as f64 * PPQ as f64) as i64);
        let on_brace = pos.y >= brace.top() - theme::GRID;
        nova.arrange.drag = if on_brace && (t.0 - lb.start.0).abs() <= edge_tol.0 {
            Some(Drag::LoopBrace { part: BracePart::Start, grab_t: t, base: lb })
        } else if on_brace && (t.0 - lb.end().0).abs() <= edge_tol.0 {
            Some(Drag::LoopBrace { part: BracePart::End, grab_t: t, base: lb })
        } else if on_brace && t > lb.start && t < lb.end() {
            Some(Drag::LoopBrace { part: BracePart::Body, grab_t: t, base: lb })
        } else {
            Some(Drag::Ruler {
                grab: pos,
                scroll0: nova.arrange.scroll,
                ppq0: nova.arrange.px_per_quarter,
                anchor_q: nova.arrange.scroll + (pos.x - r.left()) as f64 / nova.arrange.px_per_quarter as f64,
            })
        };
        if matches!(nova.arrange.drag, Some(Drag::LoopBrace { .. })) {
            nova.history.begin_gesture(s::UNDO_LOOP);
        }
    }
    if resp.dragged()
        && let Some(pos) = ptr
    {
        match nova.arrange.drag.clone() {
            Some(Drag::Ruler { grab, scroll0, ppq0, anchor_q }) => {
                // Vertical drag zooms around the grabbed point, horizontal drag scrolls.
                let dy = pos.y - grab.y;
                let ppq = (ppq0 * (1.0 + 0.01f32).powf(dy)).clamp(MIN_PX_PER_QUARTER, MAX_PX_PER_QUARTER);
                let st = &mut nova.arrange;
                st.px_per_quarter = ppq;
                let _ = scroll0;
                st.scroll = (anchor_q - (pos.x - r.left()) as f64 / ppq as f64).max(0.0);
            }
            Some(Drag::LoopBrace { part, grab_t, base }) => {
                let free = ui.input(|i| i.modifiers.alt);
                let t = nova.arrange.t_of(r, pos.x);
                let mags = magnets(nova.project(), &[]);
                let new = match part {
                    BracePart::Start => {
                        let a = nova.arrange.snap(nova.project(), t, free, &mags).min(base.end() - Ticks(1));
                        TickRange::new(a, base.end())
                    }
                    BracePart::End => {
                        let b = nova.arrange.snap(nova.project(), t, free, &mags).max(base.start + Ticks(1));
                        TickRange::new(base.start, b)
                    }
                    BracePart::Body => {
                        let start = nova.arrange.snap(nova.project(), base.start + (t - grab_t), free, &mags);
                        TickRange { start, len: base.len }
                    }
                };
                nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace = new);
            }
            _ => {}
        }
    }
    if resp.drag_stopped() {
        if matches!(nova.arrange.drag, Some(Drag::LoopBrace { .. })) {
            nova.history.end_gesture();
        }
        nova.arrange.drag = None;
    }
    if resp.clicked()
        && let Some(pos) = ptr
        && brace.expand(theme::GRID).contains(pos)
    {
        // Clicking the brace selects everything inside it.
        let tracks = nova.project().tracks.iter().map(|t| t.id).collect();
        nova.arrange.selection = Selection::Range { range: lb, tracks };
        nova.arrange.mark = nav::Mark::LoopBrace;
    }
    if resp.clicked() || resp.drag_started() {
        nova.arrange.follow.paused = true;
    }
    resp.context_menu(|ui| {
        if ui.button(s::ADD_SIGNATURE).clicked() {
            nav::insert_signature(nova);
            ui.close();
        }
    });
    if resp.double_clicked() {
        // Zoom to the selection, or show everything.
        let sel = nova.arrange.selection.span(nova.project()).map(|(r, _)| r).filter(|r| !r.is_empty());
        let all = TickRange { start: Ticks::ZERO, len: nova.project().content_end().max(Ticks::quarters(16)) };
        nova.arrange.zoom_to(sel.unwrap_or(all));
    }
}

fn time_ruler_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.panel);
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, th.line));
    let st = &nova.arrange;
    let tempo = &nova.project().tempo;
    let s0 = tempo.seconds_at(st.t_of(r, r.left()).max(Ticks::ZERO));
    let s1 = tempo.seconds_at(st.t_of(r, r.right()).max(Ticks::ZERO));
    // Current grid step, bottom right.
    let label = nova.arrange.grid.step(nova.arrange.px_per_quarter).label(nova.arrange.grid.triplet);
    let label = if nova.arrange.grid.snap { label } else { format!("{label} ({})", s::SNAP_OFF) };
    let grid = p.text(
        r.right_center() - vec2(theme::GRID * 2.0, 0.0),
        Align2::RIGHT_CENTER,
        label,
        theme::mono(theme::SIZE_SMALL),
        th.text2,
    );
    // Label spacing: the smallest step that keeps labels apart.
    let px_per_sec = r.width() as f64 / (s1 - s0).max(1e-6);
    let step = [0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0, 30.0, 60.0, 300.0, 600.0]
        .into_iter()
        .find(|s| s * px_per_sec >= 20.0 * theme::GRID as f64)
        .unwrap_or(1800.0);
    let mut sec = (s0 / step).ceil() * step;
    while sec <= s1 {
        let x = st.x_of(r, tempo.ticks_at_seconds(sec));
        p.line_segment([pos2(x, r.top()), pos2(x, r.top() + theme::GRID * 1.5)], Stroke::new(1.0, th.hover));
        let m = (sec / 60.0).floor();
        let rest = sec - m * 60.0;
        let label = if step < 1.0 { format!("{m}:{rest:06.3}") } else { format!("{m}:{:02.0}", rest) };
        let text = p.layout_no_wrap(label, theme::mono(theme::SIZE_SMALL), th.text3);
        let at = Align2::LEFT_CENTER.anchor_size(pos2(x + theme::GRID, r.center().y), text.size());
        if at.right() < grid.left() - theme::GRID {
            p.galley(at.min, text, th.text3);
        }
        sec += step;
    }
}

fn lanes_ui(nova: &mut Nova, ui: &mut Ui, lanes: Rect) {
    let th = Theme::current(ui.ctx());
    let resp = ui.interact(lanes, ui.scope_id().with("lanes"), Sense::click_and_drag());
    let painter = ui.painter_at(lanes);
    // With the take in progress.
    let project = crate::automation::preview(nova);
    let st = &nova.arrange;
    let rws = rows(st, &project, lanes.top());

    // Grid lines and track separators.
    let a = st.t_of(lanes, lanes.left()).max(Ticks::ZERO);
    let b = st.t_of(lanes, lanes.right());
    let lines: Vec<(Ticks, bool)> = st.grid.lines(&project.meter, st.px_per_quarter, a, b).into_iter().collect();
    // Every other group of four bars is a little lighter: the eye counts them.
    let mut bars = lines.iter().filter(|l| l.1).map(|l| l.0).peekable();
    while let Some(t) = bars.next() {
        if (project.meter.to_bar_beat(t).bar - 1).div_euclid(4) % 2 != 0 {
            let to = bars.peek().map_or(lanes.right(), |t| st.x_of(lanes, *t));
            let group = Rect::from_x_y_ranges(st.x_of(lanes, t)..=to, lanes.y_range());
            painter.rect_filled(group, 0.0, th.lift.gamma_multiply(0.018));
        }
    }
    for (t, bar) in lines {
        let x = st.x_of(lanes, t);
        let c = theme::mix(th.line, th.lane, if bar { 0.15 } else { 0.65 });
        painter.line_segment([pos2(x, lanes.top()), pos2(x, lanes.bottom())], Stroke::new(1.0, c));
    }
    for &Row { top, h, .. } in &rws {
        painter.line_segment([pos2(lanes.left(), top + h), pos2(lanes.right(), top + h)], Stroke::new(1.0, th.line));
    }

    // Selection range.
    if let Selection::Range { range, tracks } = &st.selection {
        for &Row { lane, top, h, .. } in &rws {
            if tracks.contains(&lane) {
                let (x0, x1) = (st.x_of(lanes, range.start), st.x_of(lanes, range.end()));
                let rr = Rect::from_min_max(pos2(x0, top), pos2(x1.max(x0 + 1.0), top + h));
                painter.rect_filled(rr, 0.0, th.accent.gamma_multiply(0.18));
            }
        }
    }

    // Clips. With the GPU pipeline, bodies and waveforms are one paint callback, drawn below
    // the names and fade lines.
    let gpu = if crate::wave_gpu::enabled(ui.ctx()) {
        let v = nova.media.version();
        if nova.arrange.gpu_upload.as_ref().is_none_or(|u| u.version != v) {
            nova.arrange.gpu_upload = Some(Arc::new(crate::wave_gpu::Upload::build(v, nova.media.all_peaks())));
        }
        nova.arrange.gpu_upload.clone()
    } else {
        None
    };
    let st = &nova.arrange;
    let slot = painter.add(egui::Shape::Noop);
    let mut instances = Vec::new();
    // A drag starts a few points after the press: what counts is where the button went down.
    let origin = resp.drag_started().then(|| ui.input(|i| i.pointer.press_origin())).flatten();
    let hover = origin.or(resp.hover_pos());
    let mut hovered_clip: Option<(PlacementId, Rect)> = None;
    let read_aloud = crate::widgets::read_aloud(ui);
    let mut heard = Vec::new();
    let mut used = Vec::new();
    for t in project.tracks.iter().filter(|t| st.shows_takes(t.id) && !t.lanes.is_empty()) {
        used.extend(comp::used(&project, t.id));
    }
    for &Row { track: i, lane, take, top, h } in &rws {
        if top > lanes.bottom() || top + h < lanes.top() {
            continue;
        }
        let track = &project.tracks[i];
        if track.kind == TrackKind::Group {
            group_summary(nova, &painter, &project, i, lanes, top, h);
            continue;
        }
        for c in track.lane(lane).unwrap_or(&track.clips) {
            let x0 = st.x_of(lanes, c.start);
            let x1 = st.x_of(lanes, c.end());
            if x1 < lanes.left() || x0 > lanes.right() {
                continue;
            }
            let cr = Rect::from_min_max(pos2(x0, top + 1.0), pos2(x1.max(x0 + 2.0), top + h - 1.0));
            let selected = st.selection.has_clip(c.id);
            if take.is_some() {
                for (piece, a, b) in crate::takes::pieces(&project, c, track.color, UNUSED, &used) {
                    let part = Rect::from_x_y_ranges(st.x_of(lanes, a)..=st.x_of(lanes, b), cr.y_range());
                    let gpu_out = gpu.as_deref().map(|u| (&mut instances, u, lanes));
                    draw_clip(nova, &painter, &project, &piece, part, selected, h, gpu_out);
                }
            } else {
                let gpu_out = gpu.as_deref().map(|u| (&mut instances, u, lanes));
                draw_clip(nova, &painter, &project, c, cr, selected, h, gpu_out);
            }
            if read_aloud && take.is_none() {
                let sig = project.meter.signature_at(c.start);
                let len = crate::control_bar::length_parts(c.len, sig);
                let name = s::clip_read(&c.clip.name, &track.name, project.meter.to_bar_beat(c.start), len);
                heard.push((c.id, cr.intersect(lanes), name, selected));
            }
            if hover.is_some_and(|p| cr.contains(p)) {
                hovered_clip = Some((c.id, cr));
            }
        }
    }
    if let Some(upload) = gpu
        && !instances.is_empty()
    {
        let ppp = ui.ctx().pixels_per_point();
        let cb =
            crate::wave_gpu::WaveCallback { instances, canvas_px: [lanes.width() * ppp, lanes.height() * ppp], upload };
        painter.set(slot, egui_wgpu::Callback::new_paint_callback(lanes, cb));
    }
    for (id, rect, name, selected) in heard {
        if crate::widgets::drawn_item(ui, ui.scope_id().with(("clip", id)), rect, name, selected) {
            nova.arrange.selection = Selection::Clips(vec![id]);
        }
    }
    // Fade handles of the hovered clip.
    if let Some((id, cr)) = hovered_clip
        && let Some((_, c)) = edit::find(&project, id)
        && c.clip.audio().is_some()
        && cr.height() - TITLE_HEIGHT >= FADE_HANDLE_MIN_HEIGHT
        && !covered(nova, ui, &project, id)
    {
        // MIDI clips have no fades.
        for (pos, _) in fade_handles(&nova.arrange.xform(), lanes, c, cr) {
            painter.rect(
                Rect::from_center_size(pos, vec2(HANDLE, HANDLE)),
                1.0,
                th.text,
                Stroke::new(1.0, th.lane),
                StrokeKind::Inside,
            );
        }
    }

    let shown: Vec<_> =
        rws.iter().filter(|r| r.take.is_none()).map(|r| (&*project.tracks[r.track], r.top, r.h)).collect();
    let env = envelopes::rows(nova, &shown, lanes);
    envelopes::draw(nova, &painter, &project, lanes, &env, hover);

    // Insert marker and playhead.
    let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
    let ins_x = nova.arrange.x_of(lanes, nova.view.insert);
    let sel_tracks = nova.arrange.selection.lanes(&project);
    let on_tracks = !matches!(nova.arrange.selection, Selection::Envelope { .. });
    if blink && on_tracks && !nova.status.playing {
        for &Row { lane, top, h, .. } in &rws {
            if sel_tracks.is_empty() || sel_tracks.contains(&lane) {
                painter.line_segment([pos2(ins_x, top), pos2(ins_x, top + h)], Stroke::new(1.0, th.text));
            }
        }
    }
    if nova.status.playing {
        let x = nova.arrange.x_of(lanes, nova.status.position);
        painter.line_segment([pos2(x, lanes.top()), pos2(x, lanes.bottom())], Stroke::new(1.5, th.text));
    }

    if !envelopes::input(nova, ui, &resp, lanes, &env) {
        lane_input(nova, ui, &resp, lanes, &rws, hovered_clip, &used);
    }
    nova.automation.rows.extend(env);
    wheel(nova, ui, &resp, lanes, &rws);
    clip_menu(nova, &resp);
}

/// The envelope of its track lies over a clip: only its title bar can be used.
fn covered(nova: &Nova, ui: &Ui, p: &Project, id: PlacementId) -> bool {
    let shown = |t| nova.automation.on && nova.automation.main_param(t).is_some();
    edit::find(p, id).is_some_and(|(t, _)| shown(t)) && !nova.keymap.is_down(ui.ctx(), Action::ShowFades)
}

/// Fade handle positions: (fade-in end, fade-out start) on the top of the waveform band, and
/// the curve handles halfway along each fade.
fn fade_handles(
    st: &Xform,
    lanes: Rect,
    c: &Placement,
    cr: Rect,
) -> impl Iterator<Item = (Pos2, (bool, bool))> + use<> {
    let f = c.clip.fades;
    let top = cr.top() + TITLE_HEIGHT + HANDLE / 2.0;
    let xi = st.x_of(lanes, c.start + f.fade_in).max(cr.left() + HANDLE / 2.0);
    let xo = st.x_of(lanes, c.end() - f.fade_out).min(cr.right() - HANDLE / 2.0);
    let mid = |a: f32, b: f32, curve: f32, rising: bool| {
        let y = theme::fade_point(curve, rising);
        pos2((a + b) / 2.0, cr.top() + TITLE_HEIGHT + (cr.bottom() - cr.top() - TITLE_HEIGHT) * (1.0 - y))
    };
    [
        (pos2(xi, top), (true, false)),
        (pos2(xo, top), (false, false)),
        (mid(cr.left(), xi, f.in_curve, true), (true, true)),
        (mid(xo, cr.right(), f.out_curve, false), (false, true)),
    ]
    .into_iter()
    // Without a fade there is no curve to bend, and its handle would cover the clip's edge.
    .filter(move |(_, (fade_in, curve))| !curve || (if *fade_in { f.fade_in } else { f.fade_out }) > Ticks::ZERO)
}

/// Where a clip goes to the GPU: the instance list, the uploaded peaks, the callback rect.
type GpuOut<'a> = (&'a mut Vec<crate::wave_gpu::Instance>, &'a crate::wave_gpu::Upload, Rect);

#[allow(clippy::too_many_arguments)]
fn draw_clip(
    nova: &Nova,
    painter: &egui::Painter,
    project: &Project,
    c: &Placement,
    cr: Rect,
    selected: bool,
    row_h: f32,
    gpu: Option<GpuOut<'_>>,
) {
    let th = Theme::current(painter.ctx());
    let (title, body, wave) = clip_colors(&th, c.clip.color, c.clip.active, selected);
    let r = theme::RADIUS_CLIP;
    let title_rect = Rect::from_min_max(cr.min, pos2(cr.right(), (cr.top() + TITLE_HEIGHT).min(cr.bottom())));
    let audio = c.clip.audio().map(|a| a.0);
    let spans = if audio.is_some() { wave_spans(project, c, cr, painter.clip_rect()) } else { Vec::new() };
    let st = &nova.arrange;
    let rms_col = theme::mix(wave, theme::INK, 0.5);
    let ppp = painter.ctx().pixels_per_point();
    let asset_info = audio.and_then(|a| project.assets.get(&a));
    let gain = c.clip.gain() * st.wave_zoom;
    let on_gpu = match gpu {
        Some((list, upload, canvas)) => match (audio.map_or(Some(&0), |a| upload.index.get(&a)), audio.is_none()) {
            (Some(&source), midi) if midi || asset_info.is_some() => {
                let folded = row_h <= FOLDED_HEIGHT;
                let frames = asset_info.filter(|_| !folded).map_or(0.0, |a| a.frames as f32);
                // One straight part is drawn with the body; more come over it, on their own.
                let (whole, parts) = if spans.len() == 1 { (spans.first(), &[][..]) } else { (None, &spans[..]) };
                let (from, step) = whole.map_or((0.0, 1.0), |s| (s.from, s.step));
                list.push(crate::wave_gpu::Instance {
                    rect: [
                        (cr.left() - canvas.left()) * ppp,
                        (cr.top() - canvas.top()) * ppp,
                        (cr.right() - canvas.left()) * ppp,
                        (cr.bottom() - canvas.top()) * ppp,
                    ],
                    start_sample: from as f32,
                    samples_per_px: (step / ppp as f64) as f32,
                    source,
                    peak_color: crate::wave_gpu::pack(wave),
                    rms_color: crate::wave_gpu::pack(rms_col),
                    // Without a length, only the body and the title are drawn.
                    source_len: if whole.is_some() { frames } else { 0.0 },
                    title_color: crate::wave_gpu::pack(title),
                    body_color: crate::wave_gpu::pack(body),
                    title_h: title_rect.height() * ppp,
                    radius: r as f32 * ppp,
                    amp: gain,
                });
                let first = list[list.len() - 1];
                list.extend(parts.iter().filter(|_| !folded).map(|s| crate::wave_gpu::Instance {
                    rect: [
                        (s.x0 - canvas.left()) * ppp,
                        first.rect[1] + first.title_h,
                        (s.x1 - canvas.left()) * ppp,
                        first.rect[3],
                    ],
                    start_sample: s.from as f32,
                    samples_per_px: (s.step / ppp as f64) as f32,
                    source_len: frames,
                    body_color: 0,
                    title_h: 0.0,
                    radius: 0.0,
                    ..first
                }));
                true
            }
            _ => false,
        },
        None => false,
    };
    if !on_gpu {
        painter.rect_filled(cr, r, body);
        painter.rect_filled(title_rect, egui::CornerRadius { nw: r, ne: r, sw: 0, se: 0 }, title);
    }
    if selected {
        painter.rect_stroke(cr, r, Stroke::new(1.0, th.text), StrokeKind::Outside);
    }
    let text_col = th.ink(title);
    let name_rect = title_rect.shrink2(vec2(theme::GRID, 0.0));
    if name_rect.width() > theme::GRID && !c.clip.name.is_empty() {
        let text = painter.layout_no_wrap(c.clip.name.clone(), theme::body(theme::SIZE_SMALL), text_col);
        let at = Align2::LEFT_CENTER.anchor_size(name_rect.left_center(), text.size()).min;
        // A clip rectangle of its own costs a draw call: only for names that need it.
        if text.size().x > name_rect.width() {
            painter.with_clip_rect(name_rect.intersect(painter.clip_rect())).galley(at, text, text_col);
        } else {
            painter.galley(at, text, text_col);
        }
    }
    if row_h <= FOLDED_HEIGHT {
        return;
    }
    let band = Rect::from_min_max(pos2(cr.left(), title_rect.bottom()), cr.max);
    if c.clip.frozen.is_some_and(|f| f.tail) {
        return hatch(painter, band, theme::mix(body, wave, 0.4));
    }
    if let Some(m) = c.clip.midi() {
        let off = theme::mix(body, wave, 0.4);
        painter.add(crate::midi_clip::notes_mesh(c, m, cr, band, band.intersect(painter.clip_rect()), wave, off));
        return;
    }
    let Some(asset) = audio else { return };
    let Some(peaks) = nova.media.peaks(asset) else {
        let msg = crate::missing::text(nova, asset);
        painter.with_clip_rect(band.intersect(painter.clip_rect())).text(
            band.left_center() + vec2(theme::GRID, 0.0),
            Align2::LEFT_CENTER,
            msg,
            theme::body(theme::SIZE_SMALL),
            th.text2,
        );
        return;
    };
    let vis = band.intersect(painter.clip_rect());
    if vis.width() <= 0.0 {
        return;
    }
    let pp = painter.with_clip_rect(vis);
    if !on_gpu {
        for s in &spans {
            let part = Rect::from_x_y_ranges(s.x0..=s.x1, band.y_range());
            let seen = part.intersect(vis);
            if seen.width() > 0.0 {
                cpu_waveform(&pp, peaks, part, band, seen, s.from, s.step, gain, wave, rms_col);
            }
        }
    }
    draw_fades(nova, &pp, c, cr, band);
}

/// Crossed lines: what still sounds after a frozen clip.
fn hatch(painter: &egui::Painter, r: Rect, color: Color32) {
    const STEP: f32 = 2.0 * theme::GRID;
    let seen = r.intersect(painter.clip_rect());
    if !seen.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(seen);
    let (h, stroke) = (r.height(), Stroke::new(1.0, color));
    let first = ((seen.left() - r.left() - h) / STEP).floor() as i64;
    let last = ((seen.right() - r.left()) / STEP).ceil() as i64;
    for k in first..=last {
        let x = r.left() + k as f32 * STEP;
        painter.line_segment([pos2(x, r.top()), pos2(x + h, r.bottom())], stroke);
        painter.line_segment([pos2(x, r.bottom()), pos2(x + h, r.top())], stroke);
    }
}

/// Straight part of a waveform on the screen.
struct WaveSpan {
    x0: f32,
    x1: f32,
    /// Frame at `x0`, and frames per point.
    from: f64,
    step: f64,
}

/// The straight parts of a clip drawn in `cr` that `seen` shows. Those thinner than a point are
/// left out.
fn wave_spans(p: &Project, c: &Placement, cr: Rect, seen: Rect) -> Vec<WaveSpan> {
    let per_tick = cr.width() as f64 / c.len.0.max(1) as f64;
    let x = |t: Ticks| cr.left() + (t.0 as f64 * per_tick) as f32;
    let all = edit::spans(p, c);
    let alone = all.len() == 1;
    let mut edge = cr.left();
    let mut out = Vec::new();
    for s in all {
        let (x0, x1) = (edge, x(s.at + s.len));
        if x1 - x0 < 1.0 && !alone {
            continue;
        }
        edge = x1;
        if alone || x1 > seen.left() && x0 < seen.right() {
            let step = (s.to - s.from) / (s.len.0 as f64 * per_tick).max(1e-9);
            out.push(WaveSpan { x0, x1, from: s.from + (x0 - x(s.at)) as f64 * step, step });
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cpu_waveform(
    pp: &egui::Painter,
    peaks: &nova_engine::audio_data::Peaks,
    cr: Rect,
    band: Rect,
    vis: Rect,
    offset: f64,
    frames_per_px: f64,
    gain: f32,
    wave: Color32,
    rms_col: Color32,
) {
    let ppp = pp.ctx().pixels_per_point();
    let cols = (vis.width() * ppp).ceil() as usize;
    let level = ((frames_per_px / ppp as f64 / nova_engine::audio_data::PEAK_BASE as f64).max(1.0).log2().floor()
        as usize)
        .min(nova_engine::audio_data::PEAK_LEVELS - 1);
    // The finest levels of a file being recorded are not there yet.
    let level = (level..peaks.levels.len()).find(|l| !peaks.levels[*l].is_empty()).unwrap_or(level);
    let Some(lv) = peaks.levels.get(level) else { return };
    let texel = (nova_engine::audio_data::PEAK_BASE << level) as f64;
    let mid = band.center().y;
    let half = band.height() / 2.0 - 1.0;
    let mut peak_mesh = egui::Mesh::default();
    let mut rms_mesh = egui::Mesh::default();
    for col in 0..cols {
        let x = vis.left() + col as f32 / ppp;
        let f0 = offset + (x - cr.left()) as f64 * frames_per_px;
        let f1 = f0 + frames_per_px / ppp as f64;
        if f1 < 0.0 || f0 >= peaks.frames as f64 {
            continue;
        }
        let (i0, i1) = ((f0 / texel).floor().max(0.0) as usize, ((f1 / texel).ceil() as usize).min(lv.len()));
        let (mut lo, mut hi, mut rms) = (f32::MAX, f32::MIN, 0.0f32);
        for e in &lv[i0..i1.max(i0 + 1).min(lv.len())] {
            lo = lo.min(e[0]);
            hi = hi.max(e[1]);
            rms = rms.max(e[2]);
        }
        if lo > hi {
            continue;
        }
        let w = 1.0 / ppp;
        let yh = mid - (hi * gain).clamp(-1.0, 1.0) * half;
        let yl = mid - (lo * gain).clamp(-1.0, 1.0) * half;
        peak_mesh.add_colored_rect(Rect::from_min_max(pos2(x, yh), pos2(x + w, yl.max(yh + w))), wave);
        let r = (rms * gain).min(1.0) * half;
        rms_mesh.add_colored_rect(Rect::from_min_max(pos2(x, mid - r), pos2(x + w, mid + r)), rms_col);
    }
    pp.add(peak_mesh);
    pp.add(rms_mesh);
}

/// Fade curves over the waveform band.
fn draw_fades(nova: &Nova, pp: &egui::Painter, c: &Placement, cr: Rect, band: Rect) {
    let st = &nova.arrange;
    let f = c.clip.fades;
    for (fade_in, len, curve) in [(true, f.fade_in, f.in_curve), (false, f.fade_out, f.out_curve)] {
        if len <= Ticks::ZERO {
            continue;
        }
        let (xa, xb) = if fade_in {
            (cr.left(), st.x_of(nova.arrange.lanes_rect, c.start + len))
        } else {
            (st.x_of(nova.arrange.lanes_rect, c.end() - len), cr.right())
        };
        let n = 24;
        let pts: Vec<Pos2> = (0..=n)
            .map(|k| {
                let u = k as f32 / n as f32;
                let g = if fade_in {
                    nova_engine::plan::fade_shape(u, curve)
                } else {
                    nova_engine::plan::fade_shape(1.0 - u, curve)
                };
                pos2(xa + (xb - xa) * u, band.bottom() - g * band.height())
            })
            .collect();
        pp.add(egui::Shape::line(pts, Stroke::new(1.5, theme::INK)));
    }
}

#[allow(clippy::too_many_arguments)]
fn lane_input(
    nova: &mut Nova,
    ui: &mut Ui,
    resp: &egui::Response,
    lanes: Rect,
    rws: &[Row],
    hovered: Option<(PlacementId, Rect)>,
    used: &[comp::Used],
) {
    let mods = ui.input(|i| i.modifiers);
    let ptr = resp.interact_pointer_pos().or(resp.hover_pos());
    let project = nova.project().clone();
    let xf = nova.arrange.xform();

    // What is under the pointer, for the cursor and for a press.
    #[derive(Clone, Copy, PartialEq)]
    enum Hit {
        Title(PlacementId),
        Edge(PlacementId, Edge),
        Fade(PlacementId, bool, bool),
        Body(PlacementId),
        /// Edge of a part of a take that the main lane plays.
        Split(TrackId, Ticks, bool),
        Empty,
    }
    let covered = hovered.is_some_and(|(id, _)| covered(nova, ui, &project, id));
    let hit = |pos: Pos2| -> Hit {
        let Some((id, cr)) = hovered.filter(|(_, cr)| cr.contains(pos)) else { return Hit::Empty };
        let Some((_, c)) = edit::find(&project, id) else { return Hit::Empty };
        if !covered && c.clip.audio().is_some() && cr.height() - TITLE_HEIGHT >= FADE_HANDLE_MIN_HEIGHT {
            for (hp, (fin, curve)) in fade_handles(&xf, lanes, c, cr) {
                if hp.distance(pos) <= HANDLE {
                    return Hit::Fade(id, fin, curve);
                }
            }
        }
        let title = pos.y < cr.top() + TITLE_HEIGHT;
        // Under an envelope, the edges are those of the title bar.
        if title == covered {
            if pos.x - cr.left() <= EDGE_GRAB {
                return Hit::Edge(id, Edge::Start);
            }
            if cr.right() - pos.x <= EDGE_GRAB {
                return Hit::Edge(id, Edge::End);
            }
        }
        if title {
            return Hit::Title(id);
        }
        for u in used.iter().filter(|u| u.clip == id) {
            for (at, end) in [(u.range.start, false), (u.range.end(), true)] {
                if (xf.x_of(lanes, at) - pos.x).abs() <= EDGE_GRAB {
                    return Hit::Split(u.lane, at, end);
                }
            }
        }
        Hit::Body(id)
    };
    let draw = nova.notes.draw;
    let take_at = |pos: Pos2| row_at(rws, pos.y).filter(|r| r.take.is_some());
    let paints = |pos: Pos2| draw && take_at(pos).is_some();
    if let Some(pos) = resp.hover_pos()
        && nova.arrange.drag.is_none()
    {
        let cursor = match hit(pos) {
            Hit::Title(_) => CursorIcon::Grab,
            Hit::Edge(..) => CursorIcon::ResizeHorizontal,
            Hit::Fade(_, _, true) => CursorIcon::ResizeVertical,
            Hit::Fade(..) | Hit::Split(..) => CursorIcon::ResizeHorizontal,
            _ if paints(pos) => CursorIcon::Crosshair,
            _ => CursorIcon::Text,
        };
        ui.ctx().set_cursor_icon(cursor);
    }

    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        let base = Arc::new(project.clone());
        let t = nova.arrange.t_of(lanes, origin.x);
        let near = row_near(rws, origin.y);
        nova.arrange.drag = Some(match hit(origin) {
            _ if mods.command && mods.alt => Drag::Pan,
            Hit::Split(lane, at, end) => {
                nova.history.begin_gesture(s::UNDO_COMP);
                let track = project.lane(lane).map_or(lane, |(t, _)| t.id);
                Drag::Split { track, lane, at, end, base }
            }
            Hit::Body(_) | Hit::Empty if paints(origin) => {
                nova.history.begin_gesture(s::UNDO_COMP);
                Drag::Comp { lane: near, from: nova.arrange.snap(&project, t, mods.alt, &[]), base }
            }
            Hit::Title(id) => {
                if !nova.arrange.selection.has_clip(id) {
                    nova.arrange.selection = Selection::Clips(vec![id]);
                }
                let ids = match &nova.arrange.selection {
                    Selection::Clips(v) => v.clone(),
                    _ => vec![id],
                };
                let anchor = edit::find(&project, id).map_or(t, |(_, c)| c.start);
                let ids = links::clips(&project, &ids);
                nova.history.begin_gesture(if mods.command { s::UNDO_COPY_CLIPS } else { s::UNDO_MOVE_CLIPS });
                Drag::Move { ids, base, grab_t: t, grab_lane: near, anchor, copy: mods.command }
            }
            Hit::Edge(id, edge) => {
                let warped =
                    edit::find(&project, id).is_some_and(|(_, c)| c.clip.warp.is_some() || c.clip.midi().is_some());
                let stretch = mods.shift && warped;
                nova.history.begin_gesture(if stretch { s::UNDO_STRETCH } else { s::UNDO_RESIZE_CLIP });
                Drag::Resize { id, edge, base, stretch }
            }
            Hit::Fade(id, fade_in, curve) => {
                nova.history.begin_gesture(s::UNDO_FADE);
                let c0 = edit::find(&project, id)
                    .map_or(0.0, |(_, c)| if fade_in { c.clip.fades.in_curve } else { c.clip.fades.out_curve });
                Drag::Fade { id, fade_in, base, curve, grab_y: origin.y, curve0: c0 }
            }
            Hit::Body(id) if mods.command && mods.shift => {
                nova.history.begin_gesture(s::UNDO_SLIDE);
                Drag::Slide { id, base, grab_x: origin.x }
            }
            _ => {
                let at = nova.arrange.snap(&project, t, mods.alt, &[]);
                Drag::Select { anchor_t: at, anchor_lane: near }
            }
        });
    }

    if resp.dragged()
        && let Some(pos) = ptr
    {
        let free = mods.alt;
        match nova.arrange.drag.clone() {
            Some(Drag::Move { ids, base, grab_t, grab_lane, anchor, copy }) => {
                let t = nova.arrange.t_of(lanes, pos.x);
                let mags = magnets(&base, &ids);
                let new_anchor = nova.arrange.snap(&base, anchor + (t - grab_t), free, &mags);
                let dt = new_anchor - anchor;
                let order = nova.arrange.lane_order(&base);
                let place = |l: TrackId| order.iter().position(|o| *o == l).unwrap_or(0) as isize;
                let dtrack = place(row_near(rws, pos.y)) - place(grab_lane);
                let mut moved = Vec::new();
                nova.history.edit(s::UNDO_MOVE_CLIPS, |p| {
                    *p = (*base).clone();
                    moved = edit::move_clips_among(p, &order, &ids, dt, dtrack, copy);
                });
                nova.arrange.selection = Selection::Clips(moved);
                ui.ctx().set_cursor_icon(if copy { CursorIcon::Copy } else { CursorIcon::Grabbing });
            }
            Some(Drag::Resize { id, edge, base, stretch }) => {
                let t = nova.arrange.t_of(lanes, pos.x);
                let ids = links::edges(&base, id, edge);
                let to = nova.arrange.snap(&base, t, free, &magnets(&base, &ids));
                let min_len = Ticks((PPQ as f64 * 2.0 / nova.arrange.px_per_quarter as f64) as i64).max(Ticks(1));
                nova.history.edit(s::UNDO_RESIZE_CLIP, |p| {
                    *p = (*base).clone();
                    for id in ids {
                        if stretch {
                            edit::stretch(p, id, edge, to, min_len);
                        } else {
                            edit::resize(p, id, edge, to, min_len);
                        }
                    }
                });
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            Some(Drag::Fade { id, fade_in, base, curve, grab_y, curve0 }) => {
                let Some((_, c)) = edit::find(&base, id) else { return };
                let c = c.clone();
                let t = nova.arrange.t_of(lanes, pos.x);
                nova.history.edit(s::UNDO_FADE, |p| {
                    *p = (*base).clone();
                    let ids = links::fades(&base, id, fade_in);
                    let mut fade = |len: Ticks, k: f32| ids.iter().for_each(|c| edit::set_fade(p, *c, fade_in, len, k));
                    if curve {
                        // Dragging the curve handle up raises the curve.
                        let k = (curve0 - (grab_y - pos.y) / 100.0).clamp(-1.0, 1.0);
                        let len = if fade_in { c.clip.fades.fade_in } else { c.clip.fades.fade_out };
                        fade(len, k);
                    } else if fade_in {
                        fade((t - c.start).max(Ticks::ZERO), c.clip.fades.in_curve);
                    } else {
                        fade((c.end() - t).max(Ticks::ZERO), c.clip.fades.out_curve);
                    }
                });
            }
            Some(Drag::Pan) => {
                let d = resp.drag_delta();
                let st = &mut nova.arrange;
                st.scroll = (st.scroll - (d.x / st.px_per_quarter) as f64).max(0.0);
                st.scroll_y -= d.y;
                st.follow.paused = true;
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
            Some(Drag::Slide { id, base, grab_x }) => {
                let Some((_, c)) = edit::find(&base, id) else { return };
                if c.clip.midi().is_some() {
                    let by = Ticks::quarters(1).0 as f64 * ((pos.x - grab_x) / nova.arrange.px_per_quarter) as f64;
                    let at = nova.arrange.snap(&base, c.start + Ticks(by.round() as i64), free, &[]);
                    let by = at - c.start;
                    nova.history.edit(s::UNDO_SLIDE, |p| crate::midi_clip::slide(p, &base, id, by));
                    return;
                }
                let (a, b) = edit::source_region(&base, c);
                let width = (c.len.as_quarters() * nova.arrange.px_per_quarter as f64).max(1.0);
                let frames = ((grab_x - pos.x) as f64 * (b - a) as f64 / width).round() as i64;
                nova.history.edit(s::UNDO_SLIDE, |p| {
                    *p = (*base).clone();
                    edit::slide_content(p, id, frames);
                });
            }
            Some(Drag::Split { track, lane, at, end, base }) => {
                let to = nova.arrange.snap(&base, nova.arrange.t_of(lanes, pos.x), free, &magnets(&base, &[]));
                nova.history.edit(s::UNDO_COMP, |p| {
                    *p = (*base).clone();
                    for l in links::lanes(&base, lane) {
                        let track = base.lane(l).map_or(track, |(t, _)| t.id);
                        comp::move_split(p, track, l, at, end, to);
                    }
                });
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            Some(Drag::Comp { lane, from, base }) => {
                let to = nova.arrange.snap(&base, nova.arrange.t_of(lanes, pos.x), free, &[]);
                nova.history.edit(s::UNDO_COMP, |p| {
                    *p = (*base).clone();
                    for l in links::lanes(&base, lane) {
                        comp::copy_to_main(p, l, TickRange::new(from, to));
                    }
                });
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            Some(Drag::Select { anchor_t, anchor_lane }) => {
                let t = nova.arrange.snap(&project, nova.arrange.t_of(lanes, pos.x), free, &[]);
                let order = nova.arrange.lane_order(&project);
                let place = |l: TrackId| order.iter().position(|o| *o == l).unwrap_or(0);
                let (a, b) = (place(anchor_lane), place(row_near(rws, pos.y)));
                let tracks = order.get(a.min(b)..=a.max(b)).unwrap_or_default().to_vec();
                nova.arrange.selection = Selection::Range { range: TickRange::new(anchor_t, t), tracks };
                nova.view.insert = anchor_t.min(t);
            }
            _ => {}
        }
    }
    if resp.drag_stopped() {
        if matches!(
            nova.arrange.drag,
            Some(
                Drag::Move { .. }
                    | Drag::Resize { .. }
                    | Drag::Fade { .. }
                    | Drag::Slide { .. }
                    | Drag::Split { .. }
                    | Drag::Comp { .. }
            )
        ) {
            // On the groove pool, a clip gives its groove and stays where it was.
            let pos = ui.input(|i| i.pointer.latest_pos());
            let pool = nova.grooves.area.zip(pos).is_some_and(|(r, p)| r.contains(p));
            let given = match nova.arrange.drag.take() {
                Some(Drag::Move { base, ids, .. }) if pool => {
                    nova.history.edit(s::UNDO_MOVE_CLIPS, |p| *p = (*base).clone());
                    nova.arrange.selection = Selection::Clips(ids.clone());
                    ids
                }
                _ => Vec::new(),
            };
            nova.history.end_gesture();
            given.into_iter().for_each(|id| crate::grooves::extract(nova, id));
        }
        nova.arrange.drag = None;
    }

    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let i = row_at(rws, pos.y);
        // Draw Mode: the time selected on the main lane is taken from the lane that is clicked.
        if paints(pos)
            && let Some(row) = i
            && let Selection::Range { range, tracks } = &nova.arrange.selection
            && tracks.contains(&project.tracks[row.track].id)
            && !range.is_empty()
        {
            let range = *range;
            nova.history.edit(s::UNDO_COMP, |p| {
                for l in links::lanes(&project, row.lane) {
                    comp::copy_to_main(p, l, range);
                }
            });
            return;
        }
        match hit(pos) {
            Hit::Title(id) => {
                if mods.shift {
                    if let Selection::Clips(v) = &mut nova.arrange.selection {
                        if let Some(k) = v.iter().position(|x| *x == id) {
                            v.remove(k);
                        } else {
                            v.push(id);
                        }
                    } else {
                        nova.arrange.selection = Selection::Clips(vec![id]);
                    }
                } else {
                    nova.arrange.selection = Selection::Clips(vec![id]);
                }
                if let Some((_, c)) = edit::find(&project, id) {
                    nova.view.insert = c.start;
                }
            }
            _ => {
                let t = nova.arrange.snap(&project, nova.arrange.t_of(lanes, pos.x), mods.alt, &[]);
                if let Some(i) = i {
                    let tid = i.lane;
                    if mods.shift
                        && let Some((range, mut tracks)) = nova.arrange.selection.span(&project)
                    {
                        // Shift-click extends the selection, to other tracks too.
                        if !tracks.contains(&tid) {
                            tracks.push(tid);
                        }
                        let a = range.start.min(t);
                        let b = range.end().max(t);
                        let mut order = nova.arrange.lane_order(&project);
                        order.retain(|id| tracks.contains(id));
                        nova.arrange.selection = Selection::Range { range: TickRange::new(a, b), tracks: order };
                    } else {
                        nova.arrange.selection =
                            Selection::Range { range: TickRange { start: t, len: Ticks::ZERO }, tracks: vec![tid] };
                        nova.view.insert = t;
                    }
                } else {
                    nova.arrange.selection = Selection::None;
                    nova.view.insert = t;
                }
            }
        }
    }
    // Double-clicking a clip's title opens the Clip View; the empty lane of a MIDI track gets a
    // new clip, and the space below the tracks a new MIDI track.
    if resp.double_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        match hit(pos) {
            Hit::Title(_) => nova.clip_view.open = true,
            Hit::Empty => match row_at(rws, pos.y) {
                Some(r) if project.tracks[r.track].kind == TrackKind::Midi => {
                    crate::midi_clip::insert_at(nova, r.lane, nova.view.insert);
                }
                Some(_) => {}
                None => crate::commands::add_midi_track_below(nova),
            },
            _ => {}
        }
    }
    if resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
        && let Hit::Title(id) | Hit::Body(id) | Hit::Edge(id, _) = hit(pos)
        && !nova.arrange.selection.has_clip(id)
    {
        nova.arrange.selection = Selection::Clips(vec![id]);
    }
}

fn wheel(nova: &mut Nova, ui: &mut Ui, resp: &egui::Response, lanes: Rect, rws: &[Row]) {
    if !resp.hovered() {
        return;
    }
    let (scroll, zoom, mods, pos) =
        ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.hover_pos()));
    let Some(pos) = pos else { return };
    if zoom != 1.0 {
        // Pinch, or Ctrl+wheel: zoom around the pointer.
        nova.arrange.zoom_at(lanes, pos.x, zoom);
        return;
    }
    if mods.alt && scroll.y != 0.0 {
        // Alt+wheel on a track: its height.
        if let Some(r) = row_at(rws, pos.y) {
            let id = r.lane;
            let least = if r.take.is_some() { FOLDED_HEIGHT } else { MIN_UNFOLDED_HEIGHT };
            let h = (r.h + scroll.y * 0.5).clamp(least, MAX_TRACK_HEIGHT);
            nova.arrange.folded.remove(&id);
            nova.arrange.heights.insert(id, h);
        }
        return;
    }
    let (dx, dy) = if mods.shift && scroll.x == 0.0 { (scroll.y, 0.0) } else { (scroll.x, scroll.y) };
    if dx != 0.0 {
        nova.arrange.follow.paused = true;
    }
    nova.arrange.scroll = (nova.arrange.scroll - (dx / nova.arrange.px_per_quarter) as f64).max(0.0);
    nova.arrange.scroll_y -= dy;
}

fn clip_menu(nova: &mut Nova, resp: &egui::Response) {
    resp.context_menu(|ui| {
        if envelopes::menu(nova, ui) {
            return;
        }
        use crate::keymap::Action as A;
        let items: [(&str, A); 9] = [
            (s::SPLIT, A::Split),
            (s::CONSOLIDATE, A::Consolidate),
            (s::DUPLICATE, A::Duplicate),
            (s::REVERSE, A::Reverse),
            (s::DEACTIVATE, A::Deactivate),
            (s::CROP, A::Crop),
            (s::FADE, A::Fade),
            (s::DELETE, A::Delete),
            (s::COPY, A::Copy),
        ];
        for (label, action) in items {
            let shortcut = nova.keymap.shortcut(action).unwrap_or_default();
            if ui.add(egui::Button::new(label).shortcut_text(shortcut)).clicked() {
                crate::commands::run(nova, action);
                ui.close();
            }
        }
        crate::takes::clip_items(nova, ui);
        crate::bounce::clip_items(nova, ui);
        if let Selection::Clips(ids) = &nova.arrange.selection
            && let [id] = ids[..]
            && let Some((_, c)) = edit::find(nova.project(), id)
        {
            let (audio, name) = (c.clip.audio().is_some(), c.clip.name.clone());
            ui.separator();
            if ui.button(s::EXTRACT_GROOVE).clicked() {
                crate::grooves::extract(nova, id);
                ui.close();
            }
            if nova.places.library.is_some() && ui.button(s::SAVE_TO_LIBRARY).clicked() {
                nova.browser.naming = Some(crate::browser::Naming::Clip(id, name));
                ui.close();
            }
            if audio && ui.button(s::SAVE_DEFAULT_CLIP).on_hover_text(s::SAVE_DEFAULT_CLIP_TIP).clicked() {
                crate::browser::save_default_clip(nova, id);
                ui.close();
            }
        }
        if let Some(id) = crate::slicing::target(nova)
            && ui.button(s::SLICE_TO_TRACK_MENU).clicked()
        {
            crate::slicing::ask(nova, id);
            ui.close();
        }
        ui.separator();
        import_item(nova, ui);
        if let Some(id) = crate::files::midi_clip(nova)
            && ui.button(s::EXPORT_MIDI).clicked()
        {
            ui.close();
            crate::files::export_midi_dialog(nova, id);
        }
    });
}

fn import_item(nova: &mut Nova, ui: &mut Ui) {
    if ui.button(s::IMPORT_MIDI).clicked() {
        ui.close();
        crate::files::import_midi_dialog(nova);
    }
}

fn headers_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    // The controls show what is heard.
    let mut project = crate::automation::shown(nova);
    if let Some(take) = nova.recorder.preview() {
        // The lanes that the take adds.
        for (t, new) in project.tracks.iter_mut().zip(&take.tracks) {
            if t.id == new.id && t.lanes.len() != new.lanes.len() {
                Arc::make_mut(t).lanes.clone_from(&new.lanes);
            }
        }
    }
    let rws = rows(&nova.arrange, &project, r.top());
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 0.0, th.panel);
    painter.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, th.line));
    for &Row { track: i, take, top, h, .. } in &rws {
        let t = &project.tracks[i];
        if top > r.bottom() || top + nova.arrange.block(t.id, h) < r.top() {
            continue;
        }
        let row = Rect::from_min_max(pos2(r.left(), top), pos2(r.right(), top + h));
        let left = r.left() + project.depth(t.id) as f32 * INDENT;
        if let Some(k) = take {
            crate::takes::header(nova, ui, t, k, row.with_min_x(left), r);
            continue;
        }
        header_row(nova, ui, &project, t, row, r);
        envelopes::headers(nova, ui, t, left, top + h, r, false);
    }
    // Empty area below the tracks: a double-click adds a MIDI track.
    let last = rws.last().map_or(r.top(), |x| x.top + nova.arrange.block(x.lane, x.h));
    if last < r.bottom() {
        let empty = Rect::from_min_max(pos2(r.left(), last), r.max);
        let e = ui.interact(empty, ui.scope_id().with("headers-empty"), Sense::click());
        if e.double_clicked() {
            crate::commands::add_midi_track_below(nova);
        }
        e.context_menu(|ui| insert_menu(nova, ui));
    }
    move_headers(nova, ui, &project, &rws, r);
    move_takes(nova, ui, &project, &rws, r);
}

/// Dragged headers: a line shows where they go; dropping on the middle of a group puts them
/// in it.
fn move_headers(nova: &mut Nova, ui: &mut Ui, p: &Project, rws: &[Row], r: Rect) {
    let Some(Drag::Header(id)) = nova.arrange.drag else { return };
    let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let th = Theme::current(ui.ctx());
    let painter = ui.painter_at(r);
    let after = |i: usize| p.tracks.get(i).map(|t| t.id);
    let target = match row_at(rws, pos.y) {
        Some(Row { track: i, .. }) => {
            // With its take lanes.
            let mine = rws.iter().filter(|x| x.track == i);
            let (top, bottom) = mine.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x.top), b.max(x.top + x.h)));
            let h = bottom - top;
            let t = &p.tracks[i];
            let part = (pos.y - top) / h;
            let open = !nova.arrange.closed.contains(&t.id);
            if t.kind == TrackKind::Group && (0.25..0.75).contains(&part) {
                let row = Rect::from_min_max(pos2(r.left(), top), pos2(r.right(), top + h));
                painter.rect_stroke(row, 0.0, Stroke::new(2.0, th.accent), StrokeKind::Inside);
                (after(p.subtree_end(i)), Some(t.id))
            } else {
                let y = if part < 0.5 { top } else { top + h };
                painter.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(2.0, th.accent));
                if part < 0.5 {
                    (Some(t.id), t.parent)
                } else if t.kind == TrackKind::Group && open {
                    (after(i + 1), Some(t.id))
                } else {
                    (after(p.subtree_end(i)), t.parent)
                }
            }
        }
        None => (None, None),
    };
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if ui.input(|i| i.pointer.any_released()) {
        nova.arrange.drag = None;
        let ids = match &nova.arrange.selection {
            Selection::Tracks(v) if v.contains(&id) => v.clone(),
            _ => vec![id],
        };
        // In front of the first track that does not move.
        let (mut before, parent) = target;
        while let Some(b) = before.filter(|b| ids.contains(b)) {
            before = p.track_index(b).and_then(|i| after(p.subtree_end(i)));
        }
        if p.tracks.iter().any(|t| ids.contains(&t.id)) {
            nova.history.edit(s::UNDO_MOVE_TRACKS, |p| {
                edit::move_tracks(p, &ids, before, parent);
            });
        }
    }
}

/// A dragged take lane: a line shows where it goes in its track.
fn move_takes(nova: &mut Nova, ui: &mut Ui, p: &Project, rws: &[Row], r: Rect) {
    let Some(Drag::Take(id)) = nova.arrange.drag else { return };
    let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let mine = p.lane(id).map(|(t, _)| t.id);
    let lanes: Vec<&Row> = rws.iter().filter(|x| x.take.is_some() && Some(p.tracks[x.track].id) == mine).collect();
    let to = lanes.iter().filter(|x| pos.y > x.top + x.h / 2.0).count();
    let Some(y) = lanes.get(to).map(|x| x.top).or(lanes.last().map(|x| x.top + x.h)) else { return };
    let accent = Theme::current(ui.ctx()).accent;
    ui.painter_at(r).line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(2.0, accent));
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if ui.input(|i| i.pointer.any_released()) {
        nova.arrange.drag = None;
        nova.history.edit(s::UNDO_MOVE_TAKES, |p| comp::move_lane(p, id, to));
    }
}

/// Returns and Main: header on the right, their envelopes on the left.
fn pinned_ui(nova: &mut Nova, ui: &mut Ui, r: Rect) {
    let th = Theme::current(ui.ctx());
    let p = crate::automation::shown(nova);
    ui.painter().rect_filled(r, 0.0, th.lane);
    let headers = Rect::from_min_max(pos2(r.right() - HEADER_WIDTH, r.top()), r.max);
    let lanes = Rect::from_min_max(r.min, pos2(headers.left(), r.bottom()));
    let mut top = r.top();
    let mut shown = Vec::new();
    for t in p.returns.iter().chain([&p.main]) {
        let h = nova.arrange.pinned_height(t.id);
        if top < r.bottom() {
            let row = Rect::from_min_max(pos2(headers.left(), top), pos2(headers.right(), top + h));
            header_row(nova, ui, &p, t, row, headers);
            envelopes::headers(nova, ui, t, headers.left(), top + h, headers, true);
            let y = top + h;
            ui.painter_at(r).line_segment([pos2(r.left(), y), pos2(headers.left(), y)], Stroke::new(1.0, th.line));
            shown.push((&**t, top, h));
        }
        top += nova.arrange.block(t.id, h);
    }
    let env = envelopes::rows(nova, &shown, lanes);
    if !env.is_empty() {
        let resp = ui.interact(lanes, ui.scope_id().with("pinned-lanes"), Sense::click_and_drag());
        let painter = ui.painter_at(lanes);
        let origin = resp.drag_started().then(|| ui.input(|i| i.pointer.press_origin())).flatten();
        let doc = crate::automation::preview(nova);
        envelopes::draw(nova, &painter, &doc, lanes, &env, origin.or(resp.hover_pos()));
        if envelopes::input(nova, ui, &resp, lanes, &env) {
            nova.arrange.mark = nav::Mark::None;
        }
        nova.automation.rows.extend(env);
        wheel(nova, ui, &resp, lanes, &[]);
        resp.context_menu(|ui| {
            envelopes::menu(nova, ui);
        });
    }
    if nova.status.playing {
        let x = nova.arrange.x_of(lanes, nova.status.position);
        ui.painter_at(lanes).line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.5, th.text));
    }
    ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, th.hover));
}

/// One track header. More controls appear as the track gets taller.
fn header_row(nova: &mut Nova, ui: &mut Ui, project: &Project, t: &Arc<Track>, row: Rect, area: Rect) {
    let th = Theme::current(ui.ctx());
    let painter = ui.painter_at(area);
    let pinned = matches!(t.kind, TrackKind::Return | TrackKind::Main);
    let selected = nova.arrange.selection.lanes(project).contains(&t.id);
    let color = if t.kind == TrackKind::Main { th.text2 } else { theme::track_color(t.color) };
    let lit = selected || crate::links::is_lit(nova, t);
    painter.rect_filled(row, 0.0, if lit { theme::mix(th.raised, color, 0.1) } else { th.panel });
    painter.line_segment([row.left_bottom(), row.right_bottom()], Stroke::new(1.0, th.line));
    let left = row.left() + project.depth(t.id) as f32 * INDENT;
    let chip = Rect::from_min_size(pos2(left, row.top()), vec2(theme::GRID, row.height())).shrink2(vec2(0.0, 1.0));
    painter.rect_filled(chip, egui::CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 }, color);
    let bars = Rect::from_min_max(pos2(row.right() - HEADER_METER, row.top() + 3.0), row.max - vec2(2.0, 3.0));
    crate::widgets::vertical_meter(ui, bars.intersect(area), &nova.mixer.meter(t.id), crate::strip::clips(t));

    // Behind the controls: selection, menu, dragging.
    nova.arrange.add_area(t.id, row.intersect(area));
    let back = ui.interact(row.intersect(area), ui.scope_id().with(("header", t.id)), Sense::click_and_drag());
    if back.clicked() {
        select_track(nova, t.id, ui.input(|i| i.modifiers));
    }
    if back.drag_started_by(egui::PointerButton::Primary) && !pinned {
        nova.arrange.drag = Some(Drag::Header(t.id));
    }
    track_menu(nova, &back, t);

    let inner = Rect::from_min_max(pos2(left + 1.5 * theme::GRID, row.top()), pos2(bars.left() - 2.0, row.bottom()));
    let line = |k: usize| {
        Rect::from_min_size(inner.min + vec2(0.0, k as f32 * FOLDED_HEIGHT), vec2(inner.width(), FOLDED_HEIGHT))
    };
    let shown = |k: usize| row.height() >= (k + 1) as f32 * FOLDED_HEIGHT;
    let begin = |ui: &mut Ui, k: usize| {
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(line(k)).layout(layout));
        child.set_clip_rect(row.intersect(area));
        child.spacing_mut().item_spacing.x = theme::GRID / 2.0;
        child
    };

    let mut child = begin(ui, 0);
    let (unfolded, tip) = match t.kind {
        TrackKind::Group => (!nova.arrange.closed.contains(&t.id), s::FOLD_GROUP),
        _ if pinned => (nova.arrange.heights.contains_key(&t.id), s::FOLD_TRACK),
        _ => (!nova.arrange.folded.contains(&t.id), s::FOLD_TRACK),
    };
    let glyph = if unfolded { egui_phosphor::regular::CARET_DOWN } else { egui_phosphor::regular::CARET_RIGHT };
    let fold = child.add(egui::Button::new(egui::RichText::new(glyph).font(theme::icons(12.0))).frame(false));
    let name = s::of(tip, &t.name);
    fold.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if fold.on_hover_text(tip).clicked() {
        nova.arrange.toggle_open(t);
    }
    let switches = match t.kind {
        TrackKind::Main => 0.0,
        TrackKind::Audio | TrackKind::Midi => 3.0,
        _ => 2.0,
    } + if t.lanes.is_empty() { 0.0 } else { 1.0 };
    crate::links::sign(nova, &mut child, t);
    if t.frozen.is_some() {
        let glyph = egui::RichText::new(egui_phosphor::regular::SNOWFLAKE).font(theme::icons(12.0)).color(th.accent);
        let r = child.add(egui::Label::new(glyph).sense(Sense::hover()));
        let name = s::of(s::FROZEN, &t.name);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &name));
        r.on_hover_text(s::TRACK_IS_FROZEN);
    }
    let switches = switches * (theme::CONTROL_HEIGHT + theme::GRID + theme::GRID / 2.0);
    let width = (child.available_width() - switches).max(0.0);
    child.allocate_ui(vec2(width, FOLDED_HEIGHT), |ui| {
        ui.set_min_width(width);
        track_name(nova, ui, t);
    });
    crate::takes::toggle(nova, &mut child, t);
    crate::strip::switches(nova, &mut child, t);

    let mut next = 1;
    if nova.automation.on && shown(1) {
        let mut ui = begin(ui, 1);
        // Room for the two buttons on the right.
        let width = ui.available_width() - 13.0 * theme::GRID;
        crate::automation::choosers(nova, &mut ui, t, None, width);
        crate::automation::lane_buttons(nova, &mut ui, t);
        next = 2;
        if nova.automation.main_param(t.id) == Some(ParamId::Tempo) && shown(2) {
            crate::automation::tempo_range(nova, &mut begin(&mut ui, 2));
            next = 3;
        }
    }
    if shown(next) {
        let mut ui = begin(ui, next);
        crate::strip::volume_field(nova, &mut ui, t);
        crate::strip::pan(nova, &mut ui, t);
        if t.kind == TrackKind::Return {
            crate::strip::pre_post(nova, &mut ui, t);
        } else if t.kind.has_clips() {
            ui.add_space(theme::GRID);
            crate::strip::monitor(nova, &mut ui, t);
        }
    }
    if shown(next + 1) {
        let mut ui = begin(ui, next + 1);
        let w = ui.available_width();
        if t.kind.has_clips() {
            let half = (w - ui.spacing().item_spacing.x) / 2.0;
            crate::strip::input_menu(nova, &mut ui, t, half);
            crate::strip::output_menu(nova, &mut ui, t, half);
        } else {
            crate::strip::output_menu(nova, &mut ui, t, w);
        }
    }
    if shown(next + 2) && t.kind != TrackKind::Main {
        let mut ui = begin(ui, next + 2);
        for (k, ret) in project.returns.iter().enumerate() {
            crate::strip::send(nova, &mut ui, t, k, ret);
        }
    }
    if shown(next + 3) {
        crate::strip::delay(nova, &mut begin(ui, next + 3), t);
    }

    // Bottom edge of a header resizes the track.
    let grip = Rect::from_min_max(pos2(row.left(), row.bottom() - theme::GRID), row.max).intersect(area);
    let g = ui.interact(grip, ui.scope_id().with(("grip", t.id)), Sense::drag());
    let g = g.on_hover_cursor(CursorIcon::ResizeVertical);
    if g.drag_started()
        && let Some(p) = g.interact_pointer_pos()
    {
        nova.arrange.drag = Some(Drag::TrackHeight { track: t.id, h0: row.height(), grab_y: p.y });
    }
    if g.dragged()
        && let (Some(Drag::TrackHeight { track, h0, grab_y }), Some(p)) =
            (nova.arrange.drag.clone(), g.interact_pointer_pos())
    {
        // Rows at the bottom of the view grow upwards.
        let d = if pinned { grab_y - p.y } else { p.y - grab_y };
        nova.arrange.folded.remove(&track);
        nova.arrange.heights.insert(track, (h0 + d).clamp(MIN_UNFOLDED_HEIGHT, MAX_TRACK_HEIGHT));
    }
    if g.drag_stopped() {
        nova.arrange.drag = None;
    }
}

fn track_name(nova: &mut Nova, ui: &mut Ui, t: &Track) {
    let name = name_field(nova, ui, t.id, &t.name, |nova, name| {
        let id = t.id;
        nova.history.edit(s::UNDO_RENAME_TRACK, |p| {
            if let Some(t) = edit::track_mut(p, id) {
                t.name = name;
                t.name_is_auto = false;
            }
        });
    });
    let Some(name) = name else { return };
    if name.clicked() {
        select_track(nova, t.id, ui.input(|i| i.modifiers));
    }
    track_menu(nova, &name, t);
}

/// A name that is edited in place: by a double-click, or "Rename". `Tab` goes to the next one.
/// Returns the text when it is not being edited.
pub(crate) fn name_field(
    nova: &mut Nova,
    ui: &mut Ui,
    id: TrackId,
    name: &str,
    set: impl FnOnce(&mut Nova, String),
) -> Option<egui::Response> {
    let th = Theme::current(ui.ctx());
    if let Some((_, text)) = nova.arrange.renaming.as_mut().filter(|r| r.0 == id) {
        let tab = ui.input_mut(|i| {
            let back = i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab);
            let on = i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
            if back { Some(false) } else { on.then_some(true) }
        });
        let te = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width()));
        te.request_focus();
        let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if te.lost_focus() || enter || esc || tab.is_some() {
            let new = text.trim().to_owned();
            nova.arrange.renaming = None;
            if !esc && !new.is_empty() {
                set(nova, new);
            }
            if let Some(on) = tab {
                rename_next(nova, id, on);
            }
        }
        return None;
    }
    let label = egui::Label::new(egui::RichText::new(name).font(theme::strong(theme::SIZE_BODY)).color(th.text))
        .truncate()
        .sense(Sense::click());
    let r = ui.add(label);
    if r.double_clicked() {
        nova.arrange.renaming = Some((id, name.to_owned()));
    }
    Some(r)
}

/// The next name of the same kind: tracks, or the take lanes of a track.
fn rename_next(nova: &mut Nova, id: TrackId, forward: bool) {
    let p = nova.project();
    let names: Vec<(TrackId, String)> = match p.lane(id) {
        Some((t, _)) if t.id != id => t.lanes.iter().map(|l| (l.id, l.name.clone())).collect(),
        _ => p.tracks.iter().map(|t| (t.id, t.name.clone())).collect(),
    };
    let i = names.iter().position(|n| n.0 == id);
    let to = i.and_then(|i| if forward { i.checked_add(1) } else { i.checked_sub(1) });
    nova.arrange.renaming = to.and_then(|i| names.get(i).cloned());
}

fn insert_menu(nova: &mut Nova, ui: &mut Ui) {
    use crate::keymap::Action as A;
    for (label, action) in [
        (s::INSERT_AUDIO_TRACK, A::NewAudioTrack),
        (s::INSERT_MIDI_TRACK, A::NewMidiTrack),
        (s::INSERT_RETURN, A::NewReturn),
    ] {
        let shortcut = nova.keymap.shortcut(action).unwrap_or_default();
        if ui.add(egui::Button::new(label).shortcut_text(shortcut)).clicked() {
            crate::commands::run(nova, action);
            ui.close();
        }
    }
    ui.separator();
    import_item(nova, ui);
}

/// Context menu of a track, in its header and in the Mixer.
pub fn track_menu(nova: &mut Nova, resp: &egui::Response, t: &Track) {
    use crate::keymap::Action as A;
    if resp.secondary_clicked() && !matches!(&nova.arrange.selection, Selection::Tracks(v) if v.contains(&t.id)) {
        nova.arrange.selection = Selection::Tracks(vec![t.id]);
    }
    resp.context_menu(|ui| {
        let mut items = vec![(s::RENAME, A::Rename)];
        if t.kind.has_clips() || t.kind == TrackKind::Group {
            items.push((s::DUPLICATE_TRACK, A::Duplicate));
            items.push((s::GROUP_TRACKS, A::GroupTracks));
        }
        if t.kind == TrackKind::Group {
            items.push((s::UNGROUP_TRACKS, A::UngroupTracks));
        }
        if t.kind != TrackKind::Main {
            items.push((s::DELETE_TRACK, A::Delete));
        }
        for (label, action) in items {
            let shortcut = nova.keymap.shortcut(action).unwrap_or_default();
            if ui.add(egui::Button::new(label).shortcut_text(shortcut)).clicked() {
                crate::commands::run(nova, action);
                ui.close();
            }
        }
        if t.kind.has_clips() {
            ui.separator();
            crate::takes::track_items(nova, ui, t);
        }
        ui.separator();
        if t.kind.has_clips() || t.kind == TrackKind::Group {
            crate::links::items(nova, ui, t);
        }
        crate::bounce::track_items(nova, ui, t);
        insert_menu(nova, ui);
    });
}

/// The clips inside a group, in small on the group's row.
fn group_summary(nova: &Nova, painter: &egui::Painter, p: &Project, i: usize, lanes: Rect, top: f32, h: f32) {
    let th = Theme::current(painter.ctx());
    let inside: Vec<_> = p.tracks[i + 1..p.subtree_end(i)].iter().filter(|t| t.kind.has_clips()).collect();
    let step = (h - 2.0) / inside.len().max(1) as f32;
    for (k, t) in inside.iter().enumerate() {
        let y = top + 1.0 + k as f32 * step;
        for c in &t.clips {
            let (x0, x1) = (nova.arrange.x_of(lanes, c.start), nova.arrange.x_of(lanes, c.end()));
            if x1 < lanes.left() || x0 > lanes.right() {
                continue;
            }
            let (_, body, _) = clip_colors(&th, c.clip.color, t.active && c.clip.active, false);
            let r = Rect::from_min_max(pos2(x0, y), pos2(x1.max(x0 + 1.0), y + (step - 1.0).max(1.0)));
            painter.rect_filled(r, 0.0, body);
        }
    }
}

pub fn select_track(nova: &mut Nova, id: TrackId, mods: egui::Modifiers) {
    let mut v = match &nova.arrange.selection {
        Selection::Tracks(v) if mods.command || mods.shift => v.clone(),
        _ => Vec::new(),
    };
    if mods.shift
        && let Some(&last) = v.last()
        && let (Some(a), Some(b)) = (nova.project().track_index(last), nova.project().track_index(id))
    {
        let p = nova.project();
        for t in &p.tracks[a.min(b)..=a.max(b)] {
            if !v.contains(&t.id) {
                v.push(t.id);
            }
        }
    } else if let Some(k) = v.iter().position(|x| *x == id) {
        v.remove(k);
    } else {
        v.push(id);
    }
    nova.arrange.selection = if v.is_empty() { Selection::None } else { Selection::Tracks(v) };
}

impl ArrangeState {
    pub(crate) fn drag_take(&mut self, lane: TrackId) {
        self.drag = Some(Drag::Take(lane));
    }

    pub fn start_frame(&mut self) {
        self.areas.swap(0, 1);
        self.areas[1].clear();
    }

    pub fn add_area(&mut self, t: TrackId, r: Rect) {
        self.areas[1].push((t, r));
    }

    /// Track whose header or strip is under `pos`.
    pub fn track_under(&self, pos: Pos2) -> Option<(TrackId, Rect)> {
        self.areas[0].iter().find(|(_, r)| r.contains(pos)).copied()
    }

    pub fn lanes(&self) -> Rect {
        self.lanes_rect
    }

    /// The arrangement is not drawn: nothing can be dropped on it.
    pub fn hidden(&mut self) {
        self.lanes_rect = Rect::from_min_size(pos2(-1e6, -1e6), self.lanes_rect.size());
    }

    pub fn lanes_height(&self) -> f32 {
        self.lanes_rect.height()
    }

    /// The caret of a header: hides the tracks of a group, folds the others.
    pub fn toggle_open(&mut self, t: &Track) {
        match t.kind {
            TrackKind::Group => {
                if !self.closed.remove(&t.id) {
                    self.closed.insert(t.id);
                }
            }
            TrackKind::Return | TrackKind::Main => {
                if self.heights.remove(&t.id).is_none() {
                    self.heights.insert(t.id, DEFAULT_TRACK_HEIGHT);
                }
            }
            TrackKind::Audio | TrackKind::Midi => self.toggle_fold(t.id),
        }
    }

    pub fn toggle_fold(&mut self, id: TrackId) {
        if !self.folded.remove(&id) {
            self.folded.insert(id);
        }
    }
}

/// Files dropped from the system: one clip per file, on the track under the pointer and the
/// ones below it, or on new tracks below the last one.
fn drop_files(nova: &mut Nova, ui: &mut Ui, lanes: Rect) {
    let pos = ui.input(|i| i.pointer.hover_pos());
    let (hovering, paths) = crate::drops::files(ui.ctx());
    let th = Theme::current(ui.ctx());
    if hovering
        && let Some(p) = pos
        && lanes.contains(p)
    {
        ui.painter().line_segment([pos2(p.x, lanes.top()), pos2(p.x, lanes.bottom())], Stroke::new(1.0, th.accent));
    }
    // The devices take theirs.
    if paths.is_empty() || pos.is_some_and(|p| !lanes.contains(p)) {
        return;
    }
    let pos = pos.unwrap_or(lanes.center());
    if let Some((first, t)) = spot_at(nova, pos) {
        crate::load::files(nova, &paths, first, t);
    }
}

/// Where a lane is drawn.
pub fn lane_rect(nova: &Nova, lane: TrackId) -> Option<Rect> {
    let lanes = nova.arrange.lanes();
    let r = rows(&nova.arrange, nova.project(), lanes.top()).into_iter().find(|r| r.lane == lane)?;
    Some(Rect::from_x_y_ranges(lanes.x_range(), r.top..=r.top + r.h).intersect(lanes))
}

/// The lane and the time at a point of the lanes; no lane below the last track.
pub fn spot_at(nova: &Nova, pos: Pos2) -> Option<(Option<TrackId>, Ticks)> {
    let lanes = nova.arrange.lanes();
    if !lanes.contains(pos) {
        return None;
    }
    let p = nova.project();
    let t = nova.arrange.snap(p, nova.arrange.t_of(lanes, pos.x), false, &[]);
    Some((row_at(&rows(&nova.arrange, p, lanes.top()), pos.y).map(|r| r.lane), t))
}
