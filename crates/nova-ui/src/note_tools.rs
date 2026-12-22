//! Commands of the note editor and its side panels: pitch and time, quantization, selection by
//! filters (`docs/spec/05-midi.md`).

use std::sync::Arc;

use egui::{Ui, vec2};
use nova_core::edit;
use nova_core::note_find::{Condition, Filter, Find};
use nova_core::notes::{GroupMode, Midi, NoteId};
use nova_core::project::{Project, TickRange};
use nova_core::scale::{SCALES, Scale};
use nova_core::time::{Meter, PPQ, Ticks};

use crate::app::Nova;
use crate::keymap::Action;
use crate::note_editor::{self as editor, Pick, Picks, Shown};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{NumField, NumOutput, menu_button, small_toggle};

/// What the panel at the left of the editor shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Clip,
    Envelopes,
    Notes,
    Quantize,
    Find,
    Transform,
    Generate,
}

impl Tab {
    pub const ALL: [(Tab, &'static str); 7] = [
        (Tab::Clip, s::TAB_CLIP),
        (Tab::Envelopes, s::TAB_ENVELOPES),
        (Tab::Notes, s::TAB_NOTES),
        (Tab::Quantize, s::TAB_QUANTIZE),
        (Tab::Find, s::TAB_FIND),
        (Tab::Transform, s::TAB_TRANSFORM),
        (Tab::Generate, s::TAB_GENERATE),
    ];
}

/// Lengths offered for quantization and note lengths; the first entry is the grid of the editor.
const LENGTHS: [(&str, i64); 9] = [
    (s::CURRENT_GRID, 0),
    ("1/4", PPQ),
    ("1/8", PPQ / 2),
    ("1/8T", PPQ / 3),
    ("1/16", PPQ / 4),
    ("1/16T", PPQ / 6),
    ("1/32", PPQ / 8),
    ("1 Bar", -1),
    ("1/2", PPQ * 2),
];

/// Settings of the tools: kept while Nova runs, not part of the document.
#[derive(Debug, Clone)]
pub struct Tools {
    pub tab: Tab,
    /// Index in [`LENGTHS`].
    quantize: usize,
    starts: bool,
    ends: bool,
    amount: f64,
    interval: i32,
    stretch: f64,
    length: usize,
    humanize: f64,
    random: f64,
    ramp: (f64, f64),
    pub find: Find,
    /// Document and notes when a transposition drag began.
    base: Option<(Arc<Project>, Vec<Pick>, i32)>,
    seed: u64,
}

impl Default for Tools {
    fn default() -> Self {
        Tools {
            tab: Tab::Clip,
            quantize: 0,
            starts: true,
            ends: false,
            amount: 100.0,
            interval: 7,
            stretch: 100.0,
            length: 0,
            humanize: 50.0,
            random: 20.0,
            ramp: (40.0, 100.0),
            find: Find::default(),
            base: None,
            seed: 1,
        }
    }
}

/// The notes a command acts on: those selected, or all those of the clips that can be edited.
fn targets(nova: &Nova, clips: &[Shown]) -> Vec<Pick> {
    let picks = &nova.notes.picks;
    let all = clips.iter().filter(|c| c.editable).flat_map(|c| c.midi.notes.iter().map(move |n| (c.id, n.id)));
    if picks.is_empty() { all.collect() } else { all.filter(|p| picks.contains(p)).collect() }
}

/// One undo step on the notes `picks` of each clip; what `f` returns becomes the selection when
/// `select` is set. `f` gets the clip's place on the editor's time axis.
fn change(
    nova: &mut Nova,
    label: &'static str,
    clips: &[Shown],
    picks: &[Pick],
    select: bool,
    f: impl Fn(&mut Midi, &[NoteId], &Shown) -> Vec<NoteId>,
) {
    let mut now = Picks::default();
    nova.history.edit(label, |p| {
        for (clip, ids) in nova.notes.by_clip(picks) {
            let Some(c) = clips.iter().find(|c| c.id == clip) else { continue };
            if let Some(ids) = edit::edit_midi(p, clip, |m| f(m, &ids, c)) {
                now.extend(ids.into_iter().map(|n| (clip, n)));
            }
        }
    });
    if select {
        nova.notes.picks = now;
    }
}

/// On every clip that can be edited.
fn change_clips(nova: &mut Nova, label: &'static str, clips: &[Shown], f: impl Fn(&mut Midi, &Shown)) {
    nova.history.edit(label, |p| {
        for c in clips.iter().filter(|c| c.editable) {
            edit::edit_midi(p, c.id, |m| f(m, c));
        }
    });
}

fn local(r: TickRange, c: &Shown) -> TickRange {
    TickRange { start: r.start - c.origin, len: r.len }
}

/// Commands of the Clip View on MIDI clips. `false` when the command is not one of them.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    let clips = editor::clips(nova);
    if clips.is_empty() {
        return false;
    }
    let p = nova.project().clone();
    let m = editor::meter(&p, &clips);
    let step = nova.notes.step(&m);
    let picks: Vec<Pick> = if nova.notes.picks.is_empty() { Vec::new() } else { targets(nova, &clips) };
    let some = !picks.is_empty();
    let range = nova.notes.range.filter(|r| !r.is_empty());
    // The time commands act on: the selected time, or what the selected notes span.
    let time = range.or_else(|| editor::span_of(&clips, &nova.notes.picks));
    let cursor = nova.notes.cursor;
    let nudge = Ticks((PPQ as f32 / nova.notes.px_per_quarter).ceil() as i64);
    match action {
        // Modes and view.
        Action::DrawMode => nova.notes.draw = !nova.notes.draw,
        Action::FoldNotes => nova.notes.fold = !nova.notes.fold,
        Action::FoldScale => nova.notes.fold_scale = !nova.notes.fold_scale,
        Action::HighlightScale => nova.notes.highlight = !nova.notes.highlight,
        Action::FocusMode => nova.notes.focus = !nova.notes.focus,
        Action::CutNotes => {}
        Action::GridNarrower => nova.notes.grid.narrower(),
        Action::GridWider => nova.notes.grid.wider(),
        Action::GridTriplet => nova.notes.grid.triplet = !nova.notes.grid.triplet,
        Action::GridSnap => nova.notes.grid.snap = !nova.notes.grid.snap,
        Action::GridFixed => {
            let px = nova.notes.px_per_quarter;
            nova.notes.grid.toggle_mode(px);
        }
        Action::ZoomIn => nova.notes.zoom(1.25),
        Action::ZoomOut => nova.notes.zoom(0.8),
        Action::ZoomToSelection => {
            if let Some(r) = time {
                let keys: Vec<u8> = clips
                    .iter()
                    .flat_map(|c| c.midi.notes.iter().filter(|n| nova.notes.picks.contains(&(c.id, n.id))))
                    .map(|n| n.key)
                    .collect();
                let keys = keys.iter().min().copied().zip(keys.iter().max().copied());
                nova.notes.show_range(r, keys);
            }
        }
        Action::ZoomBack => editor::show_all(nova, &clips),
        Action::OctaveUp => nova.notes.top -= 12.0,
        Action::OctaveDown => nova.notes.top += 12.0,
        // Selection.
        Action::SelectAll => {
            nova.notes.picks.clear();
            nova.notes.picks = targets(nova, &clips).into_iter().collect();
        }
        Action::InvertSelection => {
            let old = std::mem::take(&mut nova.notes.picks);
            let all = targets(nova, &clips);
            nova.notes.picks = all.into_iter().filter(|p| !old.contains(p)).collect();
        }
        Action::Deselect => nova.notes.clear_selection(),
        Action::SwapSelection => match (range, time) {
            // From the time to the notes in it, and back.
            (Some(r), _) => {
                if !some {
                    nova.notes.picks = clips
                        .iter()
                        .filter(|c| c.editable)
                        .flat_map(|c| c.midi.inside(local(r, c)).into_iter().map(|n| (c.id, n)))
                        .collect();
                }
                nova.notes.range = None;
            }
            (None, Some(r)) => nova.notes.range = Some(r),
            _ => {}
        },
        Action::NextEdge | Action::PrevEdge => near_note(nova, &clips, action == Action::NextEdge),
        Action::NoteAbove | Action::NoteBelow => near_key(nova, &clips, action == Action::NoteAbove),
        // Moving.
        Action::Left | Action::Right if crate::record::step(nova, action == Action::Right) => {}
        Action::Left | Action::Right if some => {
            let dt = if action == Action::Right { step } else { Ticks::ZERO - step };
            change(nova, s::UNDO_MOVE_NOTES, &clips, &picks, true, |m, ids, _| m.shift(ids, dt, 0, false));
        }
        Action::NudgeLeft | Action::NudgeRight => {
            let dt = if action == Action::NudgeRight { nudge } else { Ticks::ZERO - nudge };
            if some {
                change(nova, s::UNDO_MOVE_NOTES, &clips, &picks, true, |m, ids, _| m.shift(ids, dt, 0, false));
            } else {
                nova.notes.cursor = cursor + dt;
            }
        }
        Action::Left | Action::Right => {
            let px = nova.notes.px_per_quarter;
            nova.notes.cursor = nova.notes.grid.step_from(&m, px, cursor, action == Action::Right);
            nova.notes.range = None;
        }
        Action::ExtendLeft | Action::ExtendRight | Action::ShortenFree | Action::LengthenFree if some => {
            let dt = match action {
                Action::ExtendRight => step,
                Action::ExtendLeft => Ticks::ZERO - step,
                Action::LengthenFree => nudge,
                _ => Ticks::ZERO - nudge,
            };
            change(nova, s::UNDO_RESIZE_NOTES, &clips, &picks, true, |m, ids, _| m.lengthen(ids, true, dt));
        }
        Action::ExtendLeft | Action::ExtendRight => {
            let r = nova.notes.range.unwrap_or(TickRange { start: cursor, len: Ticks::ZERO });
            let moving = if r.start < cursor { r.start } else { r.end() };
            let fixed = if moving == r.start { r.end() } else { r.start };
            let px = nova.notes.px_per_quarter;
            let to = nova.notes.grid.step_from(&m, px, moving, action == Action::ExtendRight);
            nova.notes.range = Some(TickRange::new(fixed, to));
        }
        Action::Up | Action::Down if some => {
            let by = if action == Action::Up { 1 } else { -1 };
            change(nova, s::UNDO_TRANSPOSE, &clips, &picks, true, |m, ids, _| m.transpose(ids, by));
        }
        Action::ExtendUp | Action::ExtendDown if some => {
            let by = if action == Action::ExtendUp { 12 } else { -12 };
            change(nova, s::UNDO_TRANSPOSE, &clips, &picks, true, |m, ids, _| m.shift(ids, Ticks::ZERO, by, false));
        }
        Action::Up | Action::Down | Action::ExtendUp | Action::ExtendDown => {}
        // Editing.
        Action::Delete if some => {
            change(nova, s::UNDO_DELETE_NOTES, &clips, &picks, true, |m, ids, _| {
                m.take(ids);
                Vec::new()
            });
        }
        Action::Delete => {
            if let Some(r) = range {
                change_clips(nova, s::UNDO_DELETE_NOTES, &clips, |m, c| m.clear_range(local(r, c)));
            }
        }
        Action::Copy | Action::Cut => {
            let Some(r) = time else { return true };
            let of = editor::active(nova, &clips).map(|i| &clips[i]);
            // Notes of the active clip; those of the others only when it has none selected.
            let source = |c: &Shown| -> Vec<_> {
                let l = local(r, c);
                if some {
                    let mut v = c.midi.get(&picks.iter().filter(|p| p.0 == c.id).map(|p| p.1).collect::<Vec<_>>());
                    v.iter_mut().for_each(|n| (n.id, n.start) = (NoteId(0), n.start - l.start));
                    v
                } else {
                    c.midi.copy_range(l)
                }
            };
            let mut notes = of.map(&source).unwrap_or_default();
            if notes.is_empty() {
                notes = clips.iter().filter(|c| c.editable).flat_map(source).collect();
            }
            nova.notes.clipboard = (notes, r.len);
            if action == Action::Cut {
                run(nova, Action::Delete);
            }
        }
        Action::Paste => {
            let (notes, len) = nova.notes.clipboard.clone();
            let Some(c) = editor::active(nova, &clips).map(|i| &clips[i]).filter(|_| !notes.is_empty()) else {
                return true;
            };
            let at = range.map_or(cursor, |r| r.start) - c.origin;
            let mut ids = Vec::new();
            nova.history.edit(s::UNDO_PASTE, |p| {
                let new = notes.iter().map(|n| nova_core::notes::Note { start: n.start + at, group: None, ..*n });
                ids = edit::edit_midi(p, c.id, |m| m.put(new)).unwrap_or_default();
            });
            nova.notes.picks = ids.into_iter().map(|n| (c.id, n)).collect();
            nova.notes.range = None;
            nova.notes.cursor = at + c.origin + len;
        }
        Action::Duplicate if nova.notes.brace => {
            let Some(c) = editor::active(nova, &clips).map(|i| &clips[i]) else { return true };
            nova.history.edit(s::UNDO_DOUBLE_LOOP, |p| {
                edit::edit_midi(p, c.id, |m| m.double_loop());
            });
            editor::show_all(nova, &editor::clips(nova));
        }
        Action::Duplicate => {
            let Some(r) = time else { return true };
            // Notes repeat on the grid, a time selection by its own length.
            let by = match range {
                Some(r) => r.len,
                None => Ticks(((r.len.0 + step.0 - 1) / step.0).max(1) * step.0),
            };
            let picks = if some { picks } else { return true };
            change(nova, s::UNDO_DUPLICATE, &clips, &picks, true, |m, ids, _| m.shift(ids, by, 0, true));
            nova.notes.range = range.map(|r| TickRange { start: r.start + by, len: r.len });
        }
        Action::Split if some => {
            change(nova, s::UNDO_CHOP_NOTES, &clips, &picks, true, |m, ids, _| m.chop(ids, step));
        }
        Action::Split => {
            let at = range.map_or(vec![cursor], |r| vec![r.start, r.end()]);
            change_clips(nova, s::UNDO_SPLIT_NOTES, &clips, |m, c| {
                m.split(&at.iter().map(|t| *t - c.origin).collect::<Vec<_>>());
            });
        }
        Action::Consolidate => {
            change(nova, s::UNDO_JOIN_NOTES, &clips, &picks, true, |m, ids, _| m.join(ids));
        }
        Action::FitNotes => {
            if let Some(r) = time {
                change(nova, s::UNDO_FIT_NOTES, &clips, &picks, true, |m, ids, c| m.fit(ids, local(r, c)));
            }
        }
        Action::Deactivate if some => {
            // All on if any is off, otherwise all off.
            let off = |c: &Shown| c.midi.notes.iter().any(|n| !n.on && nova.notes.picks.contains(&(c.id, n.id)));
            let on = clips.iter().any(off);
            change(nova, s::UNDO_NOTE_ACTIVE, &clips, &picks, true, |m, ids, _| m.update(ids, |n| n.on = on));
        }
        Action::GroupTracks | Action::UngroupTracks => {
            let on = action == Action::GroupTracks;
            group(nova, &clips, &picks, on.then_some(GroupMode::PlayAll));
        }
        Action::Quantize => quantize(nova, &clips, &m),
        Action::ApplyTool => crate::midi_tools::apply_again(nova, &clips),
        Action::QuantizeSettings => nova.notes.tools.tab = Tab::Quantize,
        Action::Reverse => tool(nova, s::UNDO_REVERSE, &clips, |m, ids, _| m.reverse(ids)),
        // Time in the clip; its markers stay where they are.
        Action::LoopSelection => {
            if let Some(r) = time {
                change_clips(nova, s::UNDO_CLIP_LOOP, &clips, |m, c| {
                    m.window.brace = local(r, c);
                    m.window.looped = true;
                });
            }
        }
        Action::Crop => {
            change_clips(nova, s::UNDO_CROP, &clips, |m, c| {
                let heard = if c.midi.window.looped { c.midi.window.brace } else { c.heard };
                m.crop(range.map_or(heard, |r| local(r, c)));
            });
            nova.notes.range = None;
        }
        Action::CutTime | Action::DeleteTime => {
            if let Some(r) = time {
                if action == Action::CutTime {
                    run(nova, Action::Copy);
                }
                change_clips(nova, s::UNDO_DELETE_TIME, &clips, |m, c| m.delete_time(local(r, c)));
                nova.notes.clear_selection();
            }
        }
        Action::PasteTime => {
            let len = nova.notes.clipboard.1;
            if len > Ticks::ZERO {
                let at = range.map_or(cursor, |r| r.start);
                nova.history.begin_gesture(s::UNDO_PASTE_TIME);
                change_clips(nova, s::UNDO_PASTE_TIME, &clips, |m, c| m.insert_time(at - c.origin, len));
                nova.notes.range = None;
                nova.notes.cursor = at;
                run(nova, Action::Paste);
                nova.history.end_gesture();
            }
        }
        Action::DuplicateTime => {
            if let Some(r) = time {
                change_clips(nova, s::UNDO_DUPLICATE_TIME, &clips, |m, c| {
                    m.duplicate_time(local(r, c));
                });
                nova.notes.picks.clear();
                nova.notes.range = Some(TickRange { start: r.end(), len: r.len });
            }
        }
        Action::InsertSilence => {
            if let Some(r) = time {
                change_clips(nova, s::UNDO_INSERT_SILENCE, &clips, |m, c| m.insert_time(r.start - c.origin, r.len));
            }
        }
        // The rest acts on the clip.
        _ => return false,
    }
    true
}

