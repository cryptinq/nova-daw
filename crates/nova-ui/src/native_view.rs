//! What the cards of Nova's own devices show: every parameter, in the order of its table, and
//! a picture for those that have one.

use std::sync::Arc;

use egui::{Align2, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Device, DeviceId, TrackId};
use nova_core::automation::ParamId;
use nova_core::edit::device_mut;
use nova_core::native::{Model, Native, Scale, Unit, eq};
use nova_core::project::Project;
use nova_core::scale::Scale as Scales;

use crate::app::Nova;
use crate::automation;
use crate::device_view::{CELL, GAP, SIDE, TITLE, gesture, rows, set_parameters};
use crate::params;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, Slide};

/// Width of the picture of a device, next to its controls.
fn picture_width(m: Model, h: f32) -> f32 {
    match m {
        Model::Eq => 96.0 * theme::GRID,
        Model::Filter => 60.0 * theme::GRID,
        Model::Compressor | Model::Saturator => h - TITLE - 2.0 * GAP + REDUCTION,
        Model::Scale | Model::Velocity => h - TITLE - 2.0 * GAP,
        Model::Sampler => 96.0 * theme::GRID,
        Model::Synth => 44.0 * theme::GRID,
        Model::Limiter => REDUCTION,
        _ => 0.0,
    }
}

/// Room for a meter of what is taken away.
const REDUCTION: f32 = 6.0 * theme::GRID;

/// What a place among the controls holds.
#[derive(Clone, Copy)]
enum Cell {
    Control(u32),
    /// The buttons that move the pitch by a step.
    Steps,
    Learn,
    Empty,
}

/// Width of the names of the pages.
const PAGES: f32 = 13.0 * theme::GRID;

/// A place left empty among them, so that what goes together makes a column.
const NOTHING: usize = usize::MAX;

