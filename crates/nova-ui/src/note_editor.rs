//! The note editor of the Clip View (`docs/spec/05-midi.md`): piano, grid, value lanes, and what
//! the mouse does in them. Commands and side panels are in `note_tools`.
//!
//! Positions here are on the editor's own time axis. With one clip it is the clip's time; with
//! several, the song's: each clip then sits where it plays.

use std::sync::Arc;

use egui::{Align2, Color32, CursorIcon, Mesh, Pos2, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Placement, PlacementId};
use nova_core::edit;
use nova_core::note_ops::MIN_LEN;
use nova_core::notes::{Midi, Note, NoteId, Window};
use nova_core::project::{Project, TickRange};
use nova_core::time::{Meter, PPQ, Ticks};

use crate::app::Nova;
use crate::grid::Grid;
use crate::keymap::Action;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{small_toggle, toggle};

const KEYS_WIDTH: f32 = 14.0 * theme::GRID;
const RULER_HEIGHT: f32 = 5.0 * theme::GRID;
const BRACE_HEIGHT: f32 = 2.0 * theme::GRID;
/// Strip that holds the stretch handles, under the loop bars.
const HANDLE_HEIGHT: f32 = 2.0 * theme::GRID;
const EDGE_GRAB: f32 = 1.5 * theme::GRID;
const MARKER: f32 = 1.5 * theme::GRID;
const MIN_KEY_HEIGHT: f32 = 4.0;
const MAX_KEY_HEIGHT: f32 = 10.0 * theme::GRID;
/// Tallest keys when the view fits a clip.
const FIT_KEY_HEIGHT: f32 = 4.0 * theme::GRID;
const MIN_LANE_HEIGHT: f32 = 6.0 * theme::GRID;
const MAX_LANE_HEIGHT: f32 = 50.0 * theme::GRID;
const DEFAULT_LANE_HEIGHT: f32 = 13.0 * theme::GRID;
const MIN_PX_PER_QUARTER: f32 = 1.0;
const MAX_PX_PER_QUARTER: f32 = 4_000.0;
/// Above this many visible notes, their names are left out.
const MAX_NAMED: usize = 400;
/// Clips edited together at most.
pub const MAX_CLIPS: usize = 8;
pub const NEW_VELOCITY: u8 = 100;

/// A note of one of the clips shown.
pub type Pick = (PlacementId, NoteId);
pub type Picks = rustc_hash::FxHashSet<Pick>;

/// Per-note values with a lane under the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Velocity,
    Chance,
    Release,
}

impl Lane {
    pub const ALL: [Lane; 3] = [Lane::Velocity, Lane::Chance, Lane::Release];

    pub fn name(self) -> &'static str {
        match self {
            Lane::Velocity => s::LANE_VELOCITY,
            Lane::Chance => s::LANE_CHANCE,
            Lane::Release => s::LANE_RELEASE,
        }
    }

    fn range(self) -> (f32, f32) {
        match self {
            Lane::Velocity => (1.0, 127.0),
            Lane::Chance => (0.0, 100.0),
            Lane::Release => (0.0, 127.0),
        }
    }

    fn get(self, n: &Note) -> f32 {
        match self {
            Lane::Velocity => n.velocity as f32,
            Lane::Chance => n.probability as f32,
            Lane::Release => n.release as f32,
        }
    }

    fn set(self, n: &mut Note, v: f32) {
        let (lo, hi) = self.range();
        let v = v.round().clamp(lo, hi) as u8;
        match self {
            Lane::Velocity => n.velocity = v,
            Lane::Chance => n.probability = v,
            Lane::Release => n.release = v,
        }
    }
}

#[derive(Debug, Clone)]
enum Drag {
    Ruler {
        grab_y: f32,
        zoom0: f32,
        anchor: f64,
    },
    Keys {
        grab: Pos2,
        key_h0: f32,
        row: f32,
    },
    /// Selected notes move with the one that was grabbed.
    Move {
        base: Arc<Project>,
        picks: Vec<Pick>,
        anchor: Ticks,
        grab_t: Ticks,
        key: u8,
    },
    Velocity {
        base: Arc<Project>,
        picks: Vec<Pick>,
        grab_y: f32,
    },
    Edge {
        base: Arc<Project>,
        picks: Vec<Pick>,
        end: bool,
        anchor: Ticks,
    },
    /// Time and keys dragged over; `keep`: what was selected before (Shift).
    Range {
        t0: Ticks,
        row0: f32,
        keep: Picks,
    },
    Draw {
        base: Arc<Project>,
        key: Option<u8>,
        cells: Vec<(Ticks, u8)>,
    },
    Erase,
    Cut {
        from: Pos2,
    },
    Stretch {
        base: Arc<Project>,
        picks: Vec<Pick>,
        pivot: Ticks,
        grabbed: Ticks,
    },
    Value {
        base: Arc<Project>,
        picks: Vec<Pick>,
        lane: Lane,
        grab_y: f32,
        deviation: bool,
    },
    Paint {
        base: Arc<Project>,
        lane: Lane,
        points: Vec<Pos2>,
    },
    Brace {
        clip: PlacementId,
        part: BracePart,
        grab_t: Ticks,
        brace0: TickRange,
    },
    StartMarker(PlacementId),
    LaneHeight {
        lane: usize,
        grab_y: f32,
        height0: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BracePart {
    Start,
    End,
    All,
}

/// State of the editor: not part of the document, not undoable.
#[derive(Debug, Clone)]
pub struct NoteEditor {
    pub px_per_quarter: f32,
    /// Quarters at the left edge.
    pub scroll: f64,
    pub key_height: f32,
    /// Row at the top.
    pub top: f32,
    /// Keys shown, from the top.
    pub rows: Vec<u8>,
    pub picks: Picks,
    /// Selected time.
    pub range: Option<TickRange>,
    /// The loop bar is selected.
    pub brace: bool,
    pub cursor: Ticks,
    pub grid: Grid,
    /// Draw mode.
    pub draw: bool,
    /// Drawing stays on one key; Alt draws freely. The other way round when off.
    pub pitch_lock: bool,
    /// Notes that are clicked, added or moved are heard.
    pub preview: bool,
    pub fold: bool,
    pub fold_scale: bool,
    pub highlight: bool,
    /// Only the active clip changes.
    pub focus: bool,
    /// The active clip.
    pub active: Option<PlacementId>,
    pub lanes: [(bool, f32); 3],
    pub clipboard: (Vec<Note>, Ticks),
    pub zoom_back: Vec<(f32, f64, f32, f32)>,
    pub tools: crate::note_tools::Tools,
    pub midi_tools: crate::midi_tools::MidiTools,
    shown: Vec<PlacementId>,
    drag: Option<Drag>,
    /// The grid area, as last drawn.
    pub area: Rect,
}

impl Default for NoteEditor {
    fn default() -> Self {
        NoteEditor {
            px_per_quarter: 60.0,
            scroll: 0.0,
            key_height: 3.0 * theme::GRID,
            top: 0.0,
            rows: (0..128).rev().collect(),
            picks: Picks::default(),
            range: None,
            brace: false,
            cursor: Ticks::ZERO,
            grid: Grid::default(),
            draw: false,
            preview: false,
            pitch_lock: true,
            fold: false,
            fold_scale: false,
            highlight: true,
            focus: false,
            active: None,
            lanes: [(true, DEFAULT_LANE_HEIGHT), (false, DEFAULT_LANE_HEIGHT), (false, DEFAULT_LANE_HEIGHT)],
            clipboard: (Vec::new(), Ticks::ZERO),
            zoom_back: Vec::new(),
            tools: Default::default(),
            midi_tools: Default::default(),
            shown: Vec::new(),
            drag: None,
            area: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 200.0)),
        }
    }
}

impl NoteEditor {
    pub fn x_of(&self, t: Ticks) -> f32 {
        self.area.left() + ((t.as_quarters() - self.scroll) * self.px_per_quarter as f64) as f32
    }

    pub fn t_of(&self, x: f32) -> Ticks {
        let q = self.scroll + ((x - self.area.left()) / self.px_per_quarter) as f64;
        Ticks((q * PPQ as f64).round() as i64)
    }

    fn y_of(&self, row: usize) -> f32 {
        self.area.top() + (row as f32 - self.top) * self.key_height
    }

    fn row_at(&self, y: f32) -> f32 {
        self.top + (y - self.area.top()) / self.key_height
    }

    fn key_at(&self, y: f32) -> u8 {
        let i = self.row_at(y).floor().clamp(0.0, self.rows.len().max(1) as f32 - 1.0) as usize;
        self.rows.get(i).copied().unwrap_or(60)
    }

    pub fn row_of(&self, key: u8) -> Option<usize> {
        self.rows.binary_search_by(|k| key.cmp(k)).ok()
    }

    fn zoom_at(&mut self, x: f32, factor: f32) {
        let at = self.t_of(x).as_quarters();
        self.px_per_quarter = (self.px_per_quarter * factor).clamp(MIN_PX_PER_QUARTER, MAX_PX_PER_QUARTER);
        self.scroll = at - ((x - self.area.left()) / self.px_per_quarter) as f64;
    }

    fn set_key_height(&mut self, h: f32, y: f32) {
        let row = self.row_at(y);
        self.key_height = h.clamp(MIN_KEY_HEIGHT, MAX_KEY_HEIGHT);
        self.top = row - (y - self.area.top()) / self.key_height;
    }

    pub fn zoom(&mut self, factor: f32) {
        self.zoom_at(self.area.center().x, factor);
    }

