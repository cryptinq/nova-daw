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
