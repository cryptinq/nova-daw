//! The control bar (`docs/spec/02-transport.md`, `docs/design-ui.md`).

use egui::{Align, Layout, Ui};
use egui_phosphor::regular as icon;
use nova_core::automation::ParamId;
use nova_core::project::{ClickDivision, CountIn, Project, RecordQuantization, TickRange};
use nova_core::time::{MAX_BPM, MIN_BPM, Meter, Signature, Ticks};

use crate::app::Nova;
use crate::keymap::Action;
use crate::remote::{Mode, spot};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{NumField, NumOutput, cluster, icon_button, solid_button, stereo_meter, toggle};
use nova_core::remote::{Button, To};

const DENOMINATORS: [u8; 5] = [1, 2, 4, 8, 16];
const COUNT_INS: [u8; 3] = [1, 2, 4];
const DIVISIONS: [u8; 5] = [1, 2, 4, 8, 16];
/// Taps further apart than this start a new count.
const TAP_RESET_SECONDS: f64 = 2.0;
const TAPS_AVERAGED: usize = 4;

fn tip(nova: &Nova, text: &str, action: Action) -> String {
    match nova.keymap.shortcut(action) {
        Some(k) => format!("{text} ({k})"),
        None => text.to_owned(),
    }
}

/// Applies a field's output to the document as one undo step (a whole drag is one step).
fn edit(nova: &mut Nova, out: &NumOutput, label: &'static str, f: impl FnOnce(&mut Project, f64)) {
    if out.began {
        nova.history.begin_gesture(label);
    }
    if let Some(v) = out.value {
        crate::automation::control(nova, label, |p| f(p, v));
    }
    if out.ended {
        nova.history.end_gesture();
    }
}

/// Settings, load and a short meter.
const RIGHT_SIDE: f32 = 46.0 * theme::GRID;

/// Between two parts of a cluster.
fn gap(ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let (r, _) = ui.allocate_exact_size(egui::vec2(2.0 * theme::GRID, theme::CONTROL_HEIGHT), egui::Sense::hover());
    ui.painter().vline(r.center().x, r.shrink(1.5 * theme::GRID).y_range(), egui::Stroke::new(1.0, th.line));
}

pub fn show(nova: &mut Nova, ui: &mut Ui) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = theme::GRID;
        // In a narrow window, what does not fit is scrolled to.
        let room = (ui.available_width() - RIGHT_SIDE).max(0.0);
        let bar = egui::ScrollArea::horizontal()
            .max_width(room)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        bar.show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = theme::GRID;
            cluster(ui, |ui| file_menu(nova, ui));
            cluster(ui, |ui| {
                crate::sync::control(nova, ui);
                tempo(nova, ui);
                gap(ui);
                signature(nova, ui);
            });
            cluster(ui, |ui| {
                metronome(nova, ui);
                quantization(nova, ui);
                crate::grooves::control(nova, ui);
            });
            cluster(ui, |ui| position(nova, ui));
            cluster(ui, |ui| transport(nova, ui));
            cluster(ui, |ui| loop_punch(nova, ui));
            cluster(ui, |ui| scale_and_keys(nova, ui));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = theme::GRID / 2.0;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
            right_side(nova, ui);
        });
    });
}