/// `Ctrl+←` `→`: the nearest note of the same key, or from the marker when none is selected.
fn near_note(nova: &mut Nova, clips: &[Shown], next: bool) {
    let from = selected_note(nova, clips);
    let at = from.map_or(nova.notes.cursor, |(_, t, _)| t);
    let notes = clips.iter().filter(|c| c.editable).flat_map(|c| {
        c.midi
            .notes
            .iter()
            .filter(|n| from.is_none_or(|f| f.2 == n.key))
            .map(move |n| ((c.id, n.id), c.origin + n.start))
    });
    let found = if next {
        notes
            .filter(|(p, t)| *t > at || (from.is_none() && *t == at && !nova.notes.picks.contains(p)))
            .min_by_key(|x| x.1)
    } else {
        notes.filter(|(_, t)| *t < at).max_by_key(|x| x.1)
    };
    if let Some((pick, t)) = found {
        nova.notes.picks = Picks::from_iter([pick]);
        nova.notes.range = None;
        nova.notes.cursor = t;
    }
}

/// `Ctrl+↑` `↓`: the nearest note above or below.
fn near_key(nova: &mut Nova, clips: &[Shown], above: bool) {
    let Some((_, at, key)) = selected_note(nova, clips) else { return };
    let notes = clips
        .iter()
        .filter(|c| c.editable)
        .flat_map(|c| c.midi.notes.iter().map(move |n| ((c.id, n.id), c.origin + n.start, n.key)));
    let found = notes
        .filter(|n| if above { n.2 > key } else { n.2 < key })
        .min_by_key(|n| ((n.1 - at).0.abs(), n.2.abs_diff(key)));
    if let Some((pick, _, _)) = found {
        nova.notes.picks = Picks::from_iter([pick]);
        nova.notes.range = None;
    }
}

