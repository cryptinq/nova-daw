//! Basic controls (`docs/spec/01-fenetre.md`, « Champs et potentiomètres »).

use egui::{Align2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};

use crate::theme::{self, Theme};

const NUM_FOCUS: &str = "nova-num-field-focus";

/// Whether a numeric field has the keyboard focus.
pub fn num_field_focused(ctx: &egui::Context) -> bool {
    let id: Option<egui::Id> = ctx.data(|d| d.get_temp(egui::Id::unique(NUM_FOCUS)));
    id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
}

/// Pixels of vertical drag per step; Shift makes the drag this many times finer.
const PX_PER_STEP: f32 = 4.0;
const FINE: f32 = 8.0;

/// A numeric field: drag vertically, click and type, arrows, double-click or Delete for the
/// default value.
#[derive(Debug, Clone)]
pub struct NumField<'a> {
    pub label: &'a str,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Arrow-key and drag step.
    pub step: f64,
    pub decimals: usize,
    /// Width in characters.
    pub chars: usize,
    pub enabled: bool,
    /// Shown instead of the number (used by the position fields).
    pub text: Option<String>,
    pub color: Option<egui::Color32>,
}

/// What happened to a [`NumField`] this frame.
#[derive(Debug)]
pub struct NumOutput {
    pub response: Response,
    /// New value, already clamped.
    pub value: Option<f64>,
    /// A drag began: changes until `ended` form one undo step.
    pub began: bool,
    pub ended: bool,
}

#[derive(Debug, Clone, Default)]
struct DragState {
    start: f64,
    acc: f32,
}

impl<'a> NumField<'a> {
    pub fn new(label: &'a str, value: f64, min: f64, max: f64) -> Self {
        NumField {
            label,
            value,
            min,
            max,
            default: min,
            step: 1.0,
            decimals: 0,
            chars: 3,
            enabled: true,
            text: None,
            color: None,
        }
    }

    pub fn default_value(mut self, v: f64) -> Self {
        self.default = v;
        self
    }

    pub fn step(mut self, s: f64) -> Self {
        self.step = s;
        self
    }

    pub fn decimals(mut self, d: usize) -> Self {
        self.decimals = d;
        self
    }

