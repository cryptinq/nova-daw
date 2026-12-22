//! The sound of a sampler: its waveform, what is played of it, and its slices.

use std::path::{Path, PathBuf};

use egui::{Align2, CursorIcon, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use nova_core::arrangement::{AssetId, DeviceId};
use nova_core::edit::{self, device_mut};
use nova_core::native::instruments::SLICING;
use nova_core::native::{Model, Native, Sample, sampler::*};
use nova_core::project::Project;
use nova_dsp::instrument::Sound;
use nova_dsp::voice::Source;

use crate::app::Nova;
use crate::commands::SampleEdit;
use crate::device_view::{GAP, set_parameters};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets;

/// How near an edge is caught.
const REACH: f32 = 5.0;
/// Height of the strip that holds the ends of the region.
const STRIP: f32 = 2.0 * theme::GRID;
/// Closest look, in frames for the whole width.
const CLOSEST: f64 = 64.0;

/// What the mouse holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hold {
    From,
    To,
    Start,
    End,
    Loop,
    /// A cut, where it was.
    Cut(i64),
    /// The view: sideways it slides, up and down it zooms.
    View,
}

/// What is seen of a sound: first frame and number of frames.
pub type View = (f64, f64);

fn sample_mut(p: &mut Project, id: DeviceId) -> Option<&mut Sample> {
    device_mut(p, id)?.native_mut()?.sample.as_mut()
}

/// Name of a file without its folder nor its extension.
pub fn stem(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The name of what a sampler plays.
pub fn sample_name(p: &Project, n: &Native) -> Option<String> {
    Some(stem(&p.assets.get(&n.sample.as_ref()?.asset)?.path))
}

/// Puts a file in a sampler. What was set of the old sound goes, the rest stays.
pub fn load(nova: &mut Nova, id: DeviceId, path: &Path) -> Result<(), String> {
    let asset = crate::media::probe_asset(path)?;
    nova.history.edit(s::UNDO_LOAD_SAMPLE, |p| {
        let frames = asset.frames;
        let asset = edit::add_asset(p, asset);
        if let Some(n) = device_mut(p, id).and_then(|d| d.native_mut()) {
            put(n, asset, frames);
        }
    });
    Ok(())
}

/// The sound of a sampler; its bounds go back to the ends.
pub fn put(n: &mut Native, asset: AssetId, frames: i64) {
    n.sample = Some(Sample::new(asset, frames));
    for k in [START, LENGTH, LOOP_LENGTH] {
        n.set(k, n.model.specs()[k].default);
    }
}

/// Files dropped from the system on this area, once.
pub fn dropped(ui: &Ui, area: Rect) -> Vec<PathBuf> {
    let (files, pos) = ui.input(|i| (i.raw.dropped_files.clone(), i.pointer.hover_pos()));
    if files.is_empty() || !pos.is_some_and(|p| area.contains(p)) {
        return Vec::new();
    }
    let paths = files.iter().map(|f| f.path().to_path_buf());
    paths.filter(|p| nova_io::decode::is_audio_file(p)).collect()
}

fn pick_file() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter(s::AUDIO_FILES, &nova_io::decode::EXTENSIONS).pick_file()
}

fn report(nova: &mut Nova, r: Result<(), String>) {
    if let Err(e) = r {
        nova.view.message = e;
    }
}

