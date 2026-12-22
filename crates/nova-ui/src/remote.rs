//! MIDI and Key Map Modes (`docs/spec/12-raccourcis.md`): controls are given to a controller or
//! to a key, then follow it.

use std::collections::{BTreeSet, HashMap};

use egui::{Align, Key, Layout, Rect, Response, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo};
use nova_core::automation::{self as core, ParamId};
use nova_core::history::History;
use nova_core::midi::Message;
use nova_core::project::Project;
use nova_core::remote::{self, Button, By, Hand, How, Kind, Mapping, Signal, Takeover, To};

use crate::app::Nova;
use crate::keymap::Action;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, NumField};
use crate::{automation, params, strip};

/// Moves this far apart in time are undone apart.
const PAUSE: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Midi,
    Keys,
}

/// What was mapped last, while the controller is still touched.
#[derive(Debug, Clone)]
struct Learnt {
    by: By,
    at: f64,
    /// The last value, and how many times in a row.
    value: (u8, u32),
    held: bool,
}

#[derive(Debug, Default)]
pub struct RemoteUi {
    pub mode: Option<Mode>,
    /// The control that takes the next message.
    pub picked: Option<To>,
    pub takeover: Takeover,
    /// Ports used for controls.
    pub inputs: BTreeSet<String>,
    pub outputs: BTreeSet<String>,
    learnt: Option<Learnt>,
    hands: HashMap<(By, To), Hand>,
    /// The control being moved, and when it was last.
    moving: Option<(To, f64)>,
    /// What the controllers were told.
    told: HashMap<(By, To), u8>,
}

fn alive(p: &Project, to: To) -> bool {
    match to {
        To::Param(t, id) => p.track(t).is_some_and(|t| match id.device() {
            Some(d) => t.item(d).is_some(),
            None => true,
        }),
        To::Solo(t) | To::Arm(t) => p.track(t).is_some(),
        To::Button(_) => true,
    }
}

/// Mapped messages, for the ports.
pub fn claimed(p: &Project) -> Vec<(By, How)> {
    let midi = p.remote.iter().filter(|m| !matches!(m.by, By::Key(_)) && alive(p, m.to));
    midi.map(|m| (m.by.clone(), m.how)).collect()
}

fn kind(nova: &Nova, to: To) -> Kind {
    match to {
        To::Param(_, id) if id.is_switch() => Kind::Activator,
        To::Param(_, id) => automation::steps(nova, id).map_or(Kind::Continuous, Kind::Choice),
        To::Solo(_) | To::Arm(_) => Kind::Switch,
        To::Button(b) if button_on(nova, b).is_some() => Kind::Switch,
        To::Button(_) => Kind::Trigger,
    }
}

/// Whether a button is lit; `None` for those that do something once.
fn button_on(nova: &Nova, b: Button) -> Option<bool> {
    let p = nova.project();
    match b {
        Button::Record => Some(nova.status.recording),
        Button::Overdub => Some(p.overdub),
        Button::AutomationArm => Some(nova.automation.arm),
        Button::Metronome => Some(p.metronome.on),
        Button::Loop => Some(p.loop_on),
        Button::PunchIn => Some(p.punch_in),
        Button::PunchOut => Some(p.punch_out),
        Button::Follow => Some(nova.arrange.follow.on),
        Button::Play | Button::Stop | Button::ReEnable | Button::Capture | Button::Tap => None,
        Button::PreviousLocator | Button::SetLocator | Button::NextLocator => None,
    }
}

/// Where a control is, from 0 to 1.
fn value(nova: &Nova, shown: &Project, to: To) -> f64 {
    let on = |b: bool| f64::from(u8::from(b));
    match to {
        To::Param(_, ParamId::Tempo) => core::tempo_pos(shown, automation::tempo(nova)).clamp(0.0, 1.0),
        To::Param(t, id) => automation::base(nova, shown, t, id),
        To::Solo(t) => on(shown.track(t).is_some_and(|t| t.mixer.solo)),
        To::Arm(t) => on(shown.track(t).is_some_and(|t| t.mixer.arm)),
        To::Button(b) => on(button_on(nova, b).unwrap_or(false)),
    }
}

fn set(nova: &mut Nova, to: To, v: f64, now: f64) {
    let on = v >= 0.5;
    match to {
        To::Param(track, id) => {
            nova.automation.latch = true;
            automation::control(nova, s::UNDO_PARAMETER, |p| {
                if id == ParamId::Tempo {
                    if p.tempo.led.is_empty() && p.tempo.external.is_none() {
                        p.tempo.bpm = core::tempo_at(p, v);
                    }
                } else if let Some(t) = nova_core::edit::track_mut(p, track) {
                    core::set_value(t, id, Some(v));
                }
            });
            nova.automation.latch = false;
        }
        To::Solo(t) => strip::solo(nova, &[t], on, false),
        To::Arm(t) => strip::arm(nova, &[t], on, false),
        To::Button(b) => press(nova, b, on, now),
    }
}

