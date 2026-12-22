//! The command palette and the "Shortcuts" page of the settings: both list the actions of the
//! keymap (`docs/design-ui.md`).

use egui::{Align, Align2, Key, Layout, Modifiers, RichText, Role, ScrollArea, Sense, WidgetInfo, vec2};

use crate::app::Nova;
use crate::keymap::{self, Action, Context, Entry, Keymap};
use crate::strings as s;
use crate::theme::{self, Theme};

const WIDTH: f32 = 120.0 * theme::GRID;
const ROW: f32 = 6.0 * theme::GRID;
const ROWS: f32 = 12.0;

/// The palette while it is open.
#[derive(Debug, Clone, Default)]
pub struct Palette {
    text: String,
    at: usize,
}

/// What the "Shortcuts" page is at.
#[derive(Debug, Clone, Default)]
pub struct Shortcuts {
    filter: String,
    /// Waits for new keys for this action.
    pub waiting: Option<Entry>,
    note: String,
}

fn found(name: &str, text: &str) -> bool {
    let name = name.to_lowercase();
    text.to_lowercase().split_whitespace().all(|w| name.contains(w))
}

/// Actions whose name has every word of `text`. Those that begin with it, and those of the view
/// that has the keyboard, come first.
pub fn matching(focus: Context, text: &str) -> Vec<Entry> {
    let mut out: Vec<(bool, bool, String, Entry)> = Vec::new();
    for e in keymap::entries().into_iter().filter(|e| e.0.is_command()) {
        let name = s::action(e.0);
        if !found(&name, text) {
            continue;
        }
        let here = e.1 == focus || e.1 == Context::Global;
        // Once: where the keyboard is, else in the first view that has it.
        if let Some(k) = out.iter().position(|o| o.3.0 == e.0) {
            if here {
                out[k].3 = e;
                out[k].1 = false;
            }
            continue;
        }
        let first = !text.is_empty() && name.to_lowercase().starts_with(&text.trim().to_lowercase());
        out.push((!first, !here, name, e));
    }
    out.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    out.into_iter().map(|o| o.3).collect()
}

fn keys_of(k: &Keymap, e: Entry) -> String {
    k.keys(e).next().map(keymap::describe).unwrap_or_default()
}

pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    let Some(mut p) = nova.view.palette.clone() else { return };
    let th = Theme::current(ctx);
    let list = matching(nova.view.focus, &p.text);
    let mut run = None;
    let (up, down, enter) = ctx.input_mut(|i| {
        let mut key = |k| i.consume_key(Modifiers::NONE, k);
        (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter))
    });
    let last = list.len().saturating_sub(1);
    p.at = if down { p.at + 1 } else { p.at.saturating_sub(usize::from(up)) }.min(last);
    if enter {
        run = list.get(p.at).copied();
    }
    let modal = egui::Modal::new(egui::Id::unique("palette")).show(ctx, |ui| {
        ui.set_width(WIDTH);
        let hint = egui::TextEdit::singleline(&mut p.text).hint_text(s::PALETTE_HINT).desired_width(f32::INFINITY);
        let field = ui.add(hint);
        ui.ctx().accesskit_node_builder(field.id, |n| n.set_label(s::PALETTE));
        field.request_focus();
        if field.changed() {
            p.at = 0;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(theme::GRID);
        if list.is_empty() {
            ui.label(RichText::new(s::NO_COMMAND).color(th.text2));
        }
        let height = ROW * ROWS;
        ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false; 2]).show(ui, |ui| {
            for (k, e) in list.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let name = s::action(e.0);
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, s::of(s::PALETTE, &name)));
                let on = k == p.at;
                if on && (up || down) {
                    resp.scroll_to_me(None);
                }
                if resp.hovered() || on {
                    ui.painter().rect_filled(r, theme::RADIUS, if on { th.accent } else { th.hover });
                }
                let ink = if on { th.on_accent } else { th.text };
                let dim = if on { th.on_accent } else { th.text3 };
                let left = r.left_center() + vec2(2.0 * theme::GRID, 0.0);
                let done = ui.painter().text(left, Align2::LEFT_CENTER, &name, theme::body(theme::SIZE_BODY), ink);
                if e.1 != Context::Global {
                    let at = done.right_center() + vec2(2.0 * theme::GRID, 0.0);
                    let small = theme::body(theme::SIZE_SMALL);
                    ui.painter().text(at, Align2::LEFT_CENTER, s::context(e.1), small, dim);
                }
                let right = r.right_center() - vec2(2.0 * theme::GRID, 0.0);
                let mono = theme::mono(theme::SIZE_SMALL);
                ui.painter().text(right, Align2::RIGHT_CENTER, keys_of(&nova.keymap, *e), mono, dim);
                if resp.clicked() {
                    run = Some(*e);
                }
            }
        });
    });
    let close = run.is_some() || modal.should_close();
    nova.view.palette = (!close).then_some(p);
    if let Some((action, place)) = run {
        if place != Context::Global {
            nova.view.focus = place;
        }
        if action == Action::FullScreen {
            nova.full_screen(ctx);
        } else {
            nova.act(action, 0.0);
        }
    }
}

