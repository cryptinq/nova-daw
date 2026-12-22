//! A rust wrapper for the
//! [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch)
//! audio stretching and pitch-shifting library.

use std::ffi::{c_double, c_float, c_int, c_long};

#[repr(C)]
struct Instance {
    _private: [u8; 0],
}

extern "C" {
    fn nova_stretch_create(
        channels: c_int,
        block: c_int,
        interval: c_int,
        split: bool,
        seed: c_long,
    ) -> *mut Instance;
    fn nova_stretch_destroy(s: *mut Instance);
    fn nova_stretch_reset(s: *mut Instance);
    fn nova_stretch_input_latency(s: *const Instance) -> c_int;
    fn nova_stretch_output_latency(s: *const Instance) -> c_int;
    fn nova_stretch_set_transpose(s: *mut Instance, factor: c_float, tonality: c_float);
    fn nova_stretch_set_formants(
        s: *mut Instance,
        factor: c_float,
        compensate: bool,
        base: c_float,
    );
    fn nova_stretch_seek(s: *mut Instance, input: *const *const c_float, n: c_int, rate: c_double);
    fn nova_stretch_process(
        s: *mut Instance,
        input: *const *const c_float,
        n_in: c_int,
        output: *const *mut c_float,
        n_out: c_int,
    );
}

/// Stretches and transposes stereo audio.
pub struct Stretch {
    inner: *mut Instance,
}

// SAFETY: the instance has no thread affinity, and every change takes `&mut self`.
unsafe impl Send for Stretch {}
// SAFETY: `&self` only reads two integers.
unsafe impl Sync for Stretch {}

impl std::fmt::Debug for Stretch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stretch").finish_non_exhaustive()
    }
}

impl Stretch {
    /// `block` and `interval` in frames. `split` spreads the work of a block over the interval
    /// that follows, for one more interval of latency.
    pub fn new(block: usize, interval: usize, split: bool, seed: u32) -> Self {
        // SAFETY: plain values; the constructor returns a new instance or aborts.
        let inner = unsafe {
            nova_stretch_create(2, block as c_int, interval as c_int, split, seed as c_long)
        };
        Self { inner }
    }

    /// Back to the configured state.
    pub fn reset(&mut self) {
        // SAFETY: `inner` lives as long as `self`.
        unsafe { nova_stretch_reset(self.inner) }
    }

    /// Frames between the last input and the middle of the block it completes.
    pub fn input_latency(&self) -> usize {
        // SAFETY: as above.
        unsafe { nova_stretch_input_latency(self.inner) as usize }
    }

    /// Frames between an output and the middle of the block computed there.
    pub fn output_latency(&self) -> usize {
        // SAFETY: as above.
        unsafe { nova_stretch_output_latency(self.inner) as usize }
    }

    /// Frequency factor. Above `tonality` (a share of the sample rate) partials shift instead of
    /// scaling; 0 for no limit.
    pub fn set_transpose(&mut self, factor: f32, tonality: f32) {
        // SAFETY: as above.
        unsafe { nova_stretch_set_transpose(self.inner, factor, tonality) }
    }

    /// Moves the spectral envelope; `compensate` first undoes what the transposition did to it.
    /// `base`: the pitch expected, as a share of the sample rate, 0 to detect it.
    pub fn set_formants(&mut self, factor: f32, compensate: bool, base: f32) {
        // SAFETY: as above.
        unsafe { nova_stretch_set_formants(self.inner, factor, compensate, base) }
    }

    /// Gives the input that precedes what comes next. `rate`: input frames per output frame.
    pub fn seek(&mut self, input: [&[f32]; 2], rate: f64) {
        let n = input[0].len().min(input[1].len());
        let ptr = [input[0].as_ptr(), input[1].as_ptr()];
        // SAFETY: both channels hold `n` frames, only read during the call.
        unsafe { nova_stretch_seek(self.inner, ptr.as_ptr(), n as c_int, rate) }
    }

    /// Takes the whole input and fills the whole output; their lengths make the stretch.
    pub fn process(&mut self, input: [&[f32]; 2], output: [&mut [f32]; 2]) {
        let n = input[0].len().min(input[1].len());
        let [l, r] = output;
        let m = l.len().min(r.len());
        let from = [input[0].as_ptr(), input[1].as_ptr()];
        let to = [l.as_mut_ptr(), r.as_mut_ptr()];
        // SAFETY: the inputs hold `n` frames and the outputs `m`; the outputs are exclusive.
        unsafe {
            nova_stretch_process(
                self.inner,
                from.as_ptr(),
                n as c_int,
                to.as_ptr(),
                m as c_int,
            )
        }
    }
}

impl Drop for Stretch {
    fn drop(&mut self) {
        // SAFETY: created by `new`, destroyed once.
        unsafe { nova_stretch_destroy(self.inner) }
    }
}
