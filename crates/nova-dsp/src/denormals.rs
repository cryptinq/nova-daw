//! Flush-to-zero for audio threads. The only `unsafe` here sets the FPU control register.

/// Runs `f` with denormals flushed to zero, then restores the previous FPU state.
#[allow(unsafe_code)]
pub fn flush_to_zero<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: `no_denormals` saves the floating-point control register, sets the
    // flush-to-zero/denormals-are-zero bits for the duration of `f` and restores it afterwards.
    // `f` is ordinary safe code that only sees different rounding of subnormal values.
    unsafe { no_denormals::no_denormals(f) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn subnormals_become_zero_inside() {
        let tiny = std::hint::black_box(f32::MIN_POSITIVE);
        let inside = super::flush_to_zero(|| std::hint::black_box(tiny) / std::hint::black_box(4.0f32));
        let outside = std::hint::black_box(tiny) / std::hint::black_box(4.0f32);
        assert_eq!(inside, 0.0);
        assert!(outside > 0.0);
    }
}
