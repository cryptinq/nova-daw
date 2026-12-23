//! Settings kept from one session to the next (`docs/spec/01-fenetre.md`, « Réglages »). Those
//! that belong to a song are in the document.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use nova_engine::auto_warp::Import;
use nova_io::tape::{Bits, Kind};
use serde::{Deserialize, Serialize};

use crate::app::{AudioChoice, Nova};
use crate::keymap::{Change, Keymap};
use crate::plugins::{settings_file, write_settings};
use crate::theme::Theme;
use crate::themes::Themes;

pub const MIN_SCALE: f32 = 0.75;
pub const MAX_SCALE: f32 = 2.0;
const SCALE_STEP: f32 = 0.05;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Look {
    #[default]
    Dark,
    Light,
    /// What the system uses.
    System,
    /// One of the user's, by its name.
    Custom(String),
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Dark, Look::Light, Look::System];

    pub fn theme(&self, ctx: &egui::Context, themes: &Themes) -> Theme {
        match self {
            Look::Dark => Theme::DARK,
            Look::Light => Theme::LIGHT,
            Look::System if ctx.system_theme() == Some(egui::Theme::Light) => Theme::LIGHT,
            Look::System => Theme::DARK,
            // Its file may be gone.
            Look::Custom(name) => themes.list.get(name).copied().unwrap_or(Theme::DARK),
        }
    }
}

/// How the window looks and takes the mouse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub look: Look,
    pub scale: f32,
    /// Panels, menus and switches move.
    pub animate: bool,
    /// Tab does with the mouse what Alt does, for window managers that keep Alt for themselves.
    pub tab_is_alt: bool,
}

impl Default for Display {
    fn default() -> Self {
        Display { look: Look::Dark, scale: 1.0, animate: true, tab_is_alt: false }
    }
}

impl Display {
    pub fn zoom(&mut self, steps: f32) {
        self.scale = (((self.scale / SCALE_STEP).round() + steps * 2.0) * SCALE_STEP).clamp(MIN_SCALE, MAX_SCALE);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub audio: AudioChoice,
    display: Display,
    driver_error: f32,
    edge_fades: bool,
    solo_in_place: bool,
    compensation: bool,
    exclusive_solo: bool,
    exclusive_arm: bool,
    chase_notes: bool,
    auto_reset: bool,
    pitch_lock: bool,
    note_preview: bool,
    start_with_record: bool,
    bits: Bits,
    record_as: Kind,
    import: Import,
    shortcuts: Vec<Change>,
    info: bool,
    takeover: nova_core::remote::Takeover,
    remote_inputs: BTreeSet<String>,
    remote_outputs: BTreeSet<String>,
    sync_inputs: BTreeSet<String>,
    sync_outputs: BTreeMap<String, nova_io::midi::SyncOut>,
    external_sync: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            audio: AudioChoice::default(),
            display: Display::default(),
            driver_error: 0.0,
            edge_fades: true,
            solo_in_place: false,
            compensation: true,
            exclusive_solo: true,
            exclusive_arm: true,
            chase_notes: true,
            auto_reset: true,
            pitch_lock: true,
            note_preview: false,
            start_with_record: true,
            bits: Bits::default(),
            record_as: Kind::default(),
            import: Import::default(),
            shortcuts: Vec::new(),
            info: false,
            takeover: Default::default(),
            remote_inputs: BTreeSet::new(),
            remote_outputs: BTreeSet::new(),
            sync_inputs: BTreeSet::new(),
            sync_outputs: BTreeMap::new(),
            external_sync: false,
        }
    }
}

/// The file of the settings, and what it holds.
#[derive(Debug, Default)]
pub struct Kept(Option<(PathBuf, Prefs)>);