/// The waveform of a sampler, and the ways to play it.
pub fn show(nova: &mut Nova, ui: &mut Ui, area: Rect, id: DeviceId, v: &[f64], color: egui::Color32) {
    let th = Theme::current(ui.ctx());
    let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - theme::CONTROL_HEIGHT), area.max);
    let wave = Rect::from_min_max(area.min, pos2(area.right(), bar.top() - GAP));
    modes(nova, ui, bar, id, v, color);
    if let Some(path) = dropped(ui, wave).into_iter().next() {
        let r = load(nova, id, &path);
        report(nova, r);
        return;
    }
    ui.painter().rect(wave, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let p = nova.history.project();
    let sample = edit::find_device(p, id).and_then(|(_, d)| d.native()).and_then(|n| n.sample.clone());
    let Some(sample) = sample else {
        ui.scope_builder(UiBuilder::new().max_rect(wave), |ui| {
            ui.centered_and_justified(|ui| {
                if ui.button(s::LOAD_SAMPLE).on_hover_text(s::LOAD_SAMPLE_TIP).clicked()
                    && let Some(path) = pick_file()
                {
                    let r = load(nova, id, &path);
                    report(nova, r);
                }
            });
        });
        return;
    };
    let Some(file) = p.assets.get(&sample.asset).cloned() else { return };
    let resp = ui.interact(wave, ui.scope_id().with("wave"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::GenericContainer, true, s::SAMPLE));
    let look = nova.device_view.looks.get(&id).copied().unwrap_or((0.0, file.frames as f64));
    let look = (look.0.clamp(0.0, (file.frames as f64 - look.1).max(0.0)), look.1.clamp(CLOSEST, file.frames as f64));
    let x = |f: f64| wave.left() + wave.width() * ((f - look.0) / look.1) as f32;
    let frame = |x: f32| look.0 + f64::from((x - wave.left()) / wave.width()) * look.1;

    let slicing = v[MODE] as usize == SLICING;
    let bounds = shown_bounds(nova, &sample, v, f64::from(file.rate));
    let found = nova.media.analysis(sample.asset).cloned();
    let bpm = p.tempo.bpm_at(nova_core::time::Ticks::ZERO);
    let slices = if slicing { nova_dsp::sampler::slices(v, &sample, &file, found.as_deref(), bpm) } else { Vec::new() };
    let hit = |at: Pos2| -> Hold {
        let near = |f: i64| (x(f as f64) - at.x).abs();
        let mut all: Vec<(Hold, f32)> = Vec::new();
        if at.y < wave.top() + STRIP {
            all.extend([(Hold::From, near(sample.from)), (Hold::To, near(sample.to))]);
        } else if slicing {
            all.extend(slices.iter().skip(1).map(|c| (Hold::Cut(*c), near(*c))));
        } else {
            all.extend([(Hold::Start, near(bounds.start)), (Hold::End, near(bounds.end))]);
            if bounds.cycle > 0 {
                all.push((Hold::Loop, near(bounds.end - bounds.cycle)));
            }
        }
        let best = all.into_iter().filter(|a| a.1 <= REACH).min_by(|a, b| a.1.total_cmp(&b.1));
        best.map_or(Hold::View, |b| b.0)
    };

    if resp.drag_started()
        && let Some(at) = ui.input(|i| i.pointer.press_origin())
    {
        let hold = hit(at);
        nova.device_view.sample_hold = Some((id, hold));
        if hold != Hold::View {
            nova.history.begin_gesture(s::UNDO_SAMPLE);
        }
    }
    let held = nova.device_view.sample_hold.filter(|h| h.0 == id).map(|h| h.1);
    if let (Some(hold), Some(at), true) = (held, resp.interact_pointer_pos(), resp.dragged()) {
        let to = frame(at.x).round().clamp(0.0, file.frames as f64) as i64;
        match hold {
            Hold::View => {
                let d = resp.drag_delta();
                let len = (look.1 * f64::from(-d.y * 0.02).exp()).clamp(CLOSEST, file.frames as f64);
                // What is under the mouse stays there.
                let part = f64::from((at.x - wave.left()) / wave.width());
                let from = frame(at.x) - part * len - f64::from(d.x / wave.width()) * len;
                nova.device_view.looks.insert(id, (from.clamp(0.0, file.frames as f64 - len), len));
            }
            Hold::From | Hold::To => nova.history.edit(s::UNDO_SAMPLE, |p| {
                if let Some(x) = sample_mut(p, id) {
                    match hold {
                        Hold::From => x.from = to.min(x.to - 1),
                        _ => x.to = to.max(x.from + 1),
                    }
                }
            }),
            Hold::Cut(was) => {
                nova.history.edit(s::UNDO_SAMPLE, |p| {
                    if let Some(x) = sample_mut(p, id) {
                        drop_cut(x, was);
                        add_cut(x, to);
                    }
                });
                nova.device_view.sample_hold = Some((id, Hold::Cut(to)));
            }
            Hold::Start | Hold::End | Hold::Loop => {
                let len = (sample.to - sample.from).max(1) as f64;
                let place = |f: i64| ((f - sample.from) as f64 / len).clamp(0.0, 1.0);
                let start = v[START] / 100.0;
                let end = (start + v[LENGTH] / 100.0).min(1.0);
                let all: Vec<(u32, f64)> = match hold {
                    // The end stays where it is.
                    Hold::Start => {
                        let a = place(to).min(end);
                        vec![(START as u32, a), (LENGTH as u32, end - a)]
                    }
                    Hold::End => vec![(LENGTH as u32, place(to) - start)],
                    _ => vec![(LOOP_LENGTH as u32, (end - place(to)) / (end - start).max(1e-9))],
                };
                let all: Vec<_> = all.into_iter().map(|(k, v)| (k, v.clamp(0.0, 1.0))).collect();
                set_parameters(nova, id, &all);
            }
        }
    }
    if resp.drag_stopped() {
        nova.device_view.sample_hold = None;
        if nova.history.in_gesture() {
            nova.history.end_gesture();
        }
    }
    if resp.double_clicked()
        && slicing
        && let Some(at) = resp.interact_pointer_pos()
    {
        let hold = hit(at);
        let to = frame(at.x).round() as i64;
        nova.history.edit(s::UNDO_SAMPLE, |p| {
            if let Some(x) = sample_mut(p, id) {
                match hold {
                    Hold::Cut(c) => drop_cut(x, c),
                    _ => add_cut(x, to),
                }
            }
        });
    }
    if let Some(at) = resp.hover_pos() {
        ui.ctx().set_cursor_icon(match hit(at) {
            Hold::View => CursorIcon::ZoomIn,
            _ => CursorIcon::ResizeHorizontal,
        });
    }
    menu(nova, &resp, id, &sample);

    // The sound, then what is played of it.
    let paint = ui.painter_at(wave);
    let Some(peaks) = nova.media.peaks(sample.asset) else {
        let text = nova.media.error(sample.asset).unwrap_or(s::ANALYZING);
        paint.text(wave.center(), Align2::CENTER_CENTER, text, theme::body(theme::SIZE_BODY), th.text2);
        return;
    };
    let light = theme::mix(color, egui::Color32::WHITE, 0.25);
    let inner = wave.shrink(1.0).with_min_y(wave.top() + STRIP);
    let step = look.1 / f64::from(wave.width());
    let level = nova_dsp::effect::gain(v[GAIN]) as f32;
    crate::arrange::cpu_waveform(&paint, peaks, inner, inner, inner, look.0, step, level, color, light);
    let (a, b) = if slicing { (sample.from, sample.to) } else { (bounds.start, bounds.end) };
    let dim = th.lane.gamma_multiply(0.7);
    let (xa, xb) = (x(a as f64), x(b as f64));
    paint.rect_filled(Rect::from_x_y_ranges(wave.left()..=xa.max(wave.left()), inner.y_range()), 0.0, dim);
    paint.rect_filled(Rect::from_x_y_ranges(xb.min(wave.right())..=wave.right(), inner.y_range()), 0.0, dim);
    let line = |f: i64, color| {
        paint
            .line_segment([pos2(x(f as f64), inner.top()), pos2(x(f as f64), inner.bottom())], Stroke::new(1.0, color));
    };
    for c in slices.iter().skip(1) {
        line(*c, if sample.cuts.contains(c) { th.play } else { th.accent });
    }
    if !slicing {
        line(bounds.start, th.accent);
        line(bounds.end, th.accent);
        if bounds.cycle > 0 {
            let from = bounds.end - bounds.cycle;
            line(from, th.text2);
            let y = inner.top()..=inner.top() + theme::GRID / 2.0;
            paint.rect_filled(Rect::from_x_y_ranges(x(from as f64)..=xb, y), 0.0, th.text2);
            if bounds.fade > 0 {
                // Where one end of the loop gives way to the other.
                let up = pos2(x((bounds.end - bounds.fade) as f64), inner.top());
                paint.line_segment([up, pos2(xb, inner.bottom())], Stroke::new(1.0, th.text2));
            }
        }
    }
    for (f, dir) in [(sample.from, 1.0f32), (sample.to, -1.0)] {
        let at = pos2(x(f as f64), wave.top() + 1.0);
        let shape = vec![at, at + vec2(dir * STRIP, 0.0), at + vec2(0.0, STRIP)];
        paint.add(egui::Shape::convex_polygon(shape, th.text2, Stroke::NONE));
    }
    let at = nova.device_view.shows.get(&id).map_or(-1.0, |s| s[0]);
    if at > 0.0 {
        line((f64::from(at) * file.frames as f64) as i64, th.play);
        ui.ctx().request_repaint();
    }
}