/// The first selected note: its place and its key.
fn selected_note(nova: &Nova, clips: &[Shown]) -> Option<(Pick, Ticks, u8)> {
    let all = clips.iter().flat_map(|c| c.midi.notes.iter().map(move |n| ((c.id, n.id), c.origin + n.start, n.key)));
    all.filter(|n| nova.notes.picks.contains(&n.0)).min_by_key(|n| n.1)
}

fn group(nova: &mut Nova, clips: &[Shown], picks: &[Pick], mode: Option<GroupMode>) {
    change(nova, s::UNDO_GROUP_NOTES, clips, picks, false, |m, ids, _| {
        match mode {
            Some(mode) => m.group(ids, mode),
            None => m.ungroup(ids),
        }
        Vec::new()
    });
}

/// A button of the panel: on the selection, or on the whole clip.
fn tool(
    nova: &mut Nova,
    label: &'static str,
    clips: &[Shown],
    f: impl Fn(&mut Midi, &[NoteId], &Shown) -> Vec<NoteId>,
) {
    let picks = targets(nova, clips);
    let select = !nova.notes.picks.is_empty();
    change(nova, label, clips, &picks, select, f);
}

fn length(nova: &Nova, index: usize, m: &Meter) -> Ticks {
    match LENGTHS[index].1 {
        0 => nova.notes.step(m),
        -1 => m.signature_at(nova.notes.cursor).bar_len(),
        n => Ticks(n),
    }
}

