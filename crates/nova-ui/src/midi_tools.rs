//! The Transform and Generate panels of the note editor (`docs/spec/05-midi.md`, « MIDI
//! Tools »). While a tool is being set, it always starts from the notes there were before.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use nova_core::clip_envelope::ClipEnvelope;
use nova_core::edit;
use nova_core::note_gen::{self as tools, CHORDS, Chord, Input, Knob, Levels, Output, Settings, Tool, Unit};
use nova_core::notes::NoteId;
use nova_core::project::{Project, TickRange};

use crate::app::Nova;
use crate::note_editor::{self as editor, Pick, Picks, Shown};
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{NumField, NumOutput, menu_button, small_toggle};

const LABEL: f32 = 33.0 * theme::GRID;
const FIELD: f32 = 24.0 * theme::GRID;
/// Height of the bars that are drawn.
const DRAWING: f32 = 14.0 * theme::GRID;

/// The notes before the tool, and what it left: while nothing else changes, it starts from them
/// again.
#[derive(Debug, Clone)]
struct Base {
    tool: Tool,
    project: Arc<Project>,
    picks: Vec<Pick>,
    selected: Picks,
    range: Option<TickRange>,
    /// History, selection and time afterwards.
    after: (u64, Picks, Option<TickRange>),
}

#[derive(Debug, Clone)]
pub struct MidiTools {
    transform: Tool,
    generate: Tool,
    settings: HashMap<Tool, Settings>,
    /// Every change of a setting is heard at once.
    auto: bool,
    seed: u64,
    chord: usize,
    base: Option<Base>,
}

impl Default for MidiTools {
    fn default() -> Self {
        MidiTools {
            transform: Tool::Arpeggiate,
            generate: Tool::Rhythm,
            settings: HashMap::new(),
            auto: true,
            seed: 1,
            chord: 0,
            base: None,
        }
    }
}

impl MidiTools {
    fn shown(&self, generate: bool) -> Tool {
        if generate { self.generate } else { self.transform }
    }

    fn settings(&self, tool: Tool) -> Settings {
        self.settings.get(&tool).cloned().unwrap_or_else(|| Settings::new(tool))
    }
}

/// `Ctrl+Enter`: another draw for the tools that have one.
pub fn apply_again(nova: &mut Nova, clips: &[Shown]) {
    let generate = match nova.notes.tools.tab {
        crate::note_tools::Tab::Transform => false,
        crate::note_tools::Tab::Generate => true,
        _ => return,
    };
    let tool = nova.notes.midi_tools.shown(generate);
    nova.notes.midi_tools.seed += 1;
    apply(nova, clips, tool);
}

fn base(nova: &Nova, clips: &[Shown], tool: Tool) -> Base {
    let now = (nova.history.revision(), nova.notes.picks.clone(), nova.notes.range);
    if let Some(b) = nova.notes.midi_tools.base.as_ref().filter(|b| b.tool == tool && b.after == now) {
        return b.clone();
    }
    let ed = &nova.notes;
    let range = ed.range.filter(|r| !r.is_empty());
    let editable = clips.iter().filter(|c| c.editable);
    // The selected notes, those of the selected time, or those of the loop.
    let mut picks: Vec<Pick> = Vec::new();
    for c in editable.filter(|_| !tool.generates()) {
        for n in c.midi.notes.iter() {
            let at = c.origin + n.start;
            let heard = if c.midi.window.looped { c.midi.window.brace } else { c.heard };
            let in_it = match range {
                _ if !ed.picks.is_empty() => ed.picks.contains(&(c.id, n.id)),
                Some(r) => at >= r.start && at < r.end(),
                None => n.start >= heard.start && n.start < heard.end(),
            };
            if in_it {
                picks.push((c.id, n.id));
            }
        }
    }
    Base { tool, project: Arc::new(nova.project().clone()), picks, selected: ed.picks.clone(), range, after: now }
}

