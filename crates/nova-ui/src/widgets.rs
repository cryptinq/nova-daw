//! Basic controls (`docs/spec/01-fenetre.md`, « Champs et potentiomètres »).

use egui::{Align2, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};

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
        NumField { label, value, min, max, default: min, step: 1.0, decimals: 0, chars: 3, enabled: true, text: None }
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
        let color = if self.enabled { th.text } else { th.text3 };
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
    let fill = if on {
        on_color
    } else if r.hovered() {
        th.raised.gamma_multiply(1.25)
    } else {
        th.raised
    };
    let fg = if on { th.on_accent } else { th.text2 };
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

/// A momentary button showing an icon.
pub fn icon_button(ui: &mut Ui, glyph: &str, name: &str, lit: Option<egui::Color32>, tip: &str) -> Response {
    let th = Theme::current(ui.ctx());
    let size = vec2(theme::CONTROL_HEIGHT + theme::GRID, theme::CONTROL_HEIGHT);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let fill = if r.is_pointer_button_down_on() {
        th.lane
    } else if r.hovered() {
        th.raised.gamma_multiply(1.25)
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
