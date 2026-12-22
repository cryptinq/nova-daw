//! Sound of the selected audio clips (`docs/spec/04-audio-warp.md` §2 and §6): warp, its mode,
//! pitch and gain.

use egui::{Button, Role, Ui, WidgetInfo, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{
    MAX_CLIP_GAIN_DB, MAX_DETUNE, MAX_TRANSPOSE, MIN_CLIP_GAIN_DB, Pitch, Placement, PlacementId,
};
use nova_core::edit;
use nova_core::project::Project;
use nova_core::warp::{
    MAX_CLIP_BPM, MIN_CLIP_BPM, ORDER, Preserve, TEXTURE_GRAIN, TONES_GRAIN, TransientLoop, WarpMode, WarpParams,
};

use crate::app::Nova;
use crate::clip_view::report;
use crate::commands::{self, SampleEdit};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{NumField, NumOutput, icon_button, menu_button, small_toggle};

const MENU_WIDTH: f32 = 32.0 * theme::GRID;
const LABEL_WIDTH: f32 = 15.0 * theme::GRID;

fn row_label(ui: &mut Ui, text: &str) {
    crate::clip_view::label(ui, text, LABEL_WIDTH);
}

pub fn show(nova: &mut Nova, ui: &mut Ui, p: &Project, clips: &[Placement], ids: &[PlacementId]) {
    ui.spacing_mut().item_spacing = vec2(theme::GRID, theme::GRID);
    warp_row(nova, ui, p, clips, ids);
    if clips.iter().all(|c| c.clip.warp.is_some()) {
        mode_rows(nova, ui, clips, ids);
    }
    if clips.iter().all(|c| c.clip.warp.is_some()) {
        lead_row(nova, ui, clips, ids);
    }
    pitch_row(nova, ui, clips, ids);
    gain_row(nova, ui, clips, ids);
    ui.horizontal(|ui| {
        for (glyph, name, kind) in
            [(icon::FLIP_HORIZONTAL, s::REVERSE, SampleEdit::Reverse), (icon::CROP, s::CROP_SAMPLE, SampleEdit::Crop)]
        {
            if icon_button(ui, glyph, name, None, name).clicked() {
                report(nova, |n| commands::edit_samples(n, ids, kind));
            }
        }
        if icon_button(ui, icon::SWAP, s::REPLACE_FILE, None, s::REPLACE_FILE).clicked()
            && let Some(path) =
                rfd::FileDialog::new().add_filter(s::AUDIO_FILES, &nova_io::decode::EXTENSIONS).pick_file()
        {
            report(nova, |n| commands::replace_file(n, ids, &path));
        }
    });
}

/// Puts what a field did in the history, a drag as one step.
fn follow(nova: &mut Nova, out: &NumOutput, label: &'static str, change: impl FnOnce(&mut Project, f64)) {
    if out.began {
        nova.history.begin_gesture(label);
    }
    if let Some(v) = out.value {
        nova.history.edit(label, |p| change(p, v));
    }
    if out.ended {
        nova.history.end_gesture();
    }
}

/// The value that the clips share, or its range.
fn range_text(values: impl Iterator<Item = f64> + Clone, text: impl Fn(f64) -> String) -> (f64, String) {
    let (lo, hi) = (values.clone().fold(f64::MAX, f64::min), values.fold(f64::MIN, f64::max));
    (hi, if lo == hi { text(lo) } else { format!("{} .. {}", text(lo), text(hi)) })
}

/// Warp switch and, for warped clips, their tempo.
fn warp_row(nova: &mut Nova, ui: &mut Ui, p: &Project, clips: &[Placement], ids: &[PlacementId]) {
    let on = clips.iter().all(|c| c.clip.warp.is_some());
    ui.horizontal(|ui| {
        let b = Button::selectable(on, s::WARP)
            .frame_when_inactive(true)
            .min_size(vec2(LABEL_WIDTH, theme::CONTROL_HEIGHT));
        if ui.add(b).on_hover_text(s::WARP_TIP).clicked() {
            commands::set_warp(nova, ids, !on);
        }
        let first = &clips[0];
        let info = first.clip.audio().and_then(|(a, _)| p.assets.get(&a));
        let (Some(w), Some(a), true) = (&first.clip.warp, info, on) else { return };
        let bpm = w.map.bpm(a.rate);
        let set = |p: &mut Project, bpm: f64| ids.iter().for_each(|id| edit::set_clip_bpm(p, *id, bpm));
        let out = NumField::new(s::CLIP_BPM_LABEL, bpm, MIN_CLIP_BPM, MAX_CLIP_BPM)
            .default_value(p.tempo.bpm_at(first.start))
            .decimals(2)
            .chars(6)
            .show(ui);
        follow(nova, &out, s::UNDO_CLIP_BPM, set);
        if out.value.is_some() {
            // The same sound stays in view.
            nova.clip_view.shown = None;
        }
        let _ = out.response.on_hover_text(s::CLIP_BPM);
        for (text, name, k) in [("÷2", s::HALVE_BPM, 0.5), ("×2", s::DOUBLE_BPM, 2.0)] {
            let r = ui.add(Button::new(text).min_size(vec2(0.0, theme::CONTROL_HEIGHT)));
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if r.on_hover_text(name).clicked() {
                nova.history.edit(s::UNDO_CLIP_BPM, |p| set(p, bpm * k));
                nova.clip_view.shown = None;
            }
        }
    });
}

/// Who follows whom: the clip the song, or the song the clip.
fn lead_row(nova: &mut Nova, ui: &mut Ui, clips: &[Placement], ids: &[PlacementId]) {
    let leads = clips.iter().all(|c| c.clip.warp.as_ref().is_some_and(|w| w.lead));
    let accent = Theme::current(ui.ctx()).accent;
    let free = nova.project().tempo.external.is_none();
    let row = ui.horizontal(|ui| {
        if !free {
            ui.disable();
        }
        row_label(ui, s::LEAD_ROW);
        for (lead, text, tip) in [(false, s::FOLLOW_TEMPO, s::FOLLOW_TEMPO_TIP), (true, s::LEAD_TEMPO, s::LEAD_TIP)] {
            if small_toggle(ui, leads == lead, text, text, accent, tip).clicked() && leads != lead {
                nova.history.edit(s::UNDO_LEAD, |p| {
                    edit::update_clips(p, ids, |c, _| c.warp.iter_mut().for_each(|w| w.lead = lead));
                });
            }
        }
    });
    if !free {
        row.response.on_hover_text(s::LEAD_IS_OFF);
    }
}

fn update(p: &mut Project, ids: &[PlacementId], mut f: impl FnMut(&mut WarpParams)) {
    edit::update_clips(p, ids, |c, _| {
        if let Some(w) = &mut c.warp {
            f(&mut w.params);
        }
    });
}

/// Mode of warped clips, and its controls.
fn mode_rows(nova: &mut Nova, ui: &mut Ui, clips: &[Placement], ids: &[PlacementId]) {
    let Some(w) = clips[0].clip.warp.as_ref() else { return };
    let (mode, q) = (w.mode, w.params);
    let same = clips.iter().all(|c| c.clip.warp.as_ref().is_some_and(|w| w.mode == mode));
    ui.horizontal(|ui| {
        row_label(ui, s::WARP_MODE);
        let text = if same { s::warp_mode(mode) } else { s::MIXED };
        menu_button(ui, text, s::WARP_MODE_TIP, MENU_WIDTH, |ui| {
            for m in WarpMode::ALL {
                if ui.radio(same && m == mode, s::warp_mode(m)).clicked() {
                    nova.history.edit(s::UNDO_WARP_MODE, |p| {
                        edit::update_clips(p, ids, |c, _| c.warp.iter_mut().for_each(|w| w.mode = m));
                    });
                    ui.close();
                }
            }
        });
    });
    if !same {
        return;
    }
    let field = |nova: &mut Nova,
                 ui: &mut Ui,
                 (title, name): (&str, &str),
                 (v, lo, hi, default): (f64, f64, f64, f64),
                 unit: &str,
                 set: fn(&mut WarpParams, f64)| {
        ui.horizontal(|ui| {
            row_label(ui, title);
            let text = format!("{v:.0}{unit}");
            let out = NumField::new(name, v, lo, hi).default_value(default).chars(8).text(text).show(ui);
            follow(nova, &out, s::UNDO_WARP_MODE, |p, v| update(p, ids, |q| set(q, v)));
        });
    };
    let d = WarpParams::default();
    match mode {
        WarpMode::Beats => {
            ui.horizontal(|ui| {
                row_label(ui, s::PRESERVE);
                menu_button(ui, &s::preserve(q.preserve), s::PRESERVE_TIP, MENU_WIDTH, |ui| {
                    let all = [Preserve::Transients].into_iter().chain(Preserve::DIVISIONS.map(Preserve::Division));
                    for v in all {
                        if ui.radio(v == q.preserve, s::preserve(v)).clicked() {
                            nova.history.edit(s::UNDO_WARP_MODE, |p| update(p, ids, |q| q.preserve = v));
                            ui.close();
                        }
                    }
                });
            });
            ui.horizontal(|ui| {
                row_label(ui, s::TRANSIENT_LOOP);
                let width = 20.0 * theme::GRID;
                menu_button(ui, s::transient_loop(q.transient_loop), s::TRANSIENT_LOOP_TIP, width, |ui| {
                    for v in [TransientLoop::Off, TransientLoop::Forward, TransientLoop::BackAndForth] {
                        if ui.radio(v == q.transient_loop, s::transient_loop(v)).clicked() {
                            nova.history.edit(s::UNDO_WARP_MODE, |p| update(p, ids, |q| q.transient_loop = v));
                            ui.close();
                        }
                    }
                });
                let v = f64::from(q.envelope);
                let out = NumField::new(s::TRANSIENT_ENVELOPE, v, 0.0, 100.0).default_value(100.0).chars(3).show(ui);
                follow(nova, &out, s::UNDO_WARP_MODE, |p, v| update(p, ids, |q| q.envelope = v as u8));
                let _ = out.response.on_hover_text(s::TRANSIENT_ENVELOPE);
            });
        }
        WarpMode::Tones => {
            let (lo, hi) = (f64::from(*TONES_GRAIN.start()), f64::from(*TONES_GRAIN.end()));
            let v = (f64::from(q.tones_grain), lo, hi, f64::from(d.tones_grain));
            field(nova, ui, (s::GRAIN, s::GRAIN_SIZE), v, " ms", |q, v| q.tones_grain = v as f32);
        }
        WarpMode::Texture => {
            let (lo, hi) = (f64::from(*TEXTURE_GRAIN.start()), f64::from(*TEXTURE_GRAIN.end()));
            let v = (f64::from(q.texture_grain), lo, hi, f64::from(d.texture_grain));
            field(nova, ui, (s::GRAIN, s::GRAIN_SIZE), v, " ms", |q, v| q.texture_grain = v as f32);
            let v = (f64::from(q.fluctuation), 0.0, 100.0, f64::from(d.fluctuation));
            field(nova, ui, (s::FLUX, s::FLUCTUATION), v, "", |q, v| q.fluctuation = v as u8);
        }
        WarpMode::ComplexPro => {
            let v = (f64::from(q.formants), 0.0, 100.0, f64::from(d.formants));
            field(nova, ui, (s::FORMANTS, s::FORMANTS), v, " %", |q, v| q.formants = v as u8);
            let v = (f64::from(q.order), f64::from(*ORDER.start()), f64::from(*ORDER.end()), f64::from(d.order));
            field(nova, ui, (s::FORMANT_ENVELOPE, s::FORMANT_ENVELOPE_TIP), v, "", |q, v| q.order = v as u16);
        }
        WarpMode::RePitch | WarpMode::Complex => {}
    }
}

/// Transposition. Re-Pitch has none: its pitch is the tempo's.
fn pitch_row(nova: &mut Nova, ui: &mut Ui, clips: &[Placement], ids: &[PlacementId]) {
    let fixed = |c: &Placement| c.clip.warp.as_ref().is_some_and(|w| w.mode == WarpMode::RePitch);
    let enabled = !clips.iter().any(fixed);
    ui.horizontal(|ui| {
        row_label(ui, s::PITCH);
        let of = |c: &Placement| (f64::from(c.clip.pitch.semitones), f64::from(c.clip.pitch.cents));
        let sides = [
            (
                s::TRANSPOSE,
                f64::from(MAX_TRANSPOSE),
                range_text(clips.iter().map(|c| of(c).0), |v| s::semitones(v as i32)),
            ),
            (s::DETUNE, f64::from(MAX_DETUNE), range_text(clips.iter().map(|c| of(c).1), |v| s::cents(v as i32))),
        ];
        for (i, (name, most, (now, text))) in sides.into_iter().enumerate() {
            let chars = if text.contains("..") { 16 } else { 6 };
            let out = NumField::new(name, now, -most, most)
                .default_value(0.0)
                .chars(chars)
                .text(text)
                .enabled(enabled)
                .show(ui);
            // Dragging moves every clip by the same amount; a typed or default value sets all.
            let relative = out.response.dragged();
            follow(nova, &out, s::UNDO_PITCH, |p, v| {
                for id in ids {
                    let Some(old) = edit::find(p, *id).map(|(_, c)| c.clip.pitch) else { continue };
                    let new = |old: i8| (if relative { f64::from(old) + v - now } else { v }).clamp(-most, most) as i8;
                    let pitch = match i {
                        0 => Pitch { semitones: new(old.semitones), ..old },
                        _ => Pitch { cents: new(old.cents), ..old },
                    };
                    edit::set_pitch(p, *id, pitch);
                }
            });
            let _ = out.response.on_hover_text(name);
        }
    });
}

fn gain_text(db: f64) -> String {
    if db <= f64::from(MIN_CLIP_GAIN_DB) { "-inf".to_owned() } else { format!("{db:.1}") }
}

fn gain_row(nova: &mut Nova, ui: &mut Ui, clips: &[Placement], ids: &[PlacementId]) {
    let (hi, text) = range_text(clips.iter().map(|c| f64::from(c.clip.gain_db)), gain_text);
    ui.horizontal(|ui| {
        row_label(ui, s::GAIN);
        let chars = if text.contains("..") { 14 } else { 6 };
        let out = NumField::new(s::CLIP_GAIN, hi, f64::from(MIN_CLIP_GAIN_DB), f64::from(MAX_CLIP_GAIN_DB))
            .default_value(0.0)
            .step(0.5)
            .decimals(1)
            .chars(chars)
            .text(text)
            .show(ui);
        let relative = out.response.dragged();
        follow(nova, &out, s::UNDO_CLIP_GAIN, |p, v| {
            edit::update_clips(p, ids, |c, _| {
                let db = if relative { c.gain_db + (v - hi) as f32 } else { v as f32 };
                c.gain_db = db.clamp(MIN_CLIP_GAIN_DB, MAX_CLIP_GAIN_DB);
            });
        });
        ui.label(egui::RichText::new(s::DB).color(Theme::current(ui.ctx()).text3));
    });
}