/// The time a tool covers in a clip: that which is selected, that of the notes, or the loop.
fn covered(b: &Base, c: &Shown, notes: &[nova_core::notes::Note]) -> TickRange {
    if let Some(r) = b.range {
        return TickRange { start: r.start - c.origin, len: r.len };
    }
    let whole = if c.midi.window.looped { c.midi.window.brace } else { c.heard };
    if b.selected.is_empty() || b.tool.generates() {
        return whole;
    }
    let start = notes.iter().map(|n| n.start).min().unwrap_or(whole.start);
    TickRange::new(start, notes.iter().map(|n| n.end()).max().unwrap_or(whole.end()))
}

fn apply(nova: &mut Nova, clips: &[Shown], tool: Tool) {
    let mut b = base(nova, clips, tool);
    let settings = nova.notes.midi_tools.settings(tool);
    let grid = nova.notes.step(&editor::meter(&b.project, clips));
    let seed = nova.notes.midi_tools.seed;
    let mut results: Vec<(&Shown, Vec<NoteId>, TickRange, Output)> = Vec::new();
    let by_clip = if tool.generates() {
        editor::active(nova, clips).map(|i| (clips[i].id, Vec::new())).into_iter().collect()
    } else {
        nova.notes.by_clip(&b.picks)
    };
    for (id, ids) in by_clip {
        let Some(c) = clips.iter().find(|c| c.id == id) else { continue };
        let before = edit::find(&b.project, id).and_then(|(_, c)| c.clip.midi());
        let Some(before) = before else { continue };
        let notes = before.get(&ids);
        let range = covered(&b, c, &notes);
        if range.is_empty() || !tool.generates() && notes.is_empty() {
            continue;
        }
        let out = tools::run(tool, &settings, &Input { notes, range, grid, scale: before.scale, seed });
        results.push((c, ids, range, out));
    }
    if results.is_empty() {
        return;
    }
    let mut now = Picks::default();
    nova.history.edit(s::midi_tool(tool), |p| {
        *p = (*b.project).clone();
        for (c, ids, range, out) in results {
            let new = edit::edit_midi(p, c.id, |m| {
                m.take(&ids);
                m.put(out.notes)
            });
            now.extend(new.unwrap_or_default().into_iter().map(|n| (c.id, n)));
            if let Some((param, points)) = out.envelope {
                edit::update_clips(p, &[c.id], |clip, _| {
                    let ClipEnvelope { mut envelope, .. } = clip.envelopes.get(param).cloned().unwrap_or_default();
                    envelope.write(range, &points);
                    clip.envelopes.set(param, envelope);
                });
            }
        }
    });
    // What was made is selected, to be changed or moved.
    if tool.generates() || !b.selected.is_empty() {
        nova.notes.picks = now;
    }
    b.after = (nova.history.revision(), nova.notes.picks.clone(), nova.notes.range);
    nova.notes.midi_tools.base = Some(b);
}

/// The notes as they were before the tool.
fn restore(nova: &mut Nova, tool: Tool) {
    let now = (nova.history.revision(), nova.notes.picks.clone(), nova.notes.range);
    if let Some(b) = nova.notes.midi_tools.base.take().filter(|b| b.tool == tool && b.after == now) {
        nova.history.edit(s::midi_tool(tool), |p| *p = (*b.project).clone());
        nova.notes.picks = b.selected;
    }
}

/// What the user does to a setting.
#[derive(Debug, Default)]
struct Touch {
    began: bool,
    changed: bool,
    ended: bool,
}

impl Touch {
    fn add(&mut self, o: &NumOutput) {
        self.began |= o.began;
        self.changed |= o.value.is_some();
        self.ended |= o.ended;
    }
}

