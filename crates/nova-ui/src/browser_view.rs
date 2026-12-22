//! The panel of the browser: where to look on the left, what is there on the right, what is
//! heard below.

use std::path::PathBuf;

use egui::{Align, Align2, CursorIcon, Layout, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo};
use egui::{pos2, vec2};
use egui_phosphor::regular as icon;
use nova_library::{Kind, Place, Query};

use crate::app::Nova;
use crate::browser::{self, Naming, Node, Sort};
use crate::keymap::{Action, Context};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, Slide};
use crate::{load, preview};

const GAP: f32 = 2.0 * theme::GRID;
const SIDE: f32 = 29.0 * theme::GRID;
const ROW: f32 = 5.0 * theme::GRID;
const INDENT: f32 = 3.0 * theme::GRID;
const WAVE: f32 = 12.0 * theme::GRID;
const DOT: f32 = 1.5 * theme::GRID;

pub fn show(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let rect = ui.max_rect();
    if widgets::pressed_in(ui, rect) {
        nova.view.focus = Context::Browser;
    }
    crate::info::area(ui, rect, s::INFO_BROWSER);
    edge(nova, ui, rect);
    ui.painter().line_segment([rect.right_top(), rect.right_bottom()], Stroke::new(1.0, th.line));
    let inner = rect.shrink2(vec2(GAP, GAP));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut ui;
    ui.spacing_mut().item_spacing = vec2(theme::GRID, theme::GRID);
    top(nova, ui);
    if let Some(id) = nova.browser.swap {
        swap_line(nova, ui, id);
    }
    if nova.grooves.swap.is_some() {
        groove_swap_line(nova, ui);
    }
    if nova.browser.filters {
        filters(nova, ui);
    }
    let mut left = ui.available_rect_before_wrap();
    nova.grooves.area = None;
    if nova.grooves.open {
        let height = crate::grooves::height(nova).min(left.height() / 2.0);
        let pool = Rect::from_min_max(pos2(left.left(), left.bottom() - height), left.max);
        ui.scope_builder(UiBuilder::new().max_rect(pool), |ui| crate::grooves::pool(nova, ui));
        left.max.y = pool.top() - theme::GRID;
    }
    let foot = theme::CONTROL_HEIGHT + WAVE + 2.0 * theme::GRID;
    let foot = Rect::from_min_max(pos2(left.left(), left.bottom() - foot), left.max);
    let middle = Rect::from_min_max(left.min, pos2(left.right(), foot.top() - GAP));
    let side = Rect::from_min_max(middle.min, pos2(middle.left() + SIDE, middle.bottom()));
    let list = Rect::from_min_max(pos2(side.right() + theme::GRID, middle.top()), middle.max);
    ui.scope_builder(UiBuilder::new().max_rect(side), |ui| sidebar(nova, ui));
    let list = if nova.browser.tagging { tag_editor(nova, ui, list) } else { list };
    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| results(nova, ui));
    ui.scope_builder(UiBuilder::new().max_rect(foot), |ui| listen_bar(nova, ui));
}

/// The right edge resizes it.
fn edge(nova: &mut Nova, ui: &mut Ui, rect: Rect) {
    let grip = Rect::from_min_max(pos2(rect.right() - theme::GRID, rect.top()), rect.max);
    let g = ui.interact(grip, ui.scope_id().with("browser-grip"), Sense::drag());
    let g = g.on_hover_cursor(CursorIcon::ResizeHorizontal);
    if g.dragged() {
        let w = nova.browser.width + g.drag_delta().x;
        nova.browser.width = w.clamp(browser::MIN_WIDTH, browser::MAX_WIDTH);
    }
}