fn press(nova: &mut Nova, b: Button, on: bool, now: f64) {
    let h: &mut History = &mut nova.history;
    match b {
        Button::Play => crate::record::play(nova, nova.view.insert, nova.status.recording),
        Button::Stop => {
            nova.audio.send(nova_engine::realtime::Command::Stop);
        }
        Button::Record => nova.act(Action::Record, 0.0),
        Button::Metronome => nova.act(Action::Metronome, 0.0),
        Button::Capture => nova.act(Action::CaptureMidi, 0.0),
        Button::Follow => nova.act(Action::Follow, 0.0),
        Button::Overdub => h.edit(s::UNDO_OVERDUB, |p| p.overdub = on),
        Button::Loop => h.edit(s::UNDO_LOOP, |p| p.loop_on = on),
        Button::PunchIn => h.edit(s::UNDO_PUNCH, |p| p.punch_in = on),
        Button::PunchOut => h.edit(s::UNDO_PUNCH, |p| p.punch_out = on),
        Button::AutomationArm => nova.automation.arm = on,
        Button::ReEnable => automation::re_enable(nova, None),
        Button::Tap => crate::control_bar::tap(nova, now),
        Button::PreviousLocator => crate::nav::to_locator(nova, false),
        Button::NextLocator => crate::nav::to_locator(nova, true),
        Button::SetLocator => crate::nav::set_locator(nova),
    }
}

/// One undo step for as long as a control is moved.
fn hold(nova: &mut Nova, to: To, now: f64) {
    let ours = nova.remote.moving.is_some_and(|m| m.0 == to) && nova.history.in_gesture();
    if !ours {
        if nova.remote.moving.take().is_some() {
            nova.history.end_gesture();
        }
        // The mouse may be holding another one.
        if nova.history.in_gesture() {
            return;
        }
        nova.history.begin_gesture(s::UNDO_PARAMETER);
    }
    nova.remote.moving = Some((to, now));
}

fn follow(nova: &mut Nova, m: &Mapping, now: f64, read: impl Fn(&mut Hand) -> Option<Signal>) {
    if !alive(nova.project(), m.to) {
        return;
    }
    let key = (m.by.clone(), m.to);
    let mut hand = nova.remote.hands.get(&key).copied().unwrap_or_default();
    if let Some(signal) = read(&mut hand) {
        let (kind, at) = (kind(nova, m.to), value(nova, &automation::shown(nova), m.to));
        let v = remote::apply(m, &mut hand, signal, at, kind, nova.remote.takeover);
        if let Some(v) = v {
            if matches!(m.to, To::Param(..)) {
                hold(nova, m.to, now);
            }
            set(nova, m.to, v, now);
        }
    }
    nova.remote.hands.insert(key, hand);
}

fn put(nova: &mut Nova, by: By, to: To) {
    let keys = matches!(by, By::Key(_));
    let new = Mapping::new(by, to, kind(nova, to) == Kind::Activator);
    nova.history.edit(s::UNDO_REMOTE, |p| {
        // A control follows one key and one controller at most.
        p.remote.retain(|m| m.to != to || matches!(m.by, By::Key(_)) != keys);
        p.remote.push(new);
    });
}

fn change(nova: &mut Nova, by: &By, f: impl Fn(&mut Mapping)) {
    nova.history.edit(s::UNDO_REMOTE, |p| p.remote.iter_mut().filter(|m| m.by == *by).for_each(&f));
}

fn learn(nova: &mut Nova, channel: u8, m: Message, now: f64) {
    let Some(by) = By::of(channel, m) else { return };
    if let Some(l) = &mut nova.remote.learnt {
        let last = l.by.clone();
        match (m, &last) {
            (Message::Off { .. }, By::Notes(..)) => l.held = false,
            // A second key while the first is held: all those between.
            (Message::On { key, .. }, By::Notes(c, lo, hi)) if l.held && *c == channel => {
                let wide = By::Notes(channel, (*lo).min(key), (*hi).max(key));
                l.by = wide.clone();
                return change(nova, &last, |m| m.by = wide.clone());
            }
            (Message::Control { controller, .. }, By::Control(c, n))
                if *c == channel && *n < 32 && controller == n + 32 && now - l.at < 0.1 =>
            {
                return change(nova, &last, |m| m.how = How::Absolute14);
            }
            (Message::Control { value, .. }, _) if last == by => {
                l.at = now;
                l.value = if l.value.0 == value { (value, l.value.1 + 1) } else { (value, 1) };
                if let (3, Some(how)) = (l.value.1, How::guess(value)) {
                    change(nova, &last, |m| m.how = how);
                }
                return;
            }
            _ => {}
        }
    }
    let Some(to) = nova.remote.picked else { return };
    if matches!(m, Message::Off { .. }) {
        return;
    }
    let value = if let Message::Control { value, .. } = m { (value, 1) } else { (0, 0) };
    nova.remote.learnt = Some(Learnt { by: by.clone(), at: now, value, held: matches!(m, Message::On { .. }) });
    put(nova, by, to);
}