pub fn panel(nova: &mut Nova, ui: &mut Ui, clips: &[Shown], generate: bool) {
    let th = Theme::current(ui.ctx());
    let tool = nova.notes.midi_tools.shown(generate);
    let mut set = nova.notes.midi_tools.settings(tool);
    let scale = editor::active(nova, clips).is_some_and(|i| clips[i].midi.scale.on);
    let mut touch = Touch::default();
    ui.horizontal(|ui| {
        menu_button(ui, s::midi_tool(tool), s::MIDI_TOOL, 32.0 * theme::GRID, |ui| {
            let all: &[Tool] = if generate { &Tool::GENERATE } else { &Tool::TRANSFORM };
            for t in all {
                if ui.radio(*t == tool, s::midi_tool(*t)).clicked() {
                    let m = &mut nova.notes.midi_tools;
                    *(if generate { &mut m.generate } else { &mut m.transform }) = *t;
                    ui.close();
                }
            }
        });
        let auto = nova.notes.midi_tools.auto;
        if small_toggle(ui, auto, s::AUTO, s::AUTO_APPLY, th.accent, s::AUTO_APPLY_TIP).clicked() {
            nova.notes.midi_tools.auto = !auto;
            if auto {
                restore(nova, tool);
            }
        }
        let height = vec2(0.0, theme::CONTROL_HEIGHT);
        let reset = ui.add_enabled(set != Settings::new(tool), egui::Button::new(s::RESET).min_size(height));
        if reset.on_hover_text(s::RESET_TOOL_TIP).clicked() {
            set = Settings::new(tool);
            touch.changed = true;
        }
        if ui.add(egui::Button::new(s::APPLY).min_size(height)).clicked() {
            nova.notes.midi_tools.settings.insert(tool, set.clone());
            apply_again(nova, clips);
        }
    });
    if tool == Tool::Stacks {
        chords(nova, ui, &mut set, &mut touch);
    }
    if tool.levels() != Levels::None {
        drawing(ui, tool, &mut set, &mut touch);
    }
    for (k, knob) in tool.knobs().iter().enumerate() {
        if !used(tool, k, &set) {
            continue;
        }
        let v = set.values[k];
        if let Some(new) = field(ui, tool, knob, v, scale, &mut touch) {
            set.set(tool, k, new);
        }
    }
    if touch.changed || touch.began || touch.ended {
        if touch.began {
            nova.history.begin_gesture(s::midi_tool(tool));
        }
        nova.notes.midi_tools.settings.insert(tool, set);
        if touch.changed && nova.notes.midi_tools.auto {
            apply(nova, clips, tool);
        }
        if touch.ended {
            nova.history.end_gesture();
            // The step may have been left out, when it changed nothing.
            let now = nova.history.revision();
            if let Some(b) = &mut nova.notes.midi_tools.base {
                b.after.0 = now;
            }
        }
    }
}

/// Settings that do nothing with the others as they are.
fn used(tool: Tool, k: usize, s: &Settings) -> bool {
    match (tool, k) {
        (Tool::Ornament, 3..) => s.values[0] > 0.5,
        (Tool::Recombine, 4) => s.values[0] < 0.5,
        (Tool::TimeWarp, 1..=6) => (k - 1) / 2 < s.values[0] as usize,
        (Tool::Euclidean, 3..) => (k - 3).is_multiple_of(4) || s.values[k - (k - 3) % 4] > 0.5,
        _ => true,
    }
}

fn label(ui: &mut Ui, text: &str) {
    crate::clip_view::label(ui, text, LABEL);
}

fn text_of(k: &Knob, v: f64, scale: bool) -> String {
    match k.unit {
        Unit::None => format!("{v:.0}"),
        Unit::Percent => format!("{v:.0} %"),
        Unit::Times => format!("×{v:.0}"),
        Unit::Pitch if scale => format!("{v:+.0} {}", s::DEGREES_SHORT.trim()),
        Unit::Pitch => format!("{v:+.0} st"),
        Unit::Key => nova_core::midi::key_name(v as u8),
        Unit::Choice(list) => list[(v as usize).min(list.len() - 1)].to_owned(),
        Unit::Switch => String::new(),
    }
}

