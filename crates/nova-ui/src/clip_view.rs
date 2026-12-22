//! The Clip View (`docs/spec/04-audio-warp.md` §2 and §3): properties of the selected clips on
//! the left, the sample of the first one on the right.

use egui::{Align2, Color32, CursorIcon, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{COLORS, MAX_CLIP_GAIN_DB, MIN_CLIP_GAIN_DB, Placement, PlacementId};
use nova_core::edit::{self, Edge};
use nova_core::notes::Window;
use nova_core::project::{Project, TickRange};
use nova_core::time::{Meter, SignatureChange, Ticks};
use nova_core::warp::{MAX_CLIP_BPM, MIN_CLIP_BPM};

use crate::app::Nova;
use crate::arrange::Selection;
use crate::commands::{self, SampleEdit};
use crate::keymap::{Action, Context};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{NumField, icon_button, small_toggle, toggle};

pub const DEFAULT_HEIGHT: f32 = 60.0 * theme::GRID;
pub const MIN_HEIGHT: f32 = 54.0 * theme::GRID;
pub const MAX_HEIGHT: f32 = 140.0 * theme::GRID;
const PANEL_WIDTH: f32 = 68.0 * theme::GRID;
pub(crate) const LABEL_WIDTH: f32 = 10.0 * theme::GRID;
const RULER_HEIGHT: f32 = 5.0 * theme::GRID;
const EDGE_GRAB: f32 = 1.5 * theme::GRID;
const FLAG: f32 = 2.0 * theme::GRID;
/// Closest zoom: this many points per file frame.
const MAX_PX_PER_FRAME: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Marker(PlacementId, Edge),
    Ruler { grab_y: f32, zoom0: f64, anchor: f64 },
}

/// View state of the Clip View: not part of the document, not undoable.
#[derive(Debug, Clone)]
pub struct ClipViewState {
    pub open: bool,
    pub height: f32,
    /// File frames per point.
    frames_per_px: f64,
    /// File frame at the left edge.
    scroll: f64,
    /// What the editor was last fitted to; a new clip or time selection fits again.
    shown: Option<(PlacementId, Option<TickRange>)>,
    zoom_back: Vec<(f64, f64)>,
    drag: Option<Drag>,
    /// Name being typed.
    name: Option<String>,
    width: f32,
}

impl Default for ClipViewState {
    fn default() -> Self {
        ClipViewState {
            open: false,
            height: DEFAULT_HEIGHT,
            frames_per_px: 100.0,
            scroll: 0.0,
            shown: None,
            zoom_back: Vec::new(),
            drag: None,
            name: None,
            width: 800.0,
        }
    }
}

impl ClipViewState {
    pub(crate) fn frames_per_px(&self) -> f64 {
        self.frames_per_px
    }

    pub(crate) fn x_of(&self, r: Rect, frame: f64) -> f32 {
        r.left() + ((frame - self.scroll) / self.frames_per_px) as f32
    }

    pub(crate) fn frame_of(&self, r: Rect, x: f32) -> f64 {
        self.scroll + (x - r.left()) as f64 * self.frames_per_px
    }

    fn fit(&mut self, a: f64, b: f64) {
        let len = (b - a).max(16.0);
        self.frames_per_px = len / (self.width.max(100.0) as f64 * 0.95);
        self.scroll = a - len * 0.025;
    }

    fn zoom_at(&mut self, r: Rect, x: f32, factor: f64, file_frames: f64) {
        let at = self.frame_of(r, x);
        // From a few points per frame out to twice the file.
        let widest = (2.0 * file_frames / r.width().max(1.0) as f64).max(1.0 / MAX_PX_PER_FRAME);
        self.frames_per_px = (self.frames_per_px / factor).clamp(1.0 / MAX_PX_PER_FRAME, widest);
        self.scroll = at - (x - r.left()) as f64 * self.frames_per_px;
    }
}

/// File frame an audio clip plays at `t`, when `t` lies in the clip.
fn frame_at_tick(p: &Project, c: &Placement, t: Ticks) -> Option<i64> {
    (t >= c.start && t <= c.end()).then(|| edit::frame_at(p, c, t).round() as i64)
}

fn select_range(nova: &Nova) -> Option<TickRange> {
    match &nova.arrange.selection {
        Selection::Range { range, .. } if !range.is_empty() => Some(*range),
        _ => None,
    }
}