    /// Shows this time, and these keys when there are any.
    pub fn show_range(&mut self, r: TickRange, keys: Option<(u8, u8)>) {
        let w = self.area.width().max(50.0);
        let len = r.len.as_quarters().max(0.25);
        self.px_per_quarter = (w * 0.95 / len as f32).clamp(MIN_PX_PER_QUARTER, MAX_PX_PER_QUARTER);
        self.scroll = r.start.as_quarters() - (w * 0.025 / self.px_per_quarter) as f64;
        let row = |k: u8| self.rows.iter().position(|r| *r <= k).unwrap_or(0) as f32;
        let (a, b) = keys.map_or((row(72), row(48)), |(lo, hi)| (row(hi), row(lo)));
        // Tall enough to read, unless the keys need more room.
        let fit = self.area.height() / (b - a + 3.0);
        self.key_height = fit.clamp(MIN_KEY_HEIGHT, FIT_KEY_HEIGHT);
        self.top = (a + b + 1.0) / 2.0 - self.area.height() / self.key_height / 2.0;
    }

    /// Length of a grid step.
    pub fn step(&self, meter: &Meter) -> Ticks {
        self.grid.step(self.px_per_quarter).ticks(meter.signature_at(self.cursor).bar_len(), self.grid.triplet)
    }

    fn snap(&self, meter: &Meter, t: Ticks, free: bool) -> Ticks {
        // Alt turns the grid off, or on when it is off.
        if self.grid.snap == free { t } else { self.grid.snap(meter, self.px_per_quarter, t) }
    }

    /// The grid line at or before `t`.
    fn floor(&self, meter: &Meter, t: Ticks) -> Ticks {
        let s = self.grid.snap(meter, self.px_per_quarter, t);
        if s > t { self.grid.step_from(meter, self.px_per_quarter, t, false) } else { s }
    }

    /// How far something at `anchor` goes when dragged by `raw`: to a grid line, or by whole
    /// steps, which keeps its distance to the grid.
    fn snap_move(&self, meter: &Meter, anchor: Ticks, raw: Ticks, free: bool) -> Ticks {
        if self.grid.snap == free {
            return raw;
        }
        let to_line = self.grid.snap(meter, self.px_per_quarter, anchor + raw) - anchor;
        let step = self.step(meter).0.max(1);
        let by_steps = Ticks((raw.0 as f64 / step as f64).round() as i64 * step);
        // On the way to the first line, a note moves freely.
        if raw.0.abs() < step / 4 && raw.0.abs() < to_line.0.abs() {
            return raw;
        }
        if (raw - to_line).0.abs() <= (raw - by_steps).0.abs() { to_line } else { by_steps }
    }

    pub fn clear_selection(&mut self) {
        self.picks.clear();
        self.range = None;
        self.brace = false;
    }

    /// Selected notes, by clip.
    pub fn by_clip(&self, picks: &[Pick]) -> Vec<(PlacementId, Vec<NoteId>)> {
        group(picks)
    }
}

fn group(picks: &[Pick]) -> Vec<(PlacementId, Vec<NoteId>)> {
    let mut out: Vec<(PlacementId, Vec<NoteId>)> = Vec::new();
    for (c, n) in picks {
        match out.iter_mut().find(|(x, _)| x == c) {
            Some((_, v)) => v.push(*n),
            None => out.push((*c, vec![*n])),
        }
    }
    out
}

/// A clip in the editor.
#[derive(Debug, Clone)]
pub struct Shown {
    pub id: PlacementId,
    pub placement: Placement,
    pub midi: Midi,
    /// Editor time of the clip's own zero.
    pub origin: Ticks,
    /// Content heard, in the clip's time.
    pub heard: TickRange,
    pub editable: bool,
}

/// Clips being edited, in the order of the selection.
pub fn clips(nova: &Nova) -> Vec<Shown> {
    let p = nova.project();
    let ids = crate::commands::clips_in_selection(nova);
    let found: Vec<&Placement> = ids
        .iter()
        .filter_map(|id| edit::find(p, *id))
        .map(|(_, c)| c)
        .filter(|c| c.clip.midi().is_some())
        .take(MAX_CLIPS)
        .collect();
    let several = found.len() > 1;
    let ed = &nova.notes;
    let active = found.iter().find(|c| Some(c.id) == ed.active).or(found.first()).map(|c| c.id);
    let own = active.and_then(|id| crate::clip_envelope::own_window(nova, id));
    let shown = found.into_iter().filter_map(|c| {
        let mut midi = c.clip.midi()?.clone();
        // The region being edited is that of the envelope, when it has one.
        if let Some((_, w)) = own.filter(|_| Some(c.id) == active) {
            midi.window = w;
        }
        let w = midi.window;
        let heard = if w.looped && w.brace.end() > w.start && w.brace.end() - w.start < c.len {
            TickRange::new(w.start.min(w.brace.start), w.brace.end())
        } else {
            TickRange { start: w.start, len: c.len }
        };
        let origin = if several { c.start - w.start } else { Ticks::ZERO };
        let editable = !ed.focus || Some(c.id) == active;
        Some(Shown { id: c.id, placement: c.clone(), midi, origin, heard, editable })
    });
    shown.collect()
}

/// The clip commands act on when nothing is selected.
pub fn active(nova: &Nova, clips: &[Shown]) -> Option<usize> {
    clips.iter().position(|c| Some(c.id) == nova.notes.active).or((!clips.is_empty()).then_some(0))
}

pub fn meter(p: &Project, clips: &[Shown]) -> Meter {
    match clips {
        [one] => crate::clip_view::clip_meter(p, &one.placement),
        _ => p.meter.clone(),
    }
}

/// Applies `f` to the notes picked in each clip, starting from `base`, and selects what it
/// returns.
fn apply(
    nova: &mut Nova,
    label: &'static str,
    base: &Arc<Project>,
    picks: &[Pick],
    f: impl Fn(&mut Midi, &[NoteId]) -> Vec<NoteId>,
) {
    let mut now = Picks::default();
    nova.history.edit(label, |p| {
        *p = (**base).clone();
        for (clip, ids) in group(picks) {
            if let Some(ids) = edit::edit_midi(p, clip, |m| f(m, &ids)) {
                now.extend(ids.into_iter().map(|n| (clip, n)));
            }
        }
    });
    nova.notes.picks = now;
}

pub fn show(nova: &mut Nova, ui: &mut Ui, rect: Rect) {
    let clips = clips(nova);
    if clips.is_empty() {
        return;
    }
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), theme::CONTROL_HEIGHT));
    toolbar(nova, ui, bar, &clips);
    let body = Rect::from_min_max(pos2(rect.left(), bar.bottom() + theme::GRID), rect.max);
    let left = body.left() + KEYS_WIDTH;
    let ruler = Rect::from_min_max(pos2(left, body.top()), pos2(body.right(), body.top() + RULER_HEIGHT));
    let braces =
        Rect::from_min_size(ruler.left_bottom(), vec2(ruler.width(), BRACE_HEIGHT * clips.len().min(MAX_CLIPS) as f32));
    let handles = Rect::from_min_size(braces.left_bottom(), vec2(ruler.width(), HANDLE_HEIGHT));
    // The grid keeps some room, whatever the lanes ask for.
    let top = handles.bottom();
    let mut lanes_h: f32 = nova.notes.lanes.iter().filter(|l| l.0).map(|l| l.1).sum();
    lanes_h = lanes_h.min((body.bottom() - top) * 0.6);
    let grid = Rect::from_min_max(pos2(left, top), pos2(body.right(), body.bottom() - lanes_h));
    nova.notes.area = grid;

    let p = nova.project().clone();
    let m = meter(&p, &clips);
    prepare(nova, &clips);

    crate::info::area(ui, grid, s::INFO_NOTES);
    crate::info::area(ui, Rect::from_min_max(pos2(body.left(), grid.top()), grid.left_bottom()), s::INFO_KEYS);
    // Input first, so that what is drawn is what the document now holds.
    ruler_input(nova, ui, ruler, &clips);
    brace_input(nova, ui, braces, &clips, &m);
    keys_input(nova, ui, Rect::from_min_max(pos2(body.left(), grid.top()), grid.left_bottom()), &clips);
    let resp = ui.interact(grid, ui.scope_id().with("note-grid"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::GenericContainer, true, s::NOTE_EDITOR));
    let enveloped = crate::clip_envelope::shown(nova).is_some();
    if enveloped {
        wheel(nova, ui, &resp);
        crate::clip_envelope::edit(nova, ui, &resp, grid);
    } else {
        grid_input(nova, ui, &resp, &clips, &m);
    }
    stretch_input(nova, ui, handles, &clips, &m);
    let mut y = grid.bottom();
    let open: f32 = nova.notes.lanes.iter().filter(|l| l.0).map(|l| l.1).sum();
    let mut lane_rects = Vec::new();
    for (i, lane) in Lane::ALL.into_iter().enumerate() {
        let (on, h) = nova.notes.lanes[i];
        if on {
            let h = h / open.max(1.0) * lanes_h;
            let r = Rect::from_min_max(pos2(left, y), pos2(body.right(), y + h));
            lane_input(nova, ui, r, lane, i, &clips);
            lane_rects.push((lane, r));
            y += h;
        }
    }

    let clips = self::clips(nova);
    update_rows(nova, &clips);
    draw_ruler(nova, ui, ruler, &m);
    draw_braces(nova, ui, braces, &clips);
    draw_grid(nova, ui, grid, &clips, &m);
    crate::clip_envelope::draw(nova, ui, grid);
    draw_keys(nova, ui, Rect::from_min_max(pos2(body.left(), grid.top()), grid.left_bottom()), &clips);
    draw_handles(nova, ui, handles, &clips);
    if crate::widgets::read_aloud(ui) {
        tell_notes(nova, ui, grid, &clips, &m);
    }
    for (lane, r) in lane_rects {
        draw_lane(nova, ui, r, body.left(), lane, &clips);
    }
}