fn file_menu(nova: &mut Nova, ui: &mut Ui) {
    let r = icon_button(ui, icon::LIST, s::FILE_MENU, None, s::FILE_MENU);
    egui::Popup::menu(&r).show(|ui| {
        let groups: [&[(&str, Action)]; 5] = [
            &[(s::NEW_PROJECT, Action::New), (s::OPEN_PROJECT, Action::Open)],
            &[
                (s::SAVE_PROJECT, Action::Save),
                (s::SAVE_PROJECT_AS, Action::SaveAs),
                (s::SAVE_COPY, Action::SaveCopy),
                (s::COLLECT_ALL, Action::CollectAll),
            ],
            &[(s::SAVE_DEFAULT, Action::SaveDefault), (s::SAVE_TEMPLATE, Action::SaveTemplate)],
            &[(s::EXPORT_AUDIO, Action::Export)],
            &[(s::SETTINGS, Action::Settings)],
        ];
        for (k, group) in groups.into_iter().enumerate() {
            if k == 1 {
                ui.menu_button(s::NEW_FROM_TEMPLATE, |ui| {
                    let all = nova.places.all_templates();
                    if all.is_empty() {
                        ui.add_enabled(false, egui::Button::new(s::NO_TEMPLATE));
                    }
                    for (name, file) in all {
                        if ui.button(name).clicked() {
                            crate::files::new_from(nova, &file);
                            ui.close();
                        }
                    }
                });
            }
            if k > 0 {
                ui.separator();
            }
            for (name, action) in group {
                let keys = nova.keymap.shortcut(*action).unwrap_or_default();
                if ui.add(egui::Button::new(*name).shortcut_text(keys)).clicked() {
                    nova.act(*action, 0.0);
                    ui.close();
                }
            }
        }
    });
}

fn tempo(nova: &mut Nova, ui: &mut Ui) {
    // Rounded first: 131.998 is 132.00, not 131 and 100 hundredths.
    let bpm = (crate::automation::tempo(nova) * 100.0).round() / 100.0;
    let whole = bpm.trunc();
    let hundredths = ((bpm - whole) * 100.0).round();
    let t = &nova.project().tempo;
    let why = if t.external.is_some() { s::TEMPO_IS_EXTERNAL } else { s::TEMPO_IS_LED };
    let own = t.external.is_none() && t.led.is_empty();
    let out = NumField::new(s::TEMPO, whole, MIN_BPM, MAX_BPM).default_value(120.0).chars(3).enabled(own).show(ui);
    let out = out_on_hover(out, if own { s::TEMPO } else { why });
    crate::automation::attach(nova, ui, &out.response, nova_core::project::MAIN, ParamId::Tempo);
    edit(nova, &out, s::UNDO_TEMPO, |p, v| p.tempo.bpm = (v + hundredths / 100.0).clamp(MIN_BPM, MAX_BPM));
    let out = NumField::new(s::TEMPO_HUNDREDTHS, hundredths, 0.0, 99.0)
        .chars(2)
        .text(format!("{hundredths:02.0}"))
        .enabled(own)
        .show(ui);
    edit(nova, &out, s::UNDO_TEMPO, |p, v| p.tempo.bpm = (whole + v / 100.0).clamp(MIN_BPM, MAX_BPM));
    let r = ui.add_enabled(own, egui::Button::new(s::TAP).min_size(egui::vec2(0.0, theme::CONTROL_HEIGHT)));
    if r.clicked() {
        tap(nova, ui.input(|i| i.time));
    }
    spot(nova, ui, &r, To::Button(Button::Tap));
}

fn out_on_hover(mut out: NumOutput, text: &str) -> NumOutput {
    out.response = out.response.on_hover_text(text);
    out
}

/// Tap tempo: the tempo follows the average interval of the last taps, from the second tap.
pub fn tap(nova: &mut Nova, now: f64) {
    let t = &nova.project().tempo;
    if t.external.is_some() || !t.led.is_empty() {
        nova.view.message = if t.external.is_some() { s::TEMPO_IS_EXTERNAL } else { s::TEMPO_IS_LED }.to_owned();
        return;
    }
    let taps = &mut nova.view.taps;
    if taps.last().is_some_and(|&t| now - t > TAP_RESET_SECONDS) {
        taps.clear();
    }
    taps.push(now);
    if taps.len() > TAPS_AVERAGED + 1 {
        taps.remove(0);
    }
    if taps.len() >= 2 {
        let avg = (taps[taps.len() - 1] - taps[0]) / (taps.len() - 1) as f64;
        if avg > 0.0 {
            let bpm = ((60.0 / avg) * 100.0).round() / 100.0;
            crate::automation::control(nova, s::UNDO_TEMPO, |p| p.tempo.bpm = bpm.clamp(MIN_BPM, MAX_BPM));
        }
    }
}

