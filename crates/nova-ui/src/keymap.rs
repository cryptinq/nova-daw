//! The keymap: the only place where a keyboard shortcut exists (`docs/spec/12-raccourcis.md`).
//!
//! Letters are matched on the typed character (logical key); digits on the physical key, so
//! AZERTY keyboards get the same shortcuts as QWERTY ones (`docs/spec/01-fenetre.md`).

use egui::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    PlayStop,
    Continue,
    BackToStart,
    Metronome,
    Undo,
    Redo,
    Settings,
}

/// Where a binding applies. `Global` bindings work in every focus area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Global,
}

/// How the key is matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    Logical,
    Physical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub action: Action,
    pub context: Context,
    pub key: Key,
    /// `command` is Ctrl on Linux and Windows, Cmd on macOS.
    pub mods: Modifiers,
    pub by: Match,
}

const fn bind(action: Action, mods: Modifiers, key: Key) -> Binding {
    Binding { action, context: Context::Global, key, mods, by: Match::Logical }
}

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

/// The default table for this platform.
pub fn default_table() -> Vec<Binding> {
    let mut t = vec![
        bind(Action::PlayStop, NONE, Key::Space),
        bind(Action::Continue, SHIFT, Key::Space),
        bind(Action::Metronome, NONE, Key::O),
        bind(Action::Undo, CMD, Key::Z),
        bind(Action::Settings, CMD, Key::Comma),
        // On a Mac keyboard, Fn+Left sends Home.
        bind(Action::BackToStart, NONE, Key::Home),
    ];
    if cfg!(target_os = "macos") {
        t.push(bind(Action::Redo, CMD_SHIFT, Key::Z));
    } else {
        t.push(bind(Action::Redo, CMD, Key::Y));
    }
    t
}

/// Human-readable shortcut for tooltips and menus.
pub fn describe(b: &Binding) -> String {
    let mut s = String::new();
    let mac = cfg!(target_os = "macos");
    if b.mods.command {
        s.push_str(if mac { "Cmd+" } else { "Ctrl+" });
    }
    if b.mods.alt {
        s.push_str(if mac { "Option+" } else { "Alt+" });
    }
    if b.mods.shift {
        s.push_str("Shift+");
    }
    s.push_str(match b.key {
        Key::Space => "Space",
        Key::Comma => ",",
        k => k.name(),
    });
    s
}

#[derive(Debug, Clone)]
pub struct Keymap {
    pub table: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap { table: default_table() }
    }
}

impl Keymap {
    pub fn shortcut(&self, action: Action) -> Option<String> {
        self.table.iter().find(|b| b.action == action).map(describe)
    }

    /// Actions triggered this frame. Their key events are consumed, so a focused button does
    /// not also react to them. Nothing fires while a text field has the keyboard.
    pub fn triggered(&self, ctx: &egui::Context) -> Vec<Action> {
        if ctx.text_edit_focused() {
            return Vec::new();
        }
        ctx.input_mut(|i| {
            let mut out = Vec::new();
            let mut used = Vec::new();
            for (n, ev) in i.events.iter().enumerate() {
                let egui::Event::Key { key, physical_key, pressed: true, repeat: false, modifiers } = ev else {
                    continue;
                };
                // AltGr arrives as Ctrl+Alt on Windows: it types characters, it never triggers.
                if cfg!(windows) && modifiers.ctrl && modifiers.alt {
                    continue;
                }
                for b in &self.table {
                    let k = match b.by {
                        Match::Logical => Some(*key),
                        Match::Physical => *physical_key,
                    };
                    if k == Some(b.key) && modifiers.matches_exact(b.mods) {
                        used.push(n);
                        if !out.contains(&b.action) {
                            out.push(b.action);
                        }
                    }
                }
            }
            let mut n = 0;
            i.events.retain(|_| {
                n += 1;
                !used.contains(&(n - 1))
            });
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_one_default_binding() {
        let t = default_table();
        for a in [
            Action::PlayStop,
            Action::Continue,
            Action::BackToStart,
            Action::Metronome,
            Action::Undo,
            Action::Redo,
            Action::Settings,
        ] {
            assert_eq!(t.iter().filter(|b| b.action == a).count(), 1, "{a:?}");
        }
    }
}