impl Prefs {
    fn of(nova: &Nova) -> Prefs {
        let v = &nova.view;
        Prefs {
            audio: nova.audio.choice(),
            display: v.display.clone(),
            driver_error: v.driver_error,
            edge_fades: v.edge_fades,
            solo_in_place: v.solo_in_place,
            compensation: v.compensation,
            exclusive_solo: nova.mixer.exclusive_solo,
            exclusive_arm: nova.mixer.exclusive_arm,
            chase_notes: v.chase_notes,
            auto_reset: v.auto_reset,
            pitch_lock: nova.notes.pitch_lock,
            note_preview: nova.notes.preview,
            start_with_record: nova.recorder.starts_playback,
            bits: v.bits,
            record_as: v.record_as,
            import: v.import,
            shortcuts: nova.keymap.changes(),
            info: v.info,
            takeover: nova.remote.takeover,
            remote_inputs: nova.remote.inputs.clone(),
            remote_outputs: nova.remote.outputs.clone(),
            sync_inputs: nova.sync.inputs.clone(),
            sync_outputs: nova.sync.outputs.clone(),
            external_sync: nova.sync.on,
        }
    }

    /// The settings of this user. Those that cannot be read are the default ones.
    /// Whether panels, menus and switches move.
    pub fn animated(&self) -> bool {
        self.display.animate
    }

    pub fn from_disk() -> Prefs {
        settings_file("settings.json").map(|f| Prefs::read(&f)).unwrap_or_default()
    }

    pub fn read(file: &std::path::Path) -> Prefs {
        std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Uses these settings, and keeps those of `nova` from now on. The audio device is already
    /// open.
    pub fn install(self, nova: &mut Nova) {
        nova.kept = Kept(settings_file("settings.json").map(|f| (f, self.clone())));
        self.apply(nova);
    }

    /// The same, with a file of its own.
    pub fn install_in(self, nova: &mut Nova, file: PathBuf) {
        nova.kept = Kept(Some((file, self.clone())));
        self.apply(nova);
    }

    fn apply(self, nova: &mut Nova) {
        let v = &mut nova.view;
        let scale = if self.display.scale.is_finite() { self.display.scale } else { 1.0 };
        v.display = Display { scale: scale.clamp(MIN_SCALE, MAX_SCALE), ..self.display };
        v.driver_error = if self.driver_error.is_finite() { self.driver_error.clamp(-100.0, 100.0) } else { 0.0 };
        v.edge_fades = self.edge_fades;
        v.solo_in_place = self.solo_in_place;
        v.compensation = self.compensation;
        v.chase_notes = self.chase_notes;
        v.auto_reset = self.auto_reset;
        v.bits = self.bits;
        v.record_as = self.record_as;
        v.import = self.import;
        v.info = self.info;
        nova.remote.takeover = self.takeover;
        nova.remote.inputs = self.remote_inputs;
        nova.remote.outputs = self.remote_outputs;
        nova.sync.inputs = self.sync_inputs;
        nova.sync.outputs = self.sync_outputs;
        nova.sync.on = self.external_sync;
        nova.mixer.exclusive_solo = self.exclusive_solo;
        nova.mixer.exclusive_arm = self.exclusive_arm;
        nova.keymap = Keymap::with(&self.shortcuts);
        nova.notes.pitch_lock = self.pitch_lock;
        nova.notes.preview = self.note_preview;
        nova.recorder.starts_playback = self.start_with_record;
    }
}

/// Writes the settings when one changed. Once per frame; not while the mouse is still at it.
pub fn update(nova: &mut Nova, ctx: &egui::Context) {
    if nova.kept.0.is_none() || ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    let now = Prefs::of(nova);
    if let Some((file, last)) = &mut nova.kept.0
        && *last != now
    {
        if let Err(e) = write_settings(file, &now) {
            nova.view.message = crate::strings::settings_not_saved(&e.to_string());
        }
        *last = now;
    }
}

/// Puts the theme, the scale and the motion in the window.
pub fn dress(nova: &Nova, ctx: &egui::Context) {
    let d = &nova.view.display;
    crate::theme::dress(ctx, d.look.theme(ctx, &nova.themes), d.animate);
    // Not in the middle of a drag: the slider would move away from the pointer.
    if (ctx.zoom_factor() - d.scale).abs() > 1e-3 && !ctx.input(|i| i.pointer.any_down()) {
        ctx.set_zoom_factor(d.scale);
    }
    if d.tab_is_alt && ctx.input(|i| i.key_down(egui::Key::Tab)) {
        ctx.input_mut(|i| {
            i.modifiers.alt = true;
            i.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::Tab, .. }));
        });
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
}