/// The signature in force at the shown position. Editing it changes the segment it governs.
fn signature(nova: &mut Nova, ui: &mut Ui) {
    let (at, sig) = nova.project().meter.segment_at(nova.shown_position());
    let out =
        NumField::new(s::SIGNATURE_NUMERATOR, sig.numerator as f64, 1.0, 99.0).default_value(4.0).chars(2).show(ui);
    edit(nova, &out, s::UNDO_SIGNATURE, |p, v| {
        if let Some(n) = Signature::new(v as u8, sig.denominator) {
            nova_core::edit::set_signature(p, at, n);
        }
    });
    ui.label(egui::RichText::new("/").font(theme::mono(theme::SIZE_LARGE)).color(Theme::current(ui.ctx()).text3));
    let out =
        NumField::new(s::SIGNATURE_DENOMINATOR, sig.denominator as f64, 1.0, 16.0).default_value(4.0).chars(2).show(ui);
    edit(nova, &out, s::UNDO_SIGNATURE, |p, v| {
        if let Some(n) = Signature::new(sig.numerator, snap_denominator(sig.denominator, v as u8)) {
            nova_core::edit::set_signature(p, at, n);
        }
    });
}

fn quantization(nova: &mut Nova, ui: &mut Ui) {
    use nova_core::project::Quantization;
    let now = nova.project().quantization;
    let r = ui.add(
        egui::Button::new(crate::nav::quantization_label(now))
            .min_size(egui::vec2(12.0 * theme::GRID, theme::CONTROL_HEIGHT)),
    );
    egui::Popup::menu(&r).show(|ui| {
        for q in Quantization::ALL {
            let action = Action::GlobalQuantization(q);
            let b = egui::Button::selectable(q == now, crate::nav::quantization_label(q))
                .shortcut_text(nova.keymap.shortcut(action).unwrap_or_default());
            if ui.add(b).clicked() {
                nova.act(action, 0.0);
                ui.close();
            }
        }
    });
    let _ = r.on_hover_text(s::QUANTIZATION);
}

/// A value typed or dragged into the denominator field, moved to a valid denominator in the
/// direction of the change.
pub fn snap_denominator(old: u8, v: u8) -> u8 {
    if DENOMINATORS.contains(&v) {
        v
    } else if v > old {
        DENOMINATORS.iter().copied().find(|&d| d > v).unwrap_or(16)
    } else {
        DENOMINATORS.iter().rev().copied().find(|&d| d < v).unwrap_or(1)
    }
}

fn division_fits(division: ClickDivision, sig: Signature) -> bool {
    let step = nova_engine::plan::RenderPlan::click_step(division, sig);
    sig.bar_len().0 % step.0 == 0
}

fn metronome(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let m = nova.project().metronome.clone();
    let tip_text = tip(nova, s::METRONOME, Action::Metronome);
    let r = toggle(ui, m.on, icon::METRONOME, s::METRONOME, th.accent, &tip_text);
    if r.clicked() {
        nova.act(Action::Metronome, 0.0);
    }
    spot(nova, ui, &r, To::Button(Button::Metronome));
    let sig = nova.project().meter.signature_at(nova.shown_position());
    let r = icon_button(ui, icon::CARET_DOWN, s::METRONOME_OPTIONS, None, s::METRONOME_OPTIONS);
    egui::Popup::menu(&r).show(|ui| {
        ui.label(egui::RichText::new(s::DIVISION).color(th.text2));
        let mut choice = m.division;
        ui.radio_value(&mut choice, ClickDivision::Auto, s::DIVISION_AUTO);
        for n in DIVISIONS {
            let d = ClickDivision::Note(n);
            ui.add_enabled_ui(division_fits(d, sig), |ui| ui.radio_value(&mut choice, d, format!("1/{n}")));
        }
        if choice != m.division {
            nova.history.edit(s::UNDO_METRONOME, |p| p.metronome.division = choice);
        }
        ui.separator();
        ui.label(egui::RichText::new(s::COUNT_IN).color(th.text2));
        let mut count = m.count_in;
        ui.radio_value(&mut count, CountIn::None, s::COUNT_IN_NONE);
        for n in COUNT_INS {
            ui.radio_value(&mut count, CountIn::Bars(n), s::bars(n));
        }
        if count != m.count_in {
            nova.history.edit(s::UNDO_METRONOME, |p| p.metronome.count_in = count);
        }
        ui.separator();
        let mut only = m.only_while_recording;
        if ui.checkbox(&mut only, s::ONLY_WHILE_RECORDING).changed() {
            nova.history.edit(s::UNDO_METRONOME, |p| p.metronome.only_while_recording = only);
        }
    });
}

