//! Every text the interface shows, in one place so it can be translated.
//! Vocabulary follows Live's; the wording is Nova's own.

// Control bar.
pub const TEMPO: &str = "Tempo";
pub const TEMPO_HUNDREDTHS: &str = "Tempo hundredths";
pub const TAP: &str = "Tap";
pub const SIGNATURE_NUMERATOR: &str = "Time signature numerator";
pub const SIGNATURE_DENOMINATOR: &str = "Time signature denominator";
pub const METRONOME: &str = "Metronome";
pub const METRONOME_OPTIONS: &str = "Metronome options";
pub const DIVISION: &str = "Rhythm";
pub const DIVISION_AUTO: &str = "Auto";
pub const ONLY_WHILE_RECORDING: &str = "Enable only while recording";
pub const POSITION_BAR: &str = "Arrangement position: bar";
pub const POSITION_BEAT: &str = "Arrangement position: beat";
pub const POSITION_SIXTEENTH: &str = "Arrangement position: sixteenth";
pub const PLAY: &str = "Play";
pub const STOP: &str = "Stop";
pub const LOOP: &str = "Loop";
pub const LOOP_START_BAR: &str = "Loop start: bar";
pub const LOOP_START_BEAT: &str = "Loop start: beat";
pub const LOOP_START_SIXTEENTH: &str = "Loop start: sixteenth";
pub const LOOP_LENGTH_BARS: &str = "Loop length: bars";
pub const LOOP_LENGTH_BEATS: &str = "Loop length: beats";
pub const LOOP_LENGTH_SIXTEENTHS: &str = "Loop length: sixteenths";
pub const PUNCH_IN: &str = "Punch-In";
pub const PUNCH_OUT: &str = "Punch-Out";
pub const CPU_LOAD: &str = "CPU load";
pub const OUTPUT_METER: &str = "Main output level";
pub const AUDIO_OFF: &str = "Audio off";

// Undo labels.
pub const UNDO_TEMPO: &str = "Change Tempo";
pub const UNDO_SIGNATURE: &str = "Change Time Signature";
pub const UNDO_METRONOME: &str = "Change Metronome Settings";
pub const UNDO_LOOP: &str = "Change Loop";
pub const UNDO_PUNCH: &str = "Change Punch";

// Menus and status.
pub const UNDO: &str = "Undo";
pub const REDO: &str = "Redo";
pub const NOTHING_TO_UNDO: &str = "Nothing to undo";
pub const NOTHING_TO_REDO: &str = "Nothing to redo";

// Settings.
pub const SETTINGS: &str = "Settings";
pub const TAB_AUDIO: &str = "Audio";
pub const TAB_DISPLAY: &str = "Display & Input";
pub const THEME: &str = "Theme";
pub const THEME_DARK: &str = "Dark";
pub const THEME_LIGHT: &str = "Light";
pub const THEME_SYSTEM: &str = "Follow System";
pub const THEMES: &str = "Your Themes";
pub const THEME_FILES: &str = "Themes";
pub const NEW_THEME: &str = "New Theme";
pub const NEW_THEME_NAME: &str = "My Theme";
pub const NEW_THEME_TIP: &str = "Copies the theme in use; its colours can then be changed";
pub const IMPORT_THEME: &str = "Import Theme…";
pub const IMPORT_THEME_TIP: &str = "A theme of Nova (.json) or of Ableton Live (.ask)";
pub const THEME_NAME: &str = "Name";
pub const DELETE_THEME: &str = "Delete Theme";
pub const DELETE_THEME_ASK: &str = "Delete this theme? Its file is deleted too.";
pub const NOT_A_THEME: &str = "This is not a theme that Nova can read";
pub const COLOUR_WINDOW: &str = "Window";
pub const COLOUR_PANEL: &str = "Panels";
pub const COLOUR_LANE: &str = "Lanes and Editors";
pub const COLOUR_RAISED: &str = "Devices and Menus";
pub const COLOUR_CONTROL: &str = "Buttons and Fields";
pub const COLOUR_HOVER: &str = "Under the Mouse";
pub const COLOUR_LINE: &str = "Lines";
pub const COLOUR_TEXT: &str = "Text";
pub const COLOUR_TEXT2: &str = "Secondary Text";
pub const COLOUR_TEXT3: &str = "Scales and Units";
pub const COLOUR_ACCENT: &str = "Accent";
pub const COLOUR_ON_ACCENT: &str = "Text on Accent";
pub const COLOUR_PLAY: &str = "Play";
pub const COLOUR_REC: &str = "Record";
pub const COLOUR_SOLO: &str = "Solo";
pub const COLOUR_AUTOMATION: &str = "Automation";
pub const COLOUR_MODULATION: &str = "Modulation";
pub const COLOUR_METER: &str = "Meter";
pub const COLOUR_METER_HOT: &str = "Meter, Loud";
pub const COLOUR_METER_CLIP: &str = "Meter, Clipping";

/// While Nova starts.
pub const APP: &str = "Nova";
pub const WHAT_IT_IS: &str = "Digital audio workstation";
pub const VERSION: &str = concat!("Version ", env!("CARGO_PKG_VERSION"));
pub const LOADING_SETTINGS: &str = "Loading settings…";
pub const LOADING_AUDIO: &str = "Opening the audio device…";
pub const LOADING_PLUGINS: &str = "Loading plug-ins…";
pub const LOADING_LIBRARY: &str = "Loading the library…";
pub const LOADING_PROJECT: &str = "Opening the project…";
pub const LOADING_DONE: &str = "Ready";
pub const DISPLAY_SCALE: &str = "Zoom Display";
pub const ANIMATE: &str = "Animations";
pub const TAB_IS_ALT: &str = "Tab Acts as Alt with the Mouse";
pub const TAB_IS_ALT_TIP: &str = "For window managers that move windows with Alt and the mouse";

pub fn settings_not_saved(e: &str) -> String {
    format!("The settings could not be saved: {e}")
}
pub const DRIVER_TYPE: &str = "Driver Type";
pub const OUTPUT_DEVICE: &str = "Audio Output Device";
pub const SAMPLE_RATE: &str = "Sample Rate";
pub const BUFFER_SIZE: &str = "Buffer Size";
pub const BUFFER_SET_BY_SERVER: &str = "set by the audio server";
pub const OUTPUT_CHANNELS: &str = "Output Channels";
pub const OUTPUT_LATENCY: &str = "Output Latency";
pub const OVERALL_LATENCY: &str = "Overall Latency";
pub const DROPOUTS: &str = "Dropouts";
pub const INPUT_DEVICE: &str = "Audio Input Device";
pub const INPUT_CHANNELS: &str = "Input Channels";
pub const INPUT_LATENCY: &str = "Input Latency";
pub const DRIVER_ERROR: &str = "Driver Error Compensation";
pub const DRIVER_ERROR_TIP: &str = "What the driver leaves out of its latencies: moves the takes earlier";
pub const SHOW_TAKE_LANES: &str = "Show Take Lanes";
pub const INSERT_TAKE_LANE: &str = "Insert Take Lane";
pub const AUDITION_TAKE: &str = "Audition Take Lane";
pub const COPY_TO_MAIN: &str = "Copy Selection to Main Lane";
pub const DUPLICATE_TAKE: &str = "Duplicate Take Lane";
pub const DELETE_TAKE: &str = "Delete Take Lane";
pub const DELETE_TAKES: &str = "Delete All Take Lanes";
pub const DELETE_UNUSED_TAKES: &str = "Delete All Unused Take Lanes";
pub const UNDO_RENAME_TAKE: &str = "Rename Take Lane";
pub const UNDO_MOVE_TAKES: &str = "Move Take Lane";
pub const UNDO_COMP: &str = "Comp Takes";
pub const TAB_RECORD: &str = "Record & Warp";
pub const FILE_TYPE: &str = "File Type";

pub fn take_type(k: nova_io::tape::Kind) -> &'static str {
    match k {
        nova_io::tape::Kind::Wav => "WAV",
        nova_io::tape::Kind::Aiff => "AIFF",
    }
}

/// What a screen reader says of a clip.
pub fn clip_read(name: &str, track: &str, at: nova_core::time::BarBeat, len: [i64; 3]) -> String {
    format!("Clip {name}, track {track}, at {at}, length {}.{}.{}", len[0], len[1], len[2])
}

/// What a screen reader says of a note.
pub fn note_read(key: u8, at: nova_core::time::BarBeat, velocity: u8) -> String {
    format!("Note {}, at {at}, velocity {velocity}", key_name(key))
}

pub const BIT_DEPTH: &str = "Bit Depth";
pub const RECORDED_IN: &str = "Recordings go to";
pub const RESAMPLING: &str = "Resampling";
pub const KEEP_LATENCY: &str = "Keep Monitoring Latency in Recorded Audio";
pub const UNDO_KEEP_LATENCY: &str = "Keep Monitoring Latency";

pub fn input_pair(first: u16) -> String {
    format!("Ext. In {first}/{}", first + 1)
}

pub fn input_mono(channel: u16) -> String {
    format!("Ext. In {channel}")
}

pub fn bits(n: u16) -> String {
    format!("{n} bit")
}

pub fn lost_samples(n: i64) -> String {
    format!("{n} samples could not be recorded in time")
}
pub const DEFAULT_DEVICE: &str = "Default";
pub const CLOSE: &str = "Close";
pub const SAMPLES: &str = "samples";
pub const MS: &str = "ms";
pub const HZ: &str = "Hz";

pub fn undo_named(label: &str) -> String {
    format!("Undo {label}")
}

pub fn redo_named(label: &str) -> String {
    format!("Redo {label}")
}

pub fn audio_error(e: &str) -> String {
    format!("Audio device error: {e}")
}

// Arrangement.
pub const SCRUB_AREA: &str = "Scrub Area: click to play from here";
pub const SNAP_OFF: &str = "snap off";
pub const ANALYZING: &str = "Analyzing...";
pub const SPLIT: &str = "Split";
pub const CONSOLIDATE: &str = "Consolidate";
pub const DUPLICATE: &str = "Duplicate";
pub const REVERSE: &str = "Reverse";
pub const DEACTIVATE: &str = "Deactivate Clip(s)";
pub const CROP: &str = "Crop Clip(s)";
pub const FADE: &str = "Create Fade In/Out";
pub const DELETE: &str = "Delete";
pub const CUT: &str = "Cut";
pub const COPY: &str = "Copy";
pub const PASTE: &str = "Paste";
pub const FOLD_TRACK: &str = "Fold or unfold the track";
pub const TRACK_ACTIVATOR: &str = "Track Activator";
pub const RENAME: &str = "Rename";
pub const DUPLICATE_TRACK: &str = "Duplicate Track";
pub const DELETE_TRACK: &str = "Delete Track";
pub const NOT_AUDIO: &str = "not an audio file Nova can read";
pub const UNTITLED: &str = "Untitled";
pub const PROJECT_FILES: &str = "Nova Project";

pub const UNDO_MOVE_CLIPS: &str = "Move Clips";
pub const UNDO_COPY_CLIPS: &str = "Copy Clips";
pub const UNDO_RESIZE_CLIP: &str = "Resize Clip";
pub const UNDO_FADE: &str = "Change Fade";
pub const UNDO_SLIDE: &str = "Slide Clip Content";
pub const UNDO_TRACK_ACTIVATOR: &str = "Track Activator";
pub const UNDO_RENAME_TRACK: &str = "Rename Track";
pub const UNDO_DUPLICATE_TRACK: &str = "Duplicate Track";
pub const UNDO_DELETE_TRACK: &str = "Delete Track";
pub const UNDO_SPLIT: &str = "Split";
pub const UNDO_DELETE: &str = "Delete";
pub const UNDO_DUPLICATE: &str = "Duplicate";
pub const UNDO_CUT: &str = "Cut";
pub const UNDO_PASTE: &str = "Paste";
pub const UNDO_CUT_TIME: &str = "Cut Time";
pub const UNDO_PASTE_TIME: &str = "Paste Time";
pub const UNDO_DUPLICATE_TIME: &str = "Duplicate Time";
pub const UNDO_DELETE_TIME: &str = "Delete Time";
pub const UNDO_INSERT_SILENCE: &str = "Insert Silence";
pub const UNDO_CROP: &str = "Crop";
pub const UNDO_DEACTIVATE: &str = "Activate/Deactivate Clips";
pub const UNDO_REVERSE: &str = "Reverse";
pub const UNDO_CONSOLIDATE: &str = "Consolidate";
pub const UNDO_IMPORT: &str = "Import Audio";
pub const UNDO_IMPORT_MIDI: &str = "Import MIDI File";
pub const IMPORT_MIDI: &str = "Import MIDI File…";
pub const EXPORT_MIDI: &str = "Export MIDI Clip…";
pub const MIDI_FILES: &str = "MIDI File";
pub const NO_NOTES: &str = "no notes in this file";
pub const IMPORT_TIME: &str = "This MIDI file has its own tempo or time signatures. Use them in the song?";