fn quantize(nova: &mut Nova, clips: &[Shown], m: &Meter) {
    let t = &nova.notes.tools;
    let (starts, ends, amount) = (t.starts, t.ends, t.amount / 100.0);
    let step = length(nova, t.quantize, m);
    tool(nova, s::UNDO_QUANTIZE_NOTES, clips, |m, ids, _| m.quantize(ids, step, starts, ends, amount));
}

/// What the Quantize panel says for audio: the length of a step, `None` for the grid of the
/// editor, and the amount.
pub fn audio_quantization(nova: &Nova, bar: Ticks) -> (Option<Ticks>, f64) {
    let t = &nova.notes.tools;
    let step = match LENGTHS[t.quantize].1 {
        0 => None,
        -1 => Some(bar),
        n => Some(Ticks(n)),
    };
    (step, t.amount / 100.0)
}

// ---- Panels ----

pub fn tabs(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::splat(theme::GRID / 2.0);
        for (tab, text) in Tab::ALL {
            let on = nova.notes.tools.tab == tab;
            if small_toggle(ui, on, text, &s::show_tab(text), th.accent, &s::show_tab(text)).clicked() {
                nova.notes.tools.tab = tab;
            }
        }
    });
}

/// The scale of the clips, under their other properties.
pub fn scale_row(nova: &mut Nova, ui: &mut Ui, clips: &[Shown]) {
    let Some(sc) = editor::active(nova, clips).map(|i| clips[i].midi.scale) else { return };
    if let Some(new) = scale_fields(ui, sc, s::CLIP_SCALE) {
        change_clips(nova, s::UNDO_SCALE, clips, |m, _| m.scale = new);
    }
}

