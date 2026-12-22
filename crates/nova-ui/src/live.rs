//! Notes played from the interface: the computer keyboard (`docs/spec/07-mixer-routing.md`) and
//! the preview of the note editor. Also what the user wants of the MIDI ports.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use egui::Key;
use nova_core::arrangement::{TrackId, TrackKind};
use nova_core::midi::Message;
use nova_core::mixer::MidiTarget;
use nova_engine::live::{LiveEvent, Source};
use nova_io::midi::Wanted;

use crate::app::Nova;
use crate::strings as s;

/// White keys on the middle row from C3, black keys above, by place on the keyboard.
const KEYS: [(Key, u8); 18] = [
    (Key::A, 0),
    (Key::W, 1),
    (Key::S, 2),
    (Key::E, 3),
    (Key::D, 4),
    (Key::F, 5),
    (Key::T, 6),
    (Key::G, 7),
    (Key::Y, 8),
    (Key::H, 9),
    (Key::U, 10),
    (Key::J, 11),
    (Key::K, 12),
    (Key::O, 13),
    (Key::L, 14),
    (Key::P, 15),
    (Key::Semicolon, 16),
    (Key::Quote, 17),
];
const C3: i32 = 60;
const VELOCITY_STEP: i32 = 20;
/// Length of the preview of a note that is added.
const PREVIEW: f64 = 0.25;

#[derive(Debug)]
pub struct Live {
    /// The computer keyboard plays notes.
    pub keyboard: bool,
    /// Lowest key played.
    base: i32,
    velocity: i32,
    /// Keys held, and the note each one plays.
    down: HashMap<Key, u8>,
    /// Notes the editor plays, and when they end: with the mouse button when `None`.
    preview: Vec<(TrackId, u8)>,
    until: Option<f64>,
    /// Input ports turned on or off by the user.
    pub inputs: BTreeMap<String, bool>,
    saved: Option<(PathBuf, BTreeMap<String, bool>)>,
    /// What was asked of the ports, for this revision.
    wanted: Option<(u64, Wanted)>,
}

impl Default for Live {
    fn default() -> Self {
        Live {
            keyboard: false,
            base: C3,
            velocity: 100,
            down: HashMap::new(),
            preview: Vec::new(),
            until: None,
            inputs: BTreeMap::new(),
            saved: None,
            wanted: None,
        }
    }
}

impl Live {
    /// With the user's choices, kept from now on.
    pub fn from_disk() -> Live {
        let mut l = Live::default();
        if let Some(f) = crate::plugins::settings_file("midi.json") {
            let read = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice(&b).ok());
            l.inputs = read.unwrap_or_default();
            l.saved = Some((f, l.inputs.clone()));
        }
        l
    }
}

fn send(nova: &mut Nova, from: Source, message: Message) {
    nova.audio.play(LiveEvent { from, at: None, channel: 0, message });
}

pub fn toggle_keyboard(nova: &mut Nova) {
    nova.live.keyboard = !nova.live.keyboard;
    release_keys(nova);
}

fn release_keys(nova: &mut Nova) {
    for key in std::mem::take(&mut nova.live.down).into_values() {
        send(nova, Source::Computer, Message::Off { key, velocity: 64 });
    }
}