fn top(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    ui.horizontal(|ui| {
        for (back, glyph, name, action) in [
            (true, icon::CARET_LEFT, s::BROWSER_BACK, Action::BrowserBack),
            (false, icon::CARET_RIGHT, s::BROWSER_FORWARD, Action::BrowserForward),
        ] {
            let tip = nova.keymap.shortcut(action).map_or(name.to_owned(), |k| format!("{name} ({k})"));
            ui.add_enabled_ui(nova.browser.can_go(back), |ui| {
                if widgets::icon_button(ui, glyph, name, None, &tip).clicked() {
                    nova.browser.step(back);
                }
            });
        }
        let used = !nova.browser.query.tags.is_empty();
        let buttons = 2.0 * (theme::CONTROL_HEIGHT + 2.0 * theme::GRID);
        search_field(nova, ui, ui.available_width() - buttons);
        let on = nova.browser.filters;
        if widgets::toggle(ui, on || used, icon::FUNNEL, s::FILTERS, th.accent, s::FILTERS_TIP).clicked() {
            nova.browser.filters = !on;
        }
        let r = widgets::icon_button(ui, icon::DOTS_THREE, s::BROWSER_MENU, None, s::BROWSER_MENU);
        egui::Popup::menu(&r).show(|ui| view_menu(nova, ui));
    });
}

fn search_field(nova: &mut Nova, ui: &mut Ui, width: f32) {
    let id = egui::Id::unique("browser-search");
    let mut text = nova.browser.query.text.clone();
    let field = egui::TextEdit::singleline(&mut text).id(id).hint_text(s::SEARCH_BROWSER).desired_width(width);
    let out = field.show(ui);
    let r = &out.response;
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(s::SEARCH_BROWSER));
    if std::mem::take(&mut nova.browser.to_search) {
        r.request_focus();
        let mut state = out.state.clone();
        let all =
            egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
    }
    if r.changed() {
        nova.browser.type_text(text);
    }
    let (down, enter, escape) = ui.input(|i| {
        let p = |k| i.key_pressed(k);
        (p(egui::Key::ArrowDown), p(egui::Key::Enter), p(egui::Key::Escape))
    });
    if escape && (r.has_focus() || r.lost_focus()) {
        let q = Query { place: nova.browser.query.place.clone(), ..Default::default() };
        nova.browser.set_query(q);
    }
    if (r.has_focus() && down) || (r.lost_focus() && enter) {
        r.surrender_focus();
        nova.view.focus = Context::Browser;
        nova.browser.selected.clear();
        browser::run(nova, Action::Down);
    }
}

fn view_menu(nova: &mut Nova, ui: &mut Ui) {
    ui.label(s::SORT_BY);
    for (by, name) in [
        (Sort::Name, s::SORT_NAME),
        (Sort::Type, s::SORT_TYPE),
        (Sort::Length, s::SORT_LENGTH),
        (Sort::Modified, s::SORT_MODIFIED),
    ] {
        let (now, down) = nova.browser.sort;
        let arrow = if now != by {
            ""
        } else if down {
            icon::ARROW_DOWN
        } else {
            icon::ARROW_UP
        };
        if ui.selectable_label(now == by, format!("{name} {arrow}")).clicked() {
            nova.browser.set_sort(by);
        }
    }
    ui.separator();
    ui.checkbox(&mut nova.browser.tagging, s::TAG_EDITOR);
    if ui.add_enabled(!nova.browser.query.is_open(), egui::Button::new(s::ADD_LABEL)).clicked() {
        nova.browser.naming = Some(Naming::Label(nova.browser.query.text.trim().to_owned()));
        ui.close();
    }
}

fn swap_line(nova: &mut Nova, ui: &mut Ui, id: nova_core::arrangement::DeviceId) {
    let th = Theme::current(ui.ctx());
    let d = nova_core::edit::find_device(nova.project(), id).map(|(_, d)| crate::device_view::name(d));
    ui.horizontal(|ui| {
        let text = s::swapping(&d.unwrap_or_default());
        if widgets::icon_button(ui, icon::X, s::STOP_SWAPPING, None, s::STOP_SWAPPING).clicked() {
            nova.browser.swap = None;
        }
        ui.add(egui::Label::new(egui::RichText::new(text).color(th.accent)).truncate());
    });
}

fn groove_swap_line(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    ui.horizontal(|ui| {
        if widgets::icon_button(ui, icon::X, s::STOP_SWAPPING, None, s::STOP_SWAPPING).clicked() {
            nova.grooves.swap = None;
        }
        let id = nova.grooves.swap.as_ref().and_then(|w| w.groove);
        let now = id.and_then(|g| nova_core::groove::find(nova.project(), g)).map_or(s::GROOVE, |g| &g.name);
        ui.add(egui::Label::new(egui::RichText::new(s::swapping(now)).color(th.accent)).truncate());
    });
}