    pub fn chars(mut self, c: usize) -> Self {
        self.chars = c;
        self
    }

    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }

    pub fn color(mut self, c: Option<egui::Color32>) -> Self {
        self.color = c;
        self
    }

    pub fn text(mut self, t: String) -> Self {
        self.text = Some(t);
        self
    }

    fn format(&self, v: f64) -> String {
        format!("{v:.*}", self.decimals)
    }

    fn clamp(&self, v: f64) -> f64 {
        let q = 10f64.powi(self.decimals as i32);
        ((v * q).round() / q).clamp(self.min, self.max)
    }

    pub fn show(self, ui: &mut Ui) -> NumOutput {
        let th = Theme::current(ui.ctx());
        let font = theme::mono(theme::SIZE_LARGE);
        let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let size = vec2(char_w * self.chars as f32 + 2.0 * theme::GRID, theme::CONTROL_HEIGHT);
        let id = ui.next_auto_id();
        let edit_id = id.with("edit");
        let editing: Option<String> = ui.data(|d| d.get_temp(edit_id));
        let mut out = NumOutput {
            response: ui.allocate_response(Vec2::ZERO, Sense::hover()),
            value: None,
            began: false,
            ended: false,
        };

        if let Some(mut buf) = editing {
            let te = egui::TextEdit::singleline(&mut buf)
                .font(font.clone())
                .desired_width(size.x - 2.0 * theme::GRID)
                .margin(vec2(theme::GRID, theme::GRID))
                .align(Align2::CENTER_CENTER);
            let r = ui.add_sized(size, te);
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if r.lost_focus() || enter || esc {
                ui.data_mut(|d| d.remove::<String>(edit_id));
                if !esc && let Ok(v) = buf.trim().replace(',', ".").parse::<f64>() {
                    out.value = Some(self.clamp(v));
                }
            } else {
                ui.data_mut(|d| d.insert_temp(edit_id, buf));
            }
            out.response = r;
            return out;
        }

        let sense = if self.enabled { Sense::click_and_drag() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(size, sense);
        let label = self.label.to_owned();
        let shown = self.text.clone().unwrap_or_else(|| self.format(self.value));
        let enabled = self.enabled;
        r.widget_info(|| {
            let mut w = WidgetInfo::labeled(Role::SpinButton, enabled, &label);
            w.current_text_value = Some(shown.clone());
            w.value = Some(self.value);
            w
        });
        crate::info::control(&r, &label, crate::strings::INFO_FIELD);
        let drag_id = id.with("drag");
        if r.drag_started() {
            ui.data_mut(|d| d.insert_temp(drag_id, DragState { start: self.value, acc: 0.0 }));
            out.began = true;
        }
        if r.dragged() {
            let fine = ui.input(|i| i.modifiers.shift);
            let mut st: DragState = ui.data(|d| d.get_temp(drag_id)).unwrap_or_default();
            st.acc -= r.drag_delta().y / if fine { FINE } else { 1.0 };
            let v = self.clamp(st.start + (st.acc / PX_PER_STEP).trunc() as f64 * self.step);
            if v != self.value {
                out.value = Some(v);
            }
            ui.data_mut(|d| d.insert_temp(drag_id, st));
        }
        if r.drag_stopped() {
            ui.data_mut(|d| d.remove::<DragState>(drag_id));
            out.ended = true;
        }
        if r.double_clicked() {
            out.value = Some(self.default);
        } else if r.clicked() {
            r.request_focus();
        }
        if r.has_focus() {
            // The arrows change the value instead of moving to the field above or below.
            let arrows = egui::EventFilter { vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, arrows));
            ui.data_mut(|d| d.insert_temp(egui::Id::unique(NUM_FOCUS), r.id));
            let (up, down, del, typed) = ui.input(|i| {
                let typed = i.events.iter().find_map(|e| match e {
                    egui::Event::Text(t) if t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') => {
                        Some(t.clone())
                    }
                    _ => None,
                });
                (
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::Delete),
                    typed,
                )
            });
            if up {
                out.value = Some(self.clamp(self.value + self.step));
            } else if down {
                out.value = Some(self.clamp(self.value - self.step));
            } else if del {
                out.value = Some(self.default);
            } else if let Some(t) = typed {
                ui.data_mut(|d| d.insert_temp(edit_id, t));
                ui.ctx().request_repaint();
            }
        }
        let focused = r.has_focus();
        let fill = if r.dragged() { th.lane } else { th.raised };
        let stroke = if focused || r.dragged() {
            th.accent
        } else if r.hovered() {
            th.text3
        } else {
            th.line
        };
        let p = ui.painter();
        p.rect(rect, theme::RADIUS, fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
        let color = self.color.unwrap_or(if self.enabled { th.text } else { th.text3 });
        p.text(rect.center(), Align2::CENTER_CENTER, &shown, font, color);
        out.response = r;
        out
    }
}

/// A two-state button with a text or icon label.
pub fn toggle(ui: &mut Ui, on: bool, glyph: &str, name: &str, on_color: egui::Color32, tip: &str) -> Response {
    let th = Theme::current(ui.ctx());
    let size = vec2(theme::CONTROL_HEIGHT + theme::GRID, theme::CONTROL_HEIGHT);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    crate::info::control(&r, name, tip);
    let fill = if on {
        on_color
    } else if r.hovered() {
        th.hover
    } else {
        th.raised
    };
    let fg = if on { th.ink(on_color) } else { th.text2 };
    let p = ui.painter();
    p.rect(rect, theme::RADIUS, fill, Stroke::new(1.0, if on { on_color } else { th.line }), StrokeKind::Inside);
    let font = if glyph.chars().count() == 1 && !glyph.is_ascii() {
        theme::icons(16.0)
    } else {
        theme::body(theme::SIZE_BODY)
    };
    p.text(rect.center(), Align2::CENTER_CENTER, glyph, font, fg);
    r.on_hover_text(tip)
}

/// The mouse was pressed on a panel itself, not on a menu or a window over it.
pub fn pressed_in(ui: &Ui, rect: egui::Rect) -> bool {
    let pos = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
    pos.is_some_and(|p| rect.contains(p) && ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id()))
}

