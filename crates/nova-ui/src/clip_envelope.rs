//! The Envelopes tab of the Clip View (`docs/spec/06-automation.md`, last part): what is
//! modulated, the region of the envelope, and its place in the editors. The editing itself is
//! in [`crate::automation_lane`].

use egui::{Painter, Rect, Response, Stroke, Ui, pos2, vec2};
use nova_core::arrangement::MAX_TRANSPOSE;
use nova_core::arrangement::{Placement, PlacementId, TrackId};
use nova_core::automation::ParamId;
use nova_core::clip_envelope::{ClipParam, Effect, MAX_CONTROLLER, MAX_SAMPLE_OFFSET, clip_window};
use nova_core::edit;
use nova_core::mixer::Pan;
use nova_core::notes::Window;
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_core::warp::WarpMode;

use crate::app::Nova;
use crate::automation::{self, Group};
use crate::automation_lane::{self as lane, Axis, Of, Row, Snap};
use crate::clip_view::{self, ClipViewState};
use crate::keymap::Context;
use crate::note_tools::Tab;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets;

/// Tabs of audio clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioTab {
    #[default]
    Clip,
    Envelopes,
    Quantize,
}

impl AudioTab {
    pub const ALL: [(AudioTab, &'static str); 3] =
        [(AudioTab::Clip, s::TAB_CLIP), (AudioTab::Envelopes, s::TAB_ENVELOPES), (AudioTab::Quantize, s::TAB_QUANTIZE)];
}

/// State of the tab: not part of the document.
#[derive(Debug, Clone, Default)]
pub struct ClipEnvelopeUi {
    /// Shown for audio clips; MIDI clips have [`Tab`].
    pub audio: AudioTab,
    /// Last choice for audio clips and for MIDI clips.
    chosen: [Option<ClipParam>; 2],
    /// "Only Show Adjusted Envelopes".
    only: bool,
    /// Time selected in the envelope.
    pub range: Option<TickRange>,
    /// Clip that `range` is about.
    of: Option<PlacementId>,
}

/// What can be chosen: a device, and its controls.
struct Entry {
    name: String,
    params: Vec<ClipParam>,
}

fn entries(nova: &Nova, p: &Project, track: TrackId, c: &Placement) -> Vec<Entry> {
    let mut out = if c.clip.midi().is_some() {
        let all =
            [ClipParam::Bend, ClipParam::Pressure].into_iter().chain((0..=MAX_CONTROLLER).map(ClipParam::Control));
        vec![Entry { name: s::MIDI_CTRL.to_owned(), params: all.collect() }]
    } else {
        vec![Entry { name: s::TAB_CLIP.to_owned(), params: of_clip(c.clip.warp.as_ref().map(|w| w.mode)) }]
    };
    let Some(t) = p.track(track) else { return out };
    let mut groups: Vec<Group> = automation::groups(nova, p, t);
    // Devices first, the mixer last.
    groups.rotate_left(1);
    for g in groups {
        let params = g.params.into_iter().filter(|id| id.modulation().is_some()).map(ClipParam::Track).collect();
        out.push(Entry { name: g.name, params });
    }
    out.retain(|e| !e.params.is_empty());
    out
}

/// The controls of an audio clip itself: those its warp mode has.
fn of_clip(warp: Option<WarpMode>) -> Vec<ClipParam> {
    let mut all = vec![ClipParam::Gain];
    if warp != Some(WarpMode::RePitch) {
        all.push(ClipParam::Transpose);
    }
    if warp == Some(WarpMode::Beats) {
        all.push(ClipParam::SampleOffset);
    }
    all
}

fn name(nova: &Nova, p: &Project, id: ClipParam) -> String {
    match id {
        ClipParam::Gain => s::CLIP_GAIN_ENVELOPE.to_owned(),
        ClipParam::Transpose => s::TRANSPOSITION.to_owned(),
        ClipParam::SampleOffset => s::SAMPLE_OFFSET.to_owned(),
        ClipParam::Bend => s::PITCH_BEND.to_owned(),
        ClipParam::Pressure => s::CHANNEL_PRESSURE.to_owned(),
        ClipParam::Control(n) => s::controller(n),
        ClipParam::Track(id) => automation::name(nova, p, id),
    }
}

/// How values of a parameter read: the number at the bottom and at the top, and a unit.
fn scale(id: ClipParam) -> (f64, f64, &'static str) {
    match id {
        ClipParam::Control(_) | ClipParam::Pressure => (0.0, 127.0, ""),
        ClipParam::Bend => (-8_192.0, 8_191.0, ""),
        ClipParam::Gain => (0.0, 100.0, " %"),
        ClipParam::Transpose => (-f64::from(MAX_TRANSPOSE), f64::from(MAX_TRANSPOSE), " st"),
        ClipParam::SampleOffset => (-MAX_SAMPLE_OFFSET, MAX_SAMPLE_OFFSET, "/16"),
        ClipParam::Track(id) => match id.modulation() {
            Some(Effect::Share) | None => (0.0, 100.0, " %"),
            Some(_) => (-100.0, 100.0, " %"),
        },
    }
}

pub fn text(id: ClipParam, v: f64) -> String {
    let (lo, hi, unit) = scale(id);
    let x = lo + v * (hi - lo);
    let x = if unit.is_empty() { x.round() } else { (x * 10.0).round() / 10.0 };
    format!("{}{unit}", if x == 0.0 { 0.0 } else { x })
}

pub fn parse(id: ClipParam, typed: &str) -> Option<f64> {
    let (lo, hi, _) = scale(id);
    automation::number(typed).map(|x| ((x - lo) / (hi - lo)).clamp(0.0, 1.0))
}

/// The clip whose envelopes the tab edits.
fn clip(nova: &Nova) -> Option<&Placement> {
    let p = nova.project();
    let ids = crate::commands::clips_in_selection(nova);
    let first = ids.iter().find_map(|id| edit::find(p, *id)).map(|(_, c)| c)?;
    if first.clip.midi().is_none() {
        return Some(first);
    }
    let shown = ids.iter().filter_map(|id| edit::find(p, *id)).map(|(_, c)| c);
    shown.filter(|c| c.clip.midi().is_some()).find(|c| Some(c.id) == nova.notes.active).or(Some(first))
}

/// The envelope in the editor, when the tab is open.
pub fn shown(nova: &Nova) -> Option<(PlacementId, ClipParam)> {
    if !nova.clip_view.open {
        return None;
    }
    let c = clip(nova)?;
    let midi = c.clip.midi().is_some();
    if !(if midi { nova.notes.tools.tab == Tab::Envelopes } else { nova.automation.clip.audio == AudioTab::Envelopes })
    {
        return None;
    }
    let (track, _) = edit::find_on_track(nova.project(), c.id)?;
    let all = entries(nova, nova.project(), track, c);
    let there = |id: &ClipParam| all.iter().any(|e| e.params.contains(id));
    let first = all.first().and_then(|e| e.params.first().copied());
    let id = nova.automation.clip.chosen[usize::from(midi)].filter(there).or(first)?;
    Some((c.id, id))
}

/// The same when the Clip View has the keyboard: commands are for it.
pub fn editing(nova: &Nova) -> Option<Of> {
    let (c, id) = shown(nova).filter(|_| nova.view.focus == Context::Clip)?;
    Some(Of::Clip(c, id))
}

/// An envelope with a region of its own, when it is the one shown for this clip.
pub fn own_window(nova: &Nova, id: PlacementId) -> Option<(ClipParam, Window)> {
    let (_, param) = shown(nova).filter(|x| x.0 == id)?;
    let (_, c) = edit::find(nova.project(), id)?;
    Some((param, c.clip.envelopes.get(param)?.window?))
}

/// Changes the region of an envelope, or that of its clip.
pub fn set_window(p: &mut Project, id: PlacementId, own: Option<ClipParam>, w: Window) {
    let Some(param) = own else { return edit::set_window(p, id, w) };
    edit::update_clips(p, &[id], |c, _| {
        if let Some(e) = c.envelopes.all.get_mut(&param) {
            e.window = Some(w);
        }
    });
}

/// Content of the clip that its envelope plays in one go.
pub fn region(nova: &Nova, id: PlacementId, param: ClipParam) -> TickRange {
    let Some((_, c)) = edit::find(nova.project(), id) else {
        return TickRange { start: Ticks::ZERO, len: Ticks::ZERO };
    };
    let w = c.clip.envelopes.get(param).and_then(|e| e.window).unwrap_or_else(|| clip_window(c));
    if w.looped { w.brace } else { TickRange { start: w.start, len: c.len } }
}

/// Content time where a clip starts.
pub fn start(nova: &Nova, id: PlacementId) -> Ticks {
    edit::find(nova.project(), id).map_or(Ticks::ZERO, |(_, c)| clip_window(c).start)
}

/// The Sample Editor as an axis: places of the file, seen from the content time of the clip.
#[derive(Debug)]
pub struct Sample<'a> {
    p: &'a Project,
    c: &'a Placement,
    v: &'a ClipViewState,
}

impl Sample<'_> {
    fn shift(&self) -> Ticks {
        self.c.start - self.c.clip.envelopes.start
    }