// Navigation: overview, locators, signature changes, Follow.
pub const OVERVIEW: &str = "Overview: drag to scroll and zoom, double-click to show everything";
pub const WAVE_ZOOM: &str = "Waveform height (display only)";
pub const FOLLOW: &str = "Follow";
pub const FOLLOW_TIP: &str = "Follow playback";
pub const SET_LOCATOR: &str = "Add a locator here";
pub const DELETE_LOCATOR: &str = "Delete the selected locator";
pub const PREV_LOCATOR: &str = "Previous locator";
pub const NEXT_LOCATOR: &str = "Next locator";
pub const ADD_LOCATOR: &str = "Add Locator";
pub const EDIT_INFO_TEXT: &str = "Edit Info Text";
pub const LOOP_TO_NEXT: &str = "Loop to Next Locator";
pub const SET_SONG_START: &str = "Set Song Start Here";
pub const ADD_SIGNATURE: &str = "Insert Time Signature Change";
pub const EDIT_SIGNATURE: &str = "Edit Time Signature";
pub const DELETE_BAR_TIME: &str = "Delete Time of Incomplete Bar";
pub const COMPLETE_BAR: &str = "Insert Time to Complete Bar";
pub const BAD_SIGNATURE: &str = "A time signature is 1 to 99 over 1, 2, 4, 8 or 16";
pub const MARK_TEXT: &str = "Name or time signature";
pub const QUANTIZATION: &str = "Global quantization";
pub const QUANTIZATION_NONE: &str = "None";
pub const ONE_BAR: &str = "1 Bar";
pub const UNDO_QUANTIZATION: &str = "Change Global Quantization";
pub const UNDO_ADD_LOCATOR: &str = "Add Locator";
pub const UNDO_DELETE_LOCATOR: &str = "Delete Locator";
pub const UNDO_MOVE_LOCATOR: &str = "Move Locator";
pub const UNDO_RENAME_LOCATOR: &str = "Rename Locator";
pub const UNDO_LOCATOR_NOTE: &str = "Edit Info Text";
pub const UNDO_SONG_START: &str = "Set Song Start";
pub const UNDO_ADD_SIGNATURE: &str = "Insert Time Signature Change";
pub const UNDO_DELETE_SIGNATURE: &str = "Delete Time Signature Change";
pub const UNDO_MOVE_SIGNATURE: &str = "Move Time Signature Change";

pub fn bars(n: u8) -> String {
    if n == 1 { "1 Bar".to_owned() } else { format!("{n} Bars") }
}

pub fn locator(name: &str) -> String {
    format!("Locator {name}")
}

pub fn signature_change(text: &str) -> String {
    format!("Time signature {text}")
}

// Mixer and routing.
pub const MIXER: &str = "Mixer";
pub const MIXER_TIP: &str = "Show or hide the Mixer";
pub const MINUS_INF: &str = "-inf";
pub const VOLUME: &str = "Volume";
pub const FADER: &str = "Fader";
pub const PAN: &str = "Pan";
pub const TRACK_VOLUME: &str = "Track Volume";
pub const TRACK_PAN: &str = "Track Pan";
pub const SONG_TEMPO: &str = "Song Tempo";
pub const NONE: &str = "None";
pub const ON: &str = "On";
pub const OFF: &str = "Off";
pub const AUTOMATION_MODE: &str = "Automation Mode";
pub const LOCK_ENVELOPES: &str = "Lock Envelopes";
pub const LOCK_ENVELOPES_TIP: &str = "Lock Envelopes: automation stays in place when clips move";
pub const AUTOMATION_ARM: &str = "Automation Arm";
pub const AUTOMATION_ARM_TIP: &str = "Automation Arm: recording writes the moves of the controls";
pub const RE_ENABLE_AUTOMATION: &str = "Re-Enable Automation";
pub const RE_ENABLE_TIP: &str = "Re-Enable Automation: lit when controls were moved out of their automation";
pub const AUTOMATED_DEVICE: &str = "Automated device";
pub const AUTOMATED_PARAMETER: &str = "Automated parameter";
pub const ONLY_AUTOMATED: &str = "Show Automated Parameters Only";
pub const SHOW_LANES: &str = "Show automation lanes";
pub const ADD_LANE: &str = "Add automation lane";
pub const ADD_LANE_TIP: &str =
    "Moves the envelope to a lane of its own (Ctrl: adds a lane; Alt: one per automated parameter)";
pub const REMOVE_LANE: &str = "Remove automation lane";
pub const REMOVE_LANE_TIP: &str = "Removes this lane, not its automation (Alt: those below too)";
pub const SHOW_AUTOMATION: &str = "Show Automation";
pub const SHOW_AUTOMATION_LANE: &str = "Show Automation in New Lane";
pub const DELETE_AUTOMATION: &str = "Delete Automation";
pub const CLEAR_ENVELOPE: &str = "Clear Envelope";
pub const SIMPLIFY_ENVELOPE: &str = "Simplify Envelope";
pub const INSERT_SHAPE: &str = "Insert Shape";
pub const ADD_VALUE: &str = "Add Value";
pub const EDIT_VALUE: &str = "Edit Value";
pub const ENVELOPE_VALUE: &str = "Envelope value";
pub const DELETE_POINT: &str = "Delete Point";
pub const NOT_A_VALUE: &str = "This parameter has no such value";
pub const SHAPE_SINE: &str = "Sine";
pub const SHAPE_TRIANGLE: &str = "Triangle";
pub const SHAPE_SAW: &str = "Sawtooth Up";
pub const SHAPE_INVERSE_SAW: &str = "Sawtooth Down";
pub const SHAPE_SQUARE: &str = "Square";
pub const SHAPE_RAMP_UP: &str = "Ramp to Maximum";
pub const SHAPE_RAMP_DOWN: &str = "Ramp to Minimum";
pub const SHAPE_FROM_TOP: &str = "Ramp from Maximum";
pub const SHAPE_FROM_BOTTOM: &str = "Ramp from Minimum";
pub const SHAPE_ADSR: &str = "ADSR";
pub const TEMPO_MIN: &str = "Lowest tempo shown";
pub const TEMPO_MAX: &str = "Highest tempo shown";
pub const UNDO_TEMPO_RANGE: &str = "Change Tempo Range";
pub const UNDO_RECORD_AUTOMATION: &str = "Record Automation";
pub const UNDO_AUTOMATION: &str = "Change Automation";
pub const UNDO_ADD_POINT: &str = "Add Point";
pub const UNDO_DELETE_POINT: &str = "Delete Point";
pub const UNDO_DRAW_AUTOMATION: &str = "Draw Automation";
pub const UNDO_DELETE_AUTOMATION: &str = "Delete Automation";
pub const REMOVE_AUTOMATED: &str = "This parameter is automated. Remove it with its automation?";

pub fn parameter(id: u32) -> String {
    format!("Parameter {id}")
}

pub const PAN_LEFT: &str = "Pan of the left channel";
pub const PAN_RIGHT: &str = "Pan of the right channel";
pub const PAN_MODE: &str = "Change Pan Mode";
pub const PAN_STEREO: &str = "Stereo Pan Mode";
pub const PAN_SPLIT: &str = "Split Stereo Pan Mode";
pub const SEND: &str = "Change Send";
pub const SEND_LOOPS: &str = "not possible, the signal would loop";
pub const SEND_DISABLED: &str = "disabled, right-click to enable";
pub const ENABLE_SEND: &str = "Enable Send";
pub const ENABLE_ALL_SENDS: &str = "Enable All Sends";
pub const DISABLE_SEND: &str = "Disable Send";
pub const PRE_SEND: &str = "Pre/Post Send";
pub const PRE_SEND_TIP: &str = "Sends to this return: Pre ignores volume, pan and activator";
pub const PRE: &str = "Pre";
pub const POST: &str = "Post";
pub const SOLO: &str = "Solo";
pub const ARM: &str = "Arm";
pub const INPUT: &str = "Input";
pub const OUTPUT: &str = "Output";
pub const NO_INPUT: &str = "No Input";
pub const SENDS_ONLY: &str = "Sends Only";
pub const PRE_FX: &str = "Pre FX";
pub const POST_FX: &str = "Post FX";
pub const PLUGIN_OUTPUT: &str = "Plug-in output";
pub const POST_MIXER: &str = "Post Mixer";
pub const MONITOR_IN: &str = "In";
pub const MONITOR_AUTO: &str = "Auto";
pub const MONITOR_OFF: &str = "Off";
pub const ROUTE_LOOPS: &str = "Not possible: the signal would loop";
pub const TRACK_DELAY: &str = "Track Delay";
pub const DELAY_UNIT: &str = "Milliseconds or samples";
pub const SAMPLES_SHORT: &str = "smp";
pub const TRACK_LOAD: &str = "CPU load";
pub const PEAK: &str = "Peak level";
pub const PEAK_TIP: &str = "Highest level in dB, click to reset";
pub const SHOW_IO: &str = "Show inputs and outputs";
pub const SHOW_SENDS: &str = "Show sends";
pub const SHOW_RETURNS: &str = "Show return tracks";
pub const SHOW_DELAY: &str = "Show track delays";
pub const SHOW_LOAD: &str = "Show CPU load";
pub const FOLD_GROUP: &str = "Show or hide the tracks of the group";
pub const INSERT_AUDIO_TRACK: &str = "Insert Audio Track";
pub const INSERT_MIDI_TRACK: &str = "Insert MIDI Track";
pub const TAB_CLIP: &str = "Clip";
pub const TAB_NOTES: &str = "Pitch & Time";
pub const TAB_QUANTIZE: &str = "Quantize";
pub const TAB_ENVELOPES: &str = "Envelopes";
pub const ENVELOPE_DEVICE: &str = "Device";
pub const ENVELOPE_DEVICE_TIP: &str = "Device of the envelope";
pub const ENVELOPE_CONTROL: &str = "Control";
pub const ENVELOPE_CONTROL_TIP: &str = "Control of the envelope";
pub const ONLY_ADJUSTED: &str = "Only Show Adjusted Envelopes";
pub const MIDI_CTRL: &str = "MIDI Ctrl";
pub const CLIP_GAIN_ENVELOPE: &str = "Gain";
pub const PITCH_BEND: &str = "Pitch Bend";
pub const CHANNEL_PRESSURE: &str = "Channel Pressure";
pub const LINKED: &str = "Linked";
pub const UNLINKED: &str = "Unlinked";
pub const UNLINK: &str = "Unlink envelope from clip";
pub const UNLINK_TIP: &str =
    "Linked: the envelope follows the region and the loop of the clip. Unlinked: it has its own";
pub const UNDO_LINK: &str = "Link Envelope";
pub const PAN_STUCK: &str = "The pan knob is all the way to one side: nothing moves.";