/// A narrow toggle with a short text, for dense strips.
pub fn small_toggle(ui: &mut Ui, on: bool, text: &str, name: &str, on_color: egui::Color32, tip: &str) -> Response {
    let th = Theme::current(ui.ctx());
    let font = theme::body(theme::SIZE_SMALL);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, if on { th.ink(on_color) } else { th.text2 });
    let size = vec2(galley.size().x + 2.0 * theme::GRID, theme::CONTROL_HEIGHT - theme::GRID);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    crate::info::control(&r, name, tip);
    let fill = if on {
        on_color
    } else if r.hovered() {
        th.hover
    } else {
        th.raised
    };
    ui.painter().rect(rect, theme::RADIUS, fill, Stroke::new(1.0, th.line), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, th.text);
    r.on_hover_text(tip)
}

/// A momentary button showing an icon.
pub fn icon_button(ui: &mut Ui, glyph: &str, name: &str, lit: Option<egui::Color32>, tip: &str) -> Response {
    let th = Theme::current(ui.ctx());
    let size = vec2(theme::CONTROL_HEIGHT + theme::GRID, theme::CONTROL_HEIGHT);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    crate::info::control(&r, name, tip);
    let fill = if r.is_pointer_button_down_on() {
        th.lane
    } else if r.hovered() {
        th.hover
    } else {
        th.raised
    };
    let p = ui.painter();
    p.rect(rect, theme::RADIUS, fill, Stroke::new(1.0, th.line), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, glyph, theme::icons(16.0), lit.unwrap_or(th.text2));
    r.on_hover_text(tip)
}

/// Converts a linear peak to the meter's 0..1 scale: −60 dBFS to +6 dBFS.
pub fn meter_scale(peak: f32) -> f32 {
    if peak <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * peak.log10();
    ((db + 60.0) / 66.0).clamp(0.0, 1.0)
}

/// A horizontal stereo peak meter.
pub fn stereo_meter(ui: &mut Ui, peak: [f32; 2], name: &str, width: f32) -> Response {
    let th = Theme::current(ui.ctx());
    let (rect, r) = ui.allocate_exact_size(vec2(width, theme::CONTROL_HEIGHT), Sense::hover());
    let db = peak.iter().copied().fold(0.0f32, f32::max);
    let text = if db > 0.0 { format!("{:.1} dB", 20.0 * db.log10()) } else { "-inf dB".to_owned() };
    r.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Meter, true, name);
        w.current_text_value = Some(text.clone());
        w
    });
    let p = ui.painter();
    p.rect_filled(rect, theme::RADIUS, th.lane);
    let zero = rect.left() + rect.width() * meter_scale(1.0);
    let bar_h = (rect.height() - 3.0 * theme::GRID / 2.0) / 2.0;
    for (c, &pk) in peak.iter().enumerate() {
        let top = rect.top() + theme::GRID / 2.0 + c as f32 * (bar_h + theme::GRID / 2.0);
        let x = rect.left() + rect.width() * meter_scale(pk);
        let col = if pk >= 1.0 {
            th.meter_clip
        } else if pk >= 0.5 {
            th.meter_hot
        } else {
            th.meter
        };
        p.rect_filled(egui::Rect::from_min_max(pos2(rect.left(), top), pos2(x, top + bar_h)), 1.0, col);
    }
    p.line_segment([pos2(zero, rect.top()), pos2(zero, rect.bottom())], Stroke::new(1.0, th.text3));
    r.on_hover_text(text)
}

/// A control set by dragging vertically over its whole range: knob or fader. Positions run
/// from 0 to 1.
#[derive(Debug, Clone)]
pub struct Slide<'a> {
    pub label: &'a str,
    pub pos: f32,
    pub default: f32,
    /// Value as text, for the tooltip and assistive technology.
    pub text: String,
    pub enabled: bool,
}

#[derive(Debug)]
pub struct SlideOutput {
    pub response: Response,
    pub pos: Option<f32>,
    pub began: bool,
    pub ended: bool,
}

/// Points of drag for the whole range of a knob.
const KNOB_TRAVEL: f32 = 40.0 * theme::GRID;