/// New clips: fits the view to them and forgets the selection.
fn prepare(nova: &mut Nova, clips: &[Shown]) {
    let ids: Vec<PlacementId> = clips.iter().map(|c| c.id).collect();
    update_rows(nova, clips);
    let ed = &mut nova.notes;
    if ed.shown == ids {
        // Notes that are gone (undo, for instance) are no longer selected.
        if ed.drag.is_none() && !ed.picks.is_empty() {
            let there: Picks = clips.iter().flat_map(|c| c.midi.notes.iter().map(move |n| (c.id, n.id))).collect();
            ed.picks.retain(|p| there.contains(p));
        }
        return;
    }
    ed.shown = ids;
    ed.clear_selection();
    ed.zoom_back.clear();
    ed.drag = None;
    ed.active = clips.first().map(|c| c.id);
    ed.cursor = clips.first().map_or(Ticks::ZERO, |c| c.origin + c.midi.window.start);
    show_all(nova, clips);
}

/// Everything the clips play, and their notes.
pub fn show_all(nova: &mut Nova, clips: &[Shown]) {
    let start = clips.iter().map(|c| c.origin + c.heard.start).min().unwrap_or(Ticks::ZERO);
    let end = clips.iter().map(|c| c.origin + c.heard.end()).max().unwrap_or(Ticks::quarters(4));
    let notes = || clips.iter().flat_map(|c| c.midi.notes.iter());
    let keys = notes().map(|n| n.key).min().zip(notes().map(|n| n.key).max());
    nova.notes.show_range(TickRange::new(start, end), keys);
}

/// Keys shown: all, those in use, or those of the scale.
fn update_rows(nova: &mut Nova, clips: &[Shown]) {
    let ed = &nova.notes;
    if matches!(ed.drag, Some(Drag::Move { .. })) && (ed.fold || ed.fold_scale) {
        // The rows stay in place under a note that moves.
        return;
    }
    let mut used = [false; 128];
    for n in clips.iter().flat_map(|c| c.midi.notes.iter()) {
        used[n.key as usize & 127] = true;
    }
    let scale = active(nova, clips).map(|i| clips[i].midi.scale).unwrap_or_default();
    let by_scale = ed.fold_scale && scale.on;
    let any = used.iter().any(|u| *u);
    let rows: Vec<u8> = (0..128u8)
        .rev()
        .filter(|k| {
            let used = used[*k as usize];
            if by_scale { used || scale.contains(*k) } else { !ed.fold || !any || used }
        })
        .collect();
    let ed = &mut nova.notes;
    if rows != ed.rows {
        // The key in the middle stays there.
        let mid = ed.key_at(ed.area.center().y);
        ed.rows = rows;
        let row = ed.rows.iter().position(|k| *k <= mid).unwrap_or(0) as f32;
        ed.top = row + 0.5 - ed.area.height() / ed.key_height / 2.0;
    }
    // At most a few empty rows beyond the last one.
    let page = ed.area.height() / ed.key_height;
    let n = ed.rows.len() as f32;
    ed.top = if n <= page { (n - page) / 2.0 } else { ed.top.clamp(0.0, n - page) };
}

fn toolbar(nova: &mut Nova, ui: &mut Ui, r: Rect, clips: &[Shown]) {
    let th = Theme::current(ui.ctx());
    let mut ui =
        ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ui.spacing_mut().item_spacing.x = theme::GRID;
    let scale = active(nova, clips).is_some_and(|i| clips[i].midi.scale.on);
    let tip = |nova: &Nova, text: &str, a: Action| match nova.keymap.shortcut(a) {
        Some(k) => format!("{text} ({k})"),
        None => text.to_owned(),
    };
    let ed = &nova.notes;
    let on = ed.preview;
    if toggle(&mut ui, on, icon::HEADPHONES, s::PREVIEW, th.accent, s::PREVIEW_TIP).clicked() {
        nova.notes.preview = !on;
    }
    let ed = &nova.notes;
    let items = [
        (Action::DrawMode, s::DRAW, s::DRAW_TIP, ed.draw, true),
        (Action::FoldNotes, s::FOLD, s::FOLD_TIP, ed.fold, true),
        (Action::FoldScale, s::FOLD_SCALE, s::FOLD_SCALE_TIP, ed.fold_scale, scale),
        (Action::HighlightScale, s::HIGHLIGHT, s::HIGHLIGHT_TIP, ed.highlight, scale),
        (Action::FocusMode, s::FOCUS, s::FOCUS_TIP, ed.focus, clips.len() > 1),
    ];
    for (action, text, about, on, there) in items {
        // Scale and multi-clip buttons show only when they do something.
        if there {
            let tip = tip(nova, about, action);
            if small_toggle(&mut ui, on, text, about, th.accent, &tip).clicked() {
                crate::note_tools::run(nova, action);
            }
        }
    }
    ui.add_space(theme::SEPARATOR_GAP);
    for (i, lane) in Lane::ALL.into_iter().enumerate() {
        let on = nova.notes.lanes[i].0;
        let name = s::show_lane(lane.name());
        if small_toggle(&mut ui, on, lane.name(), &name, th.accent, &name).clicked() {
            nova.notes.lanes[i].0 = !on;
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let g = nova.notes.grid;
        let mut text = g.step(nova.notes.px_per_quarter).label(g.triplet);
        if !g.snap {
            text = format!("{text} {}", s::SNAP_OFF);
        }
        ui.label(egui::RichText::new(text).font(theme::mono(theme::SIZE_SMALL)).color(th.text2));
    });
}

// ---- Input ----

fn free(ui: &Ui) -> bool {
    ui.input(|i| i.modifiers.alt)
}