/// A place where a slice starts.
fn add_cut(x: &mut Sample, at: i64) {
    x.dropped.retain(|c| *c != at);
    if let Err(i) = x.cuts.binary_search(&at) {
        x.cuts.insert(i, at);
    }
}

/// One less: made by hand, or found.
fn drop_cut(x: &mut Sample, at: i64) {
    let before = x.cuts.len();
    x.cuts.retain(|c| *c != at);
    if x.cuts.len() == before {
        x.dropped.push(at);
    }
}

/// What the engine plays, in frames of the file.
fn shown_bounds(nova: &Nova, sample: &Sample, v: &[f64], rate: f64) -> nova_dsp::sampler::Bounds {
    let lib = nova.media.library();
    let k = f64::from(lib.rate) / rate;
    let at = |f: i64| (f as f64 * k).round() as i64;
    let data = lib.files.get(&sample.asset);
    let source = data.map_or(Source { left: &[], right: &[] }, |d| Source { left: d.channel(0), right: d.channel(1) });
    let sound = Sound { source, from: at(sample.from), to: at(sample.to), slices: &[] };
    let b = nova_dsp::sampler::bounds(v, &sound, f64::from(lib.rate));
    let back = |f: i64| (f as f64 / k).round() as i64;
    nova_dsp::sampler::Bounds { start: back(b.start), end: back(b.end), cycle: back(b.cycle), fade: back(b.fade) }
}

