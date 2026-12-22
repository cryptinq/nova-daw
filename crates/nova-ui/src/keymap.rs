//! The keymap: the only place where a keyboard shortcut exists (`docs/spec/12-raccourcis.md`).
//!
//! Letters are matched on the typed character (logical key); digits on the physical key, so
//! AZERTY keyboards get the same shortcuts as QWERTY ones (`docs/spec/01-fenetre.md`).

use egui::{Key, Modifiers};
use nova_core::project::Quantization;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Action {
    CommandPalette,
    /// The Clip View takes the place of the arrangement.
    FullClipView,
    InfoView,
    MidiMap,
    KeyMap,
    PlayStop,
    Continue,
    BackToStart,
    Metronome,
    Undo,
    Redo,
    Settings,
    FullScreen,
    /// The whole interface, larger or smaller.
    ScaleUp,
    ScaleDown,
    // Arrangement.
    Split,
    Consolidate,
    Freeze,
    BounceInPlace,
    BounceToNew,
    PasteBounced,
    Duplicate,
    Reverse,
    Deactivate,
    Crop,
    Fade,
    Delete,
    Copy,
    Cut,
    Paste,
    SelectAll,
    CutTime,
    CopyTime,
    PasteTime,
    DuplicateTime,
    DeleteTime,
    InsertSilence,
    LoopSelection,
    NewAudioTrack,
    NewMidiTrack,
    NewMidiClip,
    NewReturn,
    GroupTracks,
    UngroupTracks,
    Solo,
    Arm,
    ToggleBrowser,
    GroovePool,
    /// Gives it the keyboard.
    FocusBrowser,
    SearchBrowser,
    BrowserBack,
    BrowserForward,
    /// Puts in the song what is picked.
    BrowserLoad,
    BrowserListen,
    BrowserEscape,
    /// Collections, from 1; 0 takes out of all of them.
    ItemColor(u8),
    /// The browser looks for another device in place of this one.
    HotSwap,
    ToggleDeviceView,
    /// From the Clip View to the Device View and back.
    SwapDetail,
    /// The Drum Rack, or its last pad.
    TogglePad,
    /// Other pads.
    PadsUp,
    PadsDown,
    PadRowUp,
    PadRowDown,
    PluginWindows,
    /// The computer keyboard plays notes.
    ComputerKeyboard,
    Record,
    /// Records without starting playback, or the opposite.
    RecordOther,
    CaptureMidi,
    ToggleMixer,
    MixerIo,
    MixerSends,
    MixerReturns,
    Rename,
    ZoomToSelection,
    ZoomBack,
    FitHeight,
    FitWidth,
    Unfold,
    UnfoldAll,
    TrackTaller,
    TrackShorter,
    GridNarrower,
    GridWider,
    GridTriplet,
    GridSnap,
    GridFixed,
    Left,
    Right,
    ExtendLeft,
    ExtendRight,
    Up,
    Down,
    ExtendUp,
    ExtendDown,
    NextEdge,
    PrevEdge,
    ToggleClipView,
    AutomationMode,
    ClearEnvelope,
    /// Held in Automation Mode: the fades of the clips can be edited.
    ShowFades,
    // Notes.
    DrawMode,
    FoldNotes,
    FoldScale,
    HighlightScale,
    FocusMode,
    Quantize,
    QuantizeSettings,
    InsertTransient,
    DeleteTransient,
    // Take lanes.
    ShowTakeLanes,
    InsertTakeLane,
    AuditionTake,
    CopyToMain,
    /// Held: the mouse draws a line that cuts notes.
    CutNotes,
    FitNotes,
    ApplyTool,
    InvertSelection,
    Deselect,
    /// From the selected time to its notes and back.
    SwapSelection,
    /// Off the grid.
    NudgeLeft,
    NudgeRight,
    LengthenFree,
    ShortenFree,
    NoteAbove,
    NoteBelow,
    OctaveUp,
    OctaveDown,
    /// Of the loop brace; without it, the previous take.
    DoubleLength,
    /// Of the loop brace; without it, the next take.
    HalveLength,
    ZoomIn,
    ZoomOut,
    Follow,
    GlobalQuantization(Quantization),
    // Files.
    New,
    Open,
    Save,
    SaveAs,
    Export,
    SaveCopy,
    CollectAll,
    SaveDefault,
    SaveTemplate,
}