fn ruler_input(nova: &mut Nova, ui: &mut Ui, r: Rect, clips: &[Shown]) {
    let resp = ui.interact(r, ui.scope_id().with("note-ruler"), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    let Some(pos) = resp.interact_pointer_pos() else { return };
    let ed = &mut nova.notes;
    if resp.drag_started() {
        ed.drag = Some(Drag::Ruler { grab_y: pos.y, zoom0: ed.px_per_quarter, anchor: ed.t_of(pos.x).as_quarters() });
    }
    if resp.dragged()
        && let Some(Drag::Ruler { grab_y, zoom0, anchor }) = ed.drag
    {
        let zoom = zoom0 * 1.01f32.powf(pos.y - grab_y);
        ed.px_per_quarter = zoom.clamp(MIN_PX_PER_QUARTER, MAX_PX_PER_QUARTER);
        ed.scroll = anchor - ((pos.x - r.left()) / ed.px_per_quarter) as f64;
    }
    if resp.drag_stopped() {
        ed.drag = None;
    }
    if resp.clicked()
        && let Some(c) = active(nova, clips).map(|i| &clips[i])
    {
        // Plays from there, where the clip first plays it.
        let t = nova.notes.t_of(pos.x) - c.origin;
        let w = c.midi.window;
        let piece = w.pieces(c.placement.len).find(|p| t >= p.from && t < p.from + p.len);
        if let Some(p) = piece {
            let at = c.placement.start + p.at + (t - p.from);
            nova.audio.send(nova_engine::realtime::Command::Play(at));
        }
    }
}

fn brace_input(nova: &mut Nova, ui: &mut Ui, r: Rect, clips: &[Shown], m: &Meter) {
    let resp = ui.interact(r, ui.scope_id().with("note-braces"), Sense::click_and_drag());
    let origin = ui.input(|i| i.pointer.press_origin());
    let hit = |nova: &Nova, pos: Pos2| -> Option<(usize, BracePart)> {
        let i = ((pos.y - r.top()) / BRACE_HEIGHT) as usize;
        let c = clips.get(i)?;
        let b = c.midi.window.brace;
        let (x0, x1) = (nova.notes.x_of(c.origin + b.start), nova.notes.x_of(c.origin + b.end()));
        if (pos.x - x0).abs() <= EDGE_GRAB {
            Some((i, BracePart::Start))
        } else if (pos.x - x1).abs() <= EDGE_GRAB {
            Some((i, BracePart::End))
        } else {
            (pos.x > x0 && pos.x < x1).then_some((i, BracePart::All))
        }
    };
    if let Some(pos) = resp.hover_pos() {
        match hit(nova, pos) {
            Some((_, BracePart::All)) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
            Some(_) => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
            None => {}
        }
    }
    let Some(pos) = resp.interact_pointer_pos() else { return };
    if (resp.clicked() || resp.drag_started())
        && let Some((i, _)) = hit(nova, origin.unwrap_or(pos))
    {
        nova.notes.clear_selection();
        nova.notes.brace = true;
        nova.notes.active = Some(clips[i].id);
    }
    if resp.drag_started()
        && let Some(from) = origin
        && let Some((i, part)) = hit(nova, from)
        && clips[i].editable
    {
        let c = &clips[i];
        nova.history.begin_gesture(s::UNDO_CLIP_LOOP);
        let grab_t = nova.notes.t_of(from.x);
        nova.notes.drag = Some(Drag::Brace { clip: c.id, part, grab_t, brace0: c.midi.window.brace });
    }
    if resp.dragged()
        && let Some(Drag::Brace { clip, part, grab_t, brace0 }) = nova.notes.drag
        && let Some(c) = clips.iter().find(|c| c.id == clip)
    {
        let raw = nova.notes.t_of(pos.x) - grab_t;
        let edge = match part {
            BracePart::End => brace0.end(),
            _ => brace0.start,
        } + c.origin;
        let d = nova.notes.snap(m, edge + raw, free(ui)) - edge;
        let brace = match part {
            BracePart::All => TickRange { start: brace0.start + d, len: brace0.len },
            BracePart::Start => TickRange::new((brace0.start + d).min(brace0.end() - Ticks::beat(32)), brace0.end()),
            BracePart::End => TickRange { start: brace0.start, len: (brace0.len + d).max(Ticks::beat(32)) },
        };
        let own = crate::clip_envelope::own_window(nova, clip).map(|o| o.0);
        let w = Window { brace, ..c.midi.window };
        nova.history.edit(s::UNDO_CLIP_LOOP, |p| crate::clip_envelope::set_window(p, clip, own, w));
    }
    if resp.drag_stopped() {
        nova.history.end_gesture();
        nova.notes.drag = None;
    }
}

fn keys_input(nova: &mut Nova, ui: &mut Ui, r: Rect, clips: &[Shown]) {
    let resp = ui.interact(r, ui.scope_id().with("note-keys"), Sense::click_and_drag());
    let Some(pos) = resp.interact_pointer_pos() else { return };
    let pressed = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
    if ui.input(|i| i.modifiers.alt) {
        let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
        let (from, to) = (nova.notes.key_at(from.y), nova.notes.key_at(pos.y));
        if crate::midi_tools::pick_key(nova, clips, from, to) {
            return;
        }
    }
    if pressed && let Some(i) = active(nova, clips) {
        listen(nova, clips[i].id, nova.notes.key_at(pos.y), NEW_VELOCITY, None);
    }
    let ed = &mut nova.notes;
    if resp.drag_started() {
        ed.drag = Some(Drag::Keys { grab: pos, key_h0: ed.key_height, row: ed.row_at(pos.y) });
    }
    if resp.dragged()
        && let Some(Drag::Keys { grab, key_h0, row }) = ed.drag
    {
        // Vertically: the grabbed key follows the pointer. Horizontally: taller or thinner.
        ed.key_height = (key_h0 * 1.01f32.powf(pos.x - grab.x)).clamp(MIN_KEY_HEIGHT, MAX_KEY_HEIGHT);
        ed.top = row - (pos.y - ed.area.top()) / ed.key_height;
    }
    if resp.drag_stopped() {
        ed.drag = None;
    }
    if resp.clicked() && ui.input(|i| i.modifiers.shift) {
        // Every note of the key, or none if all were selected.
        let key = ed.key_at(pos.y);
        let of_key: Vec<Pick> = clips
            .iter()
            .filter(|c| c.editable)
            .flat_map(|c| c.midi.notes.iter().filter(|n| n.key == key).map(move |n| (c.id, n.id)))
            .collect();
        if of_key.iter().all(|p| ed.picks.contains(p)) {
            ed.picks.retain(|p| !of_key.contains(p));
        } else {
            ed.picks.extend(of_key);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Start(usize, NoteId),
    End(usize, NoteId),
    Body(usize, NoteId),
    StartMarker(usize),
    Empty,
}

fn hit(nova: &Nova, clips: &[Shown], pos: Pos2) -> Hit {
    let ed = &nova.notes;
    if pos.y < ed.area.top() || pos.y > ed.area.bottom() {
        return Hit::Empty;
    }
    let row = ed.row_at(pos.y);
    if row >= 0.0 && row < ed.rows.len() as f32 {
        let key = ed.key_at(pos.y);
        let t = ed.t_of(pos.x);
        // The active clip is on top.
        let first = active(nova, clips);
        let order = first.into_iter().chain((0..clips.len()).filter(|i| Some(*i) != first));
        for i in order {
            let c = &clips[i];
            if !c.editable {
                continue;
            }
            let near = Ticks((EDGE_GRAB / 2.0 / ed.px_per_quarter * PPQ as f32) as i64);
            let over = |n: &&Note| {
                n.key == key && c.origin + n.start <= t + near && c.origin + n.end() > t - near && visible(c, n)
            };
            let Some(n) = c.midi.notes.iter().rfind(over) else { continue };
            let (x0, x1) = (ed.x_of(c.origin + n.start), ed.x_of(c.origin + n.end()));
            // Short notes keep a body to grab.
            let grab = EDGE_GRAB.min((x1 - x0) / 4.0);
            return if pos.x > x1 - grab {
                Hit::End(i, n.id)
            } else if pos.x < x0 + grab {
                Hit::Start(i, n.id)
            } else {
                Hit::Body(i, n.id)
            };
        }
    }
    // The start marker, on the top of the grid.
    if pos.y < ed.area.top() + 2.0 * theme::GRID {
        for (i, c) in clips.iter().enumerate().filter(|(_, c)| c.editable && c.midi.window.looped) {
            let x = ed.x_of(c.origin + c.midi.window.start);
            if pos.x >= x - 1.0 && pos.x <= x + 2.0 * theme::GRID {
                return Hit::StartMarker(i);
            }
        }
    }
    Hit::Empty
}

/// With one clip, all its notes; with several, those it plays, so that clips do not cover each
/// other.
fn visible(c: &Shown, n: &Note) -> bool {
    c.origin == Ticks::ZERO || (n.start >= c.heard.start && n.start < c.heard.end())
}

fn sorted(picks: &Picks) -> Vec<Pick> {
    let mut v: Vec<Pick> = picks.iter().copied().collect();
    v.sort_unstable();
    v
}

fn note_of(clips: &[Shown], i: usize, id: NoteId) -> Option<Note> {
    clips.get(i)?.midi.notes.iter().find(|n| n.id == id).copied()
}

fn grid_input(nova: &mut Nova, ui: &mut Ui, resp: &egui::Response, clips: &[Shown], m: &Meter) {
    let mods = ui.input(|i| i.modifiers);
    let cutting = !nova.live.keyboard && nova.keymap.is_down(ui.ctx(), Action::CutNotes);
    if let Some(pos) = resp.hover_pos()
        && nova.notes.drag.is_none()
    {
        let icon = match hit(nova, clips, pos) {
            _ if cutting => CursorIcon::Crosshair,
            Hit::Start(..) | Hit::End(..) | Hit::StartMarker(_) if !nova.notes.draw => CursorIcon::ResizeHorizontal,
            Hit::Body(..) => CursorIcon::Grab,
            _ if nova.notes.draw => CursorIcon::Crosshair,
            _ => CursorIcon::Default,
        };
        ui.ctx().set_cursor_icon(icon);
    }
    wheel(nova, ui, resp);

    // The press decides, not the first movement: a drag starts a few points later.
    let pressed = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
    if pressed && let Some(pos) = resp.interact_pointer_pos() {
        press(nova, clips, m, pos, mods, cutting);
    }
    if let Some(pos) = resp.interact_pointer_pos()
        && resp.dragged()
    {
        drag(nova, ui, resp, clips, m, pos, mods);
    }
    if resp.drag_stopped() || (resp.clicked() && !resp.dragged()) {
        release(nova, clips, resp.interact_pointer_pos());
    }
    let Some(pos) = resp.interact_pointer_pos() else { return };
    let mouse_draw = nova.notes.draw || cutting;
    if resp.double_clicked() && !mouse_draw && !mods.any() {
        match hit(nova, clips, pos) {
            Hit::Start(i, id) | Hit::End(i, id) | Hit::Body(i, id) => {
                let clip = clips[i].id;
                nova.history.edit(s::UNDO_DELETE_NOTES, |p| {
                    edit::edit_midi(p, clip, |m| m.take(&[id]));
                });
                nova.notes.picks.clear();
            }
            Hit::Empty => {
                let t = nova.notes.floor(m, nova.notes.t_of(pos.x));
                let key = nova.notes.key_at(pos.y);
                let len = nova.notes.step(m);
                add_note(nova, clips, key, t, len, ui.input(|i| i.time));
            }
            Hit::StartMarker(_) => {}
        }
    }
}

/// Adds a note to the active clip and selects it.
fn add_note(nova: &mut Nova, clips: &[Shown], key: u8, at: Ticks, len: Ticks, now: f64) {
    let Some(c) = active(nova, clips).map(|i| &clips[i]) else { return };
    let (clip, origin) = (c.id, c.origin);
    let mut ids = Vec::new();
    nova.history.edit(s::UNDO_ADD_NOTE, |p| {
        let note = Note::new(key, at - origin, len, NEW_VELOCITY);
        ids = edit::edit_midi(p, clip, |m| m.put([note])).unwrap_or_default();
    });
    nova.notes.picks = ids.into_iter().map(|n| (clip, n)).collect();
    nova.notes.range = None;
    listen(nova, clip, key, NEW_VELOCITY, Some(now));
}

/// Preview of a note of a clip.
fn listen(nova: &mut Nova, clip: PlacementId, key: u8, velocity: u8, brief: Option<f64>) {
    if let Some((track, _)) = edit::find_on_track(nova.project(), clip) {
        crate::live::preview(nova, track, key, velocity, brief);
    }
}

fn press(nova: &mut Nova, clips: &[Shown], m: &Meter, pos: Pos2, mods: egui::Modifiers, cutting: bool) {
    let t = nova.notes.t_of(pos.x);
    if cutting {
        nova.notes.drag = Some(Drag::Cut { from: pos });
        return;
    }
    let base = Arc::new(nova.project().clone());
    let what = hit(nova, clips, pos);
    if nova.notes.draw {
        match what {
            Hit::Start(i, id) | Hit::End(i, id) | Hit::Body(i, id) => {
                nova.notes.drag = Some(Drag::Erase);
                nova.notes.active = Some(clips[i].id);
                nova.history.edit(s::UNDO_DELETE_NOTES, |p| {
                    edit::edit_midi(p, clips[i].id, |m| m.take(&[id]));
                });
                nova.notes.picks.clear();
            }
            _ => {
                let key = nova.notes.key_at(pos.y);
                let locked = nova.notes.pitch_lock != mods.alt;
                nova.history.begin_gesture(s::UNDO_DRAW_NOTES);
                let cell = (nova.notes.floor(m, t), key);
                if let Some(i) = active(nova, clips) {
                    listen(nova, clips[i].id, key, NEW_VELOCITY, None);
                }
                nova.notes.drag = Some(Drag::Draw { base, key: locked.then_some(key), cells: vec![cell] });
                draw_cells(nova, clips, m);
            }
        }
        return;
    }
    match what {
        Hit::Start(i, id) | Hit::End(i, id) | Hit::Body(i, id) => {
            let pick = (clips[i].id, id);
            nova.notes.active = Some(clips[i].id);
            nova.notes.brace = false;
            nova.notes.range = None;
            if mods.shift {
                if !nova.notes.picks.remove(&pick) {
                    nova.notes.picks.insert(pick);
                }
                nova.notes.drag = None;
                return;
            }
            if !nova.notes.picks.contains(&pick) {
                nova.notes.picks = Picks::from_iter([pick]);
            }
            let Some(n) = note_of(clips, i, id) else { return };
            let picks = sorted(&nova.notes.picks);
            let start = clips[i].origin + n.start;
            listen(nova, clips[i].id, n.key, n.velocity, None);
            nova.notes.drag = Some(match what {
                _ if mods.alt => Drag::Velocity { base, picks, grab_y: pos.y },
                Hit::Start(..) => Drag::Edge { base, picks, end: false, anchor: start },
                Hit::End(..) => Drag::Edge { base, picks, end: true, anchor: start + n.len },
                _ => Drag::Move { base, picks, anchor: start, grab_t: t, key: n.key },
            });
        }
        Hit::StartMarker(i) => nova.notes.drag = Some(Drag::StartMarker(clips[i].id)),
        Hit::Empty => {
            let at = nova.notes.snap(m, t, mods.alt);
            let keep = if mods.shift { nova.notes.picks.clone() } else { Picks::default() };
            nova.notes.drag = Some(Drag::Range { t0: at, row0: nova.notes.row_at(pos.y), keep });
        }
    }
}

fn drag(
    nova: &mut Nova,
    ui: &mut Ui,
    resp: &egui::Response,
    clips: &[Shown],
    m: &Meter,
    pos: Pos2,
    mods: egui::Modifiers,
) {
    let t = nova.notes.t_of(pos.x);
    if resp.drag_started() {
        let label = match nova.notes.drag {
            Some(Drag::Move { .. }) => Some(s::UNDO_MOVE_NOTES),
            Some(Drag::Velocity { .. }) => Some(s::UNDO_VELOCITY),
            Some(Drag::Edge { .. }) => Some(s::UNDO_RESIZE_NOTES),
            Some(Drag::StartMarker(_)) => Some(s::UNDO_CLIP_REGION),
            _ => None,
        };
        if let Some(l) = label {
            nova.history.begin_gesture(l);
        }
    }
    match nova.notes.drag.clone() {
        Some(Drag::Move { base, picks, anchor, grab_t, key }) => {
            let dt = nova.notes.snap_move(m, anchor, t - grab_t, mods.alt);
            let dkey = nova.notes.key_at(pos.y) as i32 - key as i32;
            let copy = mods.command;
            apply(nova, s::UNDO_MOVE_NOTES, &base, &picks, |m, ids| m.shift(ids, dt, dkey, copy));
            if let Some(i) = active(nova, clips) {
                listen(nova, clips[i].id, (key as i32 + dkey).clamp(0, 127) as u8, NEW_VELOCITY, None);
            }
            ui.ctx().set_cursor_icon(if copy { CursorIcon::Copy } else { CursorIcon::Grabbing });
        }
        Some(Drag::Velocity { base, picks, grab_y }) => {
            let d = grab_y - pos.y;
            apply(nova, s::UNDO_VELOCITY, &base, &picks, |m, ids| {
                m.update(ids, |n| Lane::Velocity.set(n, n.velocity as f32 + d))
            });
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        Some(Drag::Edge { base, picks, end, anchor }) => {
            let d = nova.notes.snap(m, t, mods.alt) - anchor;
            apply(nova, s::UNDO_RESIZE_NOTES, &base, &picks, |m, ids| m.lengthen(ids, end, d));
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        Some(Drag::StartMarker(id)) => {
            let Some(c) = clips.iter().find(|c| c.id == id) else { return };
            let to = nova.notes.snap(m, t, mods.alt) - c.origin;
            let mut w = c.midi.window;
            w.start = to.min(w.brace.end() - Ticks(1));
            let own = crate::clip_envelope::own_window(nova, id).map(|o| o.0);
            nova.history.edit(s::UNDO_CLIP_REGION, |p| crate::clip_envelope::set_window(p, id, own, w));
        }
        Some(Drag::Range { t0, row0, keep }) => {
            let t1 = nova.notes.snap(m, t, mods.alt);
            let range = TickRange::new(t0, t1);
            let row = nova.notes.row_at(pos.y);
            nova.notes.brace = false;
            nova.notes.range = Some(range);
            nova.notes.cursor = range.start;
            nova.notes.picks = keep;
            let (r0, r1) = (row0.min(row).floor(), row0.max(row));
            for c in clips.iter().filter(|c| c.editable) {
                for n in c.midi.notes.iter().filter(|n| visible(c, n)) {
                    let row = nova.notes.row_of(n.key).map_or(-1.0, |r| r as f32);
                    let (a, b) = (c.origin + n.start, c.origin + n.end());
                    if a >= range.start && b <= range.end() && row >= r0 && row <= r1 {
                        nova.notes.picks.insert((c.id, n.id));
                    }
                }
            }
        }
        Some(Drag::Draw { base, key, mut cells }) => {
            let key = key.unwrap_or_else(|| nova.notes.key_at(pos.y));
            let cell = (nova.notes.floor(m, t), key);
            // Coming back towards the first cell takes the later ones away.
            if let Some(i) = cells.iter().position(|c| *c == cell) {
                cells.truncate(i + 1);
            } else {
                // Cells jumped over by a fast pointer.
                if let Some(&(last, k)) = cells.last()
                    && k == key
                {
                    let step = nova.notes.step(m);
                    let mut t = last.min(cell.0) + step;
                    while t < last.max(cell.0) && cells.len() < 4_096 {
                        cells.push((t, key));
                        t = t + step;
                    }
                }
                cells.push(cell);
            }
            let locked = matches!(nova.notes.drag, Some(Drag::Draw { key: Some(_), .. }));
            nova.notes.drag = Some(Drag::Draw { base, key: locked.then_some(key), cells });
            draw_cells(nova, clips, m);
        }
        _ => {}
    }
}

/// The notes drawn so far, one per grid cell.
fn draw_cells(nova: &mut Nova, clips: &[Shown], m: &Meter) {
    let Some(Drag::Draw { base, cells, .. }) = nova.notes.drag.clone() else { return };
    let Some(c) = active(nova, clips).map(|i| &clips[i]) else { return };
    let (clip, origin, len) = (c.id, c.origin, nova.notes.step(m));
    nova.history.edit(s::UNDO_DRAW_NOTES, |p| {
        *p = (*base).clone();
        edit::edit_midi(p, clip, |m| m.put(cells.iter().map(|(t, k)| Note::new(*k, *t - origin, len, NEW_VELOCITY))));
    });
}

fn release(nova: &mut Nova, clips: &[Shown], pos: Option<Pos2>) {
    let moved = match nova.notes.drag.take() {
        Some(Drag::Cut { from }) => {
            cut_line(nova, clips, from, pos.unwrap_or(from));
            false
        }
        Some(Drag::Range { t0, keep, .. }) => {
            // A click: the marker goes there and nothing stays selected.
            if nova.notes.range.is_none_or(|r| r.is_empty()) || nova.notes.brace {
                nova.notes.clear_selection();
                nova.notes.picks = keep;
                nova.notes.cursor = t0;
            }
            false
        }
        Some(Drag::Erase) | None => false,
        Some(_) => true,
    };
    if moved {
        nova.history.end_gesture();
    }
}

/// Cuts the notes a line crosses, each where the line meets its row. A line that stays inside a
/// note cuts it at its end.
fn cut_line(nova: &mut Nova, clips: &[Shown], a: Pos2, b: Pos2) {
    let ed = &nova.notes;
    let (top, low) = if a.y <= b.y { (a, b) } else { (b, a) };
    let mut cuts: Vec<(PlacementId, NoteId, Ticks)> = Vec::new();
    for c in clips.iter().filter(|c| c.editable) {
        for n in c.midi.notes.iter().filter(|n| visible(c, n)) {
            let Some(row) = ed.row_of(n.key) else { continue };
            let y = ed.y_of(row) + ed.key_height / 2.0;
            let same_row = ed.row_at(a.y).floor() == row as f32 && ed.row_at(b.y).floor() == row as f32;
            if !same_row && (y < top.y || y > low.y) {
                continue;
            }
            let u = if same_row { 1.0 } else { (y - top.y) / (low.y - top.y).max(1.0) };
            let x = if same_row { b.x } else { top.x + (low.x - top.x) * u };
            let t = ed.t_of(x) - c.origin;
            if t > n.start && t < n.end() {
                cuts.push((c.id, n.id, t));
            }
        }
    }
    nova.history.edit(s::UNDO_SPLIT_NOTES, |p| {
        for (clip, id, t) in cuts {
            edit::edit_midi(p, clip, |m| m.split_note(id, t));
        }
    });
}

fn wheel(nova: &mut Nova, ui: &mut Ui, resp: &egui::Response) {
    if !resp.hovered() {
        return;
    }
    let (scroll, zoom, mods, pos) =
        ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.hover_pos()));
    let Some(pos) = pos else { return };
    let ed = &mut nova.notes;
    if zoom != 1.0 {
        ed.zoom_at(pos.x, zoom);
    } else if mods.alt {
        ed.set_key_height(ed.key_height * 1.005f32.powf(scroll.x + scroll.y), pos.y);
    } else {
        ed.scroll -= (scroll.x / ed.px_per_quarter) as f64;
        ed.top -= scroll.y / ed.key_height;
    }
}

/// The two handles around the selection: dragging one stretches the notes about the other.
fn stretch_input(nova: &mut Nova, ui: &mut Ui, r: Rect, clips: &[Shown], m: &Meter) {
    let resp = ui.interact(r, ui.scope_id().with("note-stretch"), Sense::drag());
    let Some(span) = handle_span(nova, clips) else {
        if resp.drag_stopped() {
            nova.notes.drag = None;
        }
        return;
    };
    let near = |x: f32, t: Ticks| (x - nova.notes.x_of(t)).abs() <= 2.0 * theme::GRID;
    if resp.hover_pos().is_some_and(|p| near(p.x, span.start) || near(p.x, span.end())) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.drag_started()
        && let Some(from) = ui.input(|i| i.pointer.press_origin())
    {
        let ends = if near(from.x, span.end()) {
            Some((span.start, span.end()))
        } else {
            near(from.x, span.start).then_some((span.end(), span.start))
        };
        if let Some((pivot, grabbed)) = ends {
            nova.history.begin_gesture(s::UNDO_STRETCH_NOTES);
            let base = Arc::new(nova.project().clone());
            let picks = sorted(&nova.notes.picks);
            nova.notes.drag = Some(Drag::Stretch { base, picks, pivot, grabbed });
        }
    }
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some(Drag::Stretch { base, picks, pivot, grabbed }) = nova.notes.drag.clone()
    {
        let to = nova.notes.snap(m, nova.notes.t_of(pos.x), free(ui));
        let k = (to - pivot).0 as f64 / (grabbed - pivot).0 as f64;
        // Squashed flat, the notes would all be lost.
        if (to - pivot).0.abs() >= MIN_LEN.0 {
            let origins: Vec<(PlacementId, Ticks)> = clips.iter().map(|c| (c.id, c.origin)).collect();
            let mut now = Picks::default();
            nova.history.edit(s::UNDO_STRETCH_NOTES, |p| {
                *p = (*base).clone();
                for (clip, ids) in group(&picks) {
                    let origin = origins.iter().find(|o| o.0 == clip).map_or(Ticks::ZERO, |o| o.1);
                    let ids = edit::edit_midi(p, clip, |m| m.scale_time(&ids, pivot - origin, k)).unwrap_or_default();
                    now.extend(ids.into_iter().map(|n| (clip, n)));
                }
            });
            nova.notes.picks = now;
            nova.notes.range = Some(TickRange::new(pivot, to));
        }
    }
    if resp.drag_stopped() {
        nova.history.end_gesture();
        nova.notes.drag = None;
    }
}

/// The selected time, or what the selected notes span; `None` with fewer than two notes.
fn handle_span(nova: &Nova, clips: &[Shown]) -> Option<TickRange> {
    let ed = &nova.notes;
    if ed.picks.len() < 2 && ed.range.is_none_or(|_| ed.picks.is_empty()) {
        return None;
    }
    let span = ed.range.filter(|r| !r.is_empty()).or_else(|| span_of(clips, &ed.picks))?;
    (!span.is_empty()).then_some(span)
}

/// What some notes span, in editor time.
pub fn span_of(clips: &[Shown], picks: &Picks) -> Option<TickRange> {
    let mut out: Option<(Ticks, Ticks)> = None;
    for c in clips {
        for n in c.midi.notes.iter().filter(|n| picks.contains(&(c.id, n.id))) {
            let (a, b) = (c.origin + n.start, c.origin + n.end());
            out = Some(out.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
        }
    }
    out.map(|(a, b)| TickRange::new(a, b))
}

fn lane_y(r: Rect, lane: Lane, v: f32) -> f32 {
    let (lo, hi) = lane.range();
    let area = r.shrink2(vec2(0.0, MARKER));
    area.bottom() - (v - lo) / (hi - lo) * area.height()
}

fn lane_value(r: Rect, lane: Lane, y: f32) -> f32 {
    let (lo, hi) = lane.range();
    let area = r.shrink2(vec2(0.0, MARKER));
    (lo + (area.bottom() - y) / area.height().max(1.0) * (hi - lo)).clamp(lo, hi)
}

fn lane_input(nova: &mut Nova, ui: &mut Ui, r: Rect, lane: Lane, index: usize, clips: &[Shown]) {
    // The top edge resizes the lane.
    let edge = Rect::from_min_size(r.min, vec2(r.width(), theme::GRID));
    let g = ui.interact(edge, ui.scope_id().with(("note-lane-edge", index)), Sense::drag());
    let g = g.on_hover_cursor(CursorIcon::ResizeVertical);
    if let Some(pos) = g.interact_pointer_pos() {
        if g.drag_started() {
            let height0 = nova.notes.lanes[index].1;
            nova.notes.drag = Some(Drag::LaneHeight { lane: index, grab_y: pos.y, height0 });
        }
        if let Some(Drag::LaneHeight { lane, grab_y, height0 }) = nova.notes.drag {
            nova.notes.lanes[lane].1 = (height0 + grab_y - pos.y).clamp(MIN_LANE_HEIGHT, MAX_LANE_HEIGHT);
        }
    }
    if g.drag_stopped() {
        nova.notes.drag = None;
    }
    let area = Rect::from_min_max(pos2(r.left(), edge.bottom()), r.max);
    let resp = ui.interact(area, ui.scope_id().with(("note-lane", index)), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::GenericContainer, true, lane.name()));
    // The nearest marker; a selected one before the others.
    let nearest = |nova: &Nova, pos: Pos2| -> Option<Pick> {
        let ed = &nova.notes;
        let mut best: Option<(f32, Pick)> = None;
        for c in clips.iter().filter(|c| c.editable) {
            for n in c.midi.notes.iter().filter(|n| visible(c, n)) {
                let dx = (ed.x_of(c.origin + n.start) - pos.x).abs();
                if dx > MARKER {
                    continue;
                }
                let pick = (c.id, n.id);
                let dy = (lane_y(r, lane, lane.get(n)) - pos.y).abs();
                let d = dx + dy - if ed.picks.contains(&pick) { 2.0 * r.height() } else { 0.0 };
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, pick));
                }
            }
        }
        best.map(|b| b.1)
    };
    let mods = ui.input(|i| i.modifiers);
    if resp.hover_pos().is_some_and(|p| nova.notes.draw || nearest(nova, p).is_some()) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    }
    let label = match lane {
        Lane::Velocity => s::UNDO_VELOCITY,
        Lane::Chance => s::UNDO_CHANCE,
        Lane::Release => s::UNDO_RELEASE,
    };
    let Some(pos) = resp.interact_pointer_pos() else { return };
    if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
        let base = Arc::new(nova.project().clone());
        if nova.notes.draw {
            nova.history.begin_gesture(label);
            nova.notes.drag = Some(Drag::Paint { base, lane, points: vec![pos] });
        } else if let Some(pick) = nearest(nova, pos) {
            if mods.shift {
                if !nova.notes.picks.remove(&pick) {
                    nova.notes.picks.insert(pick);
                }
            } else {
                if !nova.notes.picks.contains(&pick) {
                    nova.notes.picks = Picks::from_iter([pick]);
                    nova.notes.range = None;
                }
                nova.history.begin_gesture(label);
                let picks = sorted(&nova.notes.picks);
                let deviation = mods.command && lane == Lane::Velocity;
                nova.notes.drag = Some(Drag::Value { base, picks, lane, grab_y: pos.y, deviation });
            }
        }
    }
    match nova.notes.drag.clone() {
        Some(Drag::Value { base, picks, lane: l, grab_y, deviation }) if l == lane && resp.dragged() => {
            let d = lane_value(r, lane, pos.y) - lane_value(r, lane, grab_y);
            let fine = if mods.shift { 0.2 } else { 1.0 };
            apply(nova, label, &base, &picks, |m, ids| {
                m.update(ids, |n| {
                    if deviation {
                        n.deviation = (n.deviation as f32 + d * fine).round().clamp(-127.0, 127.0) as i8;
                    } else {
                        lane.set(n, lane.get(n) + d * fine);
                    }
                })
            });
        }
        Some(Drag::Paint { base, lane: l, mut points }) if l == lane => {
            if mods.alt {
                // A straight line from where the drag began.
                points.truncate(1);
            }
            if points.last() != Some(&pos) {
                points.push(pos);
            }
            paint(nova, label, &base, clips, r, lane, &points);
            nova.notes.drag = Some(Drag::Paint { base, lane, points });
        }
        _ => {}
    }
    if resp.drag_stopped() || resp.clicked() {
        nova.history.end_gesture();
        nova.notes.drag = None;
    }
    if resp.double_clicked()
        && lane == Lane::Velocity
        && let Some((clip, id)) = nearest(nova, pos)
    {
        nova.history.edit(s::UNDO_VELOCITY, |p| {
            edit::edit_midi(p, clip, |m| m.update(&[id], |n| n.deviation = 0));
        });
    }
}