/// A tag that is turned on and off.
fn chip(ui: &mut Ui, on: bool, tag: &str, what: &str) -> bool {
    let name = tag.split_once('/').map_or(tag, |t| t.1);
    let text = egui::RichText::new(name).font(theme::body(theme::SIZE_SMALL));
    let r = ui.selectable_label(on, text);
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, s::called(what, name)));
    r.clicked()
}

/// Tags, group by group.
fn groups(all: &[String]) -> Vec<(&str, Vec<&String>)> {
    let mut out: Vec<(&str, Vec<&String>)> = Vec::new();
    for t in all {
        let group = t.split_once('/').map_or("", |t| t.0);
        match out.last_mut().filter(|g| g.0 == group) {
            Some(g) => g.1.push(t),
            None => out.push((group, vec![t])),
        }
    }
    out
}

fn filters(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let mut all = nova.browser.all_tags.clone();
    // One that keeps nothing here can still be turned off.
    all.extend(nova.browser.query.tags.iter().filter(|t| !nova.browser.all_tags.contains(t)).cloned());
    all.sort();
    if all.is_empty() {
        ui.label(egui::RichText::new(s::NO_TAGS).color(th.text3));
        return;
    }
    let scroll = egui::ScrollArea::vertical().id_salt("browser-filters").max_height(6.0 * ROW);
    scroll.auto_shrink([false, true]).show(ui, |ui| {
        for (group, tags) in groups(&all) {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(group).font(theme::body(theme::SIZE_SMALL)).color(th.text3));
                for t in tags {
                    if chip(ui, nova.browser.query.tags.contains(t), t, s::FILTER) {
                        nova.browser.turn_tag(t);
                    }
                }
            });
        }
    });
}

/// Colours of the collections: seven of those of the tracks.
fn collection_color(k: u8) -> egui::Color32 {
    const HUES: [u8; 7] = [1, 3, 6, 9, 13, 17, 21];
    theme::track_color(HUES[usize::from(k.min(6))])
}

fn side_row(ui: &mut Ui, on: bool, glyph: (&str, egui::Color32), name: &str) -> egui::Response {
    let th = Theme::current(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, s::called(s::BROWSE, name)));
    let p = ui.painter();
    if on || resp.hovered() {
        p.rect_filled(r, theme::RADIUS, if on { th.raised } else { th.lane });
    }
    let at = pos2(r.left() + theme::GRID, r.center().y);
    p.text(at, Align2::LEFT_CENTER, glyph.0, theme::icons(14.0), glyph.1);
    let text = Rect::from_min_max(pos2(at.x + 5.0 * theme::GRID, r.top()), r.max);
    cut(ui, text, name, theme::SIZE_BODY, if on { th.text } else { th.text2 });
    resp
}

/// Text on one line, cut to its place.
fn cut(ui: &Ui, r: Rect, text: &str, size: f32, color: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), theme::body(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(0.0));
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, color);
}

fn section(ui: &mut Ui, name: &str) {
    let th = Theme::current(ui.ctx());
    ui.add_space(theme::GRID);
    ui.label(egui::RichText::new(name).font(theme::body(theme::SIZE_SMALL)).color(th.text3));
}

fn kind_icon(k: Kind) -> &'static str {
    match k {
        Kind::Sound => icon::PIANO_KEYS,
        Kind::Drum => icon::GRID_FOUR,
        Kind::Instrument => icon::PIANO_KEYS,
        Kind::AudioEffect => icon::WAVE_SINE,
        Kind::MidiEffect => icon::MUSIC_NOTES,
        Kind::PluginInstrument | Kind::PluginEffect => icon::PLUG,
        Kind::PluginPreset => icon::SLIDERS_HORIZONTAL,
        Kind::Clip => icon::FILM_STRIP,
        Kind::Sample => icon::WAVEFORM,
        Kind::Midi => icon::MUSIC_NOTE,
        Kind::Project => icon::STACK,
        Kind::Groove => icon::METRONOME,
    }
}