/// Commands that mean something else when the Clip View has the keyboard. `false` when the
/// command is not one of them.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    if crate::clip_envelope::editing(nova).is_some() && crate::automation_lane::run(nova, action, None) {
        return true;
    }
    if crate::note_tools::run(nova, action) {
        return true;
    }
    let p = nova.project().clone();
    let ids = commands::clips_in_selection(nova);
    let first = ids.first().and_then(|id| edit::find(&p, *id)).map(|(_, c)| c.clone());
    match action {
        Action::Crop => report(nova, |n| commands::edit_samples(n, &ids, SampleEdit::Crop)),
        Action::Reverse => report(nova, |n| commands::edit_samples(n, &ids, SampleEdit::Reverse)),
        Action::ZoomToSelection => {
            if let Some(c) = first {
                let (a, b) = shown_region(&p, &c, select_range(nova));
                let v = &mut nova.clip_view;
                v.zoom_back.push((v.frames_per_px, v.scroll));
                v.fit(a, b);
            }
        }
        Action::ZoomBack => {
            let v = &mut nova.clip_view;
            if let Some((z, s)) = v.zoom_back.pop() {
                v.frames_per_px = z;
                v.scroll = s;
            }
        }
        _ => return false,
    }
    true
}

fn report(nova: &mut Nova, f: impl FnOnce(&mut Nova) -> Result<(), String>) {
    if let Err(e) = f(nova) {
        nova.view.message = e;
    }
}

/// File frames to fit: the time selection inside the clip, or the whole clip.
fn shown_region(p: &Project, c: &Placement, range: Option<TickRange>) -> (f64, f64) {
    let (mut a, mut b) = edit::source_region(p, c);
    if let Some(r) = range {
        a = frame_at_tick(p, c, r.start.max(c.start)).unwrap_or(a);
        b = frame_at_tick(p, c, r.end().min(c.end())).unwrap_or(b);
    }
    (a as f64, b as f64)
}

/// The top edge of a bottom panel resizes it.
pub fn resize_edge(ui: &mut Ui, rect: Rect, height: &mut f32, (min, max): (f32, f32)) {
    let grip = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + theme::GRID));
    let g = ui.interact(grip, ui.scope_id().with("panel-grip"), Sense::drag());
    let g = g.on_hover_cursor(CursorIcon::ResizeVertical);
    if g.dragged() {
        *height = (*height - g.drag_delta().y).clamp(min, max);
    }
}

pub fn show(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let rect = ui.max_rect();
    if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))) {
        nova.view.focus = Context::Clip;
    }
    ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, th.line));
    resize_edge(ui, rect, &mut nova.clip_view.height, (MIN_HEIGHT, MAX_HEIGHT));

    let p = nova.project().clone();
    let ids = commands::clips_in_selection(nova);
    let mut clips: Vec<Placement> = ids.iter().filter_map(|id| edit::find(&p, *id)).map(|(_, c)| c.clone()).collect();
    // Audio and MIDI clips have different properties: those like the first one are shown.
    let midi = clips.first().is_some_and(|c| c.clip.midi().is_some());
    clips.retain(|c| c.clip.midi().is_some() == midi);
    let Some(first) = clips.first().cloned() else {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, s::NO_CLIP, theme::body(theme::SIZE_BODY), th.text3);
        return;
    };

    let inner = rect.shrink2(vec2(theme::GRID * 2.0, theme::GRID * 2.0));
    let panel = Rect::from_min_size(inner.min, vec2(PANEL_WIDTH, inner.height()));
    let editor = Rect::from_min_max(pos2(panel.right() + theme::GRID * 2.0, inner.top()), inner.max);
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(panel).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(panel.expand(1.0));
    if midi {
        let shown = crate::note_editor::clips(nova);
        crate::note_tools::tabs(nova, &mut child);
        if nova.notes.tools.tab == crate::note_tools::Tab::Clip {
            properties(nova, &mut child, &p, &clips);
            crate::note_tools::scale_row(nova, &mut child, &shown);
        } else if nova.notes.tools.tab == crate::note_tools::Tab::Envelopes {
            crate::clip_envelope::panel(nova, &mut child);
        } else {
            crate::note_tools::panel(nova, &mut child, &shown);
        }
        crate::note_editor::show(nova, ui, editor);
        return;
    }
    child.horizontal(|ui| {
        for (on, text) in [(false, s::TAB_CLIP), (true, s::TAB_ENVELOPES)] {
            let there = nova.automation.clip.audio == on;
            if small_toggle(ui, there, text, &s::show_tab(text), th.accent, &s::show_tab(text)).clicked() {
                nova.automation.clip.audio = on;
            }
        }
    });
    if nova.automation.clip.audio {
        crate::clip_envelope::panel(nova, &mut child);
    } else {
        properties(nova, &mut child, &p, &clips);
    }

    nova.clip_view.width = editor.width();
    let range = select_range(nova);
    if nova.clip_view.drag.is_none() && nova.clip_view.shown != Some((first.id, range)) {
        let (a, b) = shown_region(&p, &first, range);
        nova.clip_view.fit(a, b);
        nova.clip_view.zoom_back.clear();
        nova.clip_view.shown = Some((first.id, range));
    }
    sample_editor(nova, ui, editor, &p, &first);
}