/// Takes the keys pressed for the action that waits for them, before anything else sees them.
pub fn capture(nova: &mut Nova, ctx: &egui::Context) {
    let st = &mut nova.view.shortcuts;
    if !nova.view.settings_open || nova.view.settings_tab != crate::settings::Tab::Shortcuts {
        st.waiting = None;
    }
    let Some(e) = st.waiting else { return };
    let Some((key, mods)) = keymap::pressed(ctx) else { return };
    st.waiting = None;
    st.note.clear();
    let keys = match (key, mods.any()) {
        (Key::Escape, false) => return,
        (Key::Backspace, false) => None,
        _ => Some((key, mods)),
    };
    let lost = nova.keymap.set(e, keys);
    tell(nova, e, &lost);
}

fn tell(nova: &mut Nova, e: Entry, lost: &[Entry]) {
    let names: Vec<String> = lost.iter().map(|l| s::action(l.0)).collect();
    let note = s::shortcut_taken(&keys_of(&nova.keymap, e), &names.join(", "));
    nova.view.shortcuts.note = if lost.is_empty() { String::new() } else { note };
}

pub fn tab(nova: &mut Nova, ui: &mut egui::Ui) {
    let th = Theme::current(ui.ctx());
    ui.set_min_width(120.0 * theme::GRID);
    ui.horizontal(|ui| {
        let st = &mut nova.view.shortcuts;
        let field = ui.add(egui::TextEdit::singleline(&mut st.filter).hint_text(s::FILTER_SHORTCUTS));
        ui.ctx().accesskit_node_builder(field.id, |n| n.set_label(s::FILTER_SHORTCUTS));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(s::RESET_ALL).clicked() {
                nova.keymap = Keymap::default();
                nova.view.shortcuts.note.clear();
            }
        });
    });
    let note = &nova.view.shortcuts.note;
    ui.label(RichText::new(if note.is_empty() { s::PRESS_KEYS_TIP } else { note }).color(th.text2));
    let filter = nova.view.shortcuts.filter.clone();
    let mut list: Vec<(String, Entry)> = keymap::entries().into_iter().map(|e| (s::action(e.0), e)).collect();
    list.retain(|(name, e)| found(&format!("{name} {}", s::context(e.1)), &filter));
    list.sort_by(|a, b| (&a.0, s::context(a.1.1)).cmp(&(&b.0, s::context(b.1.1))));
    let height = ROW * 1.25 * ROWS;
    ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false; 2]).show(ui, |ui| {
        for (name, e) in list {
            ui.horizontal(|ui| {
                let whole = format!("{name}, {}", s::context(e.1));
                let mut cell = |width: f32, text: RichText| {
                    let (r, _) = ui.allocate_exact_size(vec2(width * theme::GRID, ROW), Sense::hover());
                    let left = egui::UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center));
                    ui.scope_builder(left, |ui| ui.add(egui::Label::new(text).truncate()));
                };
                cell(60.0, RichText::new(&name).color(th.text));
                cell(22.0, RichText::new(s::context(e.1)).color(th.text3));
                let waits = nova.view.shortcuts.waiting == Some(e);
                let keys: Vec<String> = nova.keymap.keys(e).map(keymap::describe).collect();
                let mut keys: Vec<String> = keys;
                keys.dedup();
                let text = match keys.is_empty() {
                    _ if waits => s::PRESS_KEYS.to_owned(),
                    true => s::NO_SHORTCUT.to_owned(),
                    false => keys.join("  "),
                };
                let b = egui::Button::selectable(waits, RichText::new(text).font(theme::mono(theme::SIZE_SMALL)));
                let b = ui.add(b.frame_when_inactive(true).min_size(vec2(26.0 * theme::GRID, 0.0)));
                b.widget_info(|| WidgetInfo::selected(Role::Button, true, waits, &whole));
                if b.clicked() {
                    nova.view.shortcuts.waiting = (!waits).then_some(e);
                }
                if nova.keymap.is_changed(e) {
                    let r = ui.button(s::RESET);
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, s::of(s::RESET, &whole)));
                    if r.clicked() {
                        let lost = nova.keymap.reset(e);
                        tell(nova, e, &lost);
                    }
                }
            });
        }
    });
}