/// Once per frame, before the shortcuts: a mapped key is for its control only.
pub fn update(nova: &mut Nova, ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    if let Some((_, at)) = nova.remote.moving
        && (now - at > PAUSE || ctx.input(|i| i.pointer.any_pressed()))
    {
        nova.remote.moving = None;
        nova.history.end_gesture();
    }
    for (channel, m) in nova.audio.remote() {
        if nova.remote.mode == Some(Mode::Midi) {
            learn(nova, channel, m, now);
        } else {
            let list = nova.project().remote.clone();
            for x in list.iter().filter(|x| x.by.takes(x.how, channel, m)) {
                follow(nova, x, now, |hand| hand.read(x, m));
            }
        }
    }
    keys(nova, ctx, now);
    tell(nova);
    // Messages wake the window by themselves; the end of a move does not.
    if nova.remote.moving.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(PAUSE));
    }
}

fn keys(nova: &mut Nova, ctx: &egui::Context, now: f64) {
    if ctx.text_edit_focused() || nova.view.palette.is_some() || nova.view.shortcuts.waiting.is_some() {
        return;
    }
    let (mode, picked) = (nova.remote.mode, nova.remote.picked);
    let list = nova.project().remote.clone();
    let mut pressed = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key { key, pressed: true, repeat, modifiers, .. } = e else { return true };
            if modifiers.any() {
                return true;
            }
            let erase = mode.is_some() && matches!(key, Key::Delete | Key::Backspace);
            let ours = match mode {
                Some(Mode::Keys) => true,
                _ if erase => picked.is_some(),
                _ => mode.is_none() && list.iter().any(|m| m.by == By::Key(key.name().to_owned())),
            };
            if ours && !repeat {
                pressed.push(*key);
            }
            !ours
        });
    });
    for key in pressed {
        let by = By::Key(key.name().to_owned());
        match (mode, key) {
            (None, _) => {
                for m in list.iter().filter(|m| m.by == by) {
                    follow(nova, m, now, |_| Some(Signal::Press(None)));
                }
            }
            (Some(_), Key::Delete | Key::Backspace) => {
                if let Some(to) = picked {
                    nova.history.edit(s::UNDO_REMOTE, |p| p.remote.retain(|m| m.to != to || !shown_in(m, mode)));
                }
            }
            (Some(_), Key::Escape) => leave(nova),
            (Some(_), _) => {
                if let Some(to) = picked {
                    put(nova, by, to);
                }
            }
        }
    }
}

fn shown_in(m: &Mapping, mode: Option<Mode>) -> bool {
    matches!(m.by, By::Key(_)) == (mode == Some(Mode::Keys))
}

/// Controllers with lights and motors follow.
fn tell(nova: &mut Nova) {
    if nova.remote.outputs.is_empty() || nova.project().remote.is_empty() {
        nova.remote.told.clear();
        return;
    }
    let shown = automation::shown(nova);
    for m in nova.project().remote.clone() {
        if !alive(&shown, m.to) || kind(nova, m.to) == Kind::Trigger {
            continue;
        }
        let v = value(nova, &shown, m.to);
        let place =
            if kind(nova, m.to) == Kind::Continuous && m.max != m.min { (v - m.min) / (m.max - m.min) } else { v };
        let byte = (place.clamp(0.0, 1.0) * 127.0).round() as u8;
        let message = match (&m.by, m.how) {
            (By::Control(_, n), How::Absolute | How::Absolute14) => Message::Control { controller: *n, value: byte },
            (By::Notes(_, lo, hi), _) if lo == hi && byte == 0 => Message::Off { key: *lo, velocity: 64 },
            (By::Notes(_, lo, hi), _) if lo == hi => Message::On { key: *lo, velocity: byte },
            (By::Bend(_), _) => Message::Bend((place.clamp(0.0, 1.0) * 16_383.0).round() as u16),
            _ => continue,
        };
        let (By::Control(channel, _) | By::Notes(channel, ..) | By::Bend(channel)) = m.by else { continue };
        if nova.remote.told.insert((m.by.clone(), m.to), byte) != Some(byte) {
            nova.audio.feedback(channel, message);
        }
    }
}