    /// Time of a warped clip where its envelopes are at zero.
    fn zero(&self) -> Option<Ticks> {
        self.c.clip.warp.as_ref().map(|w| w.start - self.c.clip.envelopes.start)
    }

    pub fn x_of(&self, r: Rect, t: Ticks) -> f32 {
        let ax = crate::sample_editor::Axis::new(self.v, self.c, r);
        match self.zero() {
            Some(zero) => ax.x_of(t + zero),
            None => ax.x_of_frame(edit::frame_at(self.p, self.c, t + self.shift())),
        }
    }

    pub fn t_of(&self, r: Rect, x: f32) -> Ticks {
        let ax = crate::sample_editor::Axis::new(self.v, self.c, r);
        match self.zero() {
            Some(zero) => ax.t_at(x) - zero,
            None => edit::tick_of_frame(self.p, self.c, ax.frame_at(x)) - self.shift(),
        }
    }
}

/// Editor time of the content of a MIDI clip.
fn origin(nova: &Nova, id: PlacementId) -> Ticks {
    crate::note_editor::clips(nova).iter().find(|c| c.id == id).map_or(Ticks::ZERO, |c| c.origin)
}

pub fn axis(nova: &Nova, area: Rect, id: PlacementId) -> Axis<'_> {
    match edit::find(nova.project(), id) {
        Some((_, c)) if c.clip.midi().is_none() => {
            Axis::Sample(Sample { p: nova.project(), c, v: &nova.clip_view }, area)
        }
        _ => Axis::Notes(&nova.notes, origin(nova, id)),
    }
}