/// Where a binding applies. `Global` bindings work in every focus area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Context {
    Global,
    /// The Arrangement View has the keyboard focus.
    Arrangement,
    /// The Clip View has it.
    Clip,
    /// The Device View has it.
    Device,
    /// The browser has it.
    Browser,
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

const fn arr(action: Action, mods: Modifiers, key: Key) -> Binding {
    Binding { action, context: Context::Arrangement, key, mods, by: Match::Logical }
}

/// Digits are read on the physical key (AZERTY keyboards).
const fn arr_digit(action: Action, mods: Modifiers, key: Key) -> Binding {
    Binding { action, context: Context::Arrangement, key, mods, by: Match::Physical }
}

const fn clip(action: Action, mods: Modifiers, key: Key) -> Binding {
    Binding { action, context: Context::Clip, key, mods, by: Match::Logical }
}

const fn clip_digit(action: Action, mods: Modifiers, key: Key) -> Binding {
    Binding { by: Match::Physical, ..clip(action, mods, key) }
}

/// `Alt`, or `Cmd` on macOS.
const PAD_ROW: Modifiers = if cfg!(target_os = "macos") { CMD } else { Modifiers::ALT };

const fn dev(action: Action, mods: Modifiers, key: Key) -> Binding {
    Binding { action, context: Context::Device, key, mods, by: Match::Logical }
}

const fn brw(action: Action, mods: Modifiers, key: Key) -> Binding {
    Binding { action, context: Context::Browser, key, mods, by: Match::Logical }
}

const fn quantize(key: Key, q: Quantization) -> Binding {
    Binding { by: Match::Physical, ..bind(Action::GlobalQuantization(q), Modifiers::COMMAND, key) }
}

const ALT: Modifiers = Modifiers::ALT;
const ALT_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::ALT };
const CMD_ALT: Modifiers = Modifiers { alt: true, ..Modifiers::COMMAND };

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD_ALT_SHIFT: Modifiers = Modifiers { alt: true, shift: true, ..Modifiers::COMMAND };
const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

/// Goes to the next note.
fn neighbours(t: &mut Vec<Binding>, mods: Modifiers) {
    t.extend([
        clip(Action::NextEdge, mods, Key::ArrowRight),
        clip(Action::PrevEdge, mods, Key::ArrowLeft),
        clip(Action::NoteAbove, mods, Key::ArrowUp),
        clip(Action::NoteBelow, mods, Key::ArrowDown),
    ]);
}

/// Moves notes and their ends without the grid.
fn off_grid(t: &mut Vec<Binding>, mods: Modifiers, with_shift: Modifiers) {
    t.extend([
        clip(Action::NudgeRight, mods, Key::ArrowRight),
        clip(Action::NudgeLeft, mods, Key::ArrowLeft),
        clip(Action::LengthenFree, with_shift, Key::ArrowRight),
        clip(Action::ShortenFree, with_shift, Key::ArrowLeft),
    ]);
}