impl Slide<'_> {
    fn interact(&self, ui: &mut Ui, size: Vec2, travel: f32) -> (egui::Rect, SlideOutput) {
        let sense = if self.enabled { Sense::click_and_drag() } else { Sense::click() };
        let (rect, r) = ui.allocate_exact_size(size, sense);
        let mut out = SlideOutput { pos: None, began: false, ended: false, response: r };
        let r = &out.response;
        r.widget_info(|| {
            let mut w = WidgetInfo::labeled(Role::Slider, self.enabled, self.label);
            w.current_text_value = Some(self.text.clone());
            w.value = Some(self.pos as f64);
            w
        });
        crate::info::control(r, self.label, crate::strings::INFO_FIELD);
        if !self.enabled {
            return (rect, out);
        }
        let id = r.id.with("slide");
        if r.drag_started() {
            ui.data_mut(|d| d.insert_temp(id, self.pos));
            out.began = true;
        }
        if r.dragged() {
            let fine = if ui.input(|i| i.modifiers.shift) { FINE } else { 1.0 };
            // Kept apart from the value, which may be rounded.
            let at: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(self.pos) - r.drag_delta().y / travel / fine;
            ui.data_mut(|d| d.insert_temp(id, at));
            out.pos = Some(at.clamp(0.0, 1.0));
        }
        if r.drag_stopped() {
            out.ended = true;
        }
        if r.double_clicked() {
            out.pos = Some(self.default);
        } else if r.clicked() {
            r.request_focus();
        }
        if r.has_focus() {
            // The arrows change the value instead of moving to the field above or below.
            let arrows = egui::EventFilter { vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, arrows));
            ui.data_mut(|d| d.insert_temp(egui::Id::unique(NUM_FOCUS), r.id));
            let (up, down, del) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::Delete),
                )
            });
            if up || down {
                out.pos = Some((self.pos + if up { 0.02 } else { -0.02 }).clamp(0.0, 1.0));
            } else if del {
                out.pos = Some(self.default);
            }
        }
        (rect, out)
    }

    /// A horizontal bar under its name, with the value on the right.
    pub fn bar(self, ui: &mut Ui, size: Vec2, color: egui::Color32) -> SlideOutput {
        let shown = self.label;
        self.short_bar(ui, size, color, shown)
    }

    /// The same, showing a shorter name.
    pub fn short_bar(self, ui: &mut Ui, size: Vec2, color: egui::Color32, shown: &str) -> SlideOutput {
        let th = Theme::current(ui.ctx());
        let (rect, mut out) = self.interact(ui, size, size.x);
        // Horizontal drags move it too; `interact` counts the vertical ones.
        if let Some(pos) = &mut out.pos
            && out.response.dragged()
        {
            let id = out.response.id.with("slide");
            let fine = if ui.input(|i| i.modifiers.shift) { FINE } else { 1.0 };
            let at: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(*pos) + out.response.drag_delta().x / size.x / fine;
            ui.data_mut(|d| d.insert_temp(id, at));
            *pos = at.clamp(0.0, 1.0);
        }
        let font = theme::body(theme::SIZE_SMALL);
        let mid = rect.top() + rect.height() * 0.45;
        let fg = if self.enabled { th.text } else { th.text3 };
        let value = ui.painter().layout_no_wrap(self.text.clone(), theme::mono(theme::SIZE_SMALL), th.text2);
        let left = (rect.width() - value.size().x - theme::GRID).max(rect.width() / 2.0);
        let mut job = egui::text::LayoutJob::simple_singleline(shown.to_owned(), font, fg);
        job.wrap = egui::text::TextWrapping::truncate_at_width(left);
        let name = ui.fonts_mut(|f| f.layout_job(job));
        let p = ui.painter_at(rect);
        p.galley(pos2(rect.left(), mid - name.size().y / 2.0), name, fg);
        let clip = egui::Rect::from_min_max(pos2(rect.left() + left, rect.top()), rect.max);
        let x = (rect.right() - value.size().x).max(clip.left());
        ui.painter_at(clip).galley(pos2(x, mid - value.size().y / 2.0), value, th.text2);
        let track = egui::Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.5 * theme::GRID), rect.max)
            .with_max_y(rect.bottom() - theme::GRID / 2.0);
        p.rect_filled(track, 1.0, th.lane);
        let on = if self.enabled { color } else { th.text3 };
        let x = egui::lerp(track.x_range(), self.pos.clamp(0.0, 1.0));
        p.rect_filled(track.with_max_x(x), 1.0, on);
        let hand = if out.response.has_focus() || out.response.dragged() { th.accent } else { th.text };
        let hand_x = x.clamp(track.left() + 1.0, track.right() - 1.0);
        p.line_segment([pos2(hand_x, track.top() - 1.0), pos2(hand_x, track.bottom() + 1.0)], Stroke::new(2.0, hand));
        out.response = out.response.on_hover_text(format!("{}: {}", self.label, self.text));
        out
    }

    /// A knob with an arc from the left end, or from the middle when `centred`.
    pub fn knob(self, ui: &mut Ui, centred: bool, color: egui::Color32) -> SlideOutput {
        let th = Theme::current(ui.ctx());
        let side = theme::CONTROL_HEIGHT;
        let (rect, mut out) = self.interact(ui, vec2(side, side), KNOB_TRAVEL);
        let (centre, radius) = (rect.center(), side / 2.0 - theme::GRID / 2.0);
        // From 7:30 to 4:30.
        let angle = |p: f32| (0.75 + 1.5 * p) * std::f32::consts::PI;
        let point = |p: f32, r: f32| centre + r * Vec2::angled(angle(p));
        let arc = |a: f32, b: f32| -> Vec<egui::Pos2> {
            (0..=24).map(|i| point(a + (b - a) * i as f32 / 24.0, radius)).collect()
        };
        let p = ui.painter();
        p.add(egui::Shape::line(arc(0.0, 1.0), Stroke::new(theme::GRID / 2.0, th.line)));
        let from = if centred { 0.5 } else { 0.0 };
        let on = if self.enabled { color } else { th.text3 };
        if self.pos != from {
            p.add(egui::Shape::line(arc(from, self.pos), Stroke::new(theme::GRID / 2.0, on)));
        }
        let hand = if !self.enabled {
            th.line
        } else if out.response.has_focus() || out.response.dragged() {
            th.accent
        } else {
            th.text
        };
        p.line_segment([point(self.pos, radius * 0.25), point(self.pos, radius * 0.8)], Stroke::new(1.5, hand));
        out.response = out.response.on_hover_text(format!("{}: {}", self.label, self.text));
        out
    }

    /// A vertical fader over its track's meter.
    pub fn fader(self, ui: &mut Ui, size: Vec2, meter: &MeterView, clips: bool) -> SlideOutput {
        let th = Theme::current(ui.ctx());
        let cap = 3.0 * theme::GRID;
        let (rect, mut out) = self.interact(ui, size, size.y - cap);
        let y = |pos: f32| rect.bottom() - cap / 2.0 - pos * (rect.height() - cap);
        let half = rect.width() / 2.0;
        let bars = egui::Rect::from_min_max(pos2(rect.left() + half + theme::GRID, rect.top()), rect.max);
        vertical_meter(ui, bars, meter, clips);
        let p = ui.painter();
        let x = rect.left() + half / 2.0;
        p.line_segment([pos2(x, y(0.0)), pos2(x, y(1.0))], Stroke::new(theme::GRID / 2.0, th.lane));
        // The default level.
        let zero = y(self.default);
        p.line_segment([pos2(rect.left(), zero), pos2(rect.left() + half, zero)], Stroke::new(1.0, th.text3));
        let handle = egui::Rect::from_center_size(pos2(x, y(self.pos)), vec2(half, cap));
        let edge = if out.response.has_focus() || out.response.dragged() {
            th.accent
        } else if out.response.hovered() {
            th.text2
        } else {
            th.text3
        };
        p.rect(handle, theme::RADIUS, th.raised, Stroke::new(1.0, edge), StrokeKind::Inside);
        p.line_segment([handle.left_center(), handle.right_center()], Stroke::new(1.0, th.text));
        out.response = out.response.on_hover_text(format!("{}: {}", self.label, self.text));
        out
    }
}