pub fn snap(nova: &Nova, id: PlacementId) -> Snap {
    let first = Ticks(i64::MIN / 2);
    let p = nova.project();
    let grid = nova.notes.grid;
    match edit::find(p, id) {
        Some((_, c)) if c.clip.midi().is_none() => {
            let q = Ticks::quarters(1);
            let frames = || edit::frame_at(p, c, c.start + q) - edit::frame_at(p, c, c.start);
            let units = if c.clip.warp.is_some() { q.0 as f64 } else { frames() };
            let px = (units / nova.clip_view.units_per_px()) as f32;
            Snap { grid, px, meter: clip_view::clip_meter(p, c), origin: Ticks::ZERO, first }
        }
        _ => {
            let clips = crate::note_editor::clips(nova);
            let meter = crate::note_editor::meter(p, &clips);
            Snap { grid, px: nova.notes.px_per_quarter, meter, origin: origin(nova, id), first }
        }
    }
}

/// Ends of the region of an unlinked envelope.
pub fn draw_region(nova: &Nova, painter: &Painter, ax: &Axis, row: &Row, id: PlacementId, param: ClipParam) {
    let th = Theme::current(painter.ctx());
    let Some((_, c)) = edit::find(nova.project(), id) else { return };
    let Some(w) = c.clip.envelopes.get(param).and_then(|e| e.window) else { return };
    let mark = |t: Ticks, color| {
        let x = ax.x_of(t);
        painter.line_segment([pos2(x, row.rect.top()), pos2(x, row.rect.bottom())], Stroke::new(1.0, color));
    };
    mark(w.start, th.accent);
    if w.looped {
        mark(w.brace.start, th.modulation);
        mark(w.brace.end(), th.modulation);
        let y = row.rect.top() + theme::GRID / 2.0;
        let ends = [pos2(ax.x_of(w.brace.start), y), pos2(ax.x_of(w.brace.end()), y)];
        painter.line_segment(ends, Stroke::new(theme::GRID / 2.0, th.modulation));
    }
    if nova.status.playing {
        let rel = nova.status.position - c.start;
        if rel >= Ticks::ZERO && rel < c.len {
            mark(w.at(rel), th.play);
        }
    }
}

/// The envelope over an editor: input, then drawing.
pub fn edit(nova: &mut Nova, ui: &mut Ui, resp: &Response, area: Rect) {
    let Some((id, param)) = shown(nova) else { return };
    if nova.automation.clip.of != Some(id) {
        (nova.automation.clip.of, nova.automation.clip.range) = (Some(id), None);
    }
    let band = area.shrink2(vec2(0.0, 2.0 * theme::GRID));
    let row = Row { of: Of::Clip(id, param), rect: area, band, own: true };
    // A drag that began in the arrangement is not for here.
    lane::input(nova, ui, resp, area, &[row]);
    nova.automation.rows.push(row);
    resp.context_menu(|ui| {
        lane::menu(nova, ui);
    });
}