/// Three fields showing bar.beat.sixteenth; returns the new position when one was edited.
pub(crate) fn position_fields(
    ui: &mut Ui,
    meter: &Meter,
    at: Ticks,
    labels: [&str; 3],
    (enabled, large): (bool, bool),
) -> (Option<Ticks>, bool, bool) {
    let bb = meter.to_bar_beat(at);
    let sig = meter.signature_at(at);
    let beats = sig.numerator as f64;
    let sixteenths = (Ticks::beat(sig.denominator).0 / Ticks::beat(16).0).max(1) as f64;
    let mut new = None;
    let (mut began, mut ended) = (false, false);
    let parts = [
        (bb.bar as f64, -9_999.0, 99_999.0, if large { 4 } else { 3 }),
        (bb.beat as f64, 1.0, beats, 2),
        (bb.sixteenth as f64, 1.0, sixteenths, 2),
    ];
    let mut vals = [bb.bar, bb.beat, bb.sixteenth];
    for (i, (v, lo, hi, chars)) in parts.into_iter().enumerate() {
        let out =
            NumField::new(labels[i], v, lo, hi).default_value(1.0).chars(chars).large(large).enabled(enabled).show(ui);
        began |= out.began;
        ended |= out.ended;
        if let Some(nv) = out.value {
            vals[i] = nv as i64;
            new = Some(meter.from_bar_beat(vals[0], vals[1], vals[2]));
        }
    }
    (new, began, ended)
}

/// Where the song is.
fn position(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let meter = nova.project().meter.clone();
    let labels = [s::POSITION_BAR, s::POSITION_BEAT, s::POSITION_SIXTEENTH];
    match nova.status.count_in {
        // Bars left, from -2.1.1 for two of them, then the start.
        Some(left) => {
            let sig = meter.signature_at(nova.shown_position());
            let bar = sig.bar_len().0;
            let bars = (left.0 + bar - 1) / bar;
            let [_, beat, six] = length_parts(Ticks(bars * bar - left.0), sig);
            for (label, v, chars) in [(labels[0], -bars, 4), (labels[1], beat + 1, 2), (labels[2], six + 1, 2)] {
                let v = v as f64;
                NumField::new(label, v, v, v).chars(chars).large(true).color(Some(th.solo)).enabled(false).show(ui);
            }
        }
        None => {
            let (new, _, _) = position_fields(ui, &meter, nova.shown_position(), labels, (true, true));
            if let Some(t) = new {
                nova.locate(t);
            }
        }
    }
}

fn transport(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let playing = nova.status.playing;
    let play_tip = tip(nova, s::PLAY, Action::PlayStop);
    let r = solid_button(ui, icon::PLAY, s::PLAY, playing.then_some(th.play), &play_tip);
    if r.clicked() {
        crate::record::play(nova, nova.view.insert, nova.status.recording);
    }
    spot(nova, ui, &r, To::Button(Button::Play));
    let stop_tip = tip(nova, s::STOP, Action::BackToStart);
    let r = solid_button(ui, icon::STOP, s::STOP, None, &stop_tip);
    if r.double_clicked() {
        nova.act(Action::BackToStart, 0.0);
    } else if r.clicked() {
        nova.audio.send(nova_engine::realtime::Command::Stop);
    }
    spot(nova, ui, &r, To::Button(Button::Stop));
    let on = nova.status.recording;
    let rec_tip = tip(nova, s::RECORD_TIP, Action::Record);
    let r = solid_button(ui, icon::RECORD, s::RECORD, on.then_some(th.rec), &rec_tip);
    if r.clicked() {
        let shift = ui.input(|i| i.modifiers.shift);
        nova.act(if shift { Action::RecordOther } else { Action::Record }, 0.0);
    }
    spot(nova, ui, &r, To::Button(Button::Record));
    record_options(nova, ui);
    let overdub = nova.project().overdub;
    let r = toggle(ui, overdub, icon::PLUS, s::OVERDUB, th.rec, s::OVERDUB);
    if r.clicked() {
        nova.history.edit(s::UNDO_OVERDUB, |p| p.overdub = !overdub);
    }
    spot(nova, ui, &r, To::Button(Button::Overdub));
    crate::automation::control_buttons(nova, ui);
    let capture = tip(nova, s::CAPTURE_TIP, Action::CaptureMidi);
    let r = icon_button(ui, icon::CORNERS_OUT, s::CAPTURE_MIDI, None, &capture);
    if r.clicked() {
        nova.act(Action::CaptureMidi, 0.0);
    }
    spot(nova, ui, &r, To::Button(Button::Capture));
}