/// The default table for this platform.
pub fn default_table() -> Vec<Binding> {
    let mut t = vec![
        bind(Action::PlayStop, NONE, Key::Space),
        bind(Action::Continue, SHIFT, Key::Space),
        bind(Action::Metronome, NONE, Key::O),
        bind(Action::ComputerKeyboard, NONE, Key::M),
        bind(Action::AutomationMode, NONE, Key::A),
        bind(Action::Record, NONE, Key::F9),
        bind(Action::RecordOther, SHIFT, Key::F9),
        bind(Action::CaptureMidi, CMD_SHIFT, Key::C),
        bind(Action::Undo, CMD, Key::Z),
        bind(Action::Settings, CMD, Key::Comma),
        bind(Action::CommandPalette, CMD_SHIFT, Key::P),
        bind(Action::FullClipView, CMD_ALT, Key::E),
        bind(Action::MidiMap, CMD, Key::M),
        bind(Action::KeyMap, CMD, Key::K),
        bind(Action::InfoView, SHIFT, Key::Questionmark),
        bind(Action::ScaleUp, CMD, Key::Plus),
        bind(Action::ScaleUp, CMD, Key::Equals),
        bind(Action::ScaleUp, CMD_SHIFT, Key::Plus),
        bind(Action::ScaleDown, CMD, Key::Minus),
        // On a Mac keyboard, Fn+Left sends Home.
        bind(Action::BackToStart, NONE, Key::Home),
    ];
    if cfg!(target_os = "macos") {
        t.push(bind(Action::Redo, CMD_SHIFT, Key::Z));
        t.push(bind(Action::FullScreen, Modifiers { ctrl: true, ..CMD }, Key::F));
        // Clip edges and neighbouring notes: Option+arrows on a Mac.
        neighbours(&mut t, ALT);
        off_grid(&mut t, CMD, CMD_SHIFT);
        t.push(arr(Action::NextEdge, ALT, Key::ArrowRight));
        t.push(arr(Action::PrevEdge, ALT, Key::ArrowLeft));
    } else {
        t.push(bind(Action::Redo, CMD, Key::Y));
        neighbours(&mut t, CMD);
        off_grid(&mut t, ALT, ALT_SHIFT);
        t.push(bind(Action::FullScreen, NONE, Key::F11));
        t.push(arr(Action::NextEdge, CMD, Key::ArrowRight));
        t.push(arr(Action::PrevEdge, CMD, Key::ArrowLeft));
    }
    t.extend([
        bind(Action::New, CMD, Key::N),
        bind(Action::Open, CMD, Key::O),
        bind(Action::Save, CMD, Key::S),
        bind(Action::SaveAs, CMD_SHIFT, Key::S),
        bind(Action::Export, CMD_SHIFT, Key::R),
        Binding { by: Match::Physical, ..bind(Action::ToggleClipView, CMD_ALT, Key::Num3) },
        Binding { by: Match::Physical, ..bind(Action::ToggleDeviceView, CMD_ALT, Key::Num4) },
        bind(Action::ToggleBrowser, CMD_ALT, Key::B),
        bind(Action::GroovePool, CMD_ALT, Key::Num6),
        Binding { by: Match::Physical, ..bind(Action::FocusBrowser, ALT, Key::Num5) },
        bind(Action::SearchBrowser, CMD, Key::F),
        bind(Action::BrowserBack, CMD, Key::OpenBracket),
        bind(Action::BrowserForward, CMD, Key::CloseBracket),
        brw(Action::BrowserLoad, NONE, Key::Enter),
        brw(Action::BrowserListen, SHIFT, Key::Enter),
        brw(Action::BrowserEscape, NONE, Key::Escape),
        brw(Action::HotSwap, NONE, Key::Q),
        brw(Action::SelectAll, CMD, Key::A),
        brw(Action::Up, NONE, Key::ArrowUp),
        brw(Action::Down, NONE, Key::ArrowDown),
        brw(Action::ExtendUp, SHIFT, Key::ArrowUp),
        brw(Action::ExtendDown, SHIFT, Key::ArrowDown),
        brw(Action::Left, NONE, Key::ArrowLeft),
        brw(Action::Right, NONE, Key::ArrowRight),
        dev(Action::HotSwap, NONE, Key::Q),
        bind(Action::SwapDetail, SHIFT, Key::Tab),
        bind(Action::PluginWindows, CMD_ALT, Key::P),
        dev(Action::Delete, NONE, Key::Delete),
        dev(Action::Delete, NONE, Key::Backspace),
        dev(Action::Copy, CMD, Key::C),
        dev(Action::Cut, CMD, Key::X),
        dev(Action::Paste, CMD, Key::V),
        dev(Action::Duplicate, CMD, Key::D),
        dev(Action::SelectAll, CMD, Key::A),
        dev(Action::GroupTracks, CMD, Key::G),
        dev(Action::UngroupTracks, CMD_SHIFT, Key::G),
        dev(Action::Rename, CMD, Key::R),
        dev(Action::TogglePad, NONE, Key::D),
        dev(Action::PadsUp, NONE, Key::ArrowUp),
        dev(Action::PadsDown, NONE, Key::ArrowDown),
        dev(Action::PadRowUp, PAD_ROW, Key::ArrowUp),
        dev(Action::PadRowDown, PAD_ROW, Key::ArrowDown),
        bind(Action::Follow, Modifiers { alt: true, ..SHIFT }, Key::F),
        arr(Action::DoubleLength, CMD, Key::ArrowUp),
        arr(Action::HalveLength, CMD, Key::ArrowDown),
        arr(Action::ZoomIn, NONE, Key::Plus),
        arr(Action::ZoomIn, NONE, Key::Equals),
        arr(Action::ZoomOut, NONE, Key::Minus),
        quantize(Key::Num6, Quantization::Note { n: 16, triplet: false }),
        quantize(Key::Num7, Quantization::Note { n: 8, triplet: false }),
        quantize(Key::Num8, Quantization::Note { n: 4, triplet: false }),
        quantize(Key::Num9, Quantization::Bars(1)),
        quantize(Key::Num0, Quantization::None),
        clip(Action::Crop, CMD_SHIFT, Key::J),
        clip(Action::Reverse, NONE, Key::R),
        clip(Action::ZoomToSelection, NONE, Key::Z),
        clip(Action::ZoomBack, NONE, Key::X),
        Binding { by: Match::Physical, ..clip(Action::Deactivate, NONE, Key::Num0) },
        clip(Action::DrawMode, NONE, Key::B),
        clip(Action::FoldNotes, NONE, Key::F),
        clip(Action::FoldScale, NONE, Key::G),
        clip(Action::HighlightScale, NONE, Key::K),
        clip(Action::FocusMode, NONE, Key::N),
        clip(Action::Quantize, CMD, Key::U),
        clip(Action::QuantizeSettings, CMD_SHIFT, Key::U),
        clip(Action::CutNotes, NONE, Key::E),
        clip(Action::Split, CMD, Key::E),
        clip(Action::Consolidate, CMD, Key::J),
        clip(Action::FitNotes, CMD_ALT, Key::J),
        clip(Action::ApplyTool, CMD, Key::Enter),
        clip(Action::SelectAll, CMD, Key::A),
        clip(Action::InvertSelection, CMD_SHIFT, Key::A),
        clip(Action::Deselect, NONE, Key::Escape),
        clip(Action::SwapSelection, NONE, Key::Enter),
        clip(Action::GroupTracks, CMD, Key::G),
        clip(Action::UngroupTracks, CMD_SHIFT, Key::G),
        clip(Action::Copy, CMD, Key::C),
        clip(Action::Cut, CMD, Key::X),
        clip(Action::Paste, CMD, Key::V),
        clip(Action::Duplicate, CMD, Key::D),
        clip(Action::Delete, NONE, Key::Delete),
        clip(Action::Delete, NONE, Key::Backspace),
        clip(Action::ClearEnvelope, CMD, Key::Backspace),
        clip(Action::CutTime, CMD_SHIFT, Key::X),
        clip(Action::PasteTime, CMD_SHIFT, Key::V),
        clip(Action::DuplicateTime, CMD_SHIFT, Key::D),
        clip(Action::DeleteTime, CMD_SHIFT, Key::Delete),
        clip(Action::InsertSilence, CMD, Key::I),
        clip(Action::InsertTransient, CMD_SHIFT, Key::I),
        clip(Action::DeleteTransient, CMD_SHIFT, Key::Backspace),
        clip(Action::LoopSelection, CMD, Key::L),
        clip(Action::ZoomIn, NONE, Key::Plus),
        clip(Action::ZoomIn, NONE, Key::Equals),
        clip(Action::ZoomOut, NONE, Key::Minus),
        clip(Action::OctaveUp, NONE, Key::PageUp),
        clip(Action::OctaveDown, NONE, Key::PageDown),
        clip_digit(Action::GridNarrower, CMD, Key::Num1),
        clip_digit(Action::GridWider, CMD, Key::Num2),
        clip_digit(Action::GridTriplet, CMD, Key::Num3),
        clip_digit(Action::GridSnap, CMD, Key::Num4),
        clip_digit(Action::GridFixed, CMD, Key::Num5),
        clip(Action::Left, NONE, Key::ArrowLeft),
        clip(Action::Right, NONE, Key::ArrowRight),
        clip(Action::ExtendLeft, SHIFT, Key::ArrowLeft),
        clip(Action::ExtendRight, SHIFT, Key::ArrowRight),
        clip(Action::Up, NONE, Key::ArrowUp),
        clip(Action::Down, NONE, Key::ArrowDown),
        clip(Action::ExtendUp, SHIFT, Key::ArrowUp),
        clip(Action::ExtendDown, SHIFT, Key::ArrowDown),
        arr(Action::DrawMode, NONE, Key::B),
        arr(Action::ShowTakeLanes, CMD_ALT, Key::U),
        arr(Action::InsertTakeLane, ALT_SHIFT, Key::T),
        arr(Action::AuditionTake, NONE, Key::T),
        arr(Action::CopyToMain, NONE, Key::Enter),
        arr(Action::ShowFades, NONE, Key::F),
        arr(Action::ClearEnvelope, CMD, Key::Backspace),
        arr(Action::Split, CMD, Key::E),
        arr(Action::Consolidate, CMD, Key::J),
        arr(Action::Freeze, CMD_ALT_SHIFT, Key::F),
        arr(Action::BounceToNew, CMD, Key::B),
        arr(Action::PasteBounced, CMD_ALT, Key::V),
        arr(Action::Duplicate, CMD, Key::D),
        arr(Action::Reverse, NONE, Key::R),
        arr_digit(Action::Deactivate, NONE, Key::Num0),
        arr(Action::Fade, CMD_ALT, Key::F),
        arr(Action::Delete, NONE, Key::Delete),
        arr(Action::Delete, NONE, Key::Backspace),
        arr(Action::Copy, CMD, Key::C),
        arr(Action::Cut, CMD, Key::X),
        arr(Action::Paste, CMD, Key::V),
        arr(Action::SelectAll, CMD, Key::A),
        arr(Action::CutTime, CMD_SHIFT, Key::X),
        arr(Action::PasteTime, CMD_SHIFT, Key::V),
        arr(Action::DuplicateTime, CMD_SHIFT, Key::D),
        arr(Action::DeleteTime, CMD_SHIFT, Key::Delete),
        arr(Action::InsertSilence, CMD, Key::I),
        arr(Action::LoopSelection, CMD, Key::L),
        bind(Action::NewAudioTrack, CMD, Key::T),
        bind(Action::NewMidiTrack, CMD_SHIFT, Key::T),
        bind(Action::NewMidiClip, CMD_SHIFT, Key::M),
        bind(Action::NewReturn, CMD_ALT, Key::T),
        arr(Action::GroupTracks, CMD, Key::G),
        arr(Action::UngroupTracks, CMD_SHIFT, Key::G),
        arr(Action::Solo, NONE, Key::S),
        arr(Action::Arm, NONE, Key::C),
        bind(Action::ToggleMixer, CMD_ALT, Key::M),
        bind(Action::MixerIo, CMD_ALT, Key::I),
        bind(Action::MixerSends, CMD_ALT, Key::S),
        bind(Action::MixerReturns, CMD_ALT, Key::R),
        arr(Action::Rename, CMD, Key::R),
        arr(Action::ZoomToSelection, NONE, Key::Z),
        arr(Action::ZoomBack, NONE, Key::X),
        arr(Action::FitHeight, NONE, Key::H),
        arr(Action::FitWidth, NONE, Key::W),
        arr(Action::Unfold, NONE, Key::U),
        arr(Action::UnfoldAll, ALT, Key::U),
        arr(Action::TrackTaller, ALT, Key::Plus),
        arr(Action::TrackTaller, ALT, Key::Equals),
        arr(Action::TrackShorter, ALT, Key::Minus),
        arr_digit(Action::GridNarrower, CMD, Key::Num1),
        arr_digit(Action::GridWider, CMD, Key::Num2),
        arr_digit(Action::GridTriplet, CMD, Key::Num3),
        arr_digit(Action::GridSnap, CMD, Key::Num4),
        arr_digit(Action::GridFixed, CMD, Key::Num5),
        arr(Action::Left, NONE, Key::ArrowLeft),
        arr(Action::Right, NONE, Key::ArrowRight),
        arr(Action::ExtendLeft, SHIFT, Key::ArrowLeft),
        arr(Action::ExtendRight, SHIFT, Key::ArrowRight),
        arr(Action::Up, NONE, Key::ArrowUp),
        arr(Action::Down, NONE, Key::ArrowDown),
        arr(Action::ExtendUp, SHIFT, Key::ArrowUp),
        arr(Action::ExtendDown, SHIFT, Key::ArrowDown),
    ]);
    let digits = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7];
    let color = |(k, key)| Binding { by: Match::Physical, ..brw(Action::ItemColor(k), NONE, key) };
    t.extend((0u8..).zip(digits).map(color));
    t
}