/// Switch, root and name of a scale; the new one when something changed.
pub fn scale_fields(ui: &mut Ui, sc: Scale, name: &str) -> Option<Scale> {
    let th = Theme::current(ui.ctx());
    let mut new = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::GRID;
        if small_toggle(ui, sc.on, s::SCALE, name, th.accent, name).clicked() {
            new = Some(Scale { on: !sc.on, ..sc });
        }
        let root = s::of(s::SCALE_ROOT, name);
        menu_button(ui, s::pitch_class(sc.root), &root, 10.0 * theme::GRID, |ui| {
            for root in 0..12 {
                if ui.radio(sc.root == root, s::pitch_class(root)).clicked() {
                    new = Some(Scale { root, on: true, ..sc });
                    ui.close();
                }
            }
        });
        let kind = s::of(s::SCALE_NAME, name);
        menu_button(ui, sc.name(), &kind, 27.0 * theme::GRID, |ui| {
            egui::ScrollArea::vertical().max_height(80.0 * theme::GRID).show(ui, |ui| {
                for (i, (text, _)) in SCALES.iter().enumerate() {
                    if ui.radio(sc.kind as usize == i, *text).clicked() {
                        new = Some(Scale { kind: i as u8, on: true, ..sc });
                        ui.close();
                    }
                }
            });
        });
    });
    new
}

fn label(ui: &mut Ui, text: &str) {
    let th = Theme::current(ui.ctx());
    let (r, _) = ui.allocate_exact_size(vec2(17.0 * theme::GRID, theme::CONTROL_HEIGHT), egui::Sense::hover());
    let font = theme::body(theme::SIZE_BODY);
    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, text, font, th.text2);
}

/// A tool's setting: nothing to undo, it is not in the document.
fn setting(ui: &mut Ui, name: &str, v: &mut f64, (lo, hi): (f64, f64), unit: &str) -> NumOutput {
    let out = NumField::new(name, *v, lo, hi).default_value(*v).chars(5).text(format!("{v:.0}{unit}")).show(ui);
    if let Some(new) = out.value {
        *v = new;
    }
    out
}

fn button(ui: &mut Ui, text: &str) -> bool {
    ui.add(egui::Button::new(text).min_size(vec2(0.0, theme::CONTROL_HEIGHT))).clicked()
}

