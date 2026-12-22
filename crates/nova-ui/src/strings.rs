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
pub const DRIVER_TYPE: &str = "Driver Type";
pub const OUTPUT_DEVICE: &str = "Audio Output Device";
pub const SAMPLE_RATE: &str = "Sample Rate";
pub const BUFFER_SIZE: &str = "Buffer Size";
pub const BUFFER_SET_BY_SERVER: &str = "set by the audio server";
pub const OUTPUT_CHANNELS: &str = "Output Channels";
pub const OUTPUT_LATENCY: &str = "Output Latency";
pub const OVERALL_LATENCY: &str = "Overall Latency";
pub const DROPOUTS: &str = "Dropouts";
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
pub const COPY: &str = "Copy";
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
pub const UNDO_NEW_TRACK: &str = "Insert Audio Track";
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
    format!("{n} Bars")
}

pub fn locator(name: &str) -> String {
    format!("Locator {name}")
}

pub fn signature_change(text: &str) -> String {
    format!("Time signature {text}")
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
pub const CLIP_END_BEATS: [&str; 3] = ["End: bar", "End: beat", "End: sixteenth"];
pub const WARP: &str = "Warp";
pub const WARP_TIP: &str = "Follow the song's tempo";
pub const WARP_MODE_RE_PITCH: &str = "Re-Pitch";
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