pub fn toggle(nova: &mut Nova, mode: Mode) {
    let on = nova.remote.mode != Some(mode);
    leave(nova);
    nova.remote.mode = on.then_some(mode);
}

fn leave(nova: &mut Nova) {
    (nova.remote.mode, nova.remote.picked, nova.remote.learnt) = (None, None, None);
}

/// Over a control, in a map mode: it is picked rather than moved.
pub fn spot(nova: &mut Nova, ui: &Ui, r: &Response, to: To) {
    let Some(mode) = nova.remote.mode else { return };
    let th = Theme::current(ui.ctx());
    let color = if mode == Mode::Midi { th.solo } else { th.rec };
    let picked = nova.remote.picked == Some(to);
    let resp = ui.interact(r.rect, egui::Id::unique(("remote", to, r.id)), Sense::click_and_drag());
    let mapped = nova.project().remote.iter().find(|m| m.to == to && shown_in(m, Some(mode)));
    let what = mapped.map(|m| s::mapped_by(&m.by));
    let name = s::map_parameter(&format!("{}, {}", title(nova, to), path(nova, to)));
    resp.widget_info(|| {
        let mut w = WidgetInfo::selected(Role::Button, true, picked, &name);
        w.current_text_value = what.clone();
        w
    });
    let p = ui.painter();
    let edge = if picked { th.text } else { color };
    p.rect(
        r.rect,
        theme::RADIUS,
        color.gamma_multiply(if picked { 0.6 } else { 0.3 }),
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    if let Some(text) = what {
        let small = |t: &str| p.layout_no_wrap(t.to_owned(), theme::body(theme::SIZE_SMALL), th.on_accent);
        let room = r.rect.width() - theme::GRID;
        let whole = small(&text);
        // On a narrow control, without the channel.
        let text = match text.split_once(' ') {
            Some((_, short)) if whole.size().x > room => small(short),
            _ => whole,
        };
        let at = Rect::from_center_size(r.rect.center(), text.size() + egui::vec2(theme::GRID, 0.0));
        let p = p.with_clip_rect(r.rect.intersect(p.clip_rect()));
        p.rect_filled(at, theme::RADIUS, color);
        p.galley(at.shrink2(egui::vec2(theme::GRID / 2.0, 0.0)).min, text, th.on_accent);
    }
    if resp.clicked() || resp.drag_started() {
        (nova.remote.picked, nova.remote.learnt) = (Some(to), None);
    }
}

/// Items of the context menu of a control.
pub fn menu_items(nova: &mut Nova, ui: &mut Ui, to: To) {
    for (mode, name) in [(Mode::Midi, s::EDIT_MIDI_MAP), (Mode::Keys, s::EDIT_KEY_MAP)] {
        if ui.button(name).clicked() {
            leave(nova);
            (nova.remote.mode, nova.remote.picked) = (Some(mode), Some(to));
            ui.close();
        }
    }
}

fn title(nova: &Nova, to: To) -> String {
    match to {
        To::Param(_, id) => automation::name(nova, nova.project(), id),
        To::Solo(_) => s::SOLO.to_owned(),
        To::Arm(_) => s::ARM.to_owned(),
        To::Button(b) => s::remote_button(b).to_owned(),
    }
}

/// Track, then device.
fn path(nova: &Nova, to: To) -> String {
    let p = nova.project();
    let track = |t| p.track(t).map_or_else(String::new, |t| t.name.clone());
    match to {
        To::Param(t, id) => {
            let device = id.device().and_then(|d| match params::item(p, d)? {
                nova_core::rack::Item::Device(d) => Some(params::device_name(d)),
                nova_core::rack::Item::Chain(c) => Some(c.name.clone()),
            });
            format!("{} | {}", track(t), device.unwrap_or_else(|| s::MIXER.to_owned()))
        }
        To::Solo(t) | To::Arm(t) => format!("{} | {}", track(t), s::MIXER),
        To::Button(_) => s::TRANSPORT.to_owned(),
    }
}

/// The value at one end of a mapping, as the control writes it.
fn end_text(nova: &Nova, m: &Mapping, v: f64) -> String {
    match m.to {
        To::Param(_, id) if !id.is_switch() => automation::text(nova, nova.project(), id, v),
        _ => format!("{:.0}", v * 127.0),
    }
}

/// The Mapping Browser, in the place of the browser.
pub fn panel(nova: &mut Nova, ui: &mut Ui) {
    let Some(mode) = nova.remote.mode else { return };
    let th = Theme::current(ui.ctx());
    let color = if mode == Mode::Midi { th.solo } else { th.rec };
    let rect = ui.max_rect();
    ui.painter().line_segment([rect.right_top(), rect.right_bottom()], Stroke::new(1.0, th.line));
    let inner = rect.shrink(2.0 * theme::GRID);
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        let (name, tip) = match mode {
            Mode::Midi => (s::MIDI_MAPPINGS, s::MIDI_MAP_TIP),
            Mode::Keys => (s::KEY_MAPPINGS, s::KEY_MAP_TIP),
        };
        ui.label(RichText::new(name).font(theme::body(theme::SIZE_LARGE)).color(color));
        ui.add(egui::Label::new(RichText::new(tip).color(th.text2)).wrap());
        if mode == Mode::Midi && nova.remote.inputs.is_empty() {
            ui.add(egui::Label::new(RichText::new(s::NO_REMOTE_PORT).color(th.accent)).wrap());
        }
        ui.add_space(2.0 * theme::GRID);
        let p = nova.project().clone();
        ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            let all = p.remote.iter().enumerate().filter(|(_, m)| shown_in(m, Some(mode)) && alive(&p, m.to));
            for (k, m) in all {
                row(nova, ui, k, m);
            }
        });
    });
}