/// Its name and its controls.
type Page = (&'static str, Vec<usize>);

/// The controls of an instrument, by page.
fn pages(n: &Native) -> Vec<Page> {
    match n.model {
        Model::Sampler => {
            use nova_core::native::instruments::{BY_BEAT, BY_HAND, BY_REGION, BY_TRANSIENT, ONE_SHOT, SLICING};
            use nova_core::native::sampler::*;
            let now = |k: usize| n.model.specs()[k].plain(n.value(k as u32).unwrap_or(0.0)) as usize;
            let end = [TRANSPOSE, DETUNE, VOLUME];
            let sample = match now(MODE) {
                ONE_SHOT => vec![START, LENGTH, SNAP, GAIN, TRIGGER, FADE_IN, FADE_OUT, RETRIG],
                SLICING => {
                    let how = match now(SLICE_BY) {
                        BY_TRANSIENT => Some(SENSITIVITY),
                        BY_BEAT => Some(DIVISION),
                        BY_REGION => Some(REGIONS),
                        BY_HAND.. => None,
                    };
                    let many: &[usize] = if now(PLAYBACK) == 1 { &[VOICES, RETRIG] } else { &[] };
                    let all = [SLICE_BY].into_iter().chain(how);
                    all.chain([PLAYBACK, TRIGGER, FADE_IN, FADE_OUT, GAIN]).chain(many.iter().copied()).collect()
                }
                _ => vec![START, LENGTH, LOOP, LOOP_LENGTH, LOOP_FADE, SNAP, GAIN, VOICES, RETRIG],
            };
            let amp = if now(MODE) == 0 { (ATTACK..=ENV_DIVISION).collect() } else { Vec::new() };
            vec![
                (s::PAGE_SAMPLE, sample.into_iter().chain(end).collect()),
                (s::PAGE_AMP, amp.into_iter().chain([VEL_VOLUME, PAN, SPREAD, RANDOM_PAN]).collect()),
                (s::PAGE_FILTER, (FILTER..=FILTER_LFO).chain(FILTER_ATTACK..=FILTER_RELEASE).collect()),
                (s::PAGE_PITCH, (PITCH_ENV..=PITCH_RELEASE).chain([GLIDE, GLIDE_TIME]).collect()),
                (s::PAGE_LFO, (LFO..=LFO_PAN).collect()),
            ]
        }
        Model::Synth => {
            use nova_core::native::synth::*;
            vec![
                (
                    s::PAGE_OSC,
                    vec![
                        OSC1_ON,
                        OSC1_KIND,
                        OSC1_OCTAVE,
                        OSC1_GAIN,
                        OSC1_SHAPE,
                        SHAPE_SOURCE,
                        SHAPE_AMOUNT,
                        OSC1_FILTER,
                        OSC2_ON,
                        OSC2_KIND,
                        OSC2_OCTAVE,
                        OSC2_GAIN,
                        OSC2_DETUNE,
                        RETRIG,
                        NOTHING,
                        OSC2_FILTER,
                        NOISE_ON,
                        NOISE_GAIN,
                        NOTHING,
                        NOISE_FILTER,
                    ],
                ),
                (s::PAGE_FILTER, (SLOPE..=HIGH_PASS).collect()),
                (s::PAGE_ENV, (ATTACK..=CYCLE_DIVISION).collect()),
                (s::PAGE_LFO, (LFO_SHAPE..=LFO_AMOUNT).collect()),
                (
                    s::PAGE_MOD,
                    vec![
                        SOURCE1,
                        TARGET1,
                        AMOUNT1,
                        NOTHING,
                        SOURCE2,
                        TARGET2,
                        AMOUNT2,
                        NOTHING,
                        SOURCE3,
                        TARGET3,
                        AMOUNT3,
                        NOTHING,
                        PITCH_SOURCE1,
                        PITCH_AMOUNT1,
                        PITCH_SOURCE2,
                        PITCH_AMOUNT2,
                    ],
                ),
                (s::PAGE_GLOBAL, (VOICE_MODE..=VOLUME).collect()),
            ]
        }
        _ => Vec::new(),
    }
}

/// The page of an instrument, and what it holds.
fn page(nova: &Nova, id: DeviceId, n: &Native) -> Option<(usize, Vec<Page>)> {
    let all = pages(n);
    let k = nova.device_view.pages.get(&id).copied().unwrap_or(0).min(all.len().checked_sub(1)?);
    Some((k, all))
}

/// Controls shown, in order, `rows` to a column.
fn cells(n: &Native, band: (usize, usize), rows: usize) -> Vec<Cell> {
    let control = |k: usize| Cell::Control(k as u32);
    let count = n.model.specs().len();
    match n.model {
        Model::Eq => {
            let of = [eq::ON, eq::KIND, eq::FREQ, eq::GAIN, eq::Q].map(|k| eq::band(band.0, band.1, k));
            let common = [eq::MODE, eq::ADAPTIVE, eq::SCALE, eq::OUTPUT, eq::OVERSAMPLE];
            of.into_iter().chain(common).map(control).collect()
        }
        Model::Chord => {
            use nova_core::native::notes::chord::*;
            // A column for each note.
            let empty = std::iter::repeat_n(Cell::Empty, rows.saturating_sub(3));
            let of = |i| [SHIFT_1 + i, VEL_1 + i, CHANCE_1 + i].map(control);
            let notes = (0..6).flat_map(|i| of(i).into_iter().chain(empty.clone()));
            notes.chain((STRUM..count).map(control)).chain([Cell::Learn]).collect()
        }
        Model::Scale => (0..nova_core::native::notes::scale::MAP_0).map(control).collect(),
        Model::Pitch => {
            let mut all: Vec<Cell> = (0..count).map(control).collect();
            all.insert(1, Cell::Steps);
            all
        }
        _ => (0..count).map(control).collect(),
    }
}

pub fn width(nova: &Nova, id: DeviceId, n: &Native, h: f32) -> f32 {
    let side = if n.model.side_input() { SIDE + GAP } else { 0.0 };
    let picture = picture_width(n.model, h);
    if let Some((_, all)) = page(nova, id, n) {
        // As wide as the widest, so that nothing moves from one to the next.
        let most = all.iter().map(|p| p.1.len()).max().unwrap_or(0).div_ceil(rows(h)) as f32;
        return picture + PAGES + most * CELL.x + 4.0 * GAP;
    }
    let columns = cells(n, (0, 0), rows(h)).len().div_ceil(rows(h)) as f32;
    side + picture + if picture > 0.0 { GAP } else { 0.0 } + columns * CELL.x + 2.0 * GAP
}

/// Whether a control does something, given the others. `keyed`: there is a side-chain.
fn acts(m: Model, v: &[f64], k: usize, keyed: bool) -> bool {
    let on = |k: usize| v[k] > 0.5;
    match m {
        Model::Utility => {
            use nova_core::native::utility::*;
            let whole = v[MODE] >= 2.0;
            match k {
                WIDTH => whole && !on(BY_MID_SIDE),
                MID_SIDE => whole && on(BY_MID_SIDE),
                BASS_FREQ | BASS_LISTEN => on(BASS_MONO),
                _ => true,
            }
        }
        Model::Eq => {
            let band = (0..2).flat_map(|s| (0..eq::BANDS).map(move |b| (s, b)));
            let mut gains = band.filter(|(s, b)| eq::band(*s, *b, eq::GAIN) == k);
            gains.next().is_none_or(|(s, b)| eq::has_gain(v[eq::band(s, b, eq::KIND)] as usize))
        }
        Model::Compressor => {
            use nova_core::native::compressor::*;
            match k {
                RELEASE | ENVELOPE => !on(AUTO),
                MAKEUP => !keyed,
                SIDE_TYPE | SIDE_FREQ | SIDE_Q => on(SIDE_EQ),
                SIDE_GAIN => on(SIDE_EQ) && v[SIDE_TYPE] < 3.0,
                _ => true,
            }
        }
        Model::Filter => {
            use nova_core::native::filter::*;
            match k {
                MORPH => v[KIND] > 3.5,
                LFO_RATE => !on(LFO_SYNC),
                LFO_DIVISION | LFO_OFFSET => on(LFO_SYNC),
                LFO_PHASE => !on(LFO_STEREO),
                LFO_SPIN => on(LFO_STEREO),
                _ => true,
            }
        }
        Model::Delay => {
            use nova_core::native::delay::*;
            let linked = on(LINK);
            let synced = [on(SYNC_L), on(if linked { SYNC_L } else { SYNC_R })];
            match k {
                SYNC_R => !linked,
                STEPS_L => synced[0],
                TIME_L => !synced[0],
                STEPS_R => !linked && synced[1],
                TIME_R => !linked && !synced[1],
                OFFSET_L => synced[0],
                OFFSET_R => synced[1],
                FREQ | WIDTH | LFO_FILTER => on(FILTER),
                _ => true,
            }
        }
        Model::Reverb => {
            use nova_core::native::reverb::*;
            let of = match k {
                LOW_CUT_FREQ => LOW_CUT,
                HIGH_CUT_FREQ => HIGH_CUT,
                SPIN_AMOUNT | SPIN_RATE => SPIN,
                LOW_FREQ | LOW_GAIN => LOW_SHELF,
                HIGH_FREQ | HIGH_GAIN => HIGH_SHELF,
                CHORUS_AMOUNT | CHORUS_RATE => CHORUS,
                FLAT | CUT => FREEZE,
                _ => return true,
            };
            on(of)
        }
        Model::Saturator => {
            use nova_core::native::saturator::*;
            match k {
                THRESHOLD => v[CURVE] == 2.0,
                LOW | HIGH | FREQ | WIDTH => on(COLOR),
                WS_DRIVE | WS_CURVE | WS_DEPTH | WS_LINEAR | WS_DAMP => v[CURVE] == 7.0,
                WS_PERIOD => v[CURVE] == 7.0 && v[WS_DEPTH] > 0.0,
                _ => true,
            }
        }
        Model::Arpeggiator => {
            use nova_core::native::notes::arpeggiator::*;
            match k {
                RATE => !on(SYNC),
                DIVISION | GROOVE => on(SYNC),
                DISTANCE => v[STEPS] > 0.0,
                SCALE_ON => !on(USE_SCALE),
                ROOT | SCALE => on(SCALE_ON) && !on(USE_SCALE),
                INTERVAL => v[RETRIGGER] > 1.5,
                DECAY | TARGET | VEL_RETRIGGER => on(VELOCITY),
                _ => true,
            }
        }
        Model::Chord => {
            use nova_core::native::notes::{chord::*, shifts};
            match k {
                VEL_1..=VEL_6 => shifts(v)[k - VEL_1].is_some(),
                CHANCE_1..=CHANCE_6 => shifts(v)[k - CHANCE_1].is_some(),
                TENSION | CRESCENDO | DUPLICATES => v[STRUM] != 0.0,
                _ => true,
            }
        }
        Model::NoteLength => {
            use nova_core::native::notes::note_length::*;
            match k {
                LENGTH => !on(LATCH) && !on(SYNC),
                DIVISION => !on(LATCH) && on(SYNC),
                SYNC | GATE => !on(LATCH),
                RELEASE | DECAY | KEY_SCALE => on(TRIGGER) && !on(LATCH),
                _ => true,
            }
        }
        Model::Scale => {
            use nova_core::native::notes::scale::*;
            match k {
                BASE | SCALE => !on(USE_SCALE),
                FOLD => !on(USE_SCALE) && !on(SCALE),
                _ => true,
            }
        }
        Model::Velocity => {
            use nova_core::native::notes::velocity::*;
            v[MODE] < 1.5 || matches!(k, OPERATION | MODE | OUT_HI)
        }
        Model::Sampler => {
            use nova_core::native::sampler::*;
            match k {
                LOOP_LENGTH | LOOP_FADE => v[MODE] < 0.5 && on(LOOP),
                MORPH => on(FILTER) && v[KIND] > 3.5,
                KIND..=FILTER_LFO => on(FILTER),
                FILTER_ATTACK..=FILTER_RELEASE => on(FILTER) && v[FILTER_ENV] != 0.0,
                ENV_TIME => matches!(v[ENV_LOOP] as usize, 1 | 4),
                ENV_DIVISION => matches!(v[ENV_LOOP] as usize, 2 | 3),
                PITCH_ATTACK..=PITCH_RELEASE => v[PITCH_ENV] != 0.0,
                LFO_RATE | LFO_KEY => on(LFO) && !on(LFO_SYNC),
                LFO_DIVISION => on(LFO) && on(LFO_SYNC),
                LFO_SHAPE..=LFO_PAN => on(LFO),
                GLIDE_TIME => v[GLIDE] > 0.5,
                _ => true,
            }
        }
        Model::Synth => {
            use nova_core::native::synth::*;
            let mode = |what: usize, k: usize, first: usize| v[what] as usize == k - first;
            match k {
                OSC1_KIND..=OSC1_OCTAVE | OSC1_GAIN | OSC1_FILTER => on(OSC1_ON),
                OSC2_KIND..=OSC2_OCTAVE | OSC2_GAIN | OSC2_FILTER => on(OSC2_ON),
                NOISE_GAIN | NOISE_FILTER => on(NOISE_ON),
                ATTACK2..=RELEASE2 => !on(CYCLE),
                TILT..=CYCLE_MODE => on(CYCLE),
                CYCLE_RATE..=CYCLE_DIVISION => on(CYCLE) && mode(CYCLE_MODE, k, CYCLE_RATE),
                LFO_RATE..=LFO_DIVISION => mode(LFO_MODE, k, LFO_RATE),
                SOURCE1 | AMOUNT1 => on(TARGET1),
                SOURCE2 | AMOUNT2 => on(TARGET2),
                SOURCE3 | AMOUNT3 => on(TARGET3),
                THICKNESS | LEGATO | GLIDE => v[VOICE_MODE] as usize == 1,
                SPREAD => v[VOICE_MODE] as usize == 2,
                STRENGTH => v[VOICE_MODE] as usize == 3,
                _ => true,
            }
        }
        Model::Pitch | Model::Random => true,
        Model::Limiter => k != nova_core::native::limiter::RELEASE || !on(nova_core::native::limiter::AUTO),
    }
}

/// The controls as they are heard, in their own units.
fn values(nova: &Nova, p: &Project, id: DeviceId, m: Model) -> Vec<f64> {
    let plain = |(k, s): (usize, &nova_core::native::Spec)| s.plain(params::heard(nova, p, id, k as u32));
    m.specs().iter().enumerate().map(plain).collect()
}

pub fn body(nova: &mut Nova, ui: &mut Ui, mut body: Rect, p: &Project, d: &Arc<Device>, color: egui::Color32) {
    let Some(n) = d.native() else { return };
    let Some(track) = nova_core::edit::track_of(p, d.id) else { return };
    let th = Theme::current(ui.ctx());
    let v = values(nova, p, d.id, n.model);
    let w = picture_width(n.model, body.height() + TITLE + 2.0 * GAP);
    if w > 0.0 {
        let area = Rect::from_min_size(body.min, vec2(w, body.height()));
        match n.model {
            Model::Eq => eq_ui(nova, ui, area, (track, d.id), &v, color),
            Model::Filter => filter_ui(nova, ui, area, d.id, &v, color),
            Model::Compressor => compressor_ui(nova, ui, area, d.id, &v, color),
            Model::Saturator => saturator_ui(ui, area, &v, color),
            Model::Scale => matrix_ui(nova, ui, area, (track, d.id), &v, color),
            Model::Velocity => velocity_ui(ui, area, &v, color),
            Model::Sampler => crate::sampler_view::show(nova, ui, area, d.id, &v, color),
            Model::Synth => wave_ui(ui, area, &v, color),
            _ => reduction(nova, ui, area, d.id),
        }
        body.min.x += w + GAP;
    }
    let band = nova.device_view.bands.get(&d.id).copied().unwrap_or_default();
    let per_column = rows(body.height() + TITLE + 2.0 * GAP);
    if n.model == Model::Chord {
        learn(nova, p, track, d.id, &v);
    }
    let shown = match page(nova, d.id, n) {
        Some((now, all)) => {
            let area = body.with_max_x(body.left() + PAGES);
            ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("pages"), |ui| {
                ui.spacing_mut().item_spacing.y = theme::GRID / 2.0;
                for (k, (name, _)) in all.iter().enumerate() {
                    if widgets::small_toggle(ui, k == now, name, &s::page(name), th.accent, s::PAGE_TIP).clicked() {
                        nova.device_view.pages.insert(d.id, k);
                    }
                }
            });
            body.min.x += PAGES + GAP;
            let cell = |k: &usize| if *k == NOTHING { Cell::Empty } else { Cell::Control(*k as u32) };
            // The empty places are for columns of four.
            all[now].1.iter().filter(|k| per_column == 4 || **k != NOTHING).map(cell).collect()
        }
        None => cells(n, band, per_column),
    };
    for (i, c) in shown.into_iter().enumerate() {
        let at = vec2((i / per_column) as f32 * CELL.x, (i % per_column) as f32 * CELL.y);
        let r = Rect::from_min_size(body.min + at, CELL).shrink2(vec2(GAP / 2.0, 1.0));
        match c {
            Cell::Control(k) => {
                cell(nova, ui, r, p, (track, d.id, k, acts(n.model, &v, k as usize, d.sidechain.is_some())), color);
            }
            Cell::Steps => step_buttons(nova, ui, r, d.id, &v),
            Cell::Learn => {
                let r = r.with_max_y(r.top() + theme::CONTROL_HEIGHT);
                let on = nova.device_view.learning.as_ref().is_some_and(|l| l.0 == d.id);
                let button = |ui: &mut Ui| widgets::small_toggle(ui, on, s::LEARN, s::LEARN, color, s::LEARN_TIP);
                if ui.scope_builder(UiBuilder::new().max_rect(r), button).inner.clicked() {
                    nova.device_view.learning = (!on).then(|| (d.id, Vec::new()));
                }
            }
            Cell::Empty => {}
        }
    }
}

