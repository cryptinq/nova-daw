//! Document, musical time, editing and undo history. No threads, no I/O.
#![forbid(unsafe_code)]

pub mod arp;
pub mod arrangement;
pub mod automation;
pub mod clip_envelope;
pub mod comp;
pub mod drum_edit;
pub mod edit;
pub mod freeze;
pub mod groove;
pub mod history;
pub mod import;
pub mod lead;
pub mod links;
pub mod midi;
pub mod mixer;
pub mod native;
pub mod note_find;
pub mod note_gen;
pub mod note_ops;
pub mod notes;
pub mod plugin;
pub mod project;
pub mod rack;
pub mod rack_edit;
pub mod record;
pub mod remote;
pub mod scale;
pub mod slice;
pub mod sync;
pub mod time;
pub mod warp;