/// Gives the notes under a drawn line its values; only the selected ones when there are any.
fn paint(
    nova: &mut Nova,
    label: &'static str,
    base: &Arc<Project>,
    clips: &[Shown],
    r: Rect,
    lane: Lane,
    points: &[Pos2],
) {
    let ed = &nova.notes;
    let mut set: Vec<(PlacementId, Vec<(NoteId, f32)>)> = Vec::new();
    for c in clips.iter().filter(|c| c.editable) {
        let mut v = Vec::new();
        for n in c.midi.notes.iter().filter(|n| visible(c, n)) {
            if !ed.picks.is_empty() && !ed.picks.contains(&(c.id, n.id)) {
                continue;
            }
            let x = ed.x_of(c.origin + n.start);
            // The last pass over a note wins.
            let over = points.windows(2).rev().find_map(|w| {
                let (a, b) = (w[0], w[1]);
                let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
                (x >= lo && x <= hi)
                    .then(|| if hi - lo < 0.5 { b.y } else { a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x) })
            });
            let close = |p: &Pos2| ((x - p.x).abs() <= MARKER / 2.0).then_some(p.y);
            if let Some(y) = over.or_else(|| points.last().and_then(close)) {
                v.push((n.id, lane_value(r, lane, y)));
            }
        }
        set.push((c.id, v));
    }
    nova.history.edit(label, |p| {
        *p = (**base).clone();
        for (clip, values) in set {
            let values: std::collections::HashMap<NoteId, f32> = values.into_iter().collect();
            let ids: Vec<NoteId> = values.keys().copied().collect();
            edit::edit_midi(p, clip, |m| {
                m.update(&ids, |n| {
                    if let Some(v) = values.get(&n.id) {
                        lane.set(n, *v);
                    }
                })
            });
        }
    });
}