fn sidebar(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let mut go: Option<Query> = None;
    let at = |place: Place| Query { place, ..Default::default() };
    egui::ScrollArea::vertical().id_salt("browser-side").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let now = nova.browser.query.clone();
        section(ui, s::COLLECTIONS);
        let names = nova.browser.snapshot().names.clone();
        for c in 0..7u8 {
            let name = names.get(&c).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| s::collection(c).to_owned());
            let color = collection_color(c);
            let r = side_row(ui, now.place == Place::Color(c), (icon::SQUARE, color), &name);
            if r.clicked() {
                go = Some(at(Place::Color(c)));
            }
            r.context_menu(|ui| {
                if ui.button(s::RENAME).clicked() {
                    nova.browser.naming = Some(Naming::Color(c, name.clone()));
                    ui.close();
                }
            });
        }
        section(ui, s::LIBRARY);
        if side_row(ui, now.place == Place::All, (icon::LIST, th.text2), s::ALL).clicked() {
            go = Some(at(Place::All));
        }
        for (name, kinds) in browser::categories() {
            let glyph = kind_icon(kinds[0]);
            let on = now.place == Place::Kinds(kinds.clone());
            if side_row(ui, on, (glyph, th.text2), name).clicked() {
                go = Some(at(Place::Kinds(kinds)));
            }
        }
        for (name, text) in nova.browser.snapshot().labels.clone() {
            let q = Query { place: Place::All, text: text.clone(), tags: Vec::new() };
            let r = side_row(ui, now == q, (icon::TAG, th.text2), &name);
            if r.clicked() {
                go = Some(q);
            }
            r.context_menu(|ui| {
                if ui.button(s::DELETE).clicked() {
                    if let Some(i) = &nova.browser.index {
                        i.label(&name, None);
                    }
                    ui.close();
                }
            });
        }
        section(ui, s::PLACES);
        let library = nova.places.library.clone().map(|p| (s::USER_LIBRARY.to_owned(), p, icon::USER));
        let project = browser::project_folder(nova).map(|p| (s::CURRENT_PROJECT.to_owned(), p, icon::STACK));
        for (name, path, glyph) in library.into_iter().chain(project) {
            if side_row(ui, now.place == Place::Folder(path.clone()), (glyph, th.text2), &name).clicked() {
                go = Some(at(Place::Folder(path)));
            }
        }
        for path in nova.places.folders.clone() {
            let there = path.is_dir();
            let color = if there { th.text2 } else { th.text3 };
            let on = now.place == Place::Folder(path.clone());
            let r = side_row(ui, on, (icon::FOLDER_SIMPLE, color), &browser::file_name(&path));
            let r = r.on_hover_text(path.display().to_string());
            if r.clicked() {
                go = Some(at(Place::Folder(path.clone())));
            }
            r.context_menu(|ui| {
                if ui.button(s::REMOVE_FOLDER).clicked() {
                    nova.places.folders.retain(|f| *f != path);
                    ui.close();
                }
            });
        }
        if side_row(ui, false, (icon::PLUS, th.text3), s::ADD_FOLDER).clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
        {
            add_folder(nova, dir);
        }
    });
    if let Some(q) = go {
        nova.browser.set_query(q);
        nova.browser.selected.clear();
    }
}

pub fn add_folder(nova: &mut Nova, dir: PathBuf) {
    if !nova.places.folders.contains(&dir) {
        nova.places.folders.push(dir.clone());
    }
    nova.browser.go(Place::Folder(dir));
}

