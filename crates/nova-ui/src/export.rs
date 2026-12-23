//! "Export Audio": the choices, then what was written (`docs/spec/11-navigateur-projets-export.md`).

use std::path::PathBuf;

use egui::Ui;
use nova_core::arrangement::{TrackId, TrackKind};
use nova_core::project::TickRange;
use nova_core::time::Ticks;
use nova_io::encode::{Depth, Dither, Format};
use nova_io::export::{Job, Settings, Source, Written, render_rate};

use crate::app::Nova;
use crate::control_bar::{length_fields, position_fields};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets;
use crate::work;

const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

#[derive(Debug, Clone, Default)]
pub struct Export {
    /// The question, while it is asked.
    pub ask: Option<Ask>,
    /// Kept with the project.
    pub settings: Settings,
    /// What the last one wrote, until it is read.
    pub done: Option<Vec<Written>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub source: Source,
    pub range: TickRange,
}

fn selected_time(nova: &Nova) -> Option<TickRange> {
    nova.arrange.selection.span(nova.project()).map(|(r, _)| r).filter(|r| !r.is_empty())
}

fn song(nova: &Nova) -> TickRange {
    TickRange { start: Ticks::ZERO, len: nova.project().content_end() }
}

pub fn ask(nova: &mut Nova) {
    let range = selected_time(nova).unwrap_or(song(nova));
    let range = if range.is_empty() { nova.project().loop_brace } else { range };
    nova.export.ask = Some(Ask { source: Source::Main, range });
}

fn source_name(nova: &Nova, source: &Source) -> String {
    match source {
        Source::Main => nova.project().main.name.clone(),
        Source::All => s::ALL_TRACKS.to_owned(),
        Source::Tracks(_) => s::SELECTED_TRACKS.to_owned(),
        Source::One(t) => nova.project().track(*t).map_or(String::new(), |t| t.name.clone()),
    }
}

fn row(ui: &mut Ui, name: &str, field: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(36.0 * theme::GRID, theme::CONTROL_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(36.0 * theme::GRID);
                ui.label(name);
            },
        );
        field(ui);
    });
}

fn choice<T: PartialEq + Copy>(ui: &mut Ui, name: &str, now: &mut T, all: &[(T, String)]) {
    let text = all.iter().find(|a| a.0 == *now).map_or("", |a| &a.1).to_owned();
    widgets::menu_button(ui, &text, name, 46.0 * theme::GRID, |ui| {
        for (v, text) in all {
            if ui.radio(now == v, text).clicked() {
                *now = *v;
                ui.close();
            }
        }
    });
}

fn sources(nova: &Nova, ui: &mut Ui, now: &mut Source) {
    let p = nova.project();
    let chosen: Vec<TrackId> = nova.arrange.selection.tracks(p);
    let mut item = |ui: &mut Ui, v: Source, text: &str| {
        if ui.radio(*now == v, text).clicked() {
            *now = v;
            ui.close();
        }
    };
    item(ui, Source::Main, &p.main.name);
    item(ui, Source::All, s::ALL_TRACKS);
    if !chosen.is_empty() {
        item(ui, Source::Tracks(chosen), s::SELECTED_TRACKS);
    }
    ui.separator();
    for t in p.all_tracks().filter(|t| t.kind != TrackKind::Main) {
        item(ui, Source::One(t.id), &t.name);
    }
}

pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    if nova.export.done.is_some() {
        return report(nova, ctx);
    }
    let Some(mut ask) = nova.export.ask.clone() else { return };
    let mut now = nova.export.settings;
    let (mut go, mut close) = (false, false);
    let rate = nova.rate();
    let modal = egui::Modal::new(egui::Id::unique("export")).show(ctx, |ui: &mut Ui| {
        ui.set_width(100.0 * theme::GRID);
        ui.label(s::EXPORT_AUDIO);
        ui.separator();
        row(ui, s::RENDERED_TRACK, |ui| {
            let text = source_name(nova, &ask.source);
            widgets::menu_button(ui, &text, s::RENDERED_TRACK, 46.0 * theme::GRID, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| sources(nova, ui, &mut ask.source));
            });
        });
        let meter = &nova.project().meter;
        row(ui, s::RENDER_START, |ui| {
            if let Some(t) = position_fields(ui, meter, ask.range.start, s::RENDER_START_PARTS, (true, false)).0 {
                ask.range.start = t.max(Ticks::ZERO);
            }
        });
        row(ui, s::RENDER_LENGTH, |ui| {
            let sig = meter.signature_at(ask.range.start);
            if let Some(len) = length_fields(ui, sig, ask.range.len, s::RENDER_LENGTH_PARTS).0 {
                ask.range.len = len;
            }
        });
        row(ui, "", |ui| {
            let ranges = [
                (s::SELECTION, selected_time(nova)),
                (s::LOOP_BRACE, Some(nova.project().loop_brace)),
                (s::WHOLE_SONG, Some(song(nova)).filter(|r| !r.is_empty())),
            ];
            for (name, range) in ranges {
                let on = range == Some(ask.range);
                let r = ui.add_enabled(range.is_some(), egui::Button::selectable(on, name));
                if let Some(range) = range.filter(|_| r.clicked()) {
                    ask.range = range;
                }
            }
        });
        ui.separator();
        ui.add_enabled(ask.source != Source::Main, egui::Checkbox::new(&mut now.effects, s::INCLUDE_EFFECTS))
            .on_hover_text(s::INCLUDE_EFFECTS_TIP);
        ui.checkbox(&mut now.as_loop, s::RENDER_AS_LOOP).on_hover_text(s::RENDER_AS_LOOP_TIP);
        ui.checkbox(&mut now.mono, s::CONVERT_TO_MONO);
        ui.checkbox(&mut now.normalize, s::NORMALIZE_EXPORT);
        ui.separator();
        row(ui, s::SAMPLE_RATE, |ui| {
            let mut to = now.rate.unwrap_or(rate);
            let all: Vec<u32> = RATES.into_iter().chain((!RATES.contains(&rate)).then_some(rate)).collect();
            choice(ui, s::EXPORT_RATE, &mut to, &all.iter().map(|r| (*r, s::hertz(*r))).collect::<Vec<_>>());
            now.rate = Some(to).filter(|r| *r != rate);
        });
        row(ui, s::FILE_TYPE, |ui| {
            choice(ui, s::FILE_TYPE, &mut now.format, &Format::ALL.map(|f| (f, s::format(f).to_owned())));
        });
        row(ui, s::BIT_DEPTH, |ui| {
            choice(ui, s::EXPORT_DEPTH, &mut now.depth, &Depth::ALL.map(|d| (d, d.bits().to_string())));
        });
        row(ui, s::DITHER, |ui| {
            ui.add_enabled_ui(now.depth != Depth::B32, |ui| {
                choice(ui, s::DITHER, &mut now.dither, &Dither::ALL.map(|d| (d, s::dither(d).to_owned())));
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            go = ui.add_enabled(!ask.range.is_empty(), egui::Button::new(s::EXPORT)).clicked();
            close = ui.button(s::CANCEL).clicked();
        });
    });
    nova.export.settings = now;
    if go {
        let name = nova.view.file.as_ref().and_then(|f| f.file_stem());
        let name = name.map_or(s::UNTITLED.to_owned(), |n| n.to_string_lossy().into_owned());
        let ext = now.format.extension();
        let mut chosen = rfd::AsyncFileDialog::new()
            .set_file_name(format!("{name}.{ext}"))
            .add_filter(s::format(now.format), &[ext]);
        if let Some(dir) = nova.view.file.as_ref().and_then(|f| f.parent()) {
            chosen = chosen.set_directory(dir);
        }
        let wanted = ask.clone();
        crate::ask::path(nova, crate::ask::Kind::Save, chosen, |nova, path| start(nova, wanted, path));
    }
    nova.export.ask = (!(close || modal.should_close())).then_some(ask);
}

/// Renders and writes, apart.
pub fn start(nova: &mut Nova, ask: Ask, path: PathBuf) {
    nova.export.ask = None;
    let settings = nova.export.settings;
    let project = nova.plugins.rack.stamp(nova.project());
    let rate = nova.rate();
    // The extension says what is inside.
    let path = path.with_extension(settings.format.extension());
    match work::prepare(nova, &project, render_rate(rate, &settings)) {
        Ok((library, rack)) => {
            let job = Job {
                project,
                options: nova.render_options(),
                library,
                rate,
                source: ask.source,
                range: ask.range,
                settings,
                path,
            };
            work::start(nova, s::EXPORTING, rack, move |go| {
                let done = job.run(&|part| go.on(part))?;
                Ok(Box::new(|nova: &mut Nova| nova.export.done = Some(done)))
            });
        }
        Err(e) => nova.view.message = e,
    }
}

fn report(nova: &mut Nova, ctx: &egui::Context) {
    let Some(done) = &nova.export.done else { return };
    let th = Theme::current(ctx);
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique("exported")).show(ctx, |ui: &mut Ui| {
        ui.set_width(130.0 * theme::GRID);
        ui.label(s::EXPORTED);
        ui.separator();
        egui::ScrollArea::vertical().max_height(100.0 * theme::GRID).show(ui, |ui| {
            egui::Grid::new("exported-files").num_columns(3).striped(true).show(ui, |ui| {
                for w in done {
                    let name = w.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(name).on_hover_text(w.path.display().to_string());
                    ui.label(s::lufs(w.lufs));
                    let peak = s::true_peak(w.peak);
                    if w.cut > 0 {
                        ui.colored_label(th.rec, s::clipped(&peak));
                    } else {
                        ui.label(peak);
                    }
                    ui.end_row();
                }
            });
        });
        ui.separator();
        close = ui.button(s::CLOSE).clicked();
    });
    if close || modal.should_close() {
        nova.export.done = None;
    }
}