/// The scale notes follow on a track: that of the clip at the playhead, or of the set.
fn scale_there(nova: &Nova, p: &Project, track: TrackId) -> Scales {
    let at = nova.shown_position();
    let clip = p.track(track).and_then(|t| t.clips.iter().find(|c| c.start <= at && at < c.end()));
    clip.and_then(|c| c.clip.midi()).map_or(p.scale, |m| m.scale)
}

/// Fills a chord with the keys held: the first is its root, the others its notes.
fn learn(nova: &mut Nova, p: &Project, track: TrackId, id: DeviceId, v: &[f64]) {
    use nova_core::native::notes::{chord::*, current};
    let Some((learner, mut held)) = nova.device_view.learning.take() else { return };
    if learner == id {
        let state = nova.compiler.state().cloned();
        let find = |c: &nova_engine::graph::ChainMeters| c.devices.iter().find(|(d, _)| *d == id).map(|d| d.1.keys());
        let keys = state.as_ref().and_then(|s| s.chain(track)).and_then(find).unwrap_or(0);
        if keys == 0 {
            held.clear();
        }
        let before = held.len();
        let new: Vec<u8> = (0..128).filter(|k| keys & 1 << k != 0 && !held.contains(k)).collect();
        held.extend(new);
        held.truncate(7);
        if held.len() > before.max(1) {
            let scale = current(v[USE_SCALE], scale_there(nova, p, track));
            let by = |k: u8| scale.map_or(i32::from(k) - i32::from(held[0]), |s| s.degrees_between(held[0], k));
            let shift = |i: usize| {
                let x = held.get(i + 1).map_or(0, |k| by(*k));
                ((SHIFT_1 + i) as u32, Model::Chord.specs()[SHIFT_1 + i].place(f64::from(x)))
            };
            set_parameters(nova, id, &(0..6).map(shift).collect::<Vec<_>>());
        }
    }
    nova.device_view.learning = Some((learner, held));
}