fn results(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let area = ui.max_rect();
    ui.painter().rect_filled(area, theme::RADIUS, th.lane);
    let rows = nova.browser.rows.clone();
    if rows.is_empty() {
        let text = match &nova.browser.query.place {
            _ if nova.browser.busy() => s::SEARCHING,
            Place::Color(_) if nova.browser.query.is_open() => s::EMPTY_COLLECTION,
            _ => s::NOTHING_FOUND,
        };
        let r = area.shrink(GAP);
        let g = ui.painter().layout(text.to_owned(), theme::body(theme::SIZE_BODY), th.text3, r.width());
        ui.painter().galley(r.min, g, th.text3);
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let reveal = std::mem::take(&mut nova.browser.reveal);
    let picked = nova.browser.selected.last().cloned();
    let mut scroll = egui::ScrollArea::vertical().id_salt("browser-list").auto_shrink(false);
    if let Some(k) = picked.filter(|_| reveal).and_then(|key| rows.iter().position(|r| r.node.key() == key)) {
        // It is brought into view, not to the middle.
        let id = egui::Id::unique("browser-seen");
        let seen: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
        let (top, h) = (k as f32 * ROW, area.height());
        if top < seen {
            scroll = scroll.vertical_scroll_offset(top);
        } else if top + ROW > seen + h {
            scroll = scroll.vertical_scroll_offset(top + ROW - h);
        }
    }
    let out = scroll.show_rows(ui, ROW, rows.len(), |ui, range| {
        for k in range {
            row(nova, ui, k, &rows[k]);
        }
    });
    let id = egui::Id::unique("browser-seen");
    ui.data_mut(|d| d.insert_temp(id, out.state.clamped_offset().y));
}

fn length(seconds: f64) -> String {
    if seconds < 60.0 {
        format!("{seconds:.1} s")
    } else {
        format!("{}:{:02}", (seconds / 60.0) as u64, seconds as u64 % 60)
    }
}

fn row(nova: &mut Nova, ui: &mut Ui, k: usize, row: &browser::Row) {
    let th = Theme::current(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
    let (key, name) = (row.node.key(), row.node.name());
    let on = nova.browser.selected.contains(&key);
    resp.widget_info(|| WidgetInfo::selected(Role::TreeItem, true, on, &name));
    let focused = nova.view.focus == Context::Browser;
    let p = ui.painter();
    if on {
        p.rect_filled(r, 0.0, if focused { th.accent } else { th.raised });
    } else if resp.hovered() {
        p.rect_filled(r, 0.0, th.panel);
    }
    let lit = on && focused;
    let (text, dim) = if lit { (th.on_accent, th.on_accent) } else { (th.text, th.text3) };
    let mut x = r.left() + theme::GRID + f32::from(row.depth) * INDENT;
    let caret = Rect::from_min_size(pos2(x, r.top()), vec2(INDENT, ROW));
    if let Some(open) = row.open {
        let glyph = if open { icon::CARET_DOWN } else { icon::CARET_RIGHT };
        p.text(caret.left_center(), Align2::LEFT_CENTER, glyph, theme::icons(10.0), dim);
    }
    x = caret.right() + theme::GRID;
    let (glyph, color) = match &row.node {
        Node::Folder(_) => (icon::FOLDER_SIMPLE, dim),
        Node::Group { .. } => (icon::FOLDER_SIMPLE, dim),
        Node::Item(i) => (kind_icon(i.kind), dim),
        Node::Track { color, .. } => (icon::ROWS, theme::track_color(*color)),
        Node::Clip { color, .. } => (icon::FILM_STRIP, theme::track_color(*color)),
    };
    p.text(
        pos2(x, r.center().y),
        Align2::LEFT_CENTER,
        glyph,
        theme::icons(13.0),
        if lit { th.on_accent } else { color },
    );
    x += 5.0 * theme::GRID;
    let mut right = r.right() - 2.0 * theme::GRID;
    if let Some(i) = row.node.item() {
        let about = match (i.seconds, i.kind) {
            (Some(s), _) => length(s),
            (None, Kind::PluginInstrument | Kind::PluginEffect) => plugin_format(&i.key).to_owned(),
            _ => String::new(),
        };
        let g = p.layout_no_wrap(about, theme::mono(theme::SIZE_SMALL), dim);
        right -= g.size().x;
        p.galley(pos2(right, r.center().y - g.size().y / 2.0), g, dim);
        for c in (0..7u8).rev().filter(|c| i.colors & (1 << c) != 0) {
            right -= DOT + theme::GRID;
            let dot = Rect::from_center_size(pos2(right, r.center().y), egui::Vec2::splat(DOT));
            p.rect_filled(dot, 1.0, collection_color(c));
            if lit {
                // Yellow on yellow.
                p.rect_stroke(dot, 1.0, Stroke::new(1.0, th.on_accent), StrokeKind::Outside);
            }
        }
    }
    cut(ui, Rect::from_min_max(pos2(x, r.top()), pos2(right - theme::GRID, r.bottom())), &name, theme::SIZE_BODY, text);

    let mods = ui.input(|i| i.modifiers);
    let on_caret = resp.interact_pointer_pos().is_some_and(|p| caret.contains(p)) && row.open.is_some();
    if resp.clicked() && on_caret {
        nova.browser.unfold(&key, row.open == Some(false));
    } else if resp.double_clicked() || resp.triple_clicked() {
        // After a click elsewhere, two fast ones count as three.
        browser::load_selected(nova);
    } else if resp.clicked() {
        nova.browser.pick(k, mods.command, mods.shift);
        browser::listen(nova, false);
    }
    if resp.drag_started() {
        browser::start_drag(nova, k);
    }
    if resp.secondary_clicked() && !on {
        nova.browser.pick(k, false, false);
    }
    resp.context_menu(|ui| row_menu(nova, ui, &row.node));
}

fn plugin_format(key: &str) -> &str {
    key.split(':').nth(1).unwrap_or_default()
}

fn row_menu(nova: &mut Nova, ui: &mut Ui, n: &Node) {
    let shortcut = |nova: &Nova, a| nova.keymap.shortcut(a).unwrap_or_default();
    let what = browser::load_of(nova, n);
    if what.is_some() {
        let key = shortcut(nova, Action::BrowserLoad);
        if ui.add(egui::Button::new(s::LOAD).shortcut_text(key)).clicked() {
            browser::load_selected(nova);
            ui.close();
        }
    }
    if what.as_ref().is_some_and(preview::can_play) {
        let key = shortcut(nova, Action::BrowserListen);
        if ui.add(egui::Button::new(s::PREVIEW).shortcut_text(key)).clicked() {
            browser::listen(nova, true);
            ui.close();
        }
    }
    if let (Node::Item(i), Some(what @ load::Load::Tracks(..))) = (n, &what)
        && i.kind == Kind::Project
        && ui.button(s::IMPORT_TRACKS).clicked()
    {
        load::selected(nova, what);
        ui.close();
    }
    if n.item().is_some() && nova.browser.index.is_some() {
        ui.separator();
        ui.horizontal(|ui| {
            for c in 0..7u8 {
                let (r, resp) = ui.allocate_exact_size(egui::Vec2::splat(4.0 * theme::GRID), Sense::click());
                let on = n.item().is_some_and(|i| i.colors & (1 << c) != 0);
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, s::collection(c)));
                ui.painter().rect_filled(r, theme::RADIUS, collection_color(c));
                if on || resp.hovered() {
                    let th = Theme::current(ui.ctx());
                    ui.painter().rect_stroke(r, theme::RADIUS, Stroke::new(1.0, th.text), StrokeKind::Inside);
                }
                if resp.clicked() {
                    browser::run(nova, Action::ItemColor(c + 1));
                    ui.close();
                }
            }
        });
        if ui.button(s::EDIT_TAGS).clicked() {
            nova.browser.tagging = true;
            ui.close();
        }
    }
    if let Some(dir) = n.item().and_then(|i| i.path.as_ref()).and_then(|p| p.parent())
        && ui.button(s::SHOW_IN_BROWSER).clicked()
    {
        let (dir, key) = (dir.to_path_buf(), n.key());
        nova.browser.go(Place::Folder(dir));
        nova.browser.selected = vec![key];
        nova.browser.reveal = true;
        ui.close();
    }
}