/// A MIDI controller, with the use the standard gives it.
pub fn controller(n: u8) -> String {
    let name = match n {
        0 => "Bank Select",
        1 => "Modulation",
        2 => "Breath",
        4 => "Foot Pedal",
        5 => "Portamento Time",
        6 => "Data Entry",
        7 => "Volume",
        8 => "Balance",
        10 => "Pan",
        11 => "Expression",
        64 => "Hold Pedal",
        65 => "Portamento",
        66 => "Sostenuto",
        67 => "Soft Pedal",
        71 => "Resonance",
        72 => "Release Time",
        73 => "Attack Time",
        74 => "Brightness",
        91 => "Reverb",
        93 => "Chorus",
        _ => return format!("{n} Controller"),
    };
    format!("{n} {name}")
}
pub const TAB_FIND: &str = "Find";
pub const NOTE_EDITOR: &str = "Note Editor";
pub const LANE_VELOCITY: &str = "Velocity";
pub const LANE_CHANCE: &str = "Chance";
pub const LANE_RELEASE: &str = "Release";
pub const RECORD: &str = "Record";
pub const RECORD_TIP: &str = "Record on the armed tracks. With Shift, does not start playback";
pub const RECORD_OPTIONS: &str = "Record options";
pub const START_WITH_RECORD: &str = "Start Playback with Record";
pub const RECORD_QUANTIZATION: &str = "Record Quantization";
pub const OVERDUB: &str = "MIDI Arrangement Overdub";
pub const CAPTURE_MIDI: &str = "Capture MIDI";
pub const CAPTURE_TIP: &str = "Capture MIDI: make a clip of what was just played";
pub const COUNT_IN: &str = "Count-In";
pub const COUNT_IN_NONE: &str = "None";
pub const NOTHING_ARMED: &str = "No track is armed";
pub const NOTHING_TO_CAPTURE: &str = "Nothing was played on an armed or monitored track";
pub const UNDO_RECORD: &str = "Record";
pub const UNDO_RECORD_QUANTIZATION: &str = "Record Quantization";
pub const UNDO_OVERDUB: &str = "MIDI Arrangement Overdub";
pub const UNDO_CAPTURE: &str = "Capture MIDI";
pub const UNDO_STEP: &str = "Step Recording";

pub fn record_quantization(q: nova_core::project::RecordQuantization) -> String {
    use nova_core::project::RecordQuantization::*;
    match q {
        None => "None".to_owned(),
        Straight(n) => format!("1/{n}"),
        Triplet(n) => format!("1/{n} T"),
        Both(n) => format!("1/{n} + 1/{n} T"),
    }
}

pub const PREVIEW: &str = "Preview";
pub const PREVIEW_TIP: &str = "Preview: hear notes that are clicked, added or moved";
pub const COMPUTER_KEYBOARD: &str = "Computer MIDI Keyboard";
pub const TAB_MIDI: &str = "MIDI";
pub const MIDI_INPUTS: &str = "Input Ports";
pub const MIDI_OUTPUTS: &str = "Output Ports";
pub const MIDI_NO_PORT: &str = "No port";
pub const MIDI_INPUT_TIP: &str = "Notes from this port reach the tracks";
pub const ALL_INS: &str = "All Ins";
pub const ALL_CHANNELS: &str = "All Channels";
pub const CHANNEL: &str = "Channel";
pub const NO_OUTPUT: &str = "No Output";
pub const TRACK_IN: &str = "Track In";
pub const MPE_MODE: &str = "Enable MPE Mode";
pub const UNDO_MPE: &str = "MPE Mode";

/// Channels count from zero in the document, from one here.
pub fn channel(c: u8) -> String {
    format!("Ch. {}", c + 1)
}

pub fn port_missing(name: &str) -> String {
    format!("{name} (not connected)")
}

pub fn keyboard_range(base: u8, velocity: u8) -> String {
    format!("Computer keyboard: {} to {}, velocity {velocity}", key_name(base), key_name((base + 17).min(127)))
}

pub const PITCH_LOCK: &str = "Draw Mode with Pitch Lock";
pub const DRAW: &str = "Draw";
pub const DRAW_TIP: &str = "Draw Mode: drag to add notes, click a note to delete it";
pub const FOLD: &str = "Fold";
pub const FOLD_TIP: &str = "Show only the keys in use";
pub const FOLD_SCALE: &str = "Scale Keys";
pub const FOLD_SCALE_TIP: &str = "Show only the keys of the scale";
pub const HIGHLIGHT: &str = "Highlight";
pub const HIGHLIGHT_TIP: &str = "Highlight the keys of the scale";
pub const FOCUS: &str = "Focus";
pub const FOCUS_TIP: &str = "Edit only the active clip";
pub const SCALE: &str = "Scale";
pub const SONG_SCALE: &str = "Song Scale";
pub const CLIP_SCALE: &str = "Clip Scale";
pub const SCALE_ROOT: &str = "Root";
pub const SCALE_NAME: &str = "Name";
pub const CURRENT_GRID: &str = "Current Grid";
pub const TRANSPOSE: &str = "Transpose";
pub const DEGREES: &str = "degrees";
pub const SEMITONES: &str = "st";
pub const FIT_SCALE: &str = "Fit to Scale";
pub const INVERT: &str = "Invert";
pub const LEGATO: &str = "Legato";
pub const INTERVAL: &str = "Interval";
pub const INTERVAL_SIZE: &str = "Interval Size";
pub const ADD_INTERVAL: &str = "Add";
pub const STRETCH: &str = "Stretch";
pub const STRETCH_FACTOR: &str = "Stretch Factor";
pub const APPLY: &str = "Apply";
pub const NOTE_LENGTH: &str = "Length";
pub const SET_LENGTH: &str = "Set Length";
pub const HUMANIZE: &str = "Humanize";
pub const HUMANIZE_AMOUNT: &str = "Humanize Amount";
pub const RANDOMIZE: &str = "Randomize";
pub const RANDOM_AMOUNT: &str = "Randomization Amount";
pub const RAMP: &str = "Ramp";
pub const RAMP_START: &str = "Ramp Start";
pub const RAMP_END: &str = "Ramp End";
pub const NOTE_GROUP: &str = "Group";
pub const PLAY_ALL: &str = "Play All";
pub const PLAY_ONE: &str = "Play One";
pub const UNGROUP: &str = "Ungroup";
pub const QUANTIZE: &str = "Quantize";
pub const QUANTIZE_TO: &str = "Quantize To";
pub const ADJUST: &str = "Adjust";
pub const NOTE_START: &str = "Start";
pub const NOTE_END: &str = "End";
pub const AMOUNT: &str = "Amount";
pub const QUANTIZE_AMOUNT: &str = "Quantize Amount";
pub const FIND_PITCH: &str = "Pitch";
pub const FIND_TIME: &str = "Time";
pub const FIND_TIME_START: &str = "Start, in sixteenths";
pub const FIND_TIME_LENGTH: &str = "Length, in sixteenths";
pub const FIND_TIME_REPEAT: &str = "Repeat every, in sixteenths (0: once)";
pub const FIND_CONDITION: &str = "Condition";
pub const FIND_COUNT: &str = "Count";
pub const FIND_EVERY: &str = "Every";
pub const FIND_OFFSET: &str = "Offset";
pub const FIND_DURATION: &str = "Duration";
pub const NOTE_ACTIVE: &str = "Active";
pub const DEVIATION: &str = "Velocity Deviation";
pub const INVERT_FILTER: &str = "Invert filter";
pub const MIN: &str = "Minimum";
pub const MAX: &str = "Maximum";
pub const SELECT: &str = "Select";
pub const RESET_FILTERS: &str = "Reset";

pub const UNDO_ADD_NOTE: &str = "Add Note";
pub const UNDO_DRAW_NOTES: &str = "Draw Notes";
pub const UNDO_DELETE_NOTES: &str = "Delete Notes";
pub const UNDO_MOVE_NOTES: &str = "Move Notes";
pub const UNDO_RESIZE_NOTES: &str = "Change Note Length";
pub const UNDO_STRETCH_NOTES: &str = "Stretch Notes";
pub const UNDO_SPLIT_NOTES: &str = "Split Notes";
pub const UNDO_CHOP_NOTES: &str = "Chop Notes";
pub const UNDO_JOIN_NOTES: &str = "Join Notes";
pub const UNDO_FIT_NOTES: &str = "Fit Notes to Time Range";
pub const UNDO_NOTE_ACTIVE: &str = "Activate/Deactivate Notes";
pub const UNDO_GROUP_NOTES: &str = "Group Notes";
pub const UNDO_VELOCITY: &str = "Change Velocity";
pub const UNDO_CHANCE: &str = "Change Chance";
pub const UNDO_RELEASE: &str = "Change Release Velocity";
pub const UNDO_TRANSPOSE: &str = "Transpose Notes";
pub const UNDO_INVERT: &str = "Invert Notes";
pub const UNDO_LEGATO: &str = "Legato";
pub const UNDO_INTERVAL: &str = "Add Interval";
pub const UNDO_HUMANIZE: &str = "Humanize";
pub const UNDO_QUANTIZE_NOTES: &str = "Quantize";
pub const UNDO_DOUBLE_LOOP: &str = "Duplicate Loop";
pub const UNDO_SCALE: &str = "Change Scale";

pub use nova_core::midi::{key_name, pitch_class};

pub fn show_lane(name: &str) -> String {
    format!("Show the {name} lane")
}

pub fn show_tab(name: &str) -> String {
    format!("Show {name}")
}

pub fn filter_by(name: &str) -> String {
    format!("Filter by {name}")
}

pub const INSERT_MIDI_CLIP: &str = "Insert Empty MIDI Clip(s)";
pub const SELECT_MIDI_TRACK: &str = "Select a MIDI track to insert a MIDI clip";
pub const CHASE_NOTES: &str = "Chase MIDI Notes";
pub const AUTO_RESET: &str = "MIDI Envelope Auto-Reset";
pub const INSERT_RETURN: &str = "Insert Return Track";
pub const GROUP_TRACKS: &str = "Group Tracks";
pub const UNGROUP_TRACKS: &str = "Ungroup Tracks";
pub const TOO_MANY_RETURNS: &str = "A project holds twelve return tracks at most";
pub const EXCLUSIVE_SOLO: &str = "Exclusive Solo";
pub const EXCLUSIVE_ARM: &str = "Exclusive Arm";
pub const SOLO_IN_PLACE: &str = "Solo in Place";
pub const DELAY_COMPENSATION: &str = "Delay Compensation";
pub const CLIP_EDGE_FADES: &str = "Create Fades on Clip Edges";
pub const UNDO_NEW_RETURN: &str = "Insert Return Track";
pub const UNDO_MOVE_TRACKS: &str = "Move Tracks";
pub const UNDO_INPUT: &str = "Change Input";
pub const UNDO_OUTPUT: &str = "Change Output";
pub const UNDO_MONITOR: &str = "Change Monitoring";

/// Name of a control of a track.
pub fn of(control: &str, track: &str) -> String {
    format!("{control} of {track}")
}

pub fn return_letter(i: usize) -> String {
    char::from(b'A' + (i % 26) as u8).to_string()
}

pub fn send(letter: &str) -> String {
    format!("Send {letter}")
}

pub fn monitor(mode: &str) -> String {
    format!("Monitor {mode}")
}

pub fn track_in(name: &str) -> String {
    format!("{name} · Track In")
}

pub fn external_pair(first: u16) -> String {
    format!("Ext. Out {first}/{}", first + 1)
}

pub fn external_mono(channel: u16) -> String {
    format!("Ext. Out {channel}")
}

// Device View and plug-ins.
pub const DEVICE_VIEW: &str = "Device";
pub const DEVICE_VIEW_TIP: &str = "Show or hide the Device View";
pub const NO_DEVICE: &str = "No device on this track";
pub const NO_TRACK: &str = "Select a track to see its devices";
pub const ADD_DEVICE: &str = "Add Device";
pub const SEARCH_DEVICES: &str = "Search devices and plug-ins";
pub const NO_PLUGIN_FOUND: &str = "Nothing found";
pub const MIDI_EFFECT_RACK: &str = "MIDI Effect Rack";
pub const AUDIO_EFFECT_RACK: &str = "Audio Effect Rack";
pub const INSTRUMENT_RACK: &str = "Instrument Rack";
pub const DRUM_RACK: &str = "Drum Rack";
pub const CHAIN_VOLUME: &str = "Chain Volume";
pub const CHAIN_PAN: &str = "Chain Pan";
pub const CHAIN_SELECTOR: &str = "Chain Selector";
pub const CHAIN_ACTIVATOR: &str = "Chain Activator";
pub const ROLE_RACK: &str = "Rack";
pub const ROLE_AUDIO: &str = "Audio Effect";
pub const ROLE_MIDI: &str = "MIDI Effect";
pub const ROLE_INSTRUMENT: &str = "Instrument";