fn step_buttons(nova: &mut Nova, ui: &mut Ui, r: Rect, id: DeviceId, v: &[f64]) {
    use nova_core::native::notes::pitch::*;
    let r = r.with_max_y(r.top() + theme::CONTROL_HEIGHT);
    ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
        ui.horizontal_centered(|ui| {
            for (text, name, by) in [(icon::MINUS, s::STEP_DOWN, -1.0), (icon::PLUS, s::STEP_UP, 1.0)] {
                let b = ui.button(text);
                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
                if b.on_hover_text(name).clicked() {
                    let to = Model::Pitch.specs()[PITCH].place(v[PITCH] + by * v[WIDTH]);
                    set_parameters(nova, id, &[(PITCH as u32, to)]);
                }
            }
        });
    });
}

/// Where each key of the octave goes: from left to right what comes in, from the bottom what
/// comes out.
fn matrix_ui(
    nova: &mut Nova,
    ui: &mut Ui,
    area: Rect,
    (track, id): (TrackId, DeviceId),
    v: &[f64],
    color: egui::Color32,
) {
    use nova_core::native::notes::{current, grid, scale::*};
    let th = Theme::current(ui.ctx());
    let clip = scale_there(nova, nova.history.project(), track);
    let (root, map) = grid(v, clip);
    let r = Rect::from_min_size(area.min, egui::Vec2::splat(area.height()));
    let size = r.width() / 13.0;
    let resp = ui.interact(r, ui.scope_id().with("matrix"), Sense::click());
    resp.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Image, true, s::NOTE_MATRIX);
        let text = |x: &Option<i32>| x.map_or("-", |x| s::pitch_class((root + x) as u8));
        w.current_text_value = Some(map.iter().map(text).collect::<Vec<_>>().join(" "));
        w
    });
    let black = |x: i32| s::pitch_class((root + x) as u8).len() > 1;
    let place = |x: i32, y: i32| {
        let at = pos2(r.left() + x as f32 * size, r.bottom() - (y + 1) as f32 * size);
        Rect::from_min_size(at, egui::Vec2::splat(size)).shrink(0.5)
    };
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, th.line);
    for x in 0..13 {
        // The octave does as the root.
        let to = map[(x % 12) as usize].map(|y| y + x / 12 * 12);
        for y in 0..13 {
            let fill = if to == Some(y) {
                color
            } else if black(x) || black(y) {
                th.lane
            } else {
                th.raised
            };
            p.rect_filled(place(x, y), 0.0, fill);
        }
    }
    let follows = current(v[USE_SCALE], clip).is_some();
    if resp.clicked()
        && !follows
        && let Some(at) = resp.interact_pointer_pos()
    {
        let x = ((at.x - r.left()) / size) as usize;
        let y = ((r.bottom() - at.y) / size) as i32;
        // The octave is a picture of the root.
        if x < 12 {
            let mut map = map;
            map[x] = (map[x] != Some(y)).then_some(y);
            let specs = Model::Scale.specs();
            let cell = |(i, to): (usize, Option<i32>)| {
                ((MAP_0 + i) as u32, specs[MAP_0 + i].place(f64::from(to.map_or(0, |y| y + 1))))
            };
            // From now on a map of the user's own.
            let mut all: Vec<(u32, f64)> = map.into_iter().enumerate().map(cell).collect();
            all.push((SCALE as u32, 0.0));
            set_parameters(nova, id, &all);
        }
    }
    resp.on_hover_text(s::NOTE_MATRIX_TIP);
}