fn field(ui: &mut Ui, tool: Tool, k: &Knob, v: f64, scale: bool, touch: &mut Touch) -> Option<f64> {
    let th = Theme::current(ui.ctx());
    let name = s::of(k.name, s::midi_tool(tool));
    let mut new = None;
    ui.horizontal(|ui| {
        label(ui, k.name);
        match k.unit {
            Unit::Choice(list) => {
                menu_button(ui, &text_of(k, v, scale), &name, FIELD, |ui| {
                    egui::ScrollArea::vertical().max_height(80.0 * theme::GRID).show(ui, |ui| {
                        for (i, text) in list.iter().enumerate() {
                            if ui.radio(i == v as usize, *text).clicked() {
                                new = Some(i as f64);
                                ui.close();
                            }
                        }
                    });
                });
            }
            Unit::Switch => {
                let on = v > 0.5;
                if small_toggle(ui, on, if on { s::ON } else { s::OFF }, &name, th.accent, k.name).clicked() {
                    new = Some(if on { 0.0 } else { 1.0 });
                }
            }
            _ => {
                let out = NumField::new(&name, v, k.min, k.max)
                    .default_value(k.default)
                    .chars(8)
                    .text(text_of(k, v, scale))
                    .show(ui);
                touch.add(&out);
                new = out.value;
            }
        }
    });
    touch.changed |= new.is_some();
    new
}