fn properties(nova: &mut Nova, ui: &mut Ui, p: &Project, clips: &[Placement]) {
    let th = Theme::current(ui.ctx());
    let ids: Vec<PlacementId> = clips.iter().map(|c| c.id).collect();
    let first = &clips[0];
    ui.spacing_mut().item_spacing = vec2(theme::GRID, theme::GRID);

    ui.horizontal(|ui| {
        let on = clips.iter().all(|c| c.clip.active);
        if toggle(ui, on, icon::POWER, s::CLIP_ACTIVATOR, th.accent, s::CLIP_ACTIVATOR).clicked() {
            nova.history.edit(s::UNDO_DEACTIVATE, |p| edit::update_clips(p, &ids, |c, _| c.active = !on));
        }
        color_menu(nova, ui, clips, &ids);
        if clips.len() > 1 {
            // Several clips: their number instead of a name.
            ui.label(egui::RichText::new(s::clips_selected(clips.len())).color(th.text));
            return;
        }
        let mut text = nova.clip_view.name.clone().unwrap_or_else(|| first.clip.name.clone());
        let te = ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY));
        te.widget_info(|| {
            let mut w = WidgetInfo::labeled(Role::TextInput, true, s::CLIP_NAME);
            w.current_text_value = Some(text.clone());
            w
        });
        if te.lost_focus() {
            nova.clip_view.name = None;
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if !esc && text != first.clip.name {
                nova.history.edit(s::UNDO_RENAME_CLIP, |p| edit::update_clips(p, &ids, |c, _| c.name = text.clone()));
            }
        } else if te.has_focus() {
            nova.clip_view.name = Some(text);
        } else {
            nova.clip_view.name = None;
        }
    });

    if let Some(m) = first.clip.midi() {
        if clips.len() == 1 {
            window_rows(nova, ui, p, first, m.window, None);
        }
        return;
    }
    if clips.len() == 1 {
        let (a, b) = edit::source_region(p, first);
        for (edge, frame) in [(Edge::Start, a), (Edge::End, b)] {
            match &first.clip.warp {
                Some(w) => beat_edge_row(nova, ui, p, first, edge, w.start),
                None => edge_row(nova, ui, p, first, edge, frame),
            }
        }
    }
    warp_row(nova, ui, p, clips, &ids);
    gain_row(nova, ui, clips, &ids);

    ui.horizontal(|ui| {
        for (glyph, name, kind) in
            [(icon::FLIP_HORIZONTAL, s::REVERSE, SampleEdit::Reverse), (icon::CROP, s::CROP_SAMPLE, SampleEdit::Crop)]
        {
            if icon_button(ui, glyph, name, None, name).clicked() {
                report(nova, |n| commands::edit_samples(n, &ids, kind));
            }
        }
        if icon_button(ui, icon::SWAP, s::REPLACE_FILE, None, s::REPLACE_FILE).clicked()
            && let Some(path) =
                rfd::FileDialog::new().add_filter(s::AUDIO_FILES, &nova_io::decode::EXTENSIONS).pick_file()
        {
            report(nova, |n| commands::replace_file(n, &ids, &path));
        }
    });

    if clips.len() == 1
        && let Some(a) = first.clip.audio().and_then(|(a, _)| p.assets.get(&a))
    {
        let file = std::path::Path::new(&a.path).file_name().map(|f| f.to_string_lossy().into_owned());
        let font = theme::body(theme::SIZE_SMALL);
        let name = egui::RichText::new(file.unwrap_or_default()).font(font.clone()).color(th.text2);
        ui.add(egui::Label::new(name).truncate()).on_hover_text(&a.path);
        ui.label(egui::RichText::new(s::file_format(a.rate, a.channels)).font(font).color(th.text3));
    }
}