/// Texts of the devices of Nova: the tables of `nova_core::native` hold them in English, and
/// they are translated here.
pub fn native(key: &'static str) -> &'static str {
    key
}

/// The same where there is little room.
pub fn native_short(key: &'static str) -> String {
    let mut text = native(key).to_owned();
    // The card of an equalizer tells which band it shows.
    if let Some(band) = text.strip_suffix(" A").or(text.strip_suffix(" B"))
        && let Some((n, rest)) = band.split_once(' ')
        && n.parse::<u8>().is_ok()
    {
        text = rest.to_owned();
    }
    for (long, short) in [
        ("Osc 1 Wave", "Wave"),
        ("Osc 2 Wave", "Wave"),
        ("Shape Source", "Source"),
        ("Low-Pass Type", "Type"),
        ("LP Source", "Src"),
        ("Pitch Source", "Src"),
        ("Mod 1 Source", "Src 1"),
        ("Mod 2 Source", "Src 2"),
        ("Mod 3 Source", "Src 3"),
        ("Mod 1 Target", "To"),
        ("Mod 2 Target", "To"),
        ("Mod 3 Target", "To"),
        ("Cycle Division", "Cyc Div"),
        ("LFO Shape", "Shape"),
        ("LFO Mode", "Mode"),
        ("Cycle Mode", "Cyc Mode"),
        ("< Velocity", "< Vel"),
        ("< Envelope", "< Env"),
        ("Voice Mode", "Mode"),
        ("Filter Type", "Type"),
        ("Trigger Mode", "Trigger"),
        ("Glide Mode", "Glide"),
        ("Envelope Loop", "Loop"),
        ("Envelope Rate", "Rate"),
        ("Diffusion Scale", "Diff. Scale"),
        ("Frequency", "Freq"),
        ("Side-Chain Filter", "SC Type"),
        ("Side-Chain", "SC"),
        ("Envelope A", "Env A"),
        ("Envelope R", "Env R"),
        ("Low Shelf Decay", "Low Decay"),
        ("High Shelf Decay", "High Decay"),
        ("Low Shelf F", "Low F"),
        ("High Shelf F", "High F"),
        ("Low Cut F", "Lo Cut F"),
        ("High Cut F", "Hi Cut F"),
        ("Lookahead", "Look"),
        ("Division", "Div"),
        ("Amount", "Amt"),
        ("Size Smoothing", "Smooth"),
        ("Time Change", "Change"),
        ("Stereo Link", "Link"),
        ("LFO Stereo", "LFO St."),
        ("Bass Frequency", "Bass Freq"),
        ("Use Current Scale", "Clip Scale"),
        ("Velocity Retrigger", "Vel Retrig"),
        ("Strum Duplicates", "Duplicates"),
        ("Release Velocity", "Rel. Vel."),
        ("Velocity ", "Vel "),
        ("Operation", "Acts On"),
        ("Scale Name", "Scale"),
        ("LFO Shape", "Shape"),
        ("Post Clip", "Post"),
    ] {
        text = text.replace(long, short);
    }
    text
}

/// One of the values those tables name.
pub fn native_text(value: &str) -> String {
    value.to_owned()
}

pub const FILTER_CURVE: &str = "Filter Response";
pub const COMPRESSOR_CURVE: &str = "Transfer Curve";
pub const SATURATOR_CURVE: &str = "Saturation Curve";
pub const GAIN_REDUCTION: &str = "Gain Reduction";
pub const REDUCTION_SHORT: &str = "GR";
pub const LEFT_RIGHT: [&str; 2] = ["L", "R"];
pub const MID_SIDE: [&str; 2] = ["M", "S"];
pub const VELOCITY_CURVE: &str = "Velocity Curve";
pub const NOTE_MATRIX: &str = "Note Matrix";
pub const NOTE_MATRIX_TIP: &str = "Columns: notes in; rows: notes out. Click to move or remove a note";
pub const STEP_UP: &str = "Step Up";
pub const STEP_DOWN: &str = "Step Down";
pub const LEARN: &str = "Learn";
pub const LEARN_TIP: &str = "Hold keys: the first is the root, the others fill the shifts";
/// Of a scale, after a number.
pub const DEGREES_SHORT: &str = " sd";
pub const EQ_BAND_TIP: &str = "Click to edit the band, click again to turn it on or off";
pub const EQ_AUDITION: &str = "Audition Mode";
pub const EQ_AUDITION_TIP: &str = "Hold a handle to hear its band alone";
pub const EQ_EDIT_TIP: &str = "Channel whose curve is edited";

pub fn eq_band(n: usize) -> String {
    format!("Band {n}")
}

pub fn eq_handle(n: usize) -> String {
    format!("Handle {n}")
}

pub fn eq_edit(channel: &str) -> String {
    format!("Edit {channel}")
}

pub const SAMPLE: &str = "Sample";
pub const LOAD_SAMPLE: &str = "Load Sample…";
pub const LOAD_SAMPLE_TIP: &str = "Or drop an audio file here";
pub const UNDO_LOAD_SAMPLE: &str = "Load Sample";
pub const UNDO_SAMPLE: &str = "Change Sample";
pub const NORMALIZE: &str = "Normalize Volume";
pub const ZOOM_OUT_SAMPLE: &str = "Show the Whole Sample";
pub const SAMPLER_MODE_TIP: &str = "How the sample is played";
pub const PAGE_TIP: &str = "Show these controls";
pub const SYNTH_WAVE: &str = "One cycle of the oscillators";
pub const PAGE_SAMPLE: &str = "Sample";
pub const PAGE_AMP: &str = "Amp";
pub const PAGE_FILTER: &str = "Filter";
pub const PAGE_PITCH: &str = "Pitch";
pub const PAGE_LFO: &str = "LFO";
pub const PAGE_GLOBAL: &str = "Global";
pub const PAGE_OSC: &str = "Osc";
pub const PAGE_ENV: &str = "Env";
pub const PAGE_MOD: &str = "Mod";
pub const NOT_ON_AUDIO: &str = "Samples play on MIDI tracks";

pub fn sampler_mode(name: &str) -> String {
    format!("{name} Mode")
}

pub fn page(name: &str) -> String {
    format!("{name} page")
}

pub const CHAIN: &str = "Chain";
pub const CHAIN_SOLO: &str = "Chain Solo";
pub const CANCEL: &str = "Cancel";
/// While a file dialog of the system is open.
pub const CHOOSING: &str = "Choose in the window that opened…";
pub const YES: &str = "Yes";
pub const NO: &str = "No";
pub const REMOVE: &str = "Remove";
pub const MULTI: &str = "Multi";
pub const PAD_OVERVIEW: &str = "Pad Overview";
pub const PAD_OVERVIEW_TIP: &str = "Drag to show other pads";
pub const PAD_MUTE: &str = "Mute";
pub const PREVIEW_PAD: &str = "Preview";
pub const SHOW_PADS: &str = "Show or hide the pads";
pub const UNDO_SWAP_PADS: &str = "Swap Pads";
pub const UNDO_LAYER_PADS: &str = "Layer Pads";
pub const CHAIN_IO: &str = "I/O";
pub const CHAIN_IO_TIP: &str = "Show what each chain receives and plays";
pub const CHAIN_SENDS: &str = "Sends";
pub const CHAIN_SENDS_TIP: &str = "Show the sends to the return chains";
pub const RECEIVE: &str = "Receive";
pub const ALL_NOTES: &str = "All";
pub const PLAY_NOTE: &str = "Play";
pub const CHOKE: &str = "Choke";
pub const NO_CHOKE: &str = "None";
pub const UNDO_CHAIN_IO: &str = "Change Chain Notes";
pub const RETURN_CHAINS: &str = "Returns";
pub const CREATE_RETURN: &str = "Create Return Chain";
pub const SLICE_TO_TRACK: &str = "Slice to New MIDI Track";
pub const SLICE_TO_TRACK_MENU: &str = "Slice to New MIDI Track…";
pub const ONE_SLICE_PER: &str = "Create one slice per";
pub const SLICE_BY: &str = "Slicing";
pub const BY_TRANSIENT: &str = "Transient";
pub const BY_MARKER: &str = "Warp Marker";
pub const PRESERVE_TIMING: &str = "Preserve Warped Timing";
pub const PRESERVE_TIMING_TIP: &str = "Off: the slices play the file as it was recorded";
pub const TOO_MANY_SLICES: &str = "A rack holds 128 slices at most: choose longer ones, or a shorter clip";
pub const SLICE: &str = "Slice";

pub fn slices(n: usize) -> String {
    if n == 1 { "1 slice".to_owned() } else { format!("{n} slices") }
}

pub fn slice(n: usize) -> String {
    format!("Slice {n}")
}

pub fn pad(key: &str, name: Option<&str>) -> String {
    name.map_or_else(|| format!("Pad {key}"), |n| format!("Pad {key} {n}"))
}

pub fn send_to(k: usize) -> String {
    format!("Send {}", char::from(b'a' + k as u8))
}

pub fn return_chain(k: usize) -> String {
    format!("Return {}", char::from(b'a' + k as u8))
}

/// What General MIDI plays with a note.
pub fn percussion(note: u8) -> Option<&'static str> {
    const NAMES: [&str; 47] = [
        "Acoustic Bass Drum",
        "Bass Drum 1",
        "Side Stick",
        "Acoustic Snare",
        "Hand Clap",
        "Electric Snare",
        "Low Floor Tom",
        "Closed Hi-Hat",
        "High Floor Tom",
        "Pedal Hi-Hat",
        "Low Tom",
        "Open Hi-Hat",
        "Low-Mid Tom",
        "Hi-Mid Tom",
        "Crash Cymbal 1",
        "High Tom",
        "Ride Cymbal 1",
        "Chinese Cymbal",
        "Ride Bell",
        "Tambourine",
        "Splash Cymbal",
        "Cowbell",
        "Crash Cymbal 2",
        "Vibraslap",
        "Ride Cymbal 2",
        "Hi Bongo",
        "Low Bongo",
        "Mute Hi Conga",
        "Open Hi Conga",
        "Low Conga",
        "High Timbale",
        "Low Timbale",
        "High Agogo",
        "Low Agogo",
        "Cabasa",
        "Maracas",
        "Short Whistle",
        "Long Whistle",
        "Short Guiro",
        "Long Guiro",
        "Claves",
        "Hi Wood Block",
        "Low Wood Block",
        "Mute Cuica",
        "Open Cuica",
        "Mute Triangle",
        "Open Triangle",
    ];
    NAMES.get(usize::from(note.checked_sub(35)?)).copied()
}

pub const CREATE_CHAIN: &str = "Create Chain";
pub const DELETE_CHAIN: &str = "Delete Chain";
pub const DUPLICATE_CHAIN: &str = "Duplicate Chain";
pub const MOVE_CHAIN: &str = "Move Chain";
pub const PASTE_CHAIN: &str = "Paste Chain";
pub const NO_CHAIN: &str = "Drop devices here to create a chain";
pub const SHOW_DEVICES: &str = "Show or hide the devices";
pub const SHOW_CHAINS: &str = "Show or hide the chain list";
pub const SHOW_MACROS: &str = "Show or hide the macro controls";
pub const SHOW_VARIATIONS: &str = "Show or hide the macro variations";
pub const MAP: &str = "Map";
pub const MAP_TIP: &str = "Pick a parameter of the rack, then the macro that moves it";
pub const MAP_TO: &str = "Map to Macro";
pub const UNMAP: &str = "Unmap from Macro";
pub const MAP_MIN: &str = "Minimum";
pub const MAP_MAX: &str = "Maximum";
pub const NO_MAPS: &str = "Pick a parameter of the rack, then click a macro";
pub const RANDOMIZE_MACROS: &str = "Randomize Macros";
pub const MORE_MACROS: &str = "Show one more macro";
pub const FEWER_MACROS: &str = "Show one macro less";
pub const NO_RANDOM: &str = "Exclude from Randomization";
pub const NO_VARIATION: &str = "Exclude from Variations";
pub const NEW_VARIATION: &str = "New Variation";
pub const OVERWRITE_VARIATION: &str = "Overwrite Variation";
pub const DELETE_VARIATION: &str = "Delete Variation";
pub const UNDO_RECALL: &str = "Launch Variation";
pub const UNDO_MACRO: &str = "Change Macro";
pub const UNDO_MAP: &str = "Change Macro Mapping";
pub const UNDO_COLOR: &str = "Change Color";
pub const UNDO_RENAME: &str = "Rename";
pub const UNDO_ZONE: &str = "Change Zone";
pub const UNDO_SELECTOR: &str = "Change Chain Selector";
pub const ZONE_KEY: &str = "Key";
pub const ZONE_VEL: &str = "Vel";
pub const ZONE_CHAIN: &str = "Chain";
pub const KEY_ZONES: &str = "Show the key zones";
pub const VELOCITY_ZONES: &str = "Show the velocity zones";
pub const CHAIN_ZONES: &str = "Show the chain select zones";
pub const KEY_ZONE: &str = "Key Zone";
pub const VELOCITY_ZONE: &str = "Velocity Zone";
pub const CHAIN_ZONE: &str = "Chain Select Zone";
pub const AUTO: &str = "Auto";
pub const AUTO_SELECT: &str = "Auto Select";
pub const AUTO_SELECT_TIP: &str = "Show the chain that sounds";
pub const SPREAD_EQUALLY: &str = "Distribute Ranges Equally";
pub const SPREAD_ONE: &str = "Distribute as Single Values";
pub const GROUP_DEVICES: &str = "Group";
pub const GROUP_TO_DRUM_RACK: &str = "Group to Drum Rack";
pub const UNGROUP_DEVICES: &str = "Ungroup";
pub const DEVICE_REFUSED: &str = "This device cannot go there";