/// What each velocity becomes, and how far chance takes it.
fn velocity_ui(ui: &mut Ui, area: Rect, v: &[f64], color: egui::Color32) {
    use nova_core::native::notes::{curved, velocity::*};
    let th = Theme::current(ui.ctx());
    let r = Rect::from_min_size(area.min, egui::Vec2::splat(area.height()));
    let resp = ui.interact(r, ui.scope_id().with("curve"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, s::VELOCITY_CURVE));
    let p = ui.painter_at(r);
    p.rect(r, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let (low, high) = (v[OUT_LOW].min(v[OUT_HI]), v[OUT_LOW].max(v[OUT_HI]));
    let y = |x: f64| r.bottom() - r.height() * (x.clamp(low, high) / 127.0) as f32;
    let points = (0..=127).filter_map(|i| {
        let x = r.left() + r.width() * i as f32 / 127.0;
        Some((x, curved(v, f64::from(i))?))
    });
    let points: Vec<(f32, f64)> = points.collect();
    if v[RANDOM] > 0.0 {
        for (x, to) in &points {
            let line = [pos2(*x, y(to - v[RANDOM])), pos2(*x, y(to + v[RANDOM]))];
            p.line_segment(line, Stroke::new(r.width() / 127.0 + 0.5, th.line));
        }
    }
    p.add(egui::Shape::line(points.iter().map(|(x, to)| pos2(*x, y(*to))).collect(), Stroke::new(1.5, color)));
}

const LOW: f64 = 10.0;
const HIGH: f64 = 22_000.0;
const EQ_DB: f64 = 18.0;

/// A picture where frequencies go from left to right.
struct Graph {
    r: Rect,
    db: f64,
}

impl Graph {
    fn x(&self, f: f64) -> f32 {
        self.r.left() + self.r.width() * ((f / LOW).ln() / (HIGH / LOW).ln()) as f32
    }

    fn freq(&self, x: f32) -> f64 {
        LOW * (HIGH / LOW).powf(f64::from((x - self.r.left()) / self.r.width()).clamp(0.0, 1.0))
    }

    fn y(&self, db: f64) -> f32 {
        self.r.center().y - self.r.height() / 2.0 * (db / self.db).clamp(-1.0, 1.0) as f32
    }

    fn gain(&self, y: f32) -> f64 {
        f64::from((self.r.center().y - y) / (self.r.height() / 2.0)).clamp(-1.0, 1.0) * self.db
    }

    fn back(&self, ui: &Ui) {
        let th = Theme::current(ui.ctx());
        let p = ui.painter();
        p.rect(self.r, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
        for f in [100.0, 1_000.0, 10_000.0] {
            p.line_segment(
                [pos2(self.x(f), self.r.top()), pos2(self.x(f), self.r.bottom())],
                Stroke::new(1.0, th.line),
            );
            let text = if f >= 1_000.0 { format!("{}k", f / 1_000.0) } else { format!("{f}") };
            let at = pos2(self.x(f) + 2.0, self.r.bottom() - 1.0);
            p.text(at, Align2::LEFT_BOTTOM, text, theme::mono(theme::SIZE_SMALL), th.text3);
        }
        p.line_segment(
            [pos2(self.r.left(), self.y(0.0)), pos2(self.r.right(), self.y(0.0))],
            Stroke::new(1.0, th.line),
        );
    }

    fn curve(&self, ui: &Ui, gain: impl Fn(f64) -> f64, color: egui::Color32, thick: f32) {
        let n = self.r.width() as usize;
        let at = |i: usize| self.r.left() + i as f32;
        let line = (0..=n).map(|i| pos2(at(i), self.y(gain(self.freq(at(i)))))).collect();
        ui.painter_at(self.r).add(egui::Shape::line(line, Stroke::new(thick, color)));
    }
}

/// The eight bands: their handles over the spectrum of what comes out.
fn eq_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, (track, id): (TrackId, DeviceId), v: &[f64], color: egui::Color32) {
    let th = Theme::current(ui.ctx());
    let rate = f64::from(nova.rate());
    let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - theme::CONTROL_HEIGHT), area.max);
    let g = Graph { r: Rect::from_min_max(area.min, pos2(area.right(), bar.top() - GAP)), db: EQ_DB };
    g.back(ui);
    let n = ui.painter_at(g.r);
    if let Some(levels) = spectrum(nova, ui, track, id, rate) {
        // 0 dB at the top, -90 at the bottom.
        let y = |db: f64| g.r.top() + g.r.height() * (-db / 90.0).clamp(0.0, 1.0) as f32;
        for (f, db) in SPECTRUM.iter().zip(levels) {
            let x = g.x(*f);
            n.line_segment([pos2(x, y(db)), pos2(x, g.r.bottom())], Stroke::new(2.0, th.line));
        }
    }
    let apart = v[eq::MODE] > 0.5;
    let (mut side, mut picked) = nova.device_view.bands.get(&id).copied().unwrap_or_default();
    side = if apart { side } else { 0 };
    if apart {
        g.curve(ui, |f| nova_dsp::eq::response(v, 1 - side, f, rate), th.text3, 1.0);
    }
    g.curve(ui, |f| nova_dsp::eq::response(v, side, f, rate), color, 1.5);

    let mut moved: Vec<(u32, f64)> = Vec::new();
    let listening = nova.device_view.listening.contains(&id);
    for b in 0..eq::BANDS {
        let k = |what: usize| eq::band(side, b, what);
        if v[k(eq::ON)] < 0.5 {
            continue;
        }
        let gains = eq::has_gain(v[k(eq::KIND)] as usize);
        let at = pos2(g.x(v[k(eq::FREQ)]), g.y(if gains { v[k(eq::GAIN)] * v[eq::SCALE] / 100.0 } else { 0.0 }));
        let r = ui.interact(
            Rect::from_center_size(at, egui::Vec2::splat(4.0 * theme::GRID)),
            ui.scope_id().with(("band", b)),
            Sense::click_and_drag(),
        );
        r.widget_info(|| WidgetInfo::labeled(Role::Slider, true, s::eq_handle(b + 1)));
        let hot = r.hovered() || r.dragged();
        let fill = if picked == b { color } else { th.raised };
        n.circle(at, 2.0 * theme::GRID, fill, Stroke::new(1.0, if hot { th.accent } else { th.text2 }));
        let ink = if picked == b { th.on_accent } else { th.text };
        n.text(at, Align2::CENTER_CENTER, (b + 1).to_string(), theme::body(theme::SIZE_SMALL), ink);
        let down = r.is_pointer_button_down_on();
        let held = v[eq::LISTEN] as usize == side * eq::BANDS + b + 1;
        if r.drag_started() || r.clicked() || down {
            picked = b;
        }
        if down && !nova.history.in_gesture() {
            nova.history.begin_gesture(s::UNDO_PARAMETER);
        }
        if down && listening && !held {
            moved.push((eq::LISTEN as u32, spec_place(eq::LISTEN, (side * eq::BANDS + b + 1) as f64)));
        }
        if r.dragged() {
            let d = r.drag_delta();
            let q = ui.input(|i| i.modifiers.alt) || !gains;
            let mut set = |what: usize, x: f64| moved.push((k(what) as u32, spec_place(k(what), x)));
            if !ui.input(|i| i.modifiers.alt) {
                set(eq::FREQ, g.freq(at.x + d.x));
            }
            if q {
                set(eq::Q, v[k(eq::Q)] * f64::from(-d.y * 0.03).exp());
            } else {
                let scale = if v[eq::SCALE].abs() < 1.0 { 1.0 } else { v[eq::SCALE] / 100.0 };
                set(eq::GAIN, v[k(eq::GAIN)] + (g.gain(at.y + d.y) - g.gain(at.y)) / scale);
            }
        }
        if (r.drag_stopped() || r.clicked() || held && !down) && nova.history.in_gesture() {
            if v[eq::LISTEN] > 0.5 {
                moved.push((eq::LISTEN as u32, 0.0));
            }
            set_parameters(nova, id, &moved);
            moved.clear();
            nova.history.end_gesture();
        }
    }
    if !moved.is_empty() {
        set_parameters(nova, id, &moved);
    }

    // The bands, then what is edited and heard.
    ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
        ui.spacing_mut().item_spacing.x = GAP / 2.0;
        ui.horizontal_centered(|ui| {
            for b in 0..eq::BANDS {
                let k = eq::band(side, b, eq::ON);
                let on = v[k] > 0.5;
                let (text, name) = ((b + 1).to_string(), s::eq_band(b + 1));
                let r = widgets::small_toggle(ui, on, &text, &name, color, s::EQ_BAND_TIP);
                if r.clicked() {
                    // The first click shows a band, the next ones turn it on and off.
                    if picked == b || !on {
                        set_parameters(nova, id, &[(k as u32, if on { 0.0 } else { 1.0 })]);
                    }
                    picked = b;
                }
                if picked == b {
                    ui.painter().rect_stroke(r.rect, theme::RADIUS, Stroke::new(1.0, th.accent), StrokeKind::Outside);
                }
            }
            ui.add_space(GAP);
            if widgets::toggle(ui, listening, icon::HEADPHONES, s::EQ_AUDITION, th.accent, s::EQ_AUDITION_TIP).clicked()
                && !nova.device_view.listening.remove(&id)
            {
                nova.device_view.listening.insert(id);
            }
            if apart {
                let names = if v[eq::MODE] < 1.5 { s::LEFT_RIGHT } else { s::MID_SIDE };
                for (k, name) in names.into_iter().enumerate() {
                    if widgets::small_toggle(ui, side == k, name, &s::eq_edit(name), color, s::EQ_EDIT_TIP).clicked() {
                        side = k;
                    }
                }
            }
        });
    });
    nova.device_view.bands.insert(id, (side, picked));
}