/// The tags of what is picked, below the list. Returns what is left for the list.
fn tag_editor(nova: &mut Nova, ui: &mut Ui, area: Rect) -> Rect {
    let th = Theme::current(ui.ctx());
    let h = (area.height() * 0.45).min(9.0 * ROW);
    let below = Rect::from_min_max(pos2(area.left(), area.bottom() - h), area.max);
    let keys = nova.browser.picked_keys();
    let tags: Vec<Vec<String>> =
        nova.browser.picked().iter().filter_map(|n| n.item()).map(|i| i.tags.clone()).collect();
    ui.scope_builder(UiBuilder::new().max_rect(below), |ui| {
        section(ui, s::TAG_EDITOR);
        if keys.is_empty() {
            ui.label(egui::RichText::new(s::PICK_TO_TAG).color(th.text3));
            return;
        }
        let mut put: Option<(String, bool)> = None;
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut nova.browser.new_tag).hint_text(s::NEW_TAG);
            let r = ui.add(field.desired_width(ui.available_width() - 8.0 * theme::GRID));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(s::NEW_TAG));
            let ok = !nova.browser.new_tag.trim().is_empty();
            let go = ui.add_enabled_ui(ok, |ui| widgets::icon_button(ui, icon::PLUS, s::ADD_TAG, None, s::ADD_TAG));
            if ok && (go.inner.clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) {
                let name = std::mem::take(&mut nova.browser.new_tag).trim().replace('/', "-");
                put = Some((format!("{}/{name}", s::TAGS_OF_USER), true));
            }
        });
        let mut all: Vec<String> = nova_library::tags::all().into_iter().map(str::to_owned).collect();
        all.extend(nova.browser.snapshot().tags.values().flatten().cloned());
        all.extend(tags.iter().flatten().cloned());
        all.sort();
        all.dedup();
        egui::ScrollArea::vertical().id_salt("browser-tags").auto_shrink(false).show(ui, |ui| {
            for (group, names) in groups(&all) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(group).font(theme::body(theme::SIZE_SMALL)).color(th.text3));
                    for t in names {
                        let on = tags.iter().all(|i| i.contains(t));
                        if chip(ui, on, t, s::TAG) {
                            put = Some((t.clone(), !on));
                        }
                    }
                });
            }
        });
        if let (Some((tag, on)), Some(i)) = (put, &nova.browser.index) {
            i.tag(keys, &tag, on);
        }
    });
    Rect::from_min_max(area.min, pos2(area.right(), below.top()))
}