/// A place where something goes.
pub fn to(what: &str, place: &str) -> String {
    format!("{what} to {place}")
}

pub fn chain(name: &str) -> String {
    format!("Chain {name}")
}

pub fn variation(n: usize) -> String {
    format!("Variation {n}")
}

pub fn recall(name: &str) -> String {
    format!("Launch {name}")
}

pub fn macro_label(n: usize, name: &str) -> String {
    if name == macro_number(n) { name.to_owned() } else { format!("Macro {n}: {name}") }
}

pub fn map_macro(n: usize) -> String {
    format!("Map to Macro {n}")
}

pub fn map_parameter(name: &str) -> String {
    format!("Pick {name}")
}

pub fn macro_number(n: usize) -> String {
    format!("Macro {n}")
}

pub const DEVICE_ACTIVATOR: &str = "Device Activator";
pub const PLUGIN_WINDOW: &str = "Plug-in window";
pub const SHOW_PARAMETERS: &str = "Show parameters";
pub const CONFIGURE: &str = "Configure";
pub const CONFIGURE_TIP: &str =
    "Choose the parameters: those moved in the plug-in's window are added, drag to order, Delete to remove";
pub const CONFIGURE_EMPTY: &str = "Click Configure, then move a control in the plug-in's window";
pub const CONFIGURE_NOW: &str = "Move a control in the plug-in's window to add it here";
pub const PRESETS: &str = "Presets";
pub const LOAD_PRESET: &str = "Load Preset...";
pub const SAVE_PRESET: &str = "Save Preset...";
pub const COMPARE: &str = "A/B";
pub const COMPARE_TIP: &str = "Compare two versions of this device's settings";
pub const COPY_TO_OTHER: &str = "Copy to the Other Version";
pub const XY_PAD: &str = "X-Y pad";
pub const AXIS_X: &str = "X axis";
pub const AXIS_Y: &str = "Y axis";
pub const NO_PARAMETER: &str = "None";
pub const SIDECHAIN: &str = "Sidechain";
pub const SIDECHAIN_SOURCE: &str = "Sidechain source";
pub const SIDECHAIN_TAP: &str = "Sidechain tap point";
pub const SIDECHAIN_GAIN: &str = "Sidechain gain";
pub const SIDECHAIN_MIX: &str = "Sidechain mix";
pub const SIDECHAIN_MUTE: &str = "Mute sidechain source";
pub const MIX: &str = "Mix";
pub const MUTE: &str = "Mute";
pub const LEVEL: &str = "Level";
pub const CHAIN_INPUT: &str = "Chain input level";
pub const PLUGIN_MISSING: &str = "This plug-in is not installed. Its settings are kept.";
pub const PLUGIN_FAULTY: &str = "This plug-in produced invalid audio and was silenced.";
pub const RESTART: &str = "Restart";
pub const UNDO_ADD_DEVICE: &str = "Add Device";
pub const UNDO_DELETE_DEVICE: &str = "Delete Device";
pub const UNDO_MOVE_DEVICE: &str = "Move Device";
pub const UNDO_COPY_DEVICE: &str = "Copy Device";
pub const UNDO_DEVICE_ACTIVATOR: &str = "Toggle Device";
pub const UNDO_PARAMETER: &str = "Change Parameter";
pub const UNDO_PLUGIN_CHANGE: &str = "Change Plug-in Settings";
pub const UNDO_LOAD_PRESET: &str = "Load Preset";
pub const UNDO_COMPARE: &str = "Switch A/B";
pub const UNDO_CONFIGURE: &str = "Configure Parameters";
pub const UNDO_SIDECHAIN: &str = "Change Sidechain";
pub const TAB_PLUGINS: &str = "Plug-ins";
pub const SYSTEM_FOLDERS: &str = "Use the system's plug-in folders";
pub const VST3_FOLDER: &str = "VST3 custom folder";
pub const VST2_FOLDER: &str = "VST2 custom folder";
pub const CHOOSE: &str = "Choose...";
pub const CLEAR: &str = "Clear";
pub const RESCAN: &str = "Rescan";
pub const RESCAN_TIP: &str = "Looks for new and changed plug-ins. With Alt held, examines all of them again";
pub const SET_ASIDE: &str = "Set aside";
pub const RETRY: &str = "Retry";
pub const SCAN_CRASHED: &str = "crashed";
pub const SCAN_TIMEOUT: &str = "did not answer in time";
pub const MULTIPLE_WINDOWS: &str = "Multiple plug-in windows";
pub const HIDE_WINDOWS: &str = "Hide plug-in windows of tracks that are not selected";
pub const AUTO_OPEN: &str = "Open the window of a plug-in when it is added";

pub fn scanning(n: usize, of: usize) -> String {
    format!("Scanning plug-ins: {n} of {of}")
}

pub fn plugins_found(n: usize) -> String {
    format!("{n} plug-ins")
}

pub fn plugin_output(device: &str, bus: usize) -> String {
    format!("{device}: output {}", bus + 1)
}

pub fn plugin_failed(why: &str) -> String {
    format!("This plug-in could not be used: {why}")
}

// Clip View.
pub const CLIP_VIEW: &str = "Clip";
pub const CLIP_VIEW_TIP: &str = "Show or hide the Clip View";
pub const NO_CLIP: &str = "Select a clip to see its properties";
pub const CLIP_ACTIVATOR: &str = "Clip Activator";
pub const CLIP_COLOR: &str = "Clip color";
pub const CLIP_NAME: &str = "Clip name";
pub const CLIP_START: &str = "Start";
pub const CLIP_END: &str = "End";
pub const CLIP_START_FIELDS: [&str; 3] = ["Start: minutes", "Start: seconds", "Start: milliseconds"];
pub const CLIP_END_FIELDS: [&str; 3] = ["End: minutes", "End: seconds", "End: milliseconds"];
pub const SET: &str = "Set";
pub const SET_TIP: &str = "Set to the playback position, or to the insert marker when stopped";
pub const CLIP_START_BEATS: [&str; 3] = ["Start: bar", "Start: beat", "Start: sixteenth"];
pub const CLIP_LOOP_START_BEATS: [&str; 3] = ["Loop position: bar", "Loop position: beat", "Loop position: sixteenth"];
pub const CLIP_LOOP_LENGTH: [&str; 3] =
    ["Loop length: clip bars", "Loop length: clip beats", "Loop length: clip sixteenths"];
pub const CLIP_LOOP: &str = "Loop";
pub const CLIP_LOOP_TIP: &str = "Repeat the loop over the length of the clip";
pub const CLIP_LOOP_START: &str = "Position";
pub const CLIP_LOOP_LEN: &str = "Length";
pub const UNDO_CLIP_LOOP: &str = "Change Clip Loop";
pub const CLIP_END_BEATS: [&str; 3] = ["End: bar", "End: beat", "End: sixteenth"];
pub const TRANSPOSITION: &str = "Transposition";
pub const SAMPLE_OFFSET: &str = "Sample Offset";
pub const NO_TRANSIENTS: &str = "No transient to quantize here";
pub const UNDO_QUANTIZE_AUDIO: &str = "Quantize Audio";
pub const LEAD_ROW: &str = "Tempo";
pub const FOLLOW_TEMPO: &str = "Follow";
pub const FOLLOW_TEMPO_TIP: &str = "The clip follows the song's tempo";
pub const LEAD_TEMPO: &str = "Lead";
pub const LEAD_TIP: &str = "The song follows the clip's tempo";
pub const UNDO_LEAD: &str = "Change Tempo Leader";
pub const UNFOLLOW_TEMPO: &str = "Unfollow Tempo Automation";
pub const TEMPO_IS_EXTERNAL: &str = "The tempo follows the clock of another machine";
pub const LEAD_IS_OFF: &str = "No clip leads the tempo while it follows a clock";
pub const EXTERNAL_SYNC: &str = "External Sync";
pub const EXTERNAL_SYNC_TIP: &str = "Follow the transport and the tempo of the MIDI clock";
pub const SYNC_RECEIVES: &str = "A clock is received";
pub const SYNC_SENDS: &str = "A clock is sent";
pub const SYNC: &str = "Sync";
pub const SYNC_IN_TIP: &str = "The clock of this port can be followed: turn on External Sync in the control bar";
pub const SYNC_OUT_TIP: &str = "This port is given the clock of the song";
pub const CLOCK_TYPE: &str = "MIDI Clock Type";
pub const CLOCK_SONG: &str = "Song";
pub const CLOCK_PATTERN: &str = "Pattern";
pub const CLOCK_TYPE_TIP: &str =
    "Song: tells the position. Pattern: starts on the next bar, for machines that know no position.";
pub const CLOCK_DELAY: &str = "MIDI Clock Sync Delay";
pub const CLOCK_DELAY_TIP: &str = "Added to the clock that is sent; negative to send it earlier";
pub const TEMPO_IS_LED: &str = "The tempo follows the clips set to Lead";
pub const WARP: &str = "Warp";
pub const WARP_TIP: &str = "Follow the song's tempo";
pub const WARP_MODE: &str = "Mode";
pub const WARP_MODE_TIP: &str = "Warp mode";
pub const UNDO_WARP_MODE: &str = "Change Warp Mode";
pub const MIXED: &str = "Mixed";

pub fn warp_mode(m: nova_core::warp::WarpMode) -> &'static str {
    use nova_core::warp::WarpMode;
    match m {
        WarpMode::Beats => "Beats",
        WarpMode::Tones => "Tones",
        WarpMode::Texture => "Texture",
        WarpMode::RePitch => "Re-Pitch",
        WarpMode::Complex => "Complex",
        WarpMode::ComplexPro => "Complex Pro",
    }
}

pub const SHORT_SAMPLES: &str = "Loop/Warp Short Samples";
pub const LONG_SAMPLES: &str = "Auto-Warp Long Samples";
pub const DEFAULT_WARP_MODE: &str = "Default Warp Mode";

pub fn short_samples(v: nova_engine::auto_warp::ShortSamples) -> &'static str {
    use nova_engine::auto_warp::ShortSamples;
    match v {
        ShortSamples::Auto => "Auto",
        ShortSamples::UnwarpedOneShot => "Unwarped One-Shot",
        ShortSamples::WarpedOneShot => "Warped One-Shot",
        ShortSamples::WarpedLoop => "Warped Loop",
    }
}

pub const SAMPLE_EDITOR: &str = "Sample Editor";
pub const UNDO_WARP_MARKERS: &str = "Edit Warp Markers";
pub const UNDO_TRANSIENTS: &str = "Edit Transients";
pub const INSERT_WARP_MARKER: &str = "Insert Warp Marker";
pub const DELETE_WARP_MARKER: &str = "Delete Warp Marker";
pub const INSERT_TRANSIENT: &str = "Insert Transient";
pub const DELETE_TRANSIENT: &str = "Delete Transient";
pub const RESET_TRANSIENTS: &str = "Reset Transients";
pub const SET_ZERO_HERE: &str = "Set 1.1.1 Here";
pub const WARP_FROM_HERE: &str = "Warp From Here";
pub const WARP_FROM_HERE_STRAIGHT: &str = "Warp From Here (Straight)";
pub const NO_BEATS: &str = "No beat was found from here";