/// Levels of a track as shown: peaks fall slowly, the highest one stays until clicked.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeterView {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    pub highest: f32,
    pub load: f32,
    /// Hardest note started since the last frame.
    pub velocity: u8,
}

/// Peak and RMS, one bar per channel. Red above 0 dB only where the signal really clips.
pub fn vertical_meter(ui: &Ui, rect: egui::Rect, m: &MeterView, clips: bool) {
    let th = Theme::current(ui.ctx());
    let p = ui.painter();
    p.rect_filled(rect, 0.0, th.lane);
    let gap = 1.0;
    let w = (rect.width() - gap) / 2.0;
    let y = |v: f32| rect.bottom() - rect.height() * meter_scale(v);
    for c in 0..2 {
        let x = rect.left() + c as f32 * (w + gap);
        let bar = |v: f32| egui::Rect::from_min_max(pos2(x, y(v)), pos2(x + w, rect.bottom()));
        let color = if m.peak[c] >= 1.0 && clips {
            th.meter_clip
        } else if m.peak[c] >= 0.5 {
            th.meter_hot
        } else {
            th.meter
        };
        p.rect_filled(bar(m.peak[c]), 0.0, theme::mix(color, th.lane, 0.5));
        p.rect_filled(bar(m.rms[c].min(m.peak[c].max(m.rms[c]))), 0.0, color);
    }
    p.line_segment([pos2(rect.left(), y(1.0)), pos2(rect.right(), y(1.0))], Stroke::new(1.0, th.text3));
}