fn spec_place(k: usize, x: f64) -> f64 {
    Model::Eq.specs()[k].place(x)
}

/// Frequencies of the columns of the spectrum: 24 to an octave.
static SPECTRUM: std::sync::LazyLock<Vec<f64>> = std::sync::LazyLock::new(|| {
    (0..).map(|i| 20.0 * f64::from(i).mul_add(1.0 / 24.0, 0.0).exp2()).take_while(|f| *f < HIGH).collect()
});

/// Levels that fall slowly. `None`: silence.
fn spectrum(nova: &mut Nova, ui: &Ui, track: TrackId, id: DeviceId, rate: f64) -> Option<Vec<f64>> {
    let state = nova.compiler.state()?.clone();
    let scope = state.chain(track)?.devices.iter().find(|(d, _)| *d == id)?.1.scope()?;
    let now = nova_dsp::spectrum::levels(&scope.read(), rate, &SPECTRUM);
    let fall = f64::from(ui.input(|i| i.stable_dt)) * 40.0;
    let past = nova.device_view.spectra.entry(id).or_insert_with(|| vec![-120.0; SPECTRUM.len()]);
    past.iter_mut().zip(now).for_each(|(p, n)| *p = n.max(*p - fall));
    past.iter().any(|l| *l > -90.0).then(|| past.clone())
}