fn record_options(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let r = icon_button(ui, icon::CARET_DOWN, s::RECORD_OPTIONS, None, s::RECORD_OPTIONS);
    egui::Popup::menu(&r).show(|ui| {
        ui.checkbox(&mut nova.recorder.starts_playback, s::START_WITH_RECORD);
        ui.separator();
        ui.label(egui::RichText::new(s::RECORD_QUANTIZATION).color(th.text2));
        let now = nova.project().record_quantization;
        // It cannot change during a take.
        ui.add_enabled_ui(!nova.status.recording, |ui| {
            for q in RecordQuantization::ALL {
                if ui.radio(q == now, s::record_quantization(q)).clicked() {
                    nova.history.edit(s::RECORD_QUANTIZATION, |p| p.record_quantization = q);
                    ui.close();
                }
            }
        });
    });
}

pub(crate) fn length_parts(len: Ticks, sig: Signature) -> [i64; 3] {
    let bar = sig.bar_len().0;
    let beat = Ticks::beat(sig.denominator).0;
    let six = Ticks::beat(16).0;
    [len.0 / bar, (len.0 % bar) / beat, (len.0 % beat) / six]
}

/// Bars, beats and sixteenths of a length: the new one, never zero, and whether a drag starts or
/// ends.
pub(crate) fn length_fields(ui: &mut Ui, sig: Signature, len: Ticks, labels: [&str; 3]) -> (Option<Ticks>, bool, bool) {
    let parts = length_parts(len, sig);
    let maxes =
        [9_999.0, sig.numerator as f64 - 1.0, (Ticks::beat(sig.denominator).0 / Ticks::beat(16).0 - 1).max(0) as f64];
    let mut vals = parts;
    let (mut changed, mut began, mut ended) = (false, false, false);
    for i in 0..3 {
        let out = NumField::new(labels[i], parts[i] as f64, 0.0, maxes[i])
            .default_value(if i == 0 { 4.0 } else { 0.0 })
            .chars(if i == 0 { 3 } else { 2 })
            .show(ui);
        began |= out.began;
        ended |= out.ended;
        if let Some(v) = out.value {
            vals[i] = v as i64;
            changed = true;
        }
    }
    let new = vals[0] * sig.bar_len().0 + vals[1] * Ticks::beat(sig.denominator).0 + vals[2] * Ticks::beat(16).0;
    ((changed && new > 0).then_some(Ticks(new)), began, ended)
}