/// A button that opens a menu; its text is cut to the width.
/// The colours of tracks, clips and chains. Returns the one chosen.
pub fn color_grid(ui: &mut Ui, now: Option<u8>) -> Option<u8> {
    let th = Theme::current(ui.ctx());
    let mut chosen = None;
    egui::Grid::new("colors").spacing(vec2(theme::GRID, theme::GRID)).show(ui, |ui| {
        for i in 0..nova_core::arrangement::COLORS {
            let (r, resp) = ui.allocate_exact_size(egui::Vec2::splat(4.0 * theme::GRID), Sense::click());
            resp.widget_info(|| {
                WidgetInfo::selected(Role::Button, true, now == Some(i), crate::strings::color_name(i))
            });
            ui.painter().rect_filled(r, theme::RADIUS, theme::track_color(i));
            if resp.hovered() || now == Some(i) {
                ui.painter().rect_stroke(r, theme::RADIUS, Stroke::new(1.0, th.text), StrokeKind::Inside);
            }
            if resp.clicked() {
                chosen = Some(i);
            }
            if i % 8 == 7 {
                ui.end_row();
            }
        }
    });
    chosen
}

pub fn menu_button(ui: &mut Ui, text: &str, name: &str, width: f32, menu: impl FnOnce(&mut Ui)) {
    let label = egui::RichText::new(text).font(theme::body(theme::SIZE_SMALL));
    let size = vec2(width, theme::CONTROL_HEIGHT - theme::GRID);
    // The default padding would make the button taller than its line.
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = vec2(theme::GRID, 0.0);
            ui.spacing_mut().interact_size.y = size.y;
            ui.add_sized(size, egui::Button::new(label).truncate())
        })
        .inner;
    r.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Button, true, name);
        w.current_text_value = Some(text.to_owned());
        w
    });
    crate::info::control(&r, name, text);
    egui::Popup::menu(&r).show(menu);
    r.on_hover_text(format!("{name}: {text}"));
}

/// Whether something reads the window aloud: only then is what is drawn by hand told too.
pub fn read_aloud(ui: &Ui) -> bool {
    ui.ctx().accesskit_node_builder(ui.scope_id(), |_| ()).is_some()
}

/// Gives a name to something drawn by hand, which the mouse reaches through what is around it.
/// True when a screen reader asks to select it.
pub fn drawn_item(ui: &Ui, id: egui::Id, rect: Rect, name: String, selected: bool) -> bool {
    use egui::accesskit::{Action, Role};
    let r = ui.interact(rect, id, Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(Role::ListBoxOption, true, &name));
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_selected(selected);
        n.add_action(Action::Click);
    });
    ui.input(|i| i.has_accesskit_action_request(id, Action::Click))
}