fn length_menu(ui: &mut Ui, name: &str, index: &mut usize) {
    menu_button(ui, LENGTHS[*index].0, name, 24.0 * theme::GRID, |ui| {
        for (i, (text, _)) in LENGTHS.iter().enumerate() {
            if ui.radio(*index == i, *text).clicked() {
                *index = i;
                ui.close();
            }
        }
    });
}

pub fn panel(nova: &mut Nova, ui: &mut Ui, clips: &[Shown]) {
    let p = nova.project().clone();
    let m = editor::meter(&p, clips);
    egui::ScrollArea::vertical().id_salt("note-tools").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(theme::GRID, theme::GRID);
        match nova.notes.tools.tab {
            Tab::Clip | Tab::Envelopes => {}
            Tab::Notes => pitch_and_time(nova, ui, clips, &m),
            Tab::Quantize => {
                quantize_to(nova, ui);
                let mut t = nova.notes.tools.clone();
                ui.horizontal(|ui| {
                    label(ui, s::ADJUST);
                    ui.checkbox(&mut t.starts, s::NOTE_START);
                    ui.checkbox(&mut t.ends, s::NOTE_END);
                });
                nova.notes.tools = t;
                quantize_amount(nova, ui);
                if button(ui, s::QUANTIZE) {
                    quantize(nova, clips, &m);
                }
            }
            Tab::Find => find(nova, ui, clips),
            Tab::Transform => crate::midi_tools::panel(nova, ui, clips, false),
            Tab::Generate => crate::midi_tools::panel(nova, ui, clips, true),
        }
    });
}

fn quantize_to(nova: &mut Nova, ui: &mut Ui) {
    ui.horizontal(|ui| {
        label(ui, s::QUANTIZE_TO);
        length_menu(ui, s::QUANTIZE_TO, &mut nova.notes.tools.quantize);
    });
}

fn quantize_amount(nova: &mut Nova, ui: &mut Ui) {
    ui.horizontal(|ui| {
        label(ui, s::AMOUNT);
        setting(ui, s::QUANTIZE_AMOUNT, &mut nova.notes.tools.amount, (0.0, 100.0), " %");
    });
}

/// The Quantize panel of audio clips.
pub fn audio_quantize(nova: &mut Nova, ui: &mut Ui) {
    ui.spacing_mut().item_spacing = vec2(theme::GRID, theme::GRID);
    quantize_to(nova, ui);
    quantize_amount(nova, ui);
    if button(ui, s::QUANTIZE) {
        crate::sample_editor::run(nova, Action::Quantize);
    }
}