/// What is heard, and how.
fn listen_bar(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    ui.horizontal(|ui| {
        let p = nova.browser.prefs.clone();
        let tip = s::BROWSER_PREVIEW_TIP;
        if widgets::toggle(ui, p.preview, icon::HEADPHONES, s::BROWSER_PREVIEW, th.accent, tip).clicked() {
            nova.browser.prefs.preview = !p.preview;
            if p.preview {
                preview::stop(nova);
            }
        }
        if widgets::small_toggle(ui, p.raw, s::RAW, s::RAW, th.accent, s::RAW_TIP).clicked() {
            nova.browser.prefs.raw = !p.raw;
        }
        let (lo, hi) = (browser::MIN_GAIN, browser::MAX_GAIN);
        let slide = Slide {
            label: s::PREVIEW_VOLUME,
            pos: (p.gain_db - lo) / (hi - lo),
            default: -lo / (hi - lo),
            text: if p.gain_db <= lo { s::SILENT.to_owned() } else { s::decibels(p.gain_db) },
            enabled: true,
        };
        let out = slide.short_bar(ui, vec2(ui.available_width(), theme::CONTROL_HEIGHT), th.accent, s::VOLUME);
        if let Some(pos) = out.pos {
            nova.browser.prefs.gain_db = lo + pos * (hi - lo);
        }
    });
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), WAVE), Sense::click());
    let shown = nova.browser.preview.shown.clone();
    let name = shown.as_ref().map_or(s::NOTHING_HEARD.to_owned(), |v| s::called(s::PREVIEW, &v.name));
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    let p = ui.painter();
    p.rect(r, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let Some(v) = shown else { return };
    let inner = r.shrink(theme::GRID / 2.0);
    let columns = inner.width() as usize;
    // The finest level with a block at least for each column.
    let level = v.peaks.levels.iter().rev().find(|l| l.len() >= columns).or(v.peaks.levels.first());
    let at = nova.browser.preview.at(nova.status.cue);
    if let Some(level) = level.filter(|l| !l.is_empty()) {
        for c in 0..columns {
            let of = |c: usize| c * level.len() / columns;
            let part = &level[of(c)..of(c + 1).max(of(c) + 1).min(level.len())];
            let lo = part.iter().map(|b| b[0]).fold(0.0f32, f32::min);
            let hi = part.iter().map(|b| b[1]).fold(0.0f32, f32::max);
            let k = c as f32 / columns as f32;
            let x = inner.left() + c as f32 + 0.5;
            let y = |v: f32| inner.center().y - v.clamp(-1.0, 1.0) * inner.height() / 2.0;
            let color = match at {
                _ if k < v.part.0 || k > v.part.1 => th.line,
                Some(at) if k < at => th.accent,
                _ => th.text3,
            };
            p.line_segment([pos2(x, y(hi) - 0.5), pos2(x, y(lo) + 0.5)], Stroke::new(1.0, color));
        }
    }
    p.text(
        r.right_bottom() - vec2(theme::GRID, theme::GRID / 2.0),
        Align2::RIGHT_BOTTOM,
        length(v.seconds),
        theme::mono(theme::SIZE_SMALL),
        th.text2,
    );
    let from = resp.interact_pointer_pos().map(|p| (p.x - inner.left()) / inner.width());
    if let Some(from) = from.filter(|_| resp.clicked()) {
        preview::begin(nova, from.clamp(0.001, 1.0));
    }
    if at.is_some() {
        ui.ctx().request_repaint();
    }
}