// ---- Drawing ----

fn draw_ruler(nova: &Nova, ui: &Ui, r: Rect, m: &Meter) {
    let th = Theme::current(ui.ctx());
    let ed = &nova.notes;
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.raised);
    let (a, b) = (ed.t_of(r.left()), ed.t_of(r.right()));
    let lines = ed.grid.lines(m, ed.px_per_quarter, a, b);
    let mut last = f32::MIN;
    for (t, bar) in lines {
        let x = ed.x_of(t);
        let h = if bar { r.height() } else { r.height() / 4.0 };
        p.line_segment([pos2(x, r.bottom() - h), pos2(x, r.bottom())], Stroke::new(1.0, th.text3));
        if x - last < 10.0 * theme::GRID {
            continue;
        }
        let bb = m.to_bar_beat(t);
        let text = match (bar, bb.sixteenth) {
            (true, _) => bb.bar.to_string(),
            (_, 1) => format!("{}.{}", bb.bar, bb.beat),
            _ => continue,
        };
        last = x;
        p.text(
            pos2(x + theme::GRID, r.center().y),
            Align2::LEFT_CENTER,
            text,
            theme::mono(theme::SIZE_SMALL),
            th.text2,
        );
    }
}

fn draw_braces(nova: &Nova, ui: &Ui, r: Rect, clips: &[Shown]) {
    let th = Theme::current(ui.ctx());
    let ed = &nova.notes;
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.panel);
    for (i, c) in clips.iter().enumerate() {
        let b = c.midi.window.brace;
        let y = r.top() + i as f32 * BRACE_HEIGHT;
        let bar = Rect::from_min_max(
            pos2(ed.x_of(c.origin + b.start), y + 1.0),
            pos2(ed.x_of(c.origin + b.end()), y + BRACE_HEIGHT - 1.0),
        );
        let active = ed.active == Some(c.id);
        let color = match (c.midi.window.looped, clips.len()) {
            (false, _) => th.line,
            (_, 1) => th.text3,
            _ => theme::track_color(c.placement.clip.color),
        };
        p.rect_filled(
            bar,
            theme::RADIUS_CLIP,
            if active || !ed.focus { color } else { theme::mix(color, th.panel, 0.6) },
        );
        if active && ed.brace {
            p.rect_stroke(bar, theme::RADIUS_CLIP, Stroke::new(1.0, th.accent), egui::StrokeKind::Inside);
        }
    }
}

