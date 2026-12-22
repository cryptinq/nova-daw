//! The Clip View (`docs/spec/04-audio-warp.md` §2 and §3): properties of the selected clips on
//! the left, the sample of the first one on the right.

use egui::{Align2, CursorIcon, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{COLORS, Placement, PlacementId};
use nova_core::edit::{self, Edge};
use nova_core::notes::Window;
use nova_core::project::{Project, TickRange};
use nova_core::time::{Meter, SignatureChange, Ticks};

use crate::app::Nova;
use crate::arrange::Selection;
use crate::clip_envelope::AudioTab;
use crate::commands::{self, SampleEdit};
use crate::keymap::{Action, Context};
use crate::sample_editor::Drag;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{NumField, small_toggle, toggle};

pub const DEFAULT_HEIGHT: f32 = 60.0 * theme::GRID;
pub const MIN_HEIGHT: f32 = 54.0 * theme::GRID;
pub const MAX_HEIGHT: f32 = 140.0 * theme::GRID;
const PANEL_WIDTH: f32 = 68.0 * theme::GRID;
const SOUND_WIDTH: f32 = 62.0 * theme::GRID;
pub(crate) const LABEL_WIDTH: f32 = 10.0 * theme::GRID;
/// Closest zoom: this many points per file frame.
const MAX_PX_PER_FRAME: f64 = 8.0;

/// View state of the Clip View: not part of the document, not undoable.
#[derive(Debug, Clone)]
pub struct ClipViewState {
    pub open: bool,
    /// In place of the arrangement.
    pub full: bool,
    pub height: f32,
    /// Units per point: file frames, or ticks of a warped clip (see `sample_editor::Axis`).
    per_px: f64,
    /// Unit at the left edge.
    scroll: f64,
    /// What the editor was last fitted to; a new clip, a new time selection or another unit
    /// fits again.
    pub(crate) shown: Option<(PlacementId, Option<TickRange>, bool)>,
    zoom_back: Vec<(f64, f64)>,
    pub(crate) drag: Option<Drag>,
    /// Insert marker and time selection of a warped clip, in its own time.
    pub cursor: Ticks,
    pub range: Option<TickRange>,
    /// Frames of the selected warp markers.
    pub picks: Vec<i64>,
    /// Frame of the last right click.
    pub(crate) spot: i64,
    /// Where the waveform was last drawn.
    pub wave: Rect,
    /// Name being typed.
    name: Option<String>,
    width: f32,
}

impl Default for ClipViewState {
    fn default() -> Self {
        ClipViewState {
            open: false,
            full: false,
            height: DEFAULT_HEIGHT,
            per_px: 100.0,
            scroll: 0.0,
            shown: None,
            zoom_back: Vec::new(),
            drag: None,
            cursor: Ticks::ZERO,
            range: None,
            picks: Vec::new(),
            spot: 0,
            wave: Rect::NOTHING,
            name: None,
            width: 800.0,
        }
    }
}

impl ClipViewState {
    pub(crate) fn units_per_px(&self) -> f64 {
        self.per_px
    }

    pub(crate) fn unit_of(&self, r: Rect, x: f32) -> f64 {
        self.scroll + (x - r.left()) as f64 * self.per_px
    }

    /// Where the waveform shows this time of a warped clip.
    pub fn x_of_time(&self, t: Ticks) -> f32 {
        self.wave.left() + ((t.0 as f64 - self.scroll) / self.per_px) as f32
    }

    fn fit(&mut self, (a, b): (f64, f64)) {
        let len = (b - a).max(16.0);
        self.per_px = len / (self.width.max(100.0) as f64 * 0.95);
        self.scroll = a - len * 0.025;
    }

    /// Zoom around `x` from `zoom0`. `ext`: both ends of the file, and units in a frame.
    pub(crate) fn zoom_from(&mut self, zoom0: f64, r: Rect, x: f32, factor: f64, ext: (f64, f64, f64)) {
        let at = self.unit_of(r, x);
        // From a few points per frame out to twice the file.
        let finest = ext.2 / MAX_PX_PER_FRAME;
        let widest = (2.0 * (ext.1 - ext.0) / r.width().max(1.0) as f64).max(finest);
        self.per_px = (zoom0 / factor).clamp(finest, widest);
        self.hold(r, x, at);
    }

    /// Scrolls so that `unit` is at `x`.
    pub(crate) fn hold(&mut self, r: Rect, x: f32, unit: f64) {
        self.scroll = unit - (x - r.left()) as f64 * self.per_px;
    }

    pub(crate) fn scroll_by(&mut self, px: f32) {
        self.scroll -= px as f64 * self.per_px;
    }

    /// Some of the file always stays in view.
    pub(crate) fn keep_in(&mut self, r: Rect, (a, b): (f64, f64)) {
        let page = r.width() as f64 * self.per_px;
        self.scroll = self.scroll.clamp(a - page * 0.9, (b - page * 0.1).max(a));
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
    if crate::sample_editor::run(nova, action) {
        return true;
    }
    match action {
        Action::Crop => report(nova, |n| commands::edit_samples(n, &ids, SampleEdit::Crop)),
        Action::Reverse => report(nova, |n| commands::edit_samples(n, &ids, SampleEdit::Reverse)),
        Action::ZoomToSelection => {
            if let Some(c) = first {
                let own = nova.clip_view.range.filter(|_| c.clip.warp.is_some());
                let to = own.map(|r| (r.start.0 as f64, r.end().0 as f64));
                let to = to.unwrap_or_else(|| shown_region(&p, &c, select_range(nova)));
                let v = &mut nova.clip_view;
                v.zoom_back.push((v.per_px, v.scroll));
                v.fit(to);
            }
        }
        Action::ZoomBack => {
            let v = &mut nova.clip_view;
            if let Some((z, s)) = v.zoom_back.pop() {
                v.per_px = z;
                v.scroll = s;
            }
        }
        _ => return false,
    }
    true
}

pub(crate) fn report(nova: &mut Nova, f: impl FnOnce(&mut Nova) -> Result<(), String>) {
    if let Err(e) = f(nova) {
        nova.view.message = e;
    }
}

/// What to fit, in units of the editor: the time selection inside the clip, or the whole clip.
fn shown_region(p: &Project, c: &Placement, range: Option<TickRange>) -> (f64, f64) {
    if let Some(w) = &c.clip.warp {
        let all = edit::source_region(p, c);
        let all = (w.map.time(all.0 as f64), w.map.time(all.1 as f64));
        let Some(r) = range else { return all };
        let at = |t: Ticks| w.window().at(t.clamp(c.start, c.end()) - c.start).0 as f64;
        let (a, b) = (at(r.start), at(r.end()));
        return if a < b { (a, b) } else { all };
    }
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
    crate::info::area(ui, rect, s::INFO_CLIP);
    if crate::widgets::pressed_in(ui, rect) {
        nova.view.focus = Context::Clip;
    }
    ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, th.line));
    if !nova.clip_view.full {
        resize_edge(ui, rect, &mut nova.clip_view.height, (MIN_HEIGHT, MAX_HEIGHT));
    }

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

    if first.clip.frozen.is_some() {
        if nova.view.focus == Context::Clip {
            nova.view.focus = Context::Arrangement;
        }
        let text = theme::body(theme::SIZE_BODY);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, s::TRACK_IS_FROZEN, text, th.text3);
        return;
    }

    let inner = rect.shrink2(vec2(theme::GRID * 2.0, theme::GRID * 2.0));
    let panel = Rect::from_min_size(inner.min, vec2(PANEL_WIDTH, inner.height()));
    let column = |ui: &mut Ui, r: Rect| {
        let mut child =
            ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(r.expand(1.0));
        child
    };
    // Audio clips have a second column for their sound.
    let sound = panel.translate(vec2(PANEL_WIDTH + theme::GRID * 2.0, 0.0)).with_max_x(panel.right() + SOUND_WIDTH);
    let left = if midi { panel } else { sound };
    let editor = Rect::from_min_max(pos2(left.right() + theme::GRID * 2.0, inner.top()), inner.max);
    let mut child = column(ui, panel);
    if midi {
        let shown = crate::note_editor::clips(nova);
        crate::note_tools::tabs(nova, &mut child);
        if nova.notes.tools.tab == crate::note_tools::Tab::Clip {
            scrolled(&mut child, "clip-properties", |ui| {
                properties(nova, ui, &p, &clips);
                crate::note_tools::scale_row(nova, ui, &shown);
            });
        } else if nova.notes.tools.tab == crate::note_tools::Tab::Envelopes {
            scrolled(&mut child, "clip-envelopes", |ui| crate::clip_envelope::panel(nova, ui));
        } else {
            crate::note_tools::panel(nova, &mut child, &shown);
        }
        crate::note_editor::show(nova, ui, editor);
        return;
    }
    child.horizontal(|ui| {
        for (tab, text) in AudioTab::ALL {
            let there = nova.automation.clip.audio == tab;
            if small_toggle(ui, there, text, &s::show_tab(text), th.accent, &s::show_tab(text)).clicked() {
                nova.automation.clip.audio = tab;
            }
        }
    });
    match nova.automation.clip.audio {
        AudioTab::Clip => scrolled(&mut child, "clip-properties", |ui| properties(nova, ui, &p, &clips)),
        AudioTab::Envelopes => {
            scrolled(&mut child, "clip-envelopes", |ui| crate::clip_envelope::panel(nova, ui));
        }
        AudioTab::Quantize => crate::note_tools::audio_quantize(nova, &mut child),
    }
    crate::audio_panel::show(nova, &mut column(ui, sound), &p, &clips, &ids);

    nova.clip_view.width = editor.width();
    let range = select_range(nova);
    let key = Some((first.id, range, first.clip.warp.is_some()));
    let v = &mut nova.clip_view;
    if v.drag.is_none() && v.shown != key {
        v.fit(shown_region(&p, &first, range));
        v.zoom_back.clear();
        if v.shown.map(|x| x.0) != Some(first.id) {
            v.range = None;
            v.picks.clear();
            v.cursor = first.clip.warp.as_ref().map_or(Ticks::ZERO, |w| w.start);
        }
        v.shown = key;
    }
    crate::sample_editor::show(nova, ui, editor, &p, &first);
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
        crate::grooves::clip_row(nova, ui, clips);
        return;
    }
    crate::grooves::clip_row(nova, ui, clips);
    let Some(a) = first.clip.audio().and_then(|(a, _)| p.assets.get(&a)).filter(|_| clips.len() == 1) else { return };
    match &first.clip.warp {
        Some(w) => {
            // Until it is used, the loop shown is the one that turning it on makes.
            let brace = if w.brace.is_empty() { TickRange { start: w.start, len: first.len } } else { w.brace };
            window_rows(nova, ui, p, first, Window { brace, ..w.window() }, None);
        }
        None => {
            let (a, b) = edit::source_region(p, first);
            edge_row(nova, ui, p, first, Edge::Start, a);
            edge_row(nova, ui, p, first, Edge::End, b);
        }
    }
    let file = std::path::Path::new(&a.path).file_name().map(|f| f.to_string_lossy().into_owned());
    let font = theme::body(theme::SIZE_SMALL);
    ui.horizontal(|ui| {
        let format = egui::RichText::new(s::file_format(a.rate, a.channels)).font(font.clone()).color(th.text3);
        let name = egui::RichText::new(file.unwrap_or_default()).font(font.clone()).color(th.text2);
        ui.label(format);
        ui.add(egui::Label::new(name).truncate()).on_hover_text(&a.path);
    });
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

fn scrolled(ui: &mut Ui, name: &str, body: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().id_salt(name).auto_shrink([false, false]).show(ui, body);
}

pub(crate) fn row_label(ui: &mut Ui, text: &str) {
    label(ui, text, LABEL_WIDTH);
}

pub(crate) fn label(ui: &mut Ui, text: &str, width: f32) {
    let th = Theme::current(ui.ctx());
    let (r, _) = ui.allocate_exact_size(vec2(width, theme::CONTROL_HEIGHT), Sense::hover());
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