/// The name of what is dragged, near the mouse.
pub fn ghost(nova: &Nova, ui: &Ui) {
    let (Some(_), Some(pos)) = (&nova.browser.drag, ui.input(|i| i.pointer.latest_pos())) else { return };
    let th = Theme::current(ui.ctx());
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("browser-drag"));
    let p = ui.ctx().layer_painter(layer);
    let g = p.layout_no_wrap(nova.browser.drag_name.clone(), theme::body(theme::SIZE_BODY), th.text);
    let r = Rect::from_min_size(pos + vec2(3.0 * theme::GRID, 2.0 * theme::GRID), g.size() + vec2(GAP, theme::GRID));
    p.rect(r, theme::RADIUS, th.raised, Stroke::new(1.0, th.line), StrokeKind::Inside);
    p.galley(r.min + vec2(theme::GRID, theme::GRID / 2.0), g, th.text);
}

/// Asks for a name.
pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    let Some(mut what) = nova.browser.naming.clone() else { return };
    let (mut go, mut close) = (false, false);
    let title = match &what {
        Naming::Preset(..) => s::SAVE_PRESET_AS,
        Naming::Clip(..) => s::SAVE_CLIP_AS,
        Naming::Groove(..) => s::SAVE_GROOVE_AS,
        Naming::Label(_) => s::ADD_LABEL,
        Naming::Color(..) => s::RENAME_COLLECTION,
    };
    let modal = egui::Modal::new(egui::Id::unique("browser-name")).show(ctx, |ui| {
        ui.set_width(80.0 * theme::GRID);
        let label = ui.label(title).id;
        let first = egui::Id::unique("browser-name-asked");
        let any = matches!(what, Naming::Color(..));
        let name = match &mut what {
            Naming::Preset(_, n)
            | Naming::Clip(_, n)
            | Naming::Groove(_, n)
            | Naming::Label(n)
            | Naming::Color(_, n) => n,
        };
        let field = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY)).labelled_by(label);
        if ui.data_mut(|d| !std::mem::replace(d.get_temp_mut_or_default::<bool>(first), true)) {
            field.request_focus();
        }
        let ok = any || !name.trim().is_empty();
        let there = browser::keep_path(nova, &what).is_some_and(|p| p.exists());
        ui.horizontal(|ui| {
            let text = if there { s::REPLACE } else { s::SAVE_PROJECT };
            go = ui.add_enabled(ok, egui::Button::new(text)).clicked();
            close = ui.button(s::CANCEL).clicked();
        });
        go |= ok && ui.input(|i| i.key_pressed(egui::Key::Enter));
    });
    close |= modal.should_close();
    if go {
        browser::keep(nova, &what);
    }
    if go || close {
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::unique("browser-name-asked")));
    }
    nova.browser.naming = (!(go || close)).then_some(what);
}