fn color_menu(nova: &mut Nova, ui: &mut Ui, clips: &[Placement], ids: &[PlacementId]) {
    let th = Theme::current(ui.ctx());
    let swatch = |ui: &mut Ui, colors: &[u8], name: &str| {
        let (r, resp) = ui.allocate_exact_size(vec2(theme::CONTROL_HEIGHT, theme::CONTROL_HEIGHT), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        // Differing colours show as stripes.
        let w = r.width() / colors.len().max(1) as f32;
        for (i, c) in colors.iter().enumerate() {
            let x = r.left() + i as f32 * w;
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(x, r.top()), pos2(x + w, r.bottom())),
                if colors.len() == 1 { theme::RADIUS } else { 0 },
                theme::track_color(*c),
            );
        }
        if resp.hovered() {
            ui.painter().rect_stroke(r, theme::RADIUS, Stroke::new(1.0, th.text), egui::StrokeKind::Inside);
        }
        resp
    };
    let mut colors: Vec<u8> = clips.iter().map(|c| c.clip.color).collect();
    colors.sort_unstable();
    colors.dedup();
    let r = swatch(ui, &colors, s::CLIP_COLOR).on_hover_text(s::CLIP_COLOR);
    egui::Popup::menu(&r).show(|ui| {
        egui::Grid::new("clip-colors").spacing(vec2(theme::GRID, theme::GRID)).show(ui, |ui| {
            for i in 0..COLORS {
                if swatch(ui, &[i], &s::color_name(i)).clicked() {
                    nova.history.edit(s::UNDO_CLIP_COLOR, |p| edit::update_clips(p, ids, |c, _| c.color = i));
                    ui.close();
                }
                if i % 8 == 7 {
                    ui.end_row();
                }
            }
        });
    });
}

pub(crate) fn row_label(ui: &mut Ui, text: &str) {
    let th = Theme::current(ui.ctx());
    let (r, _) = ui.allocate_exact_size(vec2(LABEL_WIDTH, theme::CONTROL_HEIGHT), Sense::hover());
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, theme::body(theme::SIZE_BODY), th.text2);
}

/// Start or End of an unwarped clip, in minutes, seconds and milliseconds of its file.
fn edge_row(nova: &mut Nova, ui: &mut Ui, p: &Project, c: &Placement, edge: Edge, frame: i64) {
    let rate = c.clip.audio().and_then(|(a, _)| p.assets.get(&a)).map_or(48_000, |a| a.rate) as f64;
    let (title, names) = match edge {
        Edge::Start => (s::CLIP_START, s::CLIP_START_FIELDS),
        Edge::End => (s::CLIP_END, s::CLIP_END_FIELDS),
    };
    let total_ms = (frame as f64 / rate * 1e3).round() as i64;
    let parts = [total_ms / 60_000, total_ms / 1_000 % 60, total_ms % 1_000];
    let scale = [60_000i64, 1_000, 1];
    ui.horizontal(|ui| {
        row_label(ui, title);
        for i in 0..3 {
            let (max, chars) = [(999.0, 3), (59.0, 2), (999.0, 3)][i];
            let text = if i == 0 { parts[i].to_string() } else { format!("{:0chars$}", parts[i]) };
            let out = NumField::new(names[i], parts[i] as f64, 0.0, max).chars(chars).text(text).show(ui);
            if out.began {
                nova.history.begin_gesture(s::UNDO_CLIP_REGION);
            }
            if let Some(v) = out.value {
                // The change is added to the exact frame, so hidden sub-millisecond digits stay.
                let ms = (v as i64 - parts[i]) * scale[i];
                let to = frame + (ms as f64 / 1e3 * rate).round() as i64;
                nova.history.edit(s::UNDO_CLIP_REGION, |p| edit::set_source_edge(p, c.id, edge, to));
            }
            if out.ended {
                nova.history.end_gesture();
            }
        }
        set_button(nova, ui, p, c, edge);
    });
}

/// "Set": the edge goes to the playback position, or to the insert marker when stopped.
fn set_button(nova: &mut Nova, ui: &mut Ui, p: &Project, c: &Placement, edge: Edge) {
    let at = frame_at_tick(p, c, nova.shown_position());
    let b = egui::Button::new(s::SET).min_size(vec2(0.0, theme::CONTROL_HEIGHT));
    if ui.add_enabled(at.is_some(), b).on_hover_text(s::SET_TIP).clicked()
        && let Some(f) = at
    {
        nova.history.edit(s::UNDO_CLIP_REGION, |p| edit::set_source_edge(p, c.id, edge, f));
    }
}

/// Bars and beats of a clip: the signature at its place in the song, from its own zero.
pub(crate) fn clip_meter(p: &Project, c: &Placement) -> Meter {
    Meter { changes: vec![SignatureChange { at: Ticks::ZERO, signature: p.meter.signature_at(c.start) }] }
}