fn modes(nova: &mut Nova, ui: &mut Ui, bar: Rect, id: DeviceId, v: &[f64], color: egui::Color32) {
    let spec = &Model::Sampler.specs()[MODE];
    let nova_core::native::Scale::Choice(names) = spec.scale else { return };
    ui.scope_builder(UiBuilder::new().max_rect(bar).id_salt("modes"), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP / 2.0;
            for (k, name) in names.iter().enumerate() {
                let on = v[MODE] as usize == k;
                let name = s::native(name);
                if widgets::small_toggle(ui, on, name, &s::sampler_mode(name), color, s::SAMPLER_MODE_TIP).clicked()
                    && !on
                {
                    set_parameters(nova, id, &[(MODE as u32, spec.place(k as f64))]);
                }
            }
        });
    });
}

fn menu(nova: &mut Nova, resp: &egui::Response, id: DeviceId, sample: &Sample) {
    resp.context_menu(|ui| {
        let mut done = false;
        if ui.button(s::LOAD_SAMPLE).clicked() {
            done = true;
            if let Some(path) = pick_file() {
                let r = load(nova, id, &path);
                report(nova, r);
            }
        }
        if ui.button(s::NORMALIZE).clicked() {
            done = true;
            normalize(nova, id, sample);
        }
        for (label, kind) in [(s::CROP_SAMPLE, SampleEdit::Crop), (s::REVERSE, SampleEdit::Reverse)] {
            if ui.button(label).clicked() {
                done = true;
                let r = rewrite(nova, id, kind);
                report(nova, r);
            }
        }
        if ui.button(s::ZOOM_OUT_SAMPLE).clicked() {
            done = true;
            nova.device_view.looks.remove(&id);
        }
        if done {
            ui.close();
        }
    });
}

/// The loudest frame of the region reaches full scale.
fn normalize(nova: &mut Nova, id: DeviceId, sample: &Sample) {
    let lib = nova.media.library();
    let Some(d) = lib.files.get(&sample.asset) else { return };
    let rate = nova.project().assets.get(&sample.asset).map_or(lib.rate, |a| a.rate);
    let at = |f: i64| ((f as f64 * f64::from(lib.rate) / f64::from(rate)) as usize).min(d.frames);
    let all = d.channels.iter().flat_map(|c| &c[at(sample.from)..at(sample.to)]);
    let peak = all.fold(0.0f32, |a, x| a.max(x.abs()));
    if peak > 0.0 {
        let place = Model::Sampler.specs()[GAIN].place(-nova_dsp::effect::decibels(f64::from(peak)));
        set_parameters(nova, id, &[(GAIN as u32, place)]);
    }
}

/// Writes the region to a new file, as it is or backwards, and plays that one.
pub fn rewrite(nova: &mut Nova, id: DeviceId, kind: SampleEdit) -> Result<(), String> {
    let p = nova.project();
    let Some(n) = edit::find_device(p, id).and_then(|(_, d)| d.native()) else { return Ok(()) };
    let (Some(x), Some(name)) = (n.sample.clone(), sample_name(p, n)) else { return Ok(()) };
    let (asset, data) = crate::commands::write_part(nova, x.asset, (x.from, x.to), kind, &name)?;
    let frames = data.frames as i64;
    let there = |f: &i64| match kind {
        SampleEdit::Crop => f - x.from,
        SampleEdit::Reverse => x.to - f,
    };
    let moved = |all: &[i64]| {
        let mut all: Vec<i64> = all.iter().map(there).filter(|f| *f > 0 && *f < frames).collect();
        all.sort_unstable();
        all
    };
    let (cuts, dropped) = (moved(&x.cuts), moved(&x.dropped));
    let mut new = x.asset;
    nova.history.edit(s::UNDO_SAMPLE, |p| {
        new = edit::add_asset(p, asset);
        if let Some(s) = sample_mut(p, id) {
            *s = Sample { asset: new, from: 0, to: frames, cuts, dropped };
        }
    });
    nova.media.insert(new, &data);
    nova.device_view.looks.remove(&id);
    Ok(())
}