pub fn warp_from_here_at(bpm: f64) -> String {
    format!("Warp From Here (Start At {bpm:.2} BPM)")
}

pub fn warp_bpm_from_here(bpm: f64) -> String {
    format!("Warp {bpm:.2} BPM From Here")
}

pub fn warp_as_loop(selection: bool, bars: u32) -> String {
    format!("Warp {} as {bars}-Bar Loop", if selection { "Selection" } else { "Sample" })
}

pub const PRESERVE: &str = "Preserve";
pub const PRESERVE_TIP: &str = "Preserve: where the sound is cut";

pub fn preserve(v: nova_core::warp::Preserve) -> String {
    match v {
        nova_core::warp::Preserve::Transients => "Transients".to_owned(),
        nova_core::warp::Preserve::Division(1) => "1 Bar".to_owned(),
        nova_core::warp::Preserve::Division(n) => format!("1/{n}"),
    }
}

pub const TRANSIENT_LOOP: &str = "Loop";
pub const TRANSIENT_LOOP_TIP: &str = "Transient loop mode: what fills the time a segment is too short for";
pub const TRANSIENT_ENVELOPE: &str = "Transient envelope";

pub fn transient_loop(v: nova_core::warp::TransientLoop) -> &'static str {
    use nova_core::warp::TransientLoop;
    match v {
        TransientLoop::Off => "Off",
        TransientLoop::Forward => "Forward",
        TransientLoop::BackAndForth => "Back-and-Forth",
    }
}

pub const GRAIN: &str = "Grain";
pub const GRAIN_SIZE: &str = "Grain size";
pub const FLUX: &str = "Flux";
pub const FLUCTUATION: &str = "Fluctuation";
pub const FORMANTS: &str = "Formants";
pub const FORMANT_ENVELOPE: &str = "Envelope";
pub const FORMANT_ENVELOPE_TIP: &str = "Formant envelope";
pub const PITCH: &str = "Pitch";
pub const DETUNE: &str = "Detune";
pub const UNDO_PITCH: &str = "Transpose Clip";

pub fn semitones(v: i32) -> String {
    if v == 0 { "0 st".to_owned() } else { format!("{v:+} st") }
}

pub fn cents(v: i32) -> String {
    if v == 0 { "0 ct".to_owned() } else { format!("{v:+} ct") }
}

pub const CLIP_BPM: &str = "BPM";
pub const CLIP_BPM_LABEL: &str = "Clip tempo";
pub const HALVE_BPM: &str = "Halve the clip tempo";
pub const DOUBLE_BPM: &str = "Double the clip tempo";
pub const UNDO_STRETCH: &str = "Stretch Clip";
pub const UNDO_WARP: &str = "Toggle Warp";
pub const UNDO_CLIP_BPM: &str = "Change Clip Tempo";
pub const GAIN: &str = "Gain";
pub const CLIP_GAIN: &str = "Clip gain";
pub const DB: &str = "dB";
pub const CROP_SAMPLE: &str = "Crop Sample";
pub const REPLACE_FILE: &str = "Replace File...";
pub const AUDIO_FILES: &str = "Audio files";
pub const UNDO_RENAME_CLIP: &str = "Rename Clip";
pub const UNDO_CLIP_COLOR: &str = "Change Clip Color";
pub const UNDO_CLIP_REGION: &str = "Change Clip Start/End";
pub const UNDO_CLIP_GAIN: &str = "Change Clip Gain";
pub const UNDO_CROP_SAMPLE: &str = "Crop Sample";
pub const UNDO_REPLACE_FILE: &str = "Replace File";

pub fn clips_selected(n: usize) -> String {
    format!("{n} clips")
}

pub fn color_name(i: u8) -> String {
    format!("Color {}", i + 1)
}

pub fn file_format(rate: u32, channels: u16) -> String {
    let ch = match channels {
        1 => "mono".to_owned(),
        2 => "stereo".to_owned(),
        n => format!("{n} channels"),
    };
    format!("{:.1} kHz, {ch}", rate as f32 / 1000.0)
}

pub fn saved(path: &str) -> String {
    format!("Saved {path}")
}

pub fn decoding(n: usize) -> String {
    format!("Analyzing {n} file(s)")
}
pub const SAVE_CHANGES: &str = "Save changes to the current project before closing it?";

pub const FILE_MENU: &str = "File";
pub const NEW_PROJECT: &str = "New";
pub const OPEN_PROJECT: &str = "Open…";
pub const SAVE_PROJECT: &str = "Save";
pub const DONT_SAVE: &str = "Don't Save";
pub const SAVE_PROJECT_AS: &str = "Save As…";
pub const PROGRESS: &str = "Progress";
pub const CANCELLED: &str = "Cancelled";
pub const WORK_FAILED: &str = "This could not be done";

pub const EXPORT_AUDIO: &str = "Export Audio…";
pub const EXPORT: &str = "Export";
pub const EXPORTING: &str = "Exporting";
pub const EXPORTED: &str = "Exported";
pub const RENDERED_TRACK: &str = "Rendered Track";
pub const ALL_TRACKS: &str = "All Individual Tracks";
pub const SELECTED_TRACKS: &str = "Selected Tracks Only";
pub const RENDER_START: &str = "Render Start";
pub const RENDER_LENGTH: &str = "Render Length";
pub const RENDER_START_PARTS: [&str; 3] = ["Render Start Bar", "Render Start Beat", "Render Start Sixteenth"];
pub const RENDER_LENGTH_PARTS: [&str; 3] = ["Render Length Bars", "Render Length Beats", "Render Length Sixteenths"];
pub const SELECTION: &str = "Selection";
pub const LOOP_BRACE: &str = "Loop Brace";
pub const WHOLE_SONG: &str = "Whole Song";
pub const INCLUDE_EFFECTS: &str = "Include Return and Main Effects";
pub const INCLUDE_EFFECTS_TIP: &str = "Each track is rendered through the returns it sends to and the devices of Main";
pub const RENDER_AS_LOOP: &str = "Render as Loop";
pub const RENDER_AS_LOOP_TIP: &str = "What still sounds at the end is heard at the start";
pub const CONVERT_TO_MONO: &str = "Convert to Mono";
pub const NORMALIZE_EXPORT: &str = "Normalize";
pub const EXPORT_RATE: &str = "Export Sample Rate";
pub const EXPORT_DEPTH: &str = "Export Bit Depth";
pub const DITHER: &str = "Dither";

pub fn hertz(rate: u32) -> String {
    format!("{rate} Hz")
}

pub fn format(f: nova_io::encode::Format) -> &'static str {
    use nova_io::encode::Format;
    match f {
        Format::Wav => "WAV",
        Format::Aiff => "AIFF",
        Format::Flac => "FLAC",
    }
}

pub fn dither(d: nova_io::encode::Dither) -> &'static str {
    use nova_io::encode::Dither;
    match d {
        Dither::None => "No Dither",
        Dither::Rectangular => "Rectangular",
        Dither::Triangular => "Triangular",
    }
}

pub fn lufs(v: f64) -> String {
    if v.is_finite() { format!("{v:.1} LUFS") } else { "Silent".to_owned() }
}

pub fn true_peak(v: f64) -> String {
    if v.is_finite() { format!("peak {v:.1} dBTP") } else { String::new() }
}

pub fn clipped(peak: &str) -> String {
    format!("{peak}, clipped")
}

pub const NEW_FROM_TEMPLATE: &str = "New from Template";
pub const SAVE_COPY: &str = "Save a Copy…";
pub const SAVE_DEFAULT: &str = "Save as Default Project";
pub const SAVE_TEMPLATE: &str = "Save as Template…";
pub const NO_TEMPLATE: &str = "No template yet";
pub const COLLECT_ALL: &str = "Collect All and Save…";
pub const COLLECT_TIP: &str = "The files of the project are copied into its folder, which can then be moved.";
pub const COLLECTING: &str = "Copying the files of the project";
pub const FROM_ELSEWHERE: &str = "Files from elsewhere";
pub const FROM_LIBRARY: &str = "Files from the User Library";
pub const OK: &str = "OK";
pub const LIBRARY: &str = "Library";
pub const USER_LIBRARY: &str = "User Library";
pub const CHOOSE_FOLDER: &str = "Choose Folder…";
pub const OFFLINE: &str = "Offline";
pub const MISSING_FILES: &str = "Missing Files";
pub const MISSING_TIP: &str = "Their clips are silent. Click to look for them.";
pub const SEARCH_FOLDER: &str = "Search Folder…";
pub const SEARCH_FOLDER_TIP: &str = "Looks for all of them in a folder and those inside it";
pub const SEARCHING: &str = "Searching…";
pub const NOTHING_MISSING: &str = "Every file is there";
pub const LOCATE: &str = "Locate…";
pub const APP_NAME: &str = "Nova";

pub fn missing(n: usize) -> String {
    if n == 1 { "1 media file is missing".to_owned() } else { format!("{n} media files are missing") }
}

pub fn candidates(n: usize) -> String {
    format!("{n} candidates")
}

pub fn files_of(n: usize, bytes: u64) -> String {
    format!("{n} ({:.1} MB)", bytes as f64 / 1e6)
}

pub fn window_title(name: Option<&str>, changed: bool) -> String {
    format!("{}{} - {APP_NAME}", name.unwrap_or(UNTITLED), if changed { "*" } else { "" })
}

pub const FREEZE_TRACK: &str = "Freeze Track";
pub const UNFREEZE_TRACK: &str = "Unfreeze Track";
pub const BOUNCE_IN_PLACE: &str = "Bounce Track in Place";
pub const BOUNCE_GROUP_IN_PLACE: &str = "Bounce Group in Place";
pub const BOUNCE_TO_NEW: &str = "Bounce to New Track";
pub const PASTE_BOUNCED: &str = "Paste Bounced Audio";
pub const FREEZING: &str = "Freezing";
pub const BOUNCING: &str = "Bouncing";
pub const FROZEN: &str = "Frozen";
pub const TRACK_IS_FROZEN: &str = "This track is frozen. Unfreeze it to edit its clips and devices.";
pub const NOTHING_TO_FREEZE: &str = "Only tracks with clips can be frozen.";
pub const NOTHING_TO_BOUNCE: &str = "There is nothing to bounce here.";
pub const NOTHING_COPIED: &str = "Copy clips first: their tracks must still be there.";
pub const TRACK_IS_TIED: &str = "Other tracks take their signal or notes from inside this track, or play it.";

pub fn bounced(name: &str) -> String {
    format!("{name} (Bounce)").trim_start().to_owned()
}