/// Start or End of a warped clip, in bars, beats and sixteenths of its own time.
fn beat_edge_row(nova: &mut Nova, ui: &mut Ui, p: &Project, c: &Placement, edge: Edge, start: Ticks) {
    let (title, names, at) = match edge {
        Edge::Start => (s::CLIP_START, s::CLIP_START_BEATS, start),
        Edge::End => (s::CLIP_END, s::CLIP_END_BEATS, start + c.len),
    };
    ui.horizontal(|ui| {
        row_label(ui, title);
        let (new, began, ended) = crate::control_bar::position_fields(ui, &clip_meter(p, c), at, names, true);
        if began {
            nova.history.begin_gesture(s::UNDO_CLIP_REGION);
        }
        if let Some(t) = new {
            let to = c.start + (t - start);
            let min = Ticks::beat(16).min(c.len);
            nova.history.edit(s::UNDO_CLIP_REGION, |p| edit::resize(p, c.id, edge, to, min));
        }
        if ended {
            nova.history.end_gesture();
        }
        set_button(nova, ui, p, c, edge);
    });
}

/// Start, end and loop of a MIDI clip.
/// Start and loop of a clip, or of one of its envelopes that has its own.
pub(crate) fn window_rows(
    nova: &mut Nova,
    ui: &mut Ui,
    p: &Project,
    c: &Placement,
    w: Window,
    own: Option<nova_core::clip_envelope::ClipParam>,
) {
    let meter = clip_meter(p, c);
    let change = |nova: &mut Nova, (began, ended): (bool, bool), new: Option<Window>| {
        if began {
            nova.history.begin_gesture(s::UNDO_CLIP_LOOP);
        }
        if let Some(new) = new {
            nova.history.edit(s::UNDO_CLIP_LOOP, |p| crate::clip_envelope::set_window(p, c.id, own, new));
        }
        if ended {
            nova.history.end_gesture();
        }
    };
    if w.looped || own.is_some() {
        ui.horizontal(|ui| {
            row_label(ui, s::CLIP_START);
            let (new, began, ended) =
                crate::control_bar::position_fields(ui, &meter, w.start, s::CLIP_START_BEATS, true);
            // Past the loop's end, the loop would never play.
            let new = new.map(|t| Window { start: if w.looped { t.min(w.brace.end() - Ticks(1)) } else { t }, ..w });
            change(nova, (began, ended), new);
        });
    } else {
        for edge in [Edge::Start, Edge::End] {
            beat_edge_row(nova, ui, p, c, edge, w.start);
        }
    }
    ui.horizontal(|ui| {
        let b = egui::Button::selectable(w.looped, s::CLIP_LOOP)
            .frame_when_inactive(true)
            .min_size(vec2(LABEL_WIDTH, theme::CONTROL_HEIGHT));
        let r = ui.add(b);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, s::CLIP_LOOP_TIP));
        if r.on_hover_text(s::CLIP_LOOP_TIP).clicked() {
            change(nova, (false, false), Some(Window { looped: !w.looped, ..w }));
        }
    });
    ui.horizontal(|ui| {
        row_label(ui, s::CLIP_LOOP_START);
        let (new, began, ended) =
            crate::control_bar::position_fields(ui, &meter, w.brace.start, s::CLIP_LOOP_START_BEATS, true);
        change(nova, (began, ended), new.map(|start| Window { brace: TickRange { start, ..w.brace }, ..w }));
    });
    ui.horizontal(|ui| {
        row_label(ui, s::CLIP_LOOP_LEN);
        let sig = meter.signature_at(Ticks::ZERO);
        let unit = [sig.bar_len(), Ticks::beat(sig.denominator), Ticks::beat(16)];
        let parts = crate::control_bar::length_parts(w.brace.len, sig);
        for i in 0..3 {
            let out = NumField::new(s::CLIP_LOOP_LENGTH[i], parts[i] as f64, 0.0, 9_999.0).chars([4, 2, 2][i]).show(ui);
            let new = out.value.map(|v| {
                let len = Ticks(w.brace.len.0 + (v as i64 - parts[i]) * unit[i].0).max(Ticks::beat(32));
                Window { brace: TickRange { len, ..w.brace }, ..w }
            });
            change(nova, (out.began, out.ended), new);
        }
    });
}