fn pitch_and_time(nova: &mut Nova, ui: &mut Ui, clips: &[Shown], m: &Meter) {
    let step = nova.notes.step(m);
    let mut t = nova.notes.tools.clone();
    let scale = editor::active(nova, clips).is_some_and(|i| clips[i].midi.scale.on);
    ui.horizontal(|ui| {
        label(ui, s::TRANSPOSE);
        let now = t.base.as_ref().map_or(0, |b| b.2);
        let out = NumField::new(s::TRANSPOSE, now as f64, -127.0, 127.0)
            .default_value(0.0)
            .chars(4)
            .text(format!("{now:+}"))
            .show(ui);
        if out.began {
            nova.history.begin_gesture(s::UNDO_TRANSPOSE);
            t.base = Some((Arc::new(nova.project().clone()), targets(nova, clips), 0));
        }
        if let Some(v) = out.value {
            let by = v as i32;
            if let Some((base, picks, last)) = &mut t.base {
                *last = by;
                let (base, picks) = (base.clone(), picks.clone());
                nova.history.edit(s::UNDO_TRANSPOSE, |p| {
                    *p = (*base).clone();
                    for (clip, ids) in nova.notes.by_clip(&picks) {
                        edit::edit_midi(p, clip, |m| m.transpose(&ids, by));
                    }
                });
            } else {
                tool(nova, s::UNDO_TRANSPOSE, clips, |m, ids, _| m.transpose(ids, by));
            }
        }
        if out.ended {
            nova.history.end_gesture();
            t.base = None;
        }
        ui.label(if scale { s::DEGREES } else { s::SEMITONES });
    });
    ui.horizontal_wrapped(|ui| {
        if scale && button(ui, s::FIT_SCALE) {
            tool(nova, s::UNDO_TRANSPOSE, clips, |m, ids, _| m.fit_scale(ids));
        }
        if button(ui, s::INVERT) {
            tool(nova, s::UNDO_INVERT, clips, |m, ids, _| m.invert(ids));
        }
        if button(ui, s::REVERSE) {
            tool(nova, s::UNDO_REVERSE, clips, |m, ids, _| m.reverse(ids));
        }
        if button(ui, s::LEGATO) {
            tool(nova, s::UNDO_LEGATO, clips, |m, ids, c| {
                let end = c.heard.end();
                m.legato(ids, end)
            });
        }
    });
    ui.horizontal(|ui| {
        label(ui, s::INTERVAL);
        let mut v = t.interval as f64;
        setting(ui, s::INTERVAL_SIZE, &mut v, (-24.0, 24.0), "");
        t.interval = v as i32;
        if button(ui, s::ADD_INTERVAL) {
            let by = t.interval;
            tool(nova, s::UNDO_INTERVAL, clips, |m, ids, _| m.add_interval(ids, by));
        }
    });
    ui.horizontal(|ui| {
        label(ui, s::STRETCH);
        setting(ui, s::STRETCH_FACTOR, &mut t.stretch, (5.0, 1_000.0), " %");
        let mut k = None;
        if button(ui, s::APPLY) {
            k = Some(t.stretch / 100.0);
        }
        for (text, by) in [("×2", 2.0), ("÷2", 0.5)] {
            if button(ui, text) {
                k = Some(by);
            }
        }
        if let Some(k) = k {
            stretch(nova, clips, k);
        }
    });
    ui.horizontal(|ui| {
        label(ui, s::NOTE_LENGTH);
        length_menu(ui, s::NOTE_LENGTH, &mut t.length);
        if button(ui, s::SET_LENGTH) {
            let len = length(nova, t.length, m);
            tool(nova, s::UNDO_RESIZE_NOTES, clips, |m, ids, _| m.set_len(ids, len));
        }
    });
    ui.horizontal(|ui| {
        label(ui, s::HUMANIZE);
        setting(ui, s::HUMANIZE_AMOUNT, &mut t.humanize, (0.0, 100.0), " %");
        if button(ui, s::HUMANIZE) {
            t.seed += 1;
            let (amount, seed) = (t.humanize / 100.0, t.seed);
            tool(nova, s::UNDO_HUMANIZE, clips, |m, ids, _| m.humanize(ids, step, amount, seed));
        }
    });
    ui.horizontal(|ui| {
        label(ui, s::LANE_VELOCITY);
        setting(ui, s::RANDOM_AMOUNT, &mut t.random, (0.0, 127.0), "");
        if button(ui, s::RANDOMIZE) {
            t.seed += 1;
            let (amount, seed) = (t.random as u8, t.seed);
            tool(nova, s::UNDO_VELOCITY, clips, |m, ids, _| m.randomize_velocity(ids, amount, seed));
        }
    });
    ui.horizontal(|ui| {
        label(ui, "");
        setting(ui, s::RAMP_START, &mut t.ramp.0, (1.0, 127.0), "");
        setting(ui, s::RAMP_END, &mut t.ramp.1, (1.0, 127.0), "");
        if button(ui, s::RAMP) {
            let (a, b) = (t.ramp.0 as u8, t.ramp.1 as u8);
            tool(nova, s::UNDO_VELOCITY, clips, |m, ids, _| m.ramp_velocity(ids, a, b));
        }
    });
    let picks = targets(nova, clips);
    if !nova.notes.picks.is_empty() {
        ui.horizontal(|ui| {
            label(ui, s::NOTE_GROUP);
            for (text, mode) in
                [(s::PLAY_ALL, Some(GroupMode::PlayAll)), (s::PLAY_ONE, Some(GroupMode::PlayOne)), (s::UNGROUP, None)]
            {
                if button(ui, text) {
                    group(nova, clips, &picks, mode);
                }
            }
        });
    }
    let (tab, find) = (nova.notes.tools.tab, nova.notes.tools.find.clone());
    nova.notes.tools = Tools { tab, find, ..t };
}

/// Stretches the notes about the start of the selection, or of the clip; the loop follows when
/// nothing is selected.
fn stretch(nova: &mut Nova, clips: &[Shown], k: f64) {
    let whole = nova.notes.picks.is_empty();
    let span = editor::span_of(clips, &nova.notes.picks);
    tool(nova, s::UNDO_STRETCH_NOTES, clips, |m, ids, c| {
        if whole {
            // Everything: the notes, the loop and the start.
            *m = m.stretched(k);
            return ids.to_vec();
        }
        let pivot = span.map_or(Ticks::ZERO, |s| s.start) - c.origin;
        m.scale_time(ids, pivot, k)
    });
    nova.notes.range = None;
}

/// One filter: its switch, its settings, and whether it is reversed.
fn filter<T>(ui: &mut Ui, name: &'static str, f: &mut Filter<T>, body: impl FnOnce(&mut Ui, &mut T) -> bool) -> bool {
    let th = Theme::current(ui.ctx());
    let mut touched = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::GRID;
        let title = s::filter_by(name);
        let width = 15.0 * theme::GRID;
        let r = ui.add_sized(
            vec2(width, theme::CONTROL_HEIGHT - theme::GRID),
            egui::Button::selectable(f.on, egui::RichText::new(name).font(theme::body(theme::SIZE_SMALL)))
                .frame_when_inactive(true),
        );
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, f.on, &title));
        if r.on_hover_text(&title).clicked() {
            f.on = !f.on;
            touched = true;
        }
        if body(ui, &mut f.want) {
            f.on = true;
            touched = true;
        }
        let invert = s::of(s::INVERT_FILTER, name);
        if small_toggle(ui, f.invert, "≠", &invert, th.accent, &invert).clicked() {
            f.invert = !f.invert;
            f.on = true;
            touched = true;
        }
    });
    touched
}