fn row(nova: &mut Nova, ui: &mut Ui, k: usize, m: &Mapping) {
    let th = Theme::current(ui.ctx());
    let name = title(nova, m.to);
    let whole = format!("{name}, {}", path(nova, m.to));
    let fill = if nova.remote.picked == Some(m.to) { th.raised } else { th.lane };
    let edit = |nova: &mut Nova, f: &dyn Fn(&mut Mapping)| {
        nova.history.edit(s::UNDO_REMOTE, |p| {
            if let Some(m) = p.remote.get_mut(k) {
                f(m);
            }
        });
    };
    egui::Frame::NONE.fill(fill).corner_radius(theme::RADIUS).inner_margin(theme::GRID).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(s::mapped_by(&m.by)).font(theme::mono(theme::SIZE_SMALL)).color(th.accent));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                use egui_phosphor::regular as icon;
                if widgets::icon_button(ui, icon::X, &s::of(s::UNMAP, &whole), None, s::UNMAP).clicked() {
                    nova.history.edit(s::UNDO_REMOTE, |p| drop(p.remote.remove(k)));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let r =
                        ui.add(egui::Label::new(RichText::new(&name).color(th.text)).truncate().sense(Sense::click()));
                    if r.clicked() {
                        (nova.remote.picked, nova.remote.learnt) = (Some(m.to), None);
                    }
                });
            });
        });
        ui.add(egui::Label::new(RichText::new(path(nova, m.to)).color(th.text3)).truncate());
        let ends = kind(nova, m.to) == Kind::Activator || matches!(m.to, To::Param(..));
        if matches!(m.by, By::Key(_)) && kind(nova, m.to) != Kind::Continuous {
            return;
        }
        ui.horizontal(|ui| {
            if ends {
                for (label, v, high) in [(s::MAP_MIN, m.min, false), (s::MAP_MAX, m.max, true)] {
                    let field = NumField::new(&s::of(label, &whole), v * 100.0, 0.0, 100.0)
                        .default_value(if high { 100.0 } else { 0.0 })
                        .chars(9)
                        .text(end_text(nova, m, v))
                        .show(ui);
                    if field.began {
                        nova.history.begin_gesture(s::UNDO_REMOTE);
                    }
                    if let Some(v) = field.value {
                        edit(nova, &|m| *(if high { &mut m.max } else { &mut m.min }) = v / 100.0);
                    }
                    if field.ended {
                        nova.history.end_gesture();
                    }
                    field.response.on_hover_text(s::MAP_END_TIP).context_menu(|ui| {
                        if ui.button(s::INVERT_RANGE).clicked() {
                            edit(nova, &|m| std::mem::swap(&mut m.min, &mut m.max));
                            ui.close();
                        }
                    });
                }
            }
            if matches!(m.by, By::Control(..)) {
                let width = 24.0 * theme::GRID;
                widgets::menu_button(ui, s::how(m.how), &s::of(s::MAP_MODE, &whole), width, |ui| {
                    for h in How::ALL {
                        if ui.radio(h == m.how, s::how(h)).clicked() {
                            edit(nova, &|m| m.how = h);
                            ui.close();
                        }
                    }
                });
            }
        });
    });
    ui.add_space(theme::GRID);
}