fn loop_punch(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let p = nova.project().clone();
    let r = toggle(ui, p.loop_on, icon::REPEAT, s::LOOP, th.accent, s::LOOP);
    if r.clicked() {
        nova.history.edit(s::UNDO_LOOP, |p| p.loop_on = !p.loop_on);
    }
    spot(nova, ui, &r, To::Button(Button::Loop));
    let lb = p.loop_brace;
    let labels = [s::LOOP_START_BAR, s::LOOP_START_BEAT, s::LOOP_START_SIXTEENTH];
    let (new, began, ended) = position_fields(ui, &p.meter, lb.start, labels, (true, false));
    if began {
        nova.history.begin_gesture(s::UNDO_LOOP);
    }
    if let Some(t) = new {
        nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace.start = t.max(Ticks::ZERO));
    }
    if ended {
        nova.history.end_gesture();
    }
    gap(ui);
    let sig = p.meter.signature_at(lb.start);
    let labels = [s::LOOP_LENGTH_BARS, s::LOOP_LENGTH_BEATS, s::LOOP_LENGTH_SIXTEENTHS];
    let (new, began, ended) = length_fields(ui, sig, lb.len, labels);
    if began {
        nova.history.begin_gesture(s::UNDO_LOOP);
    }
    if let Some(len) = new {
        nova.history.edit(s::UNDO_LOOP, |p| p.loop_brace = TickRange { start: lb.start, len });
    }
    if ended {
        nova.history.end_gesture();
    }
    gap(ui);
    let r = toggle(ui, p.punch_in, icon::ARROW_LINE_RIGHT, s::PUNCH_IN, th.rec, s::PUNCH_IN);
    if r.clicked() {
        nova.history.edit(s::UNDO_PUNCH, |p| p.punch_in = !p.punch_in);
    }
    spot(nova, ui, &r, To::Button(Button::PunchIn));
    let r = toggle(ui, p.punch_out, icon::ARROW_LINE_LEFT, s::PUNCH_OUT, th.rec, s::PUNCH_OUT);
    if r.clicked() {
        nova.history.edit(s::UNDO_PUNCH, |p| p.punch_out = !p.punch_out);
    }
    spot(nova, ui, &r, To::Button(Button::PunchOut));
}

fn scale_and_keys(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let p = nova.project().clone();
    // The fields are in a menu: the bar has no room for them.
    let text = format!("{} {}", s::pitch_class(p.scale.root), p.scale.name());
    let text = if p.scale.on { &text } else { s::SCALE };
    crate::widgets::menu_button(ui, text, s::SONG_SCALE, 20.0 * theme::GRID, |ui| {
        if let Some(scale) = crate::note_tools::scale_fields(ui, p.scale, s::SONG_SCALE) {
            nova.history.edit(s::UNDO_SCALE, |p| p.scale = scale);
        }
    });
    let keys = tip(nova, s::COMPUTER_KEYBOARD, Action::ComputerKeyboard);
    if toggle(ui, nova.live.keyboard, icon::PIANO_KEYS, s::COMPUTER_KEYBOARD, th.accent, &keys).clicked() {
        nova.act(Action::ComputerKeyboard, 0.0);
    }
}

fn right_side(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let settings_tip = tip(nova, s::SETTINGS, Action::Settings);
    if icon_button(ui, icon::GEAR, s::SETTINGS, None, &settings_tip).clicked() {
        nova.act(Action::Settings, 0.0);
    }
    for (mode, name, text, color, action) in [
        (Mode::Midi, s::MIDI_MAP_MODE, s::MIDI_MAP, th.solo, Action::MidiMap),
        (Mode::Keys, s::KEY_MAP_MODE, s::KEY_MAP, th.rec, Action::KeyMap),
    ] {
        let tip = tip(nova, name, action);
        if crate::widgets::small_toggle(ui, nova.remote.mode == Some(mode), text, name, color, &tip).clicked() {
            nova.act(action, 0.0);
        }
    }
    let dev = nova.audio.device();
    // In a narrow window, the meter gives its place first.
    let width = (ui.available_width() - 14.0 * theme::GRID).clamp(4.0 * theme::GRID, 24.0 * theme::GRID);
    stereo_meter(ui, nova.status.peak, s::OUTPUT_METER, width);
    let load = dev.as_ref().map(|d| d.load);
    let text = match load {
        Some(l) => format!("{:\u{2007}>3.0} %", l * 100.0),
        None => "\u{2007}\u{2007}- %".to_owned(),
    };
    let color = if load.is_some_and(|l| l >= 0.9) { th.rec } else { th.text2 };
    let r = ui.label(egui::RichText::new(text).font(theme::mono(theme::SIZE_BODY)).color(color));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, s::CPU_LOAD));
    let _ = r.on_hover_text(s::CPU_LOAD);
}