/// Human-readable shortcut for tooltips and menus.
pub fn describe(b: &Binding) -> String {
    let mut s = String::new();
    let mac = cfg!(target_os = "macos");
    if mac && b.mods.ctrl {
        s.push_str("Ctrl+");
    }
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
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::Plus | Key::Equals => "+",
        Key::Minus => "-",
        Key::Questionmark => "?",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        k => k.name(),
    });
    s
}

/// Actions that have no shortcut until the user gives them one.
const UNBOUND: [Action; 5] =
    [Action::SaveCopy, Action::CollectAll, Action::SaveDefault, Action::SaveTemplate, Action::BounceInPlace];

#[derive(Debug, Clone)]
pub struct Keymap {
    pub table: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap { table: default_table() }
    }
}

/// An action in one place.
pub type Entry = (Action, Context);

/// The shortcuts that the user gave to an action, in the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    action: Action,
    context: Context,
    keys: Vec<Keys>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Keys {
    key: String,
    #[serde(default)]
    command: bool,
    #[serde(default)]
    alt: bool,
    #[serde(default)]
    shift: bool,
    /// The Ctrl key of a Mac.
    #[serde(default)]
    ctrl: bool,
}

/// Every action, where it applies.
pub fn entries() -> Vec<Entry> {
    let place = |a: Action| if a == Action::BounceInPlace { Context::Arrangement } else { Context::Global };
    let mut out: Vec<Entry> = Vec::new();
    for e in default_table().iter().map(|b| (b.action, b.context)).chain(UNBOUND.map(|a| (a, place(a)))) {
        if !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

fn binding((action, context): Entry, key: Key, mods: Modifiers) -> Binding {
    let digits = Key::Num0..=Key::Num9;
    let by = if digits.contains(&key) { Match::Physical } else { Match::Logical };
    let ctrl = cfg!(target_os = "macos") && mods.ctrl;
    Binding { action, context, key, mods: Modifiers { ctrl, mac_cmd: false, ..mods }, by }
}

impl Keymap {
    pub fn keys(&self, e: Entry) -> impl Iterator<Item = &Binding> {
        self.table.iter().filter(move |b| (b.action, b.context) == e)
    }

    /// Takes out what the keys of `new` did where it applies.
    fn put(&mut self, new: Binding) -> Vec<Entry> {
        let mut gone = Vec::new();
        self.table.retain(|b| {
            let near = b.context == new.context || b.context == Context::Global || new.context == Context::Global;
            let clash = near && b.key == new.key && b.mods == new.mods;
            if clash && (b.action, b.context) != (new.action, new.context) {
                gone.push((b.action, b.context));
            }
            !clash
        });
        self.table.push(new);
        gone
    }

    /// Gives `e` one shortcut, or none. Returns the actions that lost it.
    pub fn set(&mut self, e: Entry, keys: Option<(Key, Modifiers)>) -> Vec<Entry> {
        self.table.retain(|b| (b.action, b.context) != e);
        keys.map_or(Vec::new(), |(k, m)| self.put(binding(e, k, m)))
    }

    /// Gives `e` the shortcuts it had at first.
    pub fn reset(&mut self, e: Entry) -> Vec<Entry> {
        self.table.retain(|b| (b.action, b.context) != e);
        let first: Vec<Binding> = default_table().into_iter().filter(|b| (b.action, b.context) == e).collect();
        first.into_iter().flat_map(|b| self.put(b)).collect()
    }

    fn same(a: &[Binding], b: &[Binding]) -> bool {
        a.len() == b.len() && a.iter().all(|x| b.contains(x))
    }

    pub fn is_changed(&self, e: Entry) -> bool {
        let now: Vec<Binding> = self.keys(e).copied().collect();
        let first: Vec<Binding> = default_table().into_iter().filter(|b| (b.action, b.context) == e).collect();
        !Self::same(&now, &first)
    }

    /// What differs from the shortcuts of Nova.
    pub fn changes(&self) -> Vec<Change> {
        if Self::same(&self.table, &default_table()) {
            return Vec::new();
        }
        let write = |b: &Binding| Keys {
            key: b.key.name().to_owned(),
            command: b.mods.command,
            alt: b.mods.alt,
            shift: b.mods.shift,
            ctrl: b.mods.ctrl,
        };
        let changed = entries().into_iter().filter(|e| self.is_changed(*e));
        changed.map(|e| Change { action: e.0, context: e.1, keys: self.keys(e).map(write).collect() }).collect()
    }

    pub fn with(changes: &[Change]) -> Keymap {
        let mut k = Keymap::default();
        for c in changes {
            k.table.retain(|b| (b.action, b.context) != (c.action, c.context));
        }
        for c in changes {
            for keys in &c.keys {
                let Some(key) = Key::from_name(&keys.key) else { continue };
                let Keys { command, alt, shift, ctrl, .. } = *keys;
                let mods = Modifiers { alt, ctrl, shift, mac_cmd: false, command };
                k.put(binding((c.action, c.context), key, mods));
            }
        }
        k
    }
}

/// The next shortcut pressed, for the settings. It does nothing else.
pub fn pressed(ctx: &egui::Context) -> Option<(Key, Modifiers)> {
    ctx.input_mut(|i| {
        let mut found = None;
        i.events.retain(|e| {
            let egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } = e else { return true };
            // Digits by their place, as they are read.
            let digit = physical_key.filter(|k| (Key::Num0..=Key::Num9).contains(k));
            found = found.or(Some((digit.unwrap_or(*key), *modifiers)));
            false
        });
        found
    })
}

/// Cut, copy and paste in a text field. The window gives these keys as they are, so that they
/// also work on clips, notes and devices.
pub fn clipboard(ctx: &egui::Context) {
    use egui::ViewportCommand as V;
    if !ctx.text_edit_focused() {
        return;
    }
    let mut asked = Vec::new();
    ctx.input(|i| {
        for e in &i.events {
            let egui::Event::Key { key, pressed: true, modifiers: m, .. } = e else { continue };
            let windows = cfg!(target_os = "windows");
            match key {
                Key::Cut => asked.push(V::RequestCut),
                Key::Copy => asked.push(V::RequestCopy),
                Key::Paste => asked.push(V::RequestPaste),
                Key::X if m.command_only() => asked.push(V::RequestCut),
                Key::C if m.command_only() => asked.push(V::RequestCopy),
                Key::V if m.command_only() => asked.push(V::RequestPaste),
                Key::Delete if windows && m.shift => asked.push(V::RequestCut),
                Key::Insert if windows && m.ctrl => asked.push(V::RequestCopy),
                Key::Insert if windows && m.shift => asked.push(V::RequestPaste),
                _ => {}
            }
        }
    });
    asked.into_iter().for_each(|v| ctx.send_viewport_cmd(v));
}

impl Action {
    /// Makes sense away from the keys: neither a step in a direction, nor a key that is held.
    pub fn is_command(self) -> bool {
        use Action::*;
        let step = self.repeats() && !matches!(self, Undo | Redo | ScaleUp | ScaleDown | ZoomIn | ZoomOut);
        let keys = [ShowFades, CutNotes, CommandPalette, PadsUp, PadsDown, PadRowUp, PadRowDown, BrowserEscape];
        !step && !keys.contains(&self)
    }

    /// Repeats while the key is held.
    fn repeats(self) -> bool {
        use Action::*;
        matches!(
            self,
            Left | Right
                | Up
                | Down
                | ExtendLeft
                | ExtendRight
                | ExtendUp
                | ExtendDown
                | NextEdge
                | PrevEdge
                | NudgeLeft
                | NudgeRight
                | LengthenFree
                | ShortenFree
                | NoteAbove
                | NoteBelow
                | OctaveUp
                | OctaveDown
                | ZoomIn
                | ZoomOut
                | ScaleUp
                | ScaleDown
                | TrackTaller
                | TrackShorter
                | Undo
                | Redo
        )
    }
}

impl Keymap {
    /// The key of an action that lasts as long as it is held.
    pub fn is_down(&self, ctx: &egui::Context, action: Action) -> bool {
        if ctx.text_edit_focused() {
            return false;
        }
        ctx.input(|i| self.table.iter().any(|b| b.action == action && i.key_down(b.key)))
    }

    pub fn shortcut(&self, action: Action) -> Option<String> {
        self.table.iter().find(|b| b.action == action).map(describe)
    }

    /// Actions triggered this frame in focus area `focus`. Their key events are consumed, so a
    /// focused button does not also react to them. Nothing fires while a text field has the
    /// keyboard (AltGr, which is Ctrl+Alt on Windows, types there), nor while a numeric field has
    /// it (it takes arrows and digits itself).
    pub fn triggered(&self, ctx: &egui::Context, focus: Context) -> Vec<Action> {
        if ctx.text_edit_focused() {
            return Vec::new();
        }
        // A focused numeric field keeps arrows, digits and Delete for itself.
        let control_focus = crate::widgets::num_field_focused(ctx);
        ctx.input_mut(|i| {
            let mut out = Vec::new();
            let mut used = Vec::new();
            for (n, ev) in i.events.iter().enumerate() {
                let egui::Event::Key { key, physical_key, pressed: true, repeat, modifiers } = ev else {
                    continue;
                };
                for b in &self.table {
                    if b.context != Context::Global && (b.context != focus || control_focus) {
                        continue;
                    }
                    let k = match b.by {
                        Match::Logical => Some(*key),
                        Match::Physical => *physical_key,
                    };
                    if k == Some(b.key) && modifiers.matches_exact(b.mods) {
                        used.push(n);
                        if !out.contains(&b.action) && (!repeat || b.action.repeats()) {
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
            Action::Quantize,
        ] {
            assert_eq!(t.iter().filter(|b| b.action == a).count(), 1, "{a:?}");
        }
        // No two bindings share a key, modifiers and context.
        for (i, a) in t.iter().enumerate() {
            for b in &t[i + 1..] {
                assert!(!(a.key == b.key && a.mods == b.mods && a.context == b.context), "{a:?} / {b:?}");
            }
        }
    }

    #[test]
    fn a_new_shortcut_takes_the_place_of_what_the_keys_did() {
        let mut k = Keymap::default();
        let split = (Action::Split, Context::Arrangement);
        assert_eq!(
            k.set(split, Some((Key::Y, Modifiers::COMMAND))),
            if cfg!(target_os = "macos") { vec![] } else { vec![(Action::Redo, Context::Global)] }
        );
        assert_eq!(k.keys(split).map(describe).count(), 1);
        // The other view keeps its own.
        assert_eq!(k.keys((Action::Split, Context::Clip)).next().map(|b| b.key), Some(Key::E));
        k.set(
            (Action::CollectAll, Context::Global),
            Some((Key::Num9, Modifiers { ctrl: true, alt: true, ..Modifiers::COMMAND })),
        );
        k.set((Action::Solo, Context::Arrangement), None);
        let text = serde_json::to_string(&k.changes()).unwrap();
        let back = Keymap::with(&serde_json::from_str::<Vec<Change>>(&text).unwrap());
        assert!(Keymap::same(&back.table, &k.table), "{text}");
        for e in entries() {
            k.reset(e);
        }
        assert!(k.changes().is_empty(), "{:?}", k.changes());
    }

    #[test]
    fn every_action_has_a_name_of_its_own() {
        let mut names: Vec<String> =
            entries().into_iter().map(|e| format!("{} {:?}", crate::strings::action(e.0), e.1)).collect();
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all);
    }
}