pub fn draw(nova: &Nova, ui: &Ui, area: Rect) {
    let Some((id, param)) = shown(nova) else { return };
    let band = area.shrink2(vec2(0.0, 2.0 * theme::GRID));
    let row = Row { of: Of::Clip(id, param), rect: area, band, own: true };
    let hover = ui.input(|i| i.pointer.hover_pos());
    lane::draw(nova, &ui.painter_at(area), nova.project(), area, &[row], hover);
}

/// The tab: device, control, and the region of the envelope.
pub fn panel(nova: &mut Nova, ui: &mut Ui) {
    let Some((id, param)) = shown(nova) else { return };
    let p = nova.project().clone();
    let Some((track, c)) = edit::find_on_track(&p, id) else { return };
    let th = Theme::current(ui.ctx());
    let midi = c.clip.midi().is_some();
    let all = entries(nova, &p, track, c);
    let adjusted = |id: &ClipParam| c.clip.envelopes.get(*id).is_some();
    let only = nova.automation.clip.only;
    let here = |e: &Entry| e.params.contains(&param);
    ui.spacing_mut().item_spacing = vec2(theme::GRID, theme::GRID);
    let mut chosen = None;
    // A dot stands before those that have an envelope.
    let entry = |ui: &mut Ui, on: bool, text: &str, dot: bool| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(2.0 * theme::GRID, theme::GRID), egui::Sense::hover());
            if dot {
                ui.painter().circle_filled(r.center(), theme::GRID / 2.0, th.modulation);
            }
            ui.radio(on, text).clicked()
        })
        .inner
    };
    let width = ui.available_width();
    for (label, tip, devices) in
        [(s::ENVELOPE_DEVICE, s::ENVELOPE_DEVICE_TIP, true), (s::ENVELOPE_CONTROL, s::ENVELOPE_CONTROL_TIP, false)]
    {
        ui.horizontal(|ui| {
            clip_view::row_label(ui, label);
            let text = match devices {
                true => all.iter().find(|e| here(e)).map_or(String::new(), |e| e.name.clone()),
                false => name(nova, &p, param),
            };
            let r = ui.scope(|ui| {
                widgets::menu_button(ui, &text, tip, width - clip_view::LABEL_WIDTH - 2.0 * theme::GRID, |ui| {
                    if ui.checkbox(&mut nova.automation.clip.only, s::ONLY_ADJUSTED).clicked() {
                        ui.close();
                    }
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(80.0 * theme::GRID).show(ui, |ui| {
                        if devices {
                            for e in all.iter().filter(|e| !only || here(e) || e.params.iter().any(adjusted)) {
                                let first = e.params.iter().find(|x| adjusted(x));
                                if entry(ui, here(e), &e.name, first.is_some()) {
                                    chosen = first.or(e.params.first()).copied();
                                    ui.close();
                                }
                            }
                        } else {
                            let of = all.iter().filter(|e| here(e)).flat_map(|e| &e.params);
                            for x in of.filter(|x| !only || **x == param || adjusted(x)) {
                                if entry(ui, *x == param, &name(nova, &p, *x), adjusted(x)) {
                                    chosen = Some(*x);
                                    ui.close();
                                }
                            }
                        }
                    });
                });
            });
            if !devices && adjusted(&param) {
                let at = r.response.rect.left_top() + vec2(theme::GRID / 2.0, theme::GRID / 2.0);
                ui.painter().circle_filled(at, theme::GRID / 2.0, th.modulation);
            }
        });
    }
    if chosen.is_some() {
        nova.automation.clip.chosen[usize::from(midi)] = chosen;
        nova.automation.clip.range = None;
        return;
    }
    // A knob on one side has nowhere to go.
    if let Some(ParamId::Pan) = param.target()
        && p.track(track).is_some_and(|t| matches!(t.mixer.pan, Pan::Stereo(x) if x.abs() >= 1.0))
    {
        ui.label(egui::RichText::new(s::PAN_STUCK).color(th.text3));
    }
    let Some(e) = c.clip.envelopes.get(param) else { return };
    let linked = e.window.is_none();
    let text = if linked { s::LINKED } else { s::UNLINKED };
    let b = egui::Button::selectable(!linked, text)
        .frame_when_inactive(true)
        .min_size(vec2(clip_view::LABEL_WIDTH, theme::CONTROL_HEIGHT));
    let r = ui.add(b);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, !linked, s::UNLINK));
    if r.on_hover_text(s::UNLINK_TIP).clicked() {
        let w = linked.then(|| clip_window(c));
        nova.history.edit(s::UNDO_LINK, |p| {
            edit::update_clips(p, &[id], |c, _| {
                if let Some(e) = c.envelopes.all.get_mut(&param) {
                    e.window = w;
                }
            });
        });
    }
    if let Some(w) = e.window {
        clip_view::window_rows(nova, ui, &p, c, w, Some(param));
    }
}