/// Warp switch and, for a warped clip, its tempo and mode.
fn warp_row(nova: &mut Nova, ui: &mut Ui, p: &Project, clips: &[Placement], ids: &[PlacementId]) {
    let th = Theme::current(ui.ctx());
    let on = clips.iter().all(|c| c.clip.warp.is_some());
    ui.horizontal(|ui| {
        let b = egui::Button::selectable(on, s::WARP)
            .frame_when_inactive(true)
            .min_size(vec2(LABEL_WIDTH, theme::CONTROL_HEIGHT));
        if ui.add(b).on_hover_text(s::WARP_TIP).clicked() {
            nova.history.edit(s::UNDO_WARP, |p| ids.iter().for_each(|id| edit::set_warp(p, *id, !on)));
        }
        let first = &clips[0];
        let info = first.clip.audio().and_then(|(a, _)| p.assets.get(&a));
        let (Some(w), Some(a), true) = (&first.clip.warp, info, on) else { return };
        let bpm = w.map.bpm(a.rate);
        let set = |nova: &mut Nova, bpm: f64| {
            nova.history.edit(s::UNDO_CLIP_BPM, |p| ids.iter().for_each(|id| edit::set_clip_bpm(p, *id, bpm)));
        };
        let out = NumField::new(s::CLIP_BPM_LABEL, bpm, MIN_CLIP_BPM, MAX_CLIP_BPM)
            .default_value(p.tempo.bpm_at(first.start))
            .decimals(2)
            .chars(6)
            .show(ui);
        if out.began {
            nova.history.begin_gesture(s::UNDO_CLIP_BPM);
        }
        if let Some(v) = out.value {
            set(nova, v);
        }
        if out.ended {
            nova.history.end_gesture();
        }
        let _ = out.response.on_hover_text(s::CLIP_BPM);
        for (text, name, k) in [("÷2", s::HALVE_BPM, 0.5), ("×2", s::DOUBLE_BPM, 2.0)] {
            let r = ui.add(egui::Button::new(text).min_size(vec2(0.0, theme::CONTROL_HEIGHT)));
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if r.on_hover_text(name).clicked() {
                set(nova, bpm * k);
            }
        }
        // The only mode for now: a label, not a menu with one entry.
        ui.label(egui::RichText::new(s::WARP_MODE_RE_PITCH).color(th.text2));
    });
}

fn gain_text(db: f32) -> String {
    if db <= MIN_CLIP_GAIN_DB { "-inf".to_owned() } else { format!("{db:.1}") }
}

fn gain_row(nova: &mut Nova, ui: &mut Ui, clips: &[Placement], ids: &[PlacementId]) {
    let lo = clips.iter().map(|c| c.clip.gain_db).fold(f32::MAX, f32::min);
    let hi = clips.iter().map(|c| c.clip.gain_db).fold(f32::MIN, f32::max);
    let text = if lo == hi { gain_text(lo) } else { format!("{} .. {}", gain_text(lo), gain_text(hi)) };
    ui.horizontal(|ui| {
        row_label(ui, s::GAIN);
        let out = NumField::new(s::CLIP_GAIN, hi as f64, MIN_CLIP_GAIN_DB as f64, MAX_CLIP_GAIN_DB as f64)
            .default_value(0.0)
            .step(0.5)
            .decimals(1)
            .chars(if lo == hi { 6 } else { 14 })
            .text(text)
            .show(ui);
        if out.began {
            nova.history.begin_gesture(s::UNDO_CLIP_GAIN);
        }
        if let Some(v) = out.value {
            // Dragging moves every clip by the same amount; a typed or default value sets all.
            let relative = out.response.dragged();
            nova.history.edit(s::UNDO_CLIP_GAIN, |p| {
                edit::update_clips(p, ids, |c, _| {
                    let db = if relative { c.gain_db + v as f32 - hi } else { v as f32 };
                    c.gain_db = db.clamp(MIN_CLIP_GAIN_DB, MAX_CLIP_GAIN_DB);
                });
            });
        }
        if out.ended {
            nova.history.end_gesture();
        }
        ui.label(egui::RichText::new(s::DB).color(Theme::current(ui.ctx()).text3));
    });
}

