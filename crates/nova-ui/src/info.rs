//! The Info View (`docs/spec/01-fenetre.md`): what is under the mouse, in a few words. Areas say
//! what they are, then the controls over them.

use egui::{Context, Id, Rect, Response, Ui, vec2};

use crate::strings as s;
use crate::theme::{self, Theme};

pub const WIDTH: f32 = 58.0 * theme::GRID;
/// Without a clip or a device to show.
pub const MIN_HEIGHT: f32 = 34.0 * theme::GRID;
const SEEN: &str = "nova-info";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Said {
    title: String,
    text: String,
}

fn put(ctx: &Context, title: &str, text: &str) {
    let said = Said { title: title.to_owned(), text: text.to_owned() };
    ctx.data_mut(|d| d.insert_temp(Id::unique(SEEN), said));
}

/// A part of the window. Say it before what it holds.
pub fn area(ui: &Ui, rect: Rect, about: (&str, &str)) {
    if ui.rect_contains_pointer(rect) {
        put(ui.ctx(), about.0, about.1);
    }
}

/// A control.
pub fn control(r: &Response, name: &str, tip: &str) {
    if r.contains_pointer() {
        put(&r.ctx, name, if tip == name { "" } else { tip });
    }
}

/// What was said last, in `ui`. Forgets it, for the next frame.
pub fn show(ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let said: Option<Said> = ui.data_mut(|d| {
        let said = d.get_temp(Id::unique(SEEN));
        d.remove::<Said>(Id::unique(SEEN));
        said
    });
    let rect = ui.max_rect();
    let edges = [(rect.left_top(), rect.right_top()), (rect.right_top(), rect.right_bottom())];
    for (a, b) in edges {
        ui.painter().line_segment([a, b], egui::Stroke::new(1.0, th.line));
    }
    let inner = rect.shrink2(vec2(3.0, 2.0) * theme::GRID);
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        let (title, text) = match &said {
            Some(i) => (i.title.as_str(), i.text.as_str()),
            None => (s::INFO_VIEW, ""),
        };
        let title = egui::RichText::new(title).font(theme::body(theme::SIZE_LARGE)).color(th.text);
        ui.add(egui::Label::new(title).selectable(false));
        ui.add(egui::Label::new(egui::RichText::new(text).color(th.text2)).wrap().selectable(false));
    });
}
