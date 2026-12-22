//! Audio and MIDI devices, decoding, disk streaming, analysis, peak files.
#![forbid(unsafe_code)]

pub mod audio;
pub mod bounce;
pub mod decode;
pub mod duplex;
pub mod encode;
pub mod export;
pub mod library;
pub mod midi;
pub mod tape;

/// In debug builds, whatever is allocated inside `assert_no_alloc` stops the program: this is
/// what makes those guards work, in all the programs that open an audio device.
#[cfg(debug_assertions)]
#[global_allocator]
static GUARD: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;