fn sample_editor(nova: &mut Nova, ui: &mut Ui, r: Rect, p: &Project, c: &Placement) {
    let th = Theme::current(ui.ctx());
    let ruler = Rect::from_min_max(r.min, pos2(r.right(), r.top() + RULER_HEIGHT));
    let wave = Rect::from_min_max(pos2(r.left(), ruler.bottom()), r.max);
    let painter = ui.painter_at(r);
    painter.rect_filled(ruler, 0.0, th.raised);
    painter.rect_filled(wave, 0.0, th.lane);
    let Some((asset, _)) = c.clip.audio() else { return };
    let Some(info) = p.assets.get(&asset) else { return };
    let file_frames = info.frames as f64;
    let rate = info.rate as f64;

    ruler_input(nova, ui, ruler, p, c, file_frames);
    let region = edit::source_region(p, c);
    let enveloped = crate::clip_envelope::shown(nova).is_some();
    let resp = wave_input(nova, ui, wave, c, region, file_frames, !enveloped);
    if enveloped {
        crate::clip_envelope::edit(nova, ui, &resp, wave);
    }
    // The region after this frame's input.
    let now = nova.project().clone();
    let Some((_, c)) = edit::find(&now, c.id) else { return };
    let region = edit::source_region(&now, c);
    let v = &nova.clip_view;

    for (frame, label) in ruler_lines(&now, c, v, r, rate, file_frames) {
        let x = v.x_of(r, frame);
        painter.line_segment([pos2(x, ruler.top()), pos2(x, ruler.bottom())], Stroke::new(1.0, th.text3));
        painter.line_segment([pos2(x, wave.top()), pos2(x, wave.bottom())], Stroke::new(1.0, th.line));
        let at = pos2(x + theme::GRID, ruler.center().y);
        painter.text(at, Align2::LEFT_CENTER, label, theme::mono(theme::SIZE_SMALL), th.text2);
    }

    // The whole file; what the clip does not play is dimmed.
    let (_, _, wave_color) = crate::arrange::clip_colors(&th, c.clip.color, c.clip.active, false);
    let file = Rect::from_min_max(pos2(v.x_of(r, 0.0), wave.top()), pos2(v.x_of(r, file_frames), wave.bottom()));
    let vis = file.intersect(wave);
    match nova.media.peaks(asset) {
        Some(peaks) if vis.width() > 0.0 => crate::arrange::cpu_waveform(
            &painter.with_clip_rect(vis),
            peaks,
            file,
            file,
            vis,
            0,
            v.frames_per_px,
            c.clip.gain(),
            wave_color,
            theme::mix(wave_color, Color32::WHITE, 0.25),
        ),
        Some(_) => {}
        None => {
            let msg = nova.media.error(asset).unwrap_or(s::ANALYZING);
            painter.text(wave.center(), Align2::CENTER_CENTER, msg, theme::body(theme::SIZE_BODY), th.text2);
        }
    }
    let (x0, x1) = (v.x_of(r, region.0 as f64), v.x_of(r, region.1 as f64));
    let dim = th.lane.gamma_multiply(0.7);
    painter.rect_filled(Rect::from_min_max(wave.min, pos2(x0.max(wave.left()), wave.bottom())), 0.0, dim);
    painter.rect_filled(Rect::from_min_max(pos2(x1.min(wave.right()), wave.top()), wave.max), 0.0, dim);
    for (x, dir) in [(x0, 1.0f32), (x1, -1.0)] {
        painter.line_segment([pos2(x, wave.top()), pos2(x, wave.bottom())], Stroke::new(1.0, th.accent));
        let flag = vec![pos2(x, wave.top()), pos2(x + dir * FLAG, wave.top() + FLAG / 2.0), pos2(x, wave.top() + FLAG)];
        painter.add(egui::Shape::convex_polygon(flag, th.accent, Stroke::NONE));
    }
    crate::clip_envelope::draw(nova, ui, wave);
    if nova.status.playing
        && let Some(f) = frame_at_tick(&now, c, nova.status.position)
    {
        let x = v.x_of(r, f as f64);
        painter.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, th.play));
    }
}

/// Ruler lines (file frame and label): minutes and seconds of the file, or bars and beats of
/// the clip when it is warped.
fn ruler_lines(
    p: &Project,
    c: &Placement,
    v: &ClipViewState,
    r: Rect,
    rate: f64,
    file_frames: f64,
) -> Vec<(f64, String)> {
    let min_px = 20.0 * theme::GRID as f64;
    let (first, last) = (v.scroll.max(0.0), v.frame_of(r, r.right()).min(file_frames));
    let mut out = Vec::new();
    if let Some(w) = &c.clip.warp {
        let meter = clip_meter(p, c);
        let sig = meter.signature_at(Ticks::ZERO);
        let bar = sig.bar_len();
        let frames_per_tick = file_frames / (w.map.time_at(file_frames) - w.map.time_at(0.0)).0.max(1) as f64;
        let step = [Ticks::beat(16), Ticks::beat(sig.denominator), bar]
            .into_iter()
            .chain((1..12).map(|k| Ticks(bar.0 << k)))
            .find(|t| t.0 as f64 * frames_per_tick / v.frames_per_px >= min_px)
            .unwrap_or(Ticks(bar.0 << 12));
        let end = w.map.time_at(last);
        let mut t = Ticks(w.map.time_at(first).0.div_euclid(step.0) * step.0);
        while t <= end {
            let bb = meter.to_bar_beat(t);
            let label = match step {
                x if x >= bar => bb.bar.to_string(),
                x if x == Ticks::beat(16) => bb.to_string(),
                _ => format!("{}.{}", bb.bar, bb.beat),
            };
            out.push((w.map.frame_at(t), label));
            t = t + step;
        }
        return out;
    }
    let px_per_sec = rate / v.frames_per_px;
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
        out.push((sec * rate, label));
        k += 1.0;
    }
    out
}