/// The notes in view, for screen readers.
fn tell_notes(nova: &mut Nova, ui: &Ui, r: Rect, clips: &[Shown], m: &Meter) {
    let ed = &nova.notes;
    let mut chosen = None;
    let all = clips.iter().flat_map(|c| c.midi.notes.iter().filter(|n| visible(c, n)).map(move |n| (c, n)));
    let shown = all.filter_map(|(c, n)| {
        let y = ed.y_of(ed.row_of(n.key)?);
        let x = ed.x_of(c.origin + n.start)..=ed.x_of(c.origin + n.end());
        let rect = Rect::from_x_y_ranges(x, y..=y + ed.key_height).intersect(r);
        rect.is_positive().then_some((c, n, rect))
    });
    for (c, n, rect) in shown.take(MAX_NAMED) {
        let pick = (c.id, n.id);
        let name = s::note_read(n.key, m.to_bar_beat(c.origin + n.start), n.velocity);
        if crate::widgets::drawn_item(ui, ui.scope_id().with(("note", pick)), rect, name, ed.picks.contains(&pick)) {
            chosen = Some(pick);
        }
    }
    if let Some(pick) = chosen {
        nova.notes.picks = [pick].into_iter().collect();
    }
}

fn draw_grid(nova: &Nova, ui: &Ui, r: Rect, clips: &[Shown], m: &Meter) {
    let th = Theme::current(ui.ctx());
    let ed = &nova.notes;
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.lane);
    let mut mesh = Mesh::default();
    let scale = active(nova, clips).map(|i| clips[i].midi.scale).filter(|s| s.on && ed.highlight);
    let first = ed.top.floor().max(0.0) as usize;
    let last = (ed.row_at(r.bottom()).ceil().max(0.0) as usize).min(ed.rows.len());
    for i in first..last {
        let k = ed.rows[i];
        let y = ed.y_of(i);
        let row = Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), y + ed.key_height));
        let color = match scale {
            Some(s) if s.is_root(k) => Some(theme::mix(th.lane, th.accent, 0.18)),
            Some(s) if s.contains(k) => Some(theme::mix(th.lane, th.accent, 0.08)),
            Some(_) => None,
            None => (!is_black(k)).then_some(theme::mix(th.lane, th.raised, 0.45)),
        };
        if let Some(c) = color {
            mesh.add_colored_rect(row, c);
        }
        if ed.key_height >= 6.0 || k.is_multiple_of(12) {
            let line = Rect::from_min_size(pos2(r.left(), y + ed.key_height - 0.5), vec2(r.width(), 0.5));
            mesh.add_colored_rect(line, th.line);
        }
    }
    for (t, bar) in ed.grid.lines(m, ed.px_per_quarter, ed.t_of(r.left()), ed.t_of(r.right())) {
        let color = if bar { th.text3.gamma_multiply(0.7) } else { th.line };
        mesh.add_colored_rect(Rect::from_min_size(pos2(ed.x_of(t), r.top()), vec2(1.0, r.height())), color);
    }
    // What is never heard is dimmed.
    let start = clips.iter().map(|c| c.origin + c.heard.start).min().unwrap_or(Ticks::ZERO);
    let end = clips.iter().map(|c| c.origin + c.heard.end()).max().unwrap_or(Ticks::ZERO);
    let (x0, x1) = (ed.x_of(start).clamp(r.left(), r.right()), ed.x_of(end).clamp(r.left(), r.right()));
    let dim = th.window.gamma_multiply(0.55);
    mesh.add_colored_rect(Rect::from_min_max(r.min, pos2(x0, r.bottom())), dim);
    mesh.add_colored_rect(Rect::from_min_max(pos2(x1, r.top()), r.max), dim);
    if let Some(range) = ed.range {
        let x = |t: Ticks| ed.x_of(t).clamp(r.left(), r.right());
        let sel = Rect::from_min_max(pos2(x(range.start), r.top()), pos2(x(range.end()), r.bottom()));
        mesh.add_colored_rect(sel, th.accent.gamma_multiply(0.14));
    }
    p.add(mesh);

    // Notes: other clips first, the active one on top.
    let first = active(nova, clips);
    let order = (0..clips.len()).filter(|i| Some(*i) != first).chain(first);
    let mut names = Vec::new();
    for i in order {
        notes_mesh(ed, &p, r, &clips[i], &th, &mut names);
    }
    if names.len() <= MAX_NAMED {
        for (at, key, color) in names {
            p.text(at, Align2::LEFT_CENTER, s::key_name(key), theme::body(theme::SIZE_SMALL), color);
        }
    }

    for c in clips.iter().filter(|c| c.midi.window.looped) {
        let x = ed.x_of(c.origin + c.midi.window.start);
        let (top, f) = (r.top(), 2.0 * theme::GRID);
        let flag = vec![pos2(x, top), pos2(x + f, top + f / 2.0), pos2(x, top + f)];
        p.add(egui::Shape::convex_polygon(flag, th.accent, Stroke::NONE));
    }
    let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
    if blink && !nova.status.playing && ed.range.is_none() {
        let x = ed.x_of(ed.cursor);
        p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, th.text));
    }
    if nova.status.playing {
        for c in clips {
            let rel = nova.status.position - c.placement.start;
            if rel >= Ticks::ZERO && rel < c.placement.len {
                let x = ed.x_of(c.origin + c.midi.window.at(rel));
                p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.5, th.text));
            }
        }
    }
    if let Some(Drag::Cut { from }) = ed.drag
        && let Some(to) = ui.input(|i| i.pointer.interact_pos())
    {
        p.line_segment([from, to], Stroke::new(1.5, th.rec));
    }
}