// The browser.
pub const BROWSER: &str = "Browser";
pub const BROWSER_TIP: &str = "Show or hide the browser";
pub const BROWSER_BACK: &str = "Previous Search";
pub const BROWSER_FORWARD: &str = "Next Search";
pub const BROWSER_MENU: &str = "Browser Options";
pub const SEARCH_BROWSER: &str = "Search";
pub const FILTERS: &str = "Filters";
pub const FILTERS_TIP: &str = "Filter by tags. Tags of one group add up; tags of different groups narrow the list.";
pub const FILTER: &str = "Filter";
pub const NO_TAGS: &str = "Nothing here has tags.";
pub const COLLECTIONS: &str = "Collections";
pub const ALL: &str = "All";
pub const SOUNDS: &str = "Sounds";
pub const DRUMS: &str = "Drums";
pub const INSTRUMENTS: &str = "Instruments";
pub const AUDIO_EFFECTS: &str = "Audio Effects";
pub const MIDI_EFFECTS: &str = "MIDI Effects";
pub const EFFECTS: &str = "Effects";
pub const PLUGINS: &str = "Plug-Ins";
pub const CLIPS: &str = "Clips";
pub const SAMPLE_FILES: &str = "Samples";
pub const PLACES: &str = "Places";
pub const CURRENT_PROJECT: &str = "Current Project";
pub const ADD_FOLDER: &str = "Add Folder…";
pub const REMOVE_FOLDER: &str = "Remove from Sidebar";
pub const BROWSE: &str = "Browse";
pub const EMPTY_COLLECTION: &str = "Nothing has this color yet. Pick items and press its number, from 1 to 7.";
pub const NOTHING_FOUND: &str = "Nothing here.";
pub const UNKNOWN_VENDOR: &str = "Unknown";
pub const SORT_BY: &str = "Sort by";
pub const SORT_NAME: &str = "Name";
pub const SORT_TYPE: &str = "Type";
pub const SORT_LENGTH: &str = "Length";
pub const SORT_MODIFIED: &str = "Date Modified";
pub const TAG_EDITOR: &str = "Tag Editor";
pub const TAG: &str = "Tag";
pub const TAGS_OF_USER: &str = "User";
pub const TAG_MIDI_CLIP: &str = "Clip/MIDI";
pub const TAG_AUDIO_CLIP: &str = "Clip/Audio";
pub const NEW_TAG: &str = "New tag";
pub const ADD_TAG: &str = "Add Tag";
pub const EDIT_TAGS: &str = "Edit Tags";
pub const PICK_TO_TAG: &str = "Pick items to see and change their tags.";
pub const ADD_LABEL: &str = "Add Label…";
pub const RENAME_COLLECTION: &str = "Rename Collection";
pub const LOAD: &str = "Load";
pub const IMPORT_TRACKS: &str = "Import Tracks";
pub const SHOW_IN_BROWSER: &str = "Show in Its Folder";
pub const HOT_SWAP: &str = "Hot-Swap";
pub const STOP_SWAPPING: &str = "Leave Hot-Swap";
pub const CANNOT_SWAP: &str = "This cannot take the place of the device.";
pub const NOT_A_PRESET: &str = "not a preset";
pub const NOT_A_CLIP: &str = "there is no clip in it";
pub const SAVE_TO_LIBRARY: &str = "Save to User Library…";
pub const SAVE_PRESET_AS: &str = "Name of the preset";
pub const SAVE_CLIP_AS: &str = "Name of the clip";
pub const SAVE_DEFAULT_CLIP: &str = "Save Default Clip";
pub const SAVE_DEFAULT_CLIP_TIP: &str = "New clips of this file will start with these settings";
pub const REPLACE: &str = "Replace";
pub const BROWSER_PREVIEW: &str = "Preview Items";
pub const BROWSER_PREVIEW_TIP: &str = "Hear sounds and clips when they are picked";
pub const RAW: &str = "Raw";
pub const RAW_TIP: &str = "Preview at the original tempo, at once";
pub const PREVIEW_VOLUME: &str = "Preview Volume";
pub const SILENT: &str = "-inf dB";
pub const NOTHING_HEARD: &str = "Preview Waveform";
pub const UNDO_ADD_CLIP: &str = "Add Clip";
pub const UNDO_IMPORT_TRACKS: &str = "Import Tracks";

pub fn collection(c: u8) -> &'static str {
    ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Pink"][usize::from(c.min(6))]
}

pub fn items(n: usize) -> String {
    format!("{n} items")
}

pub fn decibels(db: f32) -> String {
    format!("{db:.1} dB")
}

pub fn swapping(device: &str) -> String {
    format!("Hot-Swap: {device}")
}

pub fn format_tag(format: &str) -> String {
    format!("Format/{format}")
}

pub fn plugin_tag(category: &str) -> String {
    format!("Plug-In/{category}")
}

/// An action, or a kind of thing, and its name.
pub fn called(what: &str, name: &str) -> String {
    format!("{what} {name}")
}

/// Names of the actions, for the command palette and the shortcuts.
pub fn action(a: crate::keymap::Action) -> String {
    use crate::keymap::Action as A;
    match a {
        A::CommandPalette => "Command Palette".to_owned(),
        A::FullClipView => "Full-Size Clip View".to_owned(),
        A::MidiMap => MIDI_MAP_MODE.to_owned(),
        A::KeyMap => KEY_MAP_MODE.to_owned(),
        A::ApplyTool => "Apply MIDI Tool".to_owned(),
        A::GroovePool => "Show / Hide Groove Pool".to_owned(),
        A::InfoView => "Show / Hide Info View".to_owned(),
        A::PlayStop => "Play / Stop".to_owned(),
        A::Continue => "Continue from Stop Point".to_owned(),
        A::BackToStart => "Go to Start".to_owned(),
        A::Metronome => "Metronome".to_owned(),
        A::Undo => "Undo".to_owned(),
        A::Redo => "Redo".to_owned(),
        A::Settings => "Settings...".to_owned(),
        A::FullScreen => "Full Screen".to_owned(),
        A::ScaleUp => "Zoom In Window".to_owned(),
        A::ScaleDown => "Zoom Out Window".to_owned(),
        A::Split => "Split".to_owned(),
        A::Consolidate => "Consolidate / Join".to_owned(),
        A::Freeze => "Freeze / Unfreeze Tracks".to_owned(),
        A::BounceInPlace => "Bounce Track in Place".to_owned(),
        A::BounceToNew => "Bounce to New Track".to_owned(),
        A::PasteBounced => "Paste Bounced Audio".to_owned(),
        A::Duplicate => "Duplicate".to_owned(),
        A::Reverse => "Reverse".to_owned(),
        A::Deactivate => "Activate / Deactivate".to_owned(),
        A::Crop => "Crop".to_owned(),
        A::Fade => "Create Fade / Crossfade".to_owned(),
        A::Delete => "Delete".to_owned(),
        A::Copy => "Copy".to_owned(),
        A::Cut => "Cut".to_owned(),
        A::Paste => "Paste".to_owned(),
        A::SelectAll => "Select All".to_owned(),
        A::CutTime => "Cut Time".to_owned(),
        A::CopyTime => "Copy Time".to_owned(),
        A::PasteTime => "Paste Time".to_owned(),
        A::DuplicateTime => "Duplicate Time".to_owned(),
        A::DeleteTime => "Delete Time".to_owned(),
        A::InsertSilence => "Insert Silence".to_owned(),
        A::LoopSelection => "Loop Selection".to_owned(),
        A::NewAudioTrack => "Insert Audio Track".to_owned(),
        A::NewMidiTrack => "Insert MIDI Track".to_owned(),
        A::NewMidiClip => "Insert MIDI Clip".to_owned(),
        A::NewReturn => "Insert Return Track".to_owned(),
        A::GroupTracks => "Group".to_owned(),
        A::UngroupTracks => "Ungroup".to_owned(),
        A::Solo => "Solo".to_owned(),
        A::Arm => "Arm".to_owned(),
        A::ToggleBrowser => "Show / Hide Browser".to_owned(),
        A::FocusBrowser => "Go to Browser".to_owned(),
        A::SearchBrowser => "Search in Browser".to_owned(),
        A::BrowserBack => "Browser: Back".to_owned(),
        A::BrowserForward => "Browser: Forward".to_owned(),
        A::BrowserLoad => "Load Selected Item".to_owned(),
        A::BrowserListen => "Preview Selected Item".to_owned(),
        A::BrowserEscape => "Leave Search or Hot-Swap".to_owned(),
        A::HotSwap => "Hot-Swap".to_owned(),
        A::ToggleDeviceView => "Show / Hide Device View".to_owned(),
        A::SwapDetail => "Switch between Clip and Device View".to_owned(),
        A::TogglePad => "Drum Rack / Last Pad".to_owned(),
        A::PadsUp => "Pads Up".to_owned(),
        A::PadsDown => "Pads Down".to_owned(),
        A::PadRowUp => "Pads Up by One Row".to_owned(),
        A::PadRowDown => "Pads Down by One Row".to_owned(),
        A::PluginWindows => "Show / Hide Plug-in Windows".to_owned(),
        A::ComputerKeyboard => "Computer MIDI Keyboard".to_owned(),
        A::Record => "Arrangement Record".to_owned(),
        A::RecordOther => "Record without Starting Playback".to_owned(),
        A::CaptureMidi => "Capture MIDI".to_owned(),
        A::ToggleMixer => "Show / Hide Mixer".to_owned(),
        A::MixerIo => "Mixer: Show / Hide I/O".to_owned(),
        A::MixerSends => "Mixer: Show / Hide Sends".to_owned(),
        A::MixerReturns => "Mixer: Show / Hide Returns".to_owned(),
        A::Rename => "Rename".to_owned(),
        A::ZoomToSelection => "Zoom To Selection".to_owned(),
        A::ZoomBack => "Zoom Back".to_owned(),
        A::FitHeight => "Optimize Height".to_owned(),
        A::FitWidth => "Optimize Width".to_owned(),
        A::Unfold => "Unfold / Fold Track".to_owned(),
        A::UnfoldAll => "Unfold / Fold All Tracks".to_owned(),
        A::TrackTaller => "Taller Tracks".to_owned(),
        A::TrackShorter => "Shorter Tracks".to_owned(),
        A::GridNarrower => "Narrow Grid".to_owned(),
        A::GridWider => "Widen Grid".to_owned(),
        A::GridTriplet => "Triplet Grid".to_owned(),
        A::GridSnap => "Snap to Grid".to_owned(),
        A::GridFixed => "Fixed / Zoom-Adaptive Grid".to_owned(),
        A::Left => "Move Left".to_owned(),
        A::Right => "Move Right".to_owned(),
        A::ExtendLeft => "Extend Left".to_owned(),
        A::ExtendRight => "Extend Right".to_owned(),
        A::Up => "Move Up".to_owned(),
        A::Down => "Move Down".to_owned(),
        A::ExtendUp => "Extend Up".to_owned(),
        A::ExtendDown => "Extend Down".to_owned(),
        A::NextEdge => "Go to Next Edge or Note".to_owned(),
        A::PrevEdge => "Go to Previous Edge or Note".to_owned(),
        A::ToggleClipView => "Show / Hide Clip View".to_owned(),
        A::AutomationMode => "Automation Mode".to_owned(),
        A::ClearEnvelope => "Clear Envelope".to_owned(),
        A::ShowFades => "Show Fades while Held".to_owned(),
        A::DrawMode => "Draw Mode".to_owned(),
        A::FoldNotes => "Fold to Notes".to_owned(),
        A::FoldScale => "Fold to Scale".to_owned(),
        A::HighlightScale => "Highlight Scale".to_owned(),
        A::FocusMode => "Focus Mode".to_owned(),
        A::Quantize => "Quantize".to_owned(),
        A::QuantizeSettings => "Quantize Settings".to_owned(),
        A::InsertTransient => "Insert Transient".to_owned(),
        A::DeleteTransient => "Delete Transient".to_owned(),
        A::ShowTakeLanes => "Show / Hide Take Lanes".to_owned(),
        A::InsertTakeLane => "Insert Take Lane".to_owned(),
        A::AuditionTake => "Audition Take Lane".to_owned(),
        A::CopyToMain => "Copy Take to Main Lane".to_owned(),
        A::CutNotes => "Cut Notes while Held".to_owned(),
        A::FitNotes => "Fit Notes to Time Range".to_owned(),
        A::InvertSelection => "Invert Selection".to_owned(),
        A::Deselect => "Deselect".to_owned(),
        A::SwapSelection => "Switch between Time and Note Selection".to_owned(),
        A::NudgeLeft => "Nudge Left off the Grid".to_owned(),
        A::NudgeRight => "Nudge Right off the Grid".to_owned(),
        A::LengthenFree => "Lengthen off the Grid".to_owned(),
        A::ShortenFree => "Shorten off the Grid".to_owned(),
        A::NoteAbove => "Go to Note Above".to_owned(),
        A::NoteBelow => "Go to Note Below".to_owned(),
        A::OctaveUp => "Scroll Octave Up".to_owned(),
        A::OctaveDown => "Scroll Octave Down".to_owned(),
        A::DoubleLength => "Double Loop Length / Previous Take".to_owned(),
        A::HalveLength => "Halve Loop Length / Next Take".to_owned(),
        A::ZoomIn => "Zoom In Time Ruler".to_owned(),
        A::ZoomOut => "Zoom Out Time Ruler".to_owned(),
        A::Follow => "Follow Playback".to_owned(),
        A::New => "New Project".to_owned(),
        A::Open => "Open Project...".to_owned(),
        A::Save => "Save Project".to_owned(),
        A::SaveAs => "Save Project As...".to_owned(),
        A::Export => "Export Audio...".to_owned(),
        A::SaveCopy => "Save a Copy...".to_owned(),
        A::CollectAll => "Collect All and Save...".to_owned(),
        A::SaveDefault => "Save as Default Project".to_owned(),
        A::SaveTemplate => "Save as Template...".to_owned(),
        A::ItemColor(0) => "Remove Collection Colors".to_owned(),
        A::ItemColor(k) => format!("Assign to Collection {k}"),
        A::GlobalQuantization(q) => format!("Global Quantization: {}", crate::nav::quantization_label(q)),
    }
}