/// Ruler: vertical drag zooms, horizontal drag scrolls, a click plays from there.
fn ruler_input(nova: &mut Nova, ui: &mut Ui, r: Rect, p: &Project, c: &Placement, file_frames: f64) {
    let resp = ui.interact(r, ui.scope_id().with("clip-ruler"), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    let Some(pos) = resp.interact_pointer_pos() else { return };
    if resp.drag_started() {
        let v = &mut nova.clip_view;
        v.drag = Some(Drag::Ruler { grab_y: pos.y, zoom0: v.frames_per_px, anchor: v.frame_of(r, pos.x) });
    }
    if resp.dragged()
        && let Some(Drag::Ruler { grab_y, zoom0, anchor }) = nova.clip_view.drag
    {
        let v = &mut nova.clip_view;
        v.frames_per_px = zoom0;
        v.zoom_at(r, pos.x, 1.01f64.powf((pos.y - grab_y) as f64), file_frames);
        v.scroll = anchor - (pos.x - r.left()) as f64 * v.frames_per_px;
    }
    if resp.drag_stopped() {
        nova.clip_view.drag = None;
    }
    if resp.clicked() {
        let t = edit::tick_of_frame(p, c, nova.clip_view.frame_of(r, pos.x));
        if t >= c.start && t < c.end() {
            nova.audio.send(nova_engine::realtime::Command::Play(t));
        }
    }
}

/// Waveform: the Start and End `markers` drag, wheel and pinch scroll and zoom.
fn wave_input(
    nova: &mut Nova,
    ui: &mut Ui,
    r: Rect,
    c: &Placement,
    region: (i64, i64),
    file_frames: f64,
    markers: bool,
) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with("clip-wave"), Sense::click_and_drag());
    let v = &nova.clip_view;
    let (x0, x1) = (v.x_of(r, region.0 as f64), v.x_of(r, region.1 as f64));
    let hit = |x: f32| {
        // On a clip narrower than the grab zones, the side of the pointer decides.
        let (d0, d1) = ((x - x0).abs(), (x - x1).abs());
        if !markers || d0.min(d1) > EDGE_GRAB {
            None
        } else if d0 < d1 || (d0 == d1 && x < x0) {
            Some(Edge::Start)
        } else {
            Some(Edge::End)
        }
    };
    if resp.hover_pos().is_some_and(|pos| hit(pos.x).is_some()) || matches!(v.drag, Some(Drag::Marker(..))) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(edge) = hit(pos.x - resp.drag_delta().x)
        {
            nova.history.begin_gesture(s::UNDO_CLIP_REGION);
            nova.clip_view.drag = Some(Drag::Marker(c.id, edge));
        }
        if resp.dragged()
            && let Some(Drag::Marker(id, edge)) = nova.clip_view.drag
        {
            let to = nova.clip_view.frame_of(r, pos.x).round() as i64;
            nova.history.edit(s::UNDO_CLIP_REGION, |p| edit::set_source_edge(p, id, edge, to));
        }
    }
    if resp.drag_stopped() {
        if matches!(nova.clip_view.drag, Some(Drag::Marker(..))) {
            nova.history.end_gesture();
        }
        nova.clip_view.drag = None;
    }
    if resp.hovered() {
        let (scroll, zoom, pos) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
        let v = &mut nova.clip_view;
        if zoom != 1.0
            && let Some(pos) = pos
        {
            v.zoom_at(r, pos.x, zoom as f64, file_frames);
        } else {
            let d = if scroll.x != 0.0 { scroll.x } else { scroll.y };
            v.scroll -= d as f64 * v.frames_per_px;
        }
    }
    // Some of the file always stays in view.
    let v = &mut nova.clip_view;
    let page = r.width() as f64 * v.frames_per_px;
    v.scroll = v.scroll.clamp(-page * 0.9, (file_frames - page * 0.1).max(0.0));
    resp
}