fn range_fields(ui: &mut Ui, name: &str, v: &mut (u8, u8), max: f64) -> bool {
    let mut touched = false;
    for (end, x) in [(s::MIN, &mut v.0), (s::MAX, &mut v.1)] {
        let mut y = *x as f64;
        touched |= setting(ui, &s::of(end, name), &mut y, (0.0, max), "").value.is_some();
        *x = y as u8;
    }
    touched
}

/// Times in sixteenths of a whole note, which the fields show as such.
fn sixteenths(ui: &mut Ui, name: &str, t: &mut Ticks) -> bool {
    let unit = Ticks::beat(16).0 as f64;
    let mut v = t.0 as f64 / unit;
    let out = NumField::new(name, v, 0.0, 9_999.0).default_value(v).decimals(1).chars(4).show(ui);
    if let Some(new) = out.value {
        v = new;
        *t = Ticks((v * unit).round() as i64);
    }
    out.value.is_some()
}

fn find(nova: &mut Nova, ui: &mut Ui, clips: &[Shown]) {
    let mut f = nova.notes.tools.find.clone();
    let mut touched = filter(ui, s::FIND_PITCH, &mut f.pitch, |ui, mask| {
        let mut touched = false;
        ui.spacing_mut().item_spacing.x = 0.0;
        for k in 0..12u8 {
            let th = Theme::current(ui.ctx());
            let on = *mask >> k & 1 == 1;
            let name = s::pitch_class(k);
            let (r, resp) = ui.allocate_exact_size(vec2(2.8 * theme::GRID, 5.0 * theme::GRID), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, s::filter_by(name)));
            let black = name.len() > 1;
            let fill = if on {
                th.accent
            } else if black {
                th.window
            } else {
                th.text3
            };
            ui.painter().rect(r.shrink(0.5), 1.0, fill, egui::Stroke::new(1.0, th.line), egui::StrokeKind::Inside);
            if resp.on_hover_text(name).clicked() {
                *mask ^= 1 << k;
                touched = true;
            }
        }
        touched
    });
    touched |= filter(ui, s::FIND_TIME, &mut f.time, |ui, t| {
        let a = sixteenths(ui, s::FIND_TIME_START, &mut t.start);
        let b = sixteenths(ui, s::FIND_TIME_LENGTH, &mut t.len);
        let c = sixteenths(ui, s::FIND_TIME_REPEAT, &mut t.every);
        a || b || c
    });
    touched |= filter(ui, s::LANE_CHANCE, &mut f.chance, |ui, v| range_fields(ui, s::LANE_CHANCE, v, 100.0));
    touched |= filter(ui, s::FIND_CONDITION, &mut f.condition, |ui, c| {
        let all = [
            (Condition::Active, s::NOTE_ACTIVE),
            (Condition::Chance, s::LANE_CHANCE),
            (Condition::Deviation, s::DEVIATION),
        ];
        let text = all.iter().find(|x| x.0 == *c).map_or("", |x| x.1);
        let mut touched = false;
        menu_button(ui, text, s::FIND_CONDITION, 24.0 * theme::GRID, |ui| {
            for (v, text) in all {
                if ui.radio(*c == v, text).clicked() {
                    *c = v;
                    touched = true;
                    ui.close();
                }
            }
        });
        touched
    });
    touched |= filter(ui, s::FIND_COUNT, &mut f.count, |ui, (every, offset)| {
        let (mut e, mut o) = (*every as f64, *offset as f64);
        let a = setting(ui, s::FIND_EVERY, &mut e, (1.0, 64.0), "").value.is_some();
        let b = setting(ui, s::FIND_OFFSET, &mut o, (0.0, 63.0), "").value.is_some();
        (*every, *offset) = (e as u32, o as u32);
        a || b
    });
    touched |= filter(ui, s::FIND_DURATION, &mut f.duration, |ui, (lo, hi)| {
        let a = sixteenths(ui, &s::of(s::MIN, s::FIND_DURATION), lo);
        let b = sixteenths(ui, &s::of(s::MAX, s::FIND_DURATION), hi);
        a || b
    });
    touched |= filter(ui, s::SCALE, &mut f.scale, |_, _| false);
    touched |= filter(ui, s::LANE_VELOCITY, &mut f.velocity, |ui, v| range_fields(ui, s::LANE_VELOCITY, v, 127.0));
    ui.horizontal(|ui| {
        if button(ui, s::SELECT) {
            touched = true;
        }
        if f.is_on() && button(ui, s::RESET_FILTERS) {
            f = Find::default();
            nova.notes.clear_selection();
        }
    });
    if touched {
        nova.notes.range = None;
        nova.notes.picks = clips
            .iter()
            .filter(|c| c.editable)
            .flat_map(|c| f.select(&c.midi).into_iter().map(|n| (c.id, n)))
            .collect();
    }
    nova.notes.tools.find = f;
}