/// The response, moved by the hand.
fn filter_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, id: DeviceId, v: &[f64], color: egui::Color32) {
    use nova_core::native::filter::*;
    let g = Graph { r: area, db: 36.0 };
    let rate = f64::from(nova.rate());
    g.back(ui);
    g.curve(ui, |f| nova_dsp::auto_filter::response(v, f, rate), color, 1.5);
    let r = ui.interact(area, ui.scope_id().with("filter"), Sense::click_and_drag());
    r.widget_info(|| WidgetInfo::labeled(Role::Image, true, s::FILTER_CURVE));
    if r.drag_started() {
        nova.history.begin_gesture(s::UNDO_PARAMETER);
    }
    if r.dragged() {
        let specs = Model::Filter.specs();
        let d = r.drag_delta();
        let freq = g.freq(g.x(v[FREQ]) + d.x);
        let res = v[RES] - f64::from(d.y / area.height()) * 100.0;
        set_parameters(nova, id, &[(FREQ as u32, specs[FREQ].place(freq)), (RES as u32, specs[RES].place(res))]);
    }
    if r.drag_stopped() {
        nova.history.end_gesture();
    }
}

/// What comes out for what goes in, and what is taken away now.
fn compressor_ui(nova: &mut Nova, ui: &mut Ui, area: Rect, id: DeviceId, v: &[f64], color: egui::Color32) {
    use nova_core::native::compressor::*;
    let th = Theme::current(ui.ctx());
    let r = area.with_max_x(area.right() - REDUCTION);
    let (lo, hi) = (-70.0, 6.0);
    let x = |db: f64| egui::lerp(r.x_range(), ((db - lo) / (hi - lo)).clamp(0.0, 1.0) as f32);
    let y = |db: f64| egui::lerp(r.bottom()..=r.top(), ((db - lo) / (hi - lo)).clamp(0.0, 1.0) as f32);
    let p = ui.painter_at(r);
    p.rect(r, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    p.line_segment([pos2(x(lo), y(lo)), pos2(x(hi), y(hi))], Stroke::new(1.0, th.line));
    let t = v[THRESHOLD];
    p.line_segment([pos2(x(t), r.top()), pos2(x(t), r.bottom())], Stroke::new(1.0, th.line));
    let steps = (r.width() / 2.0) as usize;
    let line = (0..=steps).map(|i| lo + (hi - lo) * i as f64 / steps as f64);
    let out = |db: f64| db + nova_dsp::compressor::curve(v, db) + v[OUTPUT];
    p.add(egui::Shape::line(line.map(|db| pos2(x(db), y(out(db)))).collect(), Stroke::new(1.5, color)));
    let shows = nova.device_view.shows.get(&id).copied().unwrap_or_default();
    if shows[1] > 0.001 {
        let level = 20.0 * f64::from(shows[1]).log10();
        p.circle_filled(pos2(x(level), y(out(level))), theme::GRID, th.accent);
    }
    let resp = ui.interact(r, ui.scope_id().with("curve"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, s::COMPRESSOR_CURVE));
    if resp.drag_started() {
        nova.history.begin_gesture(s::UNDO_PARAMETER);
    }
    if resp.dragged() {
        let to = t + f64::from(resp.drag_delta().x / r.width()) * (hi - lo);
        set_parameters(nova, id, &[(THRESHOLD as u32, Model::Compressor.specs()[THRESHOLD].place(to))]);
    }
    if resp.drag_stopped() {
        nova.history.end_gesture();
    }
    reduction(nova, ui, area.with_min_x(r.right() + GAP), id);
}

/// Decibels taken away, from the top down.
fn reduction(nova: &Nova, ui: &mut Ui, area: Rect, id: DeviceId) {
    let th = Theme::current(ui.ctx());
    let shows = nova.device_view.shows.get(&id).copied().unwrap_or_default();
    let db = shows[0];
    let resp = ui.interact(area, ui.scope_id().with("reduction"), Sense::hover());
    resp.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Meter, true, s::GAIN_REDUCTION);
        w.current_text_value = Some(format!("{db:.1} dB"));
        w
    });
    let p = ui.painter_at(area);
    p.text(area.center_top(), Align2::CENTER_TOP, s::REDUCTION_SHORT, theme::body(theme::SIZE_SMALL), th.text3);
    let r = area.with_min_y(area.top() + 4.0 * theme::GRID).shrink2(vec2(theme::GRID, 0.0));
    p.rect_filled(r, 1.0, th.lane);
    let part = (db.abs() / 24.0).clamp(0.0, 1.0);
    let fill = if db <= 0.0 {
        r.with_max_y(r.top() + r.height() * part)
    } else {
        r.with_min_y(r.bottom() - r.height() * part)
    };
    p.rect_filled(fill, 1.0, th.accent);
    resp.on_hover_text(format!("{}: {db:.1} dB", s::GAIN_REDUCTION));
}

/// Two cycles of what the oscillators make, before the filters.
fn wave_ui(ui: &mut Ui, area: Rect, v: &[f64], color: egui::Color32) {
    use nova_core::native::synth::*;
    use nova_dsp::blep::Wave;
    let th = Theme::current(ui.ctx());
    let resp = ui.interact(area, ui.scope_id().with("wave"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, s::SYNTH_WAVE));
    let p = ui.painter_at(area);
    p.rect(area, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let n = area.width() as usize * 2;
    let waves = [
        (OSC1_ON, Wave::FIRST[v[OSC1_KIND] as usize], v[OSC1_SHAPE] / 100.0, OSC1_GAIN),
        (OSC2_ON, Wave::SECOND[v[OSC2_KIND] as usize], 0.0, OSC2_GAIN),
    ];
    for (i, (on, wave, shape, level)) in waves.into_iter().enumerate().rev() {
        if v[on] < 0.5 {
            continue;
        }
        let level = nova_dsp::effect::gain(v[level]).min(1.2) / 1.5;
        let at = |i: usize| {
            let phase = 2.0 * i as f64 / n as f64;
            let y = wave.at(phase.fract(), 2.0 / n as f64, shape) * level;
            pos2(area.left() + i as f32 / 2.0, area.center().y - area.height() / 2.0 * y as f32)
        };
        let ink = if i == 0 { color } else { th.text3 };
        p.add(egui::Shape::line((0..=n).map(at).collect(), Stroke::new(1.5, ink)));
    }
}

/// What each value becomes.
fn saturator_ui(ui: &mut Ui, area: Rect, v: &[f64], color: egui::Color32) {
    use nova_core::native::saturator::*;
    let th = Theme::current(ui.ctx());
    let r = Rect::from_min_size(area.min, egui::Vec2::splat(area.height()));
    let resp = ui.interact(r, ui.scope_id().with("curve"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, s::SATURATOR_CURVE));
    let p = ui.painter_at(r);
    p.rect(r, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    p.line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0, th.line));
    p.line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, th.line));
    let n = r.width() as usize;
    let drive = nova_dsp::effect::gain(v[DRIVE]);
    let at = |i: usize| {
        let x = 2.0 * i as f64 / n as f64 - 1.0;
        let y = nova_dsp::saturator::curve(v, x * drive).clamp(-1.2, 1.2) / 1.2;
        pos2(r.left() + i as f32, r.center().y - r.height() / 2.0 * y as f32)
    };
    p.add(egui::Shape::line((0..=n).map(at).collect(), Stroke::new(1.5, color)));
}