/// Fill of a note: its velocity is how strong the colour of the clip is.
fn note_color(th: &Theme, color: u8, n: &Note, editable: bool) -> Color32 {
    let grey = theme::mix(th.raised, th.text3, 0.6);
    if !n.on || !editable {
        return theme::mix(th.raised, th.text3, if n.on { 0.5 } else { 0.25 });
    }
    theme::mix(grey, theme::track_color(color), 0.15 + 0.85 * n.velocity as f32 / 127.0)
}

fn notes_mesh(
    ed: &NoteEditor,
    p: &egui::Painter,
    r: Rect,
    c: &Shown,
    th: &Theme,
    names: &mut Vec<(Pos2, u8, Color32)>,
) {
    let (a, b) = (ed.t_of(r.left()) - c.origin, ed.t_of(r.right()) - c.origin);
    let mut mesh = Mesh::default();
    let gap = if ed.key_height > 6.0 { 1.0 } else { 0.0 };
    for n in c.midi.notes.iter().take_while(|n| n.start < b).filter(|n| n.end() > a && visible(c, n)) {
        let Some(row) = ed.row_of(n.key) else { continue };
        let y = ed.y_of(row);
        if y > r.bottom() || y + ed.key_height < r.top() {
            continue;
        }
        let (x0, x1) = (ed.x_of(c.origin + n.start), ed.x_of(c.origin + n.end()));
        let nr = Rect::from_min_max(pos2(x0, y), pos2((x1 - 0.5).max(x0 + 2.0), y + ed.key_height - gap));
        let picked = ed.picks.contains(&(c.id, n.id));
        let fill = note_color(th, c.placement.clip.color, n, c.editable);
        let border = if picked { th.text } else { theme::mix(fill, th.lane, 0.6) };
        mesh.add_colored_rect(nr, border);
        let inner = nr.shrink(if picked && ed.key_height > 6.0 { 1.5 } else { 0.5 });
        let fill = if picked { theme::mix(fill, Color32::WHITE, 0.35) } else { fill };
        if inner.is_positive() {
            mesh.add_colored_rect(inner, fill);
        }
        if n.probability < 100 && ed.key_height > 6.0 {
            let i = mesh.vertices.len() as u32;
            let s = (ed.key_height / 2.0).min(1.5 * theme::GRID);
            for v in [nr.min, nr.min + vec2(s, 0.0), nr.min + vec2(0.0, s)] {
                mesh.colored_vertex(v, th.ink(fill));
            }
            mesh.add_triangle(i, i + 1, i + 2);
        }
        if ed.key_height >= 11.0 && x1 - x0 > 7.0 * theme::GRID && names.len() <= MAX_NAMED {
            let left = x0.max(r.left()) + if n.probability < 100 { 2.0 * theme::GRID } else { theme::GRID };
            names.push((pos2(left, nr.center().y), n.key, th.ink(fill)));
        }
    }
    p.add(mesh);
}

fn is_black(k: u8) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
}

fn draw_keys(nova: &Nova, ui: &Ui, r: Rect, clips: &[Shown]) {
    let th = Theme::current(ui.ctx());
    let ed = &nova.notes;
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.panel);
    let folded = ed.rows.len() < 128;
    // With a Drum Rack, what each pad plays.
    let track = active(nova, clips).and_then(|i| nova_core::edit::track_of_clip(nova.project(), clips[i].id));
    let pads = track.and_then(|t| crate::pads_view::names(nova.project(), t));
    let scale = active(nova, clips).map(|i| clips[i].midi.scale).filter(|s| s.on);
    for (i, &k) in ed.rows.iter().enumerate().skip(ed.top.max(0.0) as usize) {
        let y = ed.y_of(i);
        if y > r.bottom() {
            break;
        }
        let key = Rect::from_min_max(pos2(r.left() + KEYS_WIDTH * 0.45, y), pos2(r.right(), y + ed.key_height));
        if let Some(pads) = &pads {
            let row = key.with_min_x(r.left()).shrink2(vec2(0.0, 0.25));
            let name = &pads[usize::from(k)];
            p.rect_filled(row, 0.0, if name.is_some() { th.raised } else { th.panel });
            if ed.key_height >= 9.0 {
                let ink = if name.is_some() { th.text } else { th.text3 };
                let text = name.clone().unwrap_or_else(|| s::key_name(k));
                crate::rack_view::paint_text(ui, row.shrink2(vec2(theme::GRID / 2.0, 0.0)), &text, ink);
            }
            continue;
        }
        let color = if is_black(k) { th.window } else { theme::mix(th.text2, th.text, 0.5) };
        p.rect_filled(key.shrink2(vec2(0.0, 0.25)), 0.0, color);
        if scale.is_some_and(|s| s.contains(k)) {
            let dot = pos2(key.right() - 1.5 * theme::GRID, key.center().y);
            p.circle_filled(dot, (ed.key_height / 4.0).clamp(1.0, 3.0), th.accent);
        }
        let show = k % 12 == 0 || (folded && ed.key_height >= 9.0);
        if show {
            let at = pos2(key.left() - theme::GRID, key.center().y);
            p.text(at, Align2::RIGHT_CENTER, s::key_name(k), theme::body(theme::SIZE_SMALL), th.text2);
        }
    }
}

fn draw_handles(nova: &Nova, ui: &Ui, r: Rect, clips: &[Shown]) {
    let th = Theme::current(ui.ctx());
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.panel);
    if let Some(span) = handle_span(nova, clips) {
        let h = r.height();
        for t in [span.start, span.end()] {
            let x = nova.notes.x_of(t);
            let tri = vec![pos2(x - h / 2.0, r.top()), pos2(x + h / 2.0, r.top()), pos2(x, r.bottom())];
            p.add(egui::Shape::convex_polygon(tri, th.accent, Stroke::NONE));
        }
    }
}

fn draw_lane(nova: &Nova, ui: &Ui, r: Rect, left: f32, lane: Lane, clips: &[Shown]) {
    let th = Theme::current(ui.ctx());
    let ed = &nova.notes;
    let whole = ui.painter().with_clip_rect(Rect::from_min_max(pos2(left, r.top()), r.max));
    let head = Rect::from_min_max(pos2(left, r.top()), r.left_bottom());
    whole.rect_filled(head, 0.0, th.panel);
    whole.rect_filled(r, 0.0, theme::mix(th.lane, th.panel, 0.4));
    whole.line_segment([pos2(left, r.top()), r.right_top()], Stroke::new(1.0, th.line));
    whole.text(head.left_center(), Align2::LEFT_CENTER, lane.name(), theme::body(theme::SIZE_SMALL), th.text2);
    let (lo, hi) = lane.range();
    for (v, y) in [(hi, r.top() + MARKER), (lo, r.bottom() - MARKER)] {
        let at = pos2(head.right() - theme::GRID, y);
        whole.text(at, Align2::RIGHT_CENTER, format!("{v:.0}"), theme::mono(theme::SIZE_SMALL), th.text3);
    }
    let p = ui.painter_at(r);
    let mut mesh = Mesh::default();
    let (a, b) = (ed.t_of(r.left() - MARKER), ed.t_of(r.right() + MARKER));
    let mut value: Option<Option<f32>> = None;
    for c in clips {
        for n in c.midi.notes.iter().filter(|n| visible(c, n)) {
            let t = c.origin + n.start;
            if t > b {
                break;
            }
            let picked = ed.picks.contains(&(c.id, n.id));
            if picked {
                let v = lane.get(n);
                value = Some(match value {
                    None => Some(v),
                    Some(x) => x.filter(|x| *x == v),
                });
            }
            if t < a {
                continue;
            }
            let x = ed.x_of(t);
            let y = lane_y(r, lane, lane.get(n));
            let color = if picked { th.text } else { note_color(&th, c.placement.clip.color, n, c.editable) };
            mesh.add_colored_rect(Rect::from_min_max(pos2(x, y), pos2(x + 1.0, r.bottom())), color);
            if lane == Lane::Velocity && n.deviation != 0 {
                let to = lane_y(r, lane, (n.velocity as f32 + n.deviation as f32).clamp(1.0, 127.0));
                let band = Rect::from_min_max(pos2(x - 1.5, y.min(to)), pos2(x + 2.5, y.max(to)));
                mesh.add_colored_rect(band, color.gamma_multiply(0.5));
            }
            let m = MARKER / 2.0;
            mesh.add_colored_rect(Rect::from_center_size(pos2(x + 0.5, y), vec2(2.0 * m, 2.0 * m)), color);
        }
    }
    p.add(mesh);
    // Value of the selected notes, when they share it.
    if let Some(Some(v)) = value {
        let at = pos2(head.left(), head.top() + MARKER);
        whole.text(at, Align2::LEFT_CENTER, format!("{v:.0}"), theme::mono(theme::SIZE_SMALL), th.text);
    }
}