pub fn context(c: crate::keymap::Context) -> &'static str {
    use crate::keymap::Context as C;
    match c {
        C::Global => "Everywhere",
        C::Arrangement => "Arrangement",
        C::Clip => CLIP_VIEW,
        C::Device => DEVICE_VIEW,
        C::Browser => BROWSER,
    }
}

pub const TAB_SHORTCUTS: &str = "Shortcuts";
pub const PALETTE: &str = "Command Palette";
pub const PALETTE_HINT: &str = "Type a command";
pub const NO_COMMAND: &str = "No command has this name";
pub const RESET: &str = "Reset";
pub const RESET_ALL: &str = "Reset All";
pub const NO_SHORTCUT: &str = "None";
pub const PRESS_KEYS: &str = "Press keys...";
pub const PRESS_KEYS_TIP: &str = "Click, then press the new shortcut. Escape cancels, Backspace removes it.";
pub const FILTER_SHORTCUTS: &str = "Find a command";
pub const UNDO_REMOTE: &str = "Remote Mapping";
pub const EDIT_MIDI_MAP: &str = "Edit MIDI Map";
pub const EDIT_KEY_MAP: &str = "Edit Key Map";
pub const MIDI_MAP: &str = "MIDI";
pub const KEY_MAP: &str = "KEY";
pub const MIDI_MAP_MODE: &str = "MIDI Map Mode";
pub const KEY_MAP_MODE: &str = "Key Map Mode";
pub const MIDI_MAPPINGS: &str = "MIDI Mappings";
pub const KEY_MAPPINGS: &str = "Key Mappings";
pub const MIDI_MAP_TIP: &str = "Click a blue control, then move a knob or press a key of the controller. Hold two keys for all those between them.";
pub const KEY_MAP_TIP: &str = "Click a red control, then press a key of the computer. Escape ends, Delete removes.";
pub const NO_REMOTE_PORT: &str = "Turn on Remote for the port of your controller in the MIDI settings first.";
pub const MAP_END_TIP: &str = "In percent of the range when typed. The right button inverts the two ends.";
pub const INVERT_RANGE: &str = "Invert Range";
pub const MAP_MODE: &str = "Controller Type";
pub const TRANSPORT: &str = "Transport";
pub const TAKEOVER: &str = "Takeover Mode";
pub const REMOTE: &str = "Remote";
pub const TRACK: &str = "Track";
pub const REMOTE_TIP: &str = "This port moves the controls mapped to it";
pub const REMOTE_OUT_TIP: &str = "This port is told where the mapped controls are, for lights and motors";

pub fn takeover(t: nova_core::remote::Takeover) -> &'static str {
    use nova_core::remote::Takeover as T;
    match t {
        T::None => "None",
        T::PickUp => "Pick-Up",
        T::Scaling => "Value Scaling",
    }
}

pub fn how(h: nova_core::remote::How) -> &'static str {
    use nova_core::remote::How as H;
    match h {
        H::Absolute => "Absolute",
        H::Absolute14 => "Absolute (14 bit)",
        H::SignedBit => "Relative (Signed Bit)",
        H::SignedBit2 => "Relative (Signed Bit 2)",
        H::BinOffset => "Relative (Bin Offset)",
        H::TwosComplement => "Relative (2's Comp.)",
    }
}

pub fn mapped_by(b: &nova_core::remote::By) -> String {
    use nova_core::midi::key_name;
    use nova_core::remote::By;
    match b {
        By::Key(k) => k.clone(),
        By::Notes(c, lo, hi) if lo == hi => format!("{} {}", c + 1, key_name(*lo)),
        By::Notes(c, lo, hi) => format!("{} {}..{}", c + 1, key_name(*lo), key_name(*hi)),
        By::Control(c, n) => format!("{} CC{n}", c + 1),
        By::Bend(c) => format!("{} Bend", c + 1),
    }
}

pub fn remote_button(b: nova_core::remote::Button) -> &'static str {
    use nova_core::remote::Button as B;
    match b {
        B::Play => PLAY,
        B::Stop => STOP,
        B::Record => RECORD,
        B::Overdub => OVERDUB,
        B::AutomationArm => AUTOMATION_ARM,
        B::ReEnable => RE_ENABLE_AUTOMATION,
        B::Capture => CAPTURE_MIDI,
        B::Metronome => METRONOME,
        B::Tap => TAP,
        B::Loop => LOOP,
        B::PunchIn => PUNCH_IN,
        B::PunchOut => PUNCH_OUT,
        B::PreviousLocator => PREV_LOCATOR,
        B::SetLocator => SET_LOCATOR,
        B::NextLocator => NEXT_LOCATOR,
        B::Follow => FOLLOW,
    }
}

pub const TAB_TRANSFORM: &str = "Transform";
pub const TAB_GENERATE: &str = "Generate";
pub const MIDI_TOOL: &str = "MIDI Tool";
pub const AUTO_APPLY: &str = "Auto Apply";
pub const AUTO_APPLY_TIP: &str = "Change the notes with each setting. Turned off, they come back as they were";
pub const RESET_TOOL_TIP: &str = "The settings of this tool as they were at first";
pub const ADD_CHORD: &str = "Add Chord";
pub const DELETE_CHORD: &str = "Delete Chord";
pub const CHORD: &str = "Chord";
pub const CHORD_ROOT: &str = "Chord Root";
pub const CHORD_INVERSION: &str = "Chord Inversion";
pub const CHORD_LENGTH: &str = "Chord Duration";
pub const CHORD_OFFSET: &str = "Chord Offset";

pub fn chord_number(i: usize) -> String {
    format!("Chord {}", i + 1)
}

pub fn bar_number(i: usize) -> String {
    format!("Bar {}", i + 1)
}

pub fn part_state(level: f64) -> &'static str {
    match level as u8 {
        0 => "Gap",
        1 => "Note",
        2 => "Stretched note",
        _ => "Stretched gap",
    }
}

pub fn midi_tool(t: nova_core::note_gen::Tool) -> &'static str {
    use nova_core::note_gen::Tool as T;
    match t {
        T::Arpeggiate => "Arpeggiate",
        T::Chop => "Chop",
        T::Connect => "Connect",
        T::Glissando => "Glissando",
        T::Lfo => "LFO",
        T::Ornament => "Ornament",
        T::Recombine => "Recombine",
        T::Span => "Span",
        T::Strum => "Strum",
        T::TimeWarp => "Time Warp",
        T::VelocityShaper => "Velocity Shaper",
        T::Rhythm => "Rhythm",
        T::Seed => "Seed",
        T::Shape => "Shape",
        T::Stacks => "Stacks",
        T::Euclidean => "Euclidean",
    }
}

pub const GROOVE: &str = "Groove";
pub const GROOVES: &str = "Grooves";
pub const CLIP_GROOVE: &str = "Clip Groove";
pub const GROOVE_POOL: &str = "Groove Pool";
pub const OPEN_GROOVE_POOL: &str = "Open Groove Pool";
pub const CLOSE_GROOVE_POOL: &str = "Close Groove Pool";
pub const GROOVE_POOL_EMPTY: &str = "Load grooves from the browser, or drop clips here to take theirs.";
pub const GROOVE_AMOUNT: &str = "Global Groove Amount";
pub const GROOVE_AMOUNT_BAR: &str = "Groove Amount";
pub const HOT_SWAP_GROOVE: &str = "Hot-Swap Groove";
pub const COMMIT: &str = "Commit";
pub const COMMIT_TIP: &str = "Write what the groove does in the clip, which then has none";
pub const SAVE_GROOVE: &str = "Save";
pub const SAVE_GROOVE_AS: &str = "Save groove as";
pub const GROOVE_TIP: &str = "Drag it to a clip, or to a MIDI track to see it as notes";
pub const UNUSED_GROOVE_TIP: &str = "No clip has this groove. Drag it to a clip, or to a MIDI track to see it as notes";
pub const GROOVE_NEEDS_WARP: &str = "Grooves work on audio clips that are warped";
pub const EXTRACT_GROOVE: &str = "Extract Groove";
pub const NOTHING_TO_EXTRACT: &str = "No notes or sounds to take a groove from";
pub const SEVERAL: &str = "Several";
pub const STRAIGHT: &str = "Straight";
pub const BASE: &str = "Base";
pub const GROOVE_QUANTIZE: &str = "Quantize";
pub const TIMING: &str = "Timing";
pub const GROOVE_RANDOM: &str = "Random";
pub const GROOVE_VELOCITY: &str = "Velocity";
pub const UNDO_GROOVE: &str = "Groove";
pub const UNDO_ADD_GROOVE: &str = "Load Groove";
pub const UNDO_SWAP_GROOVE: &str = "Hot-Swap Groove";
pub const UNDO_APPLY_GROOVE: &str = "Clip Groove";
pub const UNDO_COMMIT_GROOVE: &str = "Commit Groove";
pub const UNDO_DELETE_GROOVE: &str = "Delete Groove";

pub fn swing(grid: &str, percent: u8) -> String {
    format!("Swing {grid} {percent} %")
}

pub const LINKED_TRACKS: &str = "Linked Tracks";
pub const LINKED_TRACKS_TIP: &str = "What is done to the clips of one is done to all. Click to select them";
pub const LINK_TRACKS: &str = "Link Tracks";
pub const LINK_TIP: &str = "With Ctrl, the selected tracks join those this one is linked to";
pub const UNLINK_TRACKS: &str = "Unlink Track(s)";
pub const INFO_VIEW: &str = "Info";
pub const INFO_VIEW_TIP: &str = "Show what is under the mouse";
pub const INFO_FIELD: &str =
    "Drag up or down, with Shift for small steps, or click and type a value. Double-click to reset it.";

// Texts of the Info View, by area.
pub const INFO_OVERVIEW: (&str, &str) = (
    "Overview",
    "The whole song. Drag sideways to move through it, up and down to zoom. Double-click to see all of it.",
);
pub const INFO_RULER: (&str, &str) = (
    "Beat Time Ruler",
    "Drag up and down to zoom, sideways to scroll. The loop brace below is moved by its middle and sized by its ends.",
);
pub const INFO_SCRUB: (&str, &str) = (
    "Scrub Area",
    "Click to play from here. Hold the button to repeat a short part. Locators and changes of time signature are here too.",
);
pub const INFO_LANES: (&str, &str) = (
    "Arrangement",
    "Drag the title of a clip to move it, its ends to size it, its upper corners to fade it. Drag elsewhere to select time. Double-click the title for its content. Drop sounds and devices here.",
);
pub const INFO_HEADERS: (&str, &str) = (
    "Track Header",
    "Click to select the track, drag to move it. Its lower edge sets its height. The right button has more commands.",
);
pub const INFO_TIME: (&str, &str) =
    ("Time Ruler", "The song in minutes and seconds. The current step of the grid is on the right.");
pub const INFO_MIXER: (&str, &str) = (
    "Mixer",
    "One strip per track: input and output, sends, volume, pan, activator, solo and arm. What is changed on a selected track is changed on all of them.",
);
pub const INFO_DEVICES: (&str, &str) = (
    "Device View",
    "The devices of the selected track, played from left to right. Drag their titles to move them, or drop new ones between them.",
);
pub const INFO_CLIP: (&str, &str) = ("Clip View", "The content of the selected clips, and their settings on the left.");
pub const INFO_NOTES: (&str, &str) = (
    "Note Editor",
    "Double-click to add or delete a note. Drag notes to move them and their ends to size them. Drag elsewhere to select time.",
);
pub const INFO_KEYS: (&str, &str) = (
    "Piano Ruler",
    "Click a key to hear it, with Shift to select its notes. Drag sideways to zoom and up and down to scroll.",
);
pub const INFO_SAMPLE: (&str, &str) = (
    "Sample Editor",
    "The sound of the clip. In a warped clip, double-click to add a warp marker and drag it to move the sound in time.",
);
pub const INFO_BROWSER: (&str, &str) = (
    "Browser",
    "Sounds, devices, clips and projects. Click to hear, double-click to load, or drag to where it goes. Keys 1 to 7 give colors.",
);

pub fn shortcut_taken(keys: &str, from: &str) -> String {
    format!("{keys} no longer does: {from}")
}