/// Takes the keys that play notes, before the shortcuts see them. Shift, Ctrl and Alt give the
/// letters back to the shortcuts.
pub fn keyboard(nova: &mut Nova, ctx: &egui::Context) {
    if !nova.live.keyboard {
        return;
    }
    let focused = ctx.input(|i| i.focused);
    if ctx.text_edit_focused() || !focused {
        release_keys(nova);
        return;
    }
    let mut played = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain_mut(|e| {
            let egui::Event::Key { key, physical_key, pressed, repeat, modifiers } = e else { return true };
            let key = physical_key.unwrap_or(*key);
            let ours = KEYS.iter().any(|k| k.0 == key) || matches!(key, Key::Z | Key::X | Key::C | Key::V);
            // The end of a note counts whatever is held with it.
            if ours && *pressed && *modifiers == egui::Modifiers::SHIFT {
                *modifiers = egui::Modifiers::NONE;
                return true;
            }
            if !ours || (*pressed && modifiers.any()) {
                return true;
            }
            if !*repeat {
                played.push((key, *pressed));
            }
            false
        });
    });
    for (key, pressed) in played {
        if !pressed {
            if let Some(key) = nova.live.down.remove(&key) {
                send(nova, Source::Computer, Message::Off { key, velocity: 64 });
            }
            continue;
        }
        let l = &mut nova.live;
        match key {
            Key::Z => l.base = (l.base - 12).max(0),
            Key::X => l.base = (l.base + 12).min(108),
            Key::C => l.velocity = (l.velocity - VELOCITY_STEP).max(1),
            // 1, 20, 40…
            Key::V => l.velocity = (l.velocity / VELOCITY_STEP * VELOCITY_STEP + VELOCITY_STEP).min(127),
            _ => {
                let Some(note) = KEYS.iter().find(|k| k.0 == key).map(|k| l.base + k.1 as i32) else { continue };
                let (note, velocity) = (note as u8, l.velocity as u8);
                if note < 128 && l.down.insert(key, note).is_none() {
                    send(nova, Source::Computer, Message::On { key: note, velocity });
                }
                continue;
            }
        }
        let l = &nova.live;
        nova.view.message = s::keyboard_range(l.base as u8, l.velocity as u8);
    }
}

/// Plays a note of the editor in place of the last one, when Preview is on: until the mouse
/// button is up, or shortly.
pub fn preview(nova: &mut Nova, track: TrackId, key: u8, velocity: u8, brief: Option<f64>) {
    if !nova.notes.preview || nova.live.preview == [(track, key)] {
        return;
    }
    end_preview(nova);
    send(nova, Source::Preview(track), Message::On { key, velocity });
    nova.live.preview = vec![(track, key)];
    nova.live.until = brief.map(|now| now + PREVIEW);
}

/// Plays a note until the mouse button is up, whatever the switch of the editor says.
pub fn audition(nova: &mut Nova, track: TrackId, key: u8, velocity: u8) {
    let on = std::mem::replace(&mut nova.notes.preview, true);
    preview(nova, track, key, velocity, None);
    nova.notes.preview = on;
}

fn end_preview(nova: &mut Nova) {
    for (track, key) in std::mem::take(&mut nova.live.preview) {
        send(nova, Source::Preview(track), Message::Off { key, velocity: 64 });
    }
}

/// Once per frame, after the editor.
pub fn update(nova: &mut Nova, ctx: &egui::Context) {
    if !nova.live.preview.is_empty() {
        let (now, down) = ctx.input(|i| (i.time, i.pointer.primary_down()));
        let over = match nova.live.until {
            Some(t) => now >= t,
            None => !down,
        };
        if over {
            end_preview(nova);
        } else {
            ctx.request_repaint();
        }
    }
    let l = &mut nova.live;
    let mut changed = false;
    if let Some((file, saved)) = l.saved.as_mut().filter(|(_, p)| *p != l.inputs) {
        *saved = l.inputs.clone();
        changed = true;
        if let Err(e) = crate::plugins::write_settings(file, saved) {
            nova.view.message = format!("{}: {e}", file.display());
        }
    }
    let revision = nova.history.revision();
    let (r, y) = (&nova.remote, &nova.sync);
    let same = l.wanted.as_ref().is_some_and(|(rev, w)| {
        *rev == revision
            && (&w.remote_in, &w.remote_out) == (&r.inputs, &r.outputs)
            && (&w.sync_in, &w.sync_out) == (&y.inputs, &y.outputs)
    });
    if changed || l.saved.is_none() || !same {
        let inputs = l.inputs.clone();
        let tracks = nova.project().tracks.iter().filter(|t| t.kind == TrackKind::Midi && t.instrument().is_none());
        let outputs = tracks.filter_map(|t| match &t.midi.output {
            MidiTarget::Port { name, .. } => Some(name.clone()),
            _ => None,
        });
        let wanted = Wanted {
            inputs,
            outputs: outputs.collect(),
            remote_in: nova.remote.inputs.clone(),
            remote_out: nova.remote.outputs.clone(),
            claimed: crate::remote::claimed(nova.project()),
            sync_in: nova.sync.inputs.clone(),
            sync_out: nova.sync.outputs.clone(),
        };
        nova.audio.want_midi(&wanted);
        nova.live.wanted = Some((revision, wanted));
    }
}
