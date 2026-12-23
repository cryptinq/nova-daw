//! The window shown while Nova starts.

use egui::{Align2, Color32, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::strings as s;
use crate::theme::{self, Theme};

pub const SIZE: egui::Vec2 = vec2(560.0, 320.0);
const MARGIN: f32 = 7.0 * theme::GRID;
const LOGO: f32 = 168.0;

/// `part`, from 0 to 1, is what is done; `doing` says what is under way.
pub fn show(ui: &mut Ui, part: f32, doing: &str) {
    let th = Theme::DARK;
    let r = ui.max_rect();
    let p = ui.painter();
    p.rect_filled(r, 0.0, th.window);
    // A faint light behind the logo.
    let middle = pos2(r.left() + MARGIN + 0.62 * LOGO, r.center().y - 4.0 * theme::GRID);
    for i in 0..12 {
        let radius = LOGO * (1.3 - i as f32 * 0.09);
        p.circle_filled(middle, radius, th.accent.gamma_multiply(0.012));
    }
    p.rect_stroke(r, 0.0, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let logo = Rect::from_center_size(middle, vec2(LOGO, LOGO));
    p.image(logo_texture(ui.ctx()), logo, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

    let left = r.center().x + 2.0 * theme::GRID;
    let line = |y: f32, text: &str, font: egui::FontId, color: Color32| {
        p.text(pos2(left, middle.y + y), Align2::LEFT_CENTER, text, font, color);
    };
    line(-26.0, s::APP, theme::strong(60.0), th.text);
    line(20.0, s::WHAT_IT_IS, theme::body(15.0), th.text2);
    line(42.0, s::VERSION, theme::body(theme::SIZE_SMALL), th.text3);

    let bar = Rect::from_min_max(
        pos2(r.left() + MARGIN, r.bottom() - MARGIN),
        pos2(r.right() - MARGIN, r.bottom() - MARGIN + theme::GRID),
    );
    p.text(
        bar.left_top() - vec2(0.0, 2.0 * theme::GRID),
        Align2::LEFT_BOTTOM,
        doing,
        theme::body(theme::SIZE_SMALL),
        th.text3,
    );
    p.rect_filled(bar, 2.0, th.control);
    let done = Rect::from_min_size(bar.min, vec2(bar.width() * part.clamp(0.0, 1.0), bar.height()));
    p.rect_filled(done, 2.0, th.accent);
    let shown = ui.interact(bar, ui.scope_id().with("progress"), egui::Sense::hover());
    shown.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, doing);
        info.value = Some(f64::from(part * 100.0));
        info
    });
}

fn logo_texture(ctx: &egui::Context) -> egui::TextureId {
    let id = egui::Id::unique("nova-logo");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t.id();
    }
    // Drawn by `packaging/icon.py`, without its tile.
    let rgba = include_bytes!("../assets/logo.rgba");
    let side = ((rgba.len() / 4) as f64).sqrt() as usize;
    let image = egui::ColorImage::from_rgba_premultiplied([side, side], rgba);
    let t = ctx.load_texture("nova-logo", image, egui::TextureOptions::LINEAR);
    let shown = t.id();
    ctx.data_mut(|d| d.insert_temp(id, t));
    shown
}