/// Whether a control counts the degrees of a scale.
fn in_degrees(nova: &Nova, p: &Project, track: TrackId, n: &Native, k: u32) -> bool {
    use nova_core::native::notes::{arpeggiator as arp, chord, current, pitch, random};
    let k = k as usize;
    let on = |k: usize| n.value(k as u32).unwrap_or(0.0);
    let follows = match n.model {
        Model::Arpeggiator if k == arp::DISTANCE && on(arp::USE_SCALE) < 0.5 => return on(arp::SCALE_ON) > 0.5,
        Model::Arpeggiator if k == arp::DISTANCE => arp::USE_SCALE,
        Model::Chord if k <= chord::SHIFT_6 => chord::USE_SCALE,
        Model::Pitch if k <= pitch::WIDTH => pitch::USE_SCALE,
        Model::Random if k == random::INTERVAL => random::USE_SCALE,
        _ => return false,
    };
    current(on(follows), scale_there(nova, p, track)).is_some()
}

/// One control: a switch, a list or a bar.
pub fn cell(
    nova: &mut Nova,
    ui: &mut Ui,
    r: Rect,
    p: &Project,
    (track, id, k, acts): (TrackId, DeviceId, u32, bool),
    color: egui::Color32,
) {
    let th = Theme::current(ui.ctx());
    let Some(n) = params::item(p, id).and_then(|i| i.device()).and_then(|d| d.native()) else { return };
    let Some(spec) = n.model.spec(k) else { return };
    let which = ParamId::Device(id, k);
    let name = s::native(spec.name);
    let short = s::native_short(spec.name);
    let v = params::heard(nova, p, id, k);
    // What a macro moves can only be moved by it.
    let free = acts && p.track(track).is_none_or(|t| t.mapped(which).is_none());
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("native", id, k)));
    let ui = &mut ui;
    // Painted: the control beside it already tells its name.
    let label = |ui: &Ui, left: f32, right: f32, y: f32| {
        let font = theme::body(theme::SIZE_SMALL);
        let mut job = egui::text::LayoutJob::simple_singleline(short.clone(), font, th.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(right - left);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let color = if free { th.text } else { th.text3 };
        ui.painter().galley_with_override_text_color(pos2(left, y - galley.size().y / 2.0), galley, color);
    };
    let response = match spec.scale {
        Scale::Switch => {
            let mut at = r;
            at.set_height(theme::CONTROL_HEIGHT);
            let out = ui.scope_builder(UiBuilder::new().max_rect(at), |ui| {
                ui.add_enabled_ui(free, |ui| {
                    let state = if v > 0.5 { s::ON } else { s::OFF };
                    ui.horizontal_centered(|ui| widgets::small_toggle(ui, v > 0.5, state, name, color, name)).inner
                })
                .inner
            });
            label(ui, out.inner.rect.right() + GAP, r.right(), out.inner.rect.center().y);
            if out.inner.clicked() {
                automation::control(nova, s::UNDO_PARAMETER, |p| {
                    if let Some(d) = device_mut(p, id) {
                        d.set_value(k, Some(if v > 0.5 { 0.0 } else { 1.0 }));
                    }
                });
            }
            out.inner
        }
        Scale::Choice(all) => {
            let half = r.width() * 0.45;
            label(ui, r.left(), r.left() + half - GAP, r.top() + r.height() * 0.45);
            let now = spec.plain(v) as usize;
            let at = Rect::from_min_max(pos2(r.left() + half, r.top() + theme::GRID / 2.0), r.max);
            let mut chosen = None;
            ui.scope_builder(UiBuilder::new().max_rect(at), |ui| {
                ui.add_enabled_ui(free, |ui| {
                    widgets::menu_button(ui, s::native(all[now]), name, at.width(), |ui| {
                        for (i, t) in all.iter().enumerate() {
                            if ui.radio(i == now, s::native(t)).clicked() {
                                chosen = Some(i);
                                ui.close();
                            }
                        }
                    });
                });
            });
            if let Some(i) = chosen {
                set_parameters(nova, id, &[(k, spec.place(i as f64))]);
            }
            // The name carries the marks and the menu.
            ui.interact(r.with_max_x(at.left()), ui.scope_id().with("name"), Sense::click())
        }
        _ => {
            let mut text = params::text(nova, p, id, k, v);
            // Steps of a scale rather than semitones.
            if spec.unit == Unit::Semitones && in_degrees(nova, p, track, n, k) {
                text = text.replace(" st", s::DEGREES_SHORT);
            }
            let slide = Slide { label: name, pos: v as f32, default: spec.start() as f32, text, enabled: free };
            let out = slide.short_bar(ui, r.size(), color, &short);
            gesture(nova, &out, s::UNDO_PARAMETER, |nova, pos| set_parameters(nova, id, &[(k, f64::from(pos))]));
            out.response
        }
    };
    if !spec.fixed {
        automation::mark(nova, ui, &response, track, which);
        response.context_menu(|ui| automation::menu_items(nova, ui, track, which));
        crate::rack_view::pick(nova, ui, r, which, name);
    }
}