/// Bars: parts of a note, clicked in turn, or a curve drawn with the mouse.
fn drawing(ui: &mut Ui, tool: Tool, set: &mut Settings, touch: &mut Touch) {
    let th = Theme::current(ui.ctx());
    let parts = tool.levels() == Levels::Parts;
    let count = if parts { (set.values[0] as usize).min(set.levels.len()) } else { set.levels.len() };
    let width = ui.available_width().min(LABEL + FIELD + 8.0 * theme::GRID);
    let (r, _) = ui.allocate_exact_size(vec2(width, DRAWING), Sense::hover());
    ui.painter().rect(r, theme::RADIUS, th.lane, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let w = r.width() / count as f32;
    let cell = |i: usize| Rect::from_min_size(pos2(r.left() + i as f32 * w, r.top()), vec2(w, r.height())).shrink(1.0);
    if !parts {
        let resp = ui.interact(r, ui.scope_id().with(("drawing", tool)), Sense::click_and_drag());
        touch.began |= resp.drag_started();
        touch.ended |= resp.drag_stopped();
        if let Some(pos) = resp.interact_pointer_pos() {
            // Everything passed over since the last frame.
            let from = if resp.drag_started() { pos } else { pos - resp.drag_delta() };
            let at = |x: f32| (((x - r.left()) / w).floor().max(0.0) as usize).min(count - 1);
            let level = f64::from(((r.bottom() - pos.y) / r.height()).clamp(0.0, 1.0));
            let (a, b) = (at(from.x.min(pos.x)), at(from.x.max(pos.x)));
            for l in &mut set.levels[a..=b] {
                touch.changed |= *l != level;
                *l = level;
            }
            if touch.changed && tool == Tool::Shape {
                set.values[0] = 0.0;
            }
        }
    }
    for (i, l) in set.levels.iter_mut().enumerate().take(count) {
        let (c, level) = (cell(i), *l);
        let (name, on) = (s::of(&s::bar_number(i), s::midi_tool(tool)), level > 0.0);
        if parts {
            let resp = ui.interact(c, ui.scope_id().with((tool, i)), Sense::click());
            let text = s::part_state(level);
            resp.widget_info(|| {
                let mut w = WidgetInfo::selected(Role::Button, true, on, &name);
                w.current_text_value = Some(text.to_owned());
                w
            });
            let long = level >= tools::LONG;
            let c = if long { c } else { c.with_min_y(c.center().y) };
            if level == tools::PART || level == tools::LONG {
                ui.painter().rect_filled(c, theme::RADIUS, th.accent);
            } else {
                ui.painter().rect_stroke(c, theme::RADIUS, Stroke::new(1.0, th.text3), StrokeKind::Inside);
            }
            if resp.on_hover_text(text).clicked() {
                *l = (level + 1.0) % 4.0;
                touch.changed = true;
            }
        } else {
            let top = c.bottom() - (c.height() - 1.0) * level as f32 - 1.0;
            ui.painter().rect_filled(c.with_min_y(top), 0.0, th.accent);
        }
    }
}

/// The progression, then the chord that is selected.
fn chords(nova: &mut Nova, ui: &mut Ui, set: &mut Settings, touch: &mut Touch) {
    use egui_phosphor::regular as icon;
    let th = Theme::current(ui.ctx());
    let mut at = nova.notes.midi_tools.chord.min(set.chords.len() - 1);
    ui.horizontal_wrapped(|ui| {
        for (i, c) in set.chords.iter().enumerate() {
            let text = format!("{} {}", s::pitch_class(c.root % 12), CHORDS[c.kind].0);
            if small_toggle(ui, i == at, &text, &s::chord_number(i), th.accent, &text).clicked() {
                at = i;
            }
        }
        if crate::widgets::icon_button(ui, icon::PLUS, s::ADD_CHORD, None, s::ADD_CHORD).clicked() {
            let copy = set.chords[at];
            set.chords.insert(at + 1, copy);
            at += 1;
            touch.changed = true;
        }
        if set.chords.len() > 1
            && crate::widgets::icon_button(ui, icon::MINUS, s::DELETE_CHORD, None, s::DELETE_CHORD).clicked()
        {
            set.chords.remove(at);
            at = at.min(set.chords.len() - 1);
            touch.changed = true;
        }
    });
    nova.notes.midi_tools.chord = at;
    let c: &mut Chord = &mut set.chords[at];
    ui.horizontal(|ui| {
        label(ui, s::CHORD);
        menu_button(ui, CHORDS[c.kind].0, s::CHORD, FIELD, |ui| {
            for (i, (name, _)) in CHORDS.iter().enumerate() {
                if ui.radio(c.kind == i, *name).clicked() {
                    c.kind = i;
                    touch.changed = true;
                    ui.close();
                }
            }
        });
    });
    let mut number = |ui: &mut Ui, name: &str, v: f64, (lo, hi): (f64, f64), text: String| {
        let out = ui.horizontal(|ui| {
            label(ui, name);
            NumField::new(name, v, lo, hi).default_value(v).chars(8).text(text).show(ui)
        });
        touch.add(&out.inner);
        out.inner.value
    };
    let root = nova_core::midi::key_name(c.root);
    if let Some(v) = number(ui, s::CHORD_ROOT, f64::from(c.root), (0.0, 127.0), root) {
        c.root = v as u8;
    }
    let text = format!("{:+}", c.inversion);
    if let Some(v) = number(ui, s::CHORD_INVERSION, f64::from(c.inversion), (-12.0, 12.0), text) {
        c.inversion = v as i32;
    }
    if let Some(v) = number(ui, s::CHORD_LENGTH, f64::from(c.len), (1.0, 8.0), format!("{}/8", c.len)) {
        c.len = v as u8;
    }
    if let Some(v) = number(ui, s::CHORD_OFFSET, f64::from(c.offset), (0.0, 7.0), format!("{}/8", c.offset)) {
        c.offset = v as u8;
    }
}

/// Alt and a click on the keys of the editor: the key of the tool, or its lowest and highest
/// while dragging. `false` when the tool has none.
pub fn pick_key(nova: &mut Nova, clips: &[Shown], from: u8, to: u8) -> bool {
    if nova.notes.tools.tab != crate::note_tools::Tab::Generate {
        return false;
    }
    let tool = nova.notes.midi_tools.generate;
    let mut set = nova.notes.midi_tools.settings(tool);
    let at = nova.notes.midi_tools.chord.min(set.chords.len().max(1) - 1);
    let (lo, hi) = (f64::from(from.min(to)), f64::from(from.max(to)));
    match tool {
        Tool::Rhythm => set.values[0] = f64::from(to),
        Tool::Seed => (set.values[0], set.values[1]) = (lo, hi),
        Tool::Shape => (set.values[1], set.values[2]) = (lo, hi),
        Tool::Stacks => set.chords[at].root = to,
        _ => return false,
    }
    if set != nova.notes.midi_tools.settings(tool) {
        nova.notes.midi_tools.settings.insert(tool, set);
        if nova.notes.midi_tools.auto {
            apply(nova, clips, tool);
        }
    }
    true
}
