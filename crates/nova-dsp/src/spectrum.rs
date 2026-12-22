//! What a sound is made of, for the eye.

use realfft::RealFftPlanner;

/// Level in dB around each frequency: a sine at full scale reads 0. Not for the audio thread.
pub fn levels(x: &[f32], rate: f64, at: &[f64]) -> Vec<f64> {
    let n = x.len();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut time = x.to_vec();
    for (i, x) in time.iter_mut().enumerate() {
        *x *= 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
    }
    let mut bins = fft.make_output_vec();
    if fft.process(&mut time, &mut bins).is_err() {
        return vec![-120.0; at.len()];
    }
    let size: Vec<f64> = bins.iter().map(|c| f64::from(c.norm()) * 4.0 / n as f64).collect();
    let bin = |f: f64| f / rate * n as f64;
    // Between bins in the low end, the highest of those covered above.
    let read = |i: usize| {
        let b = bin(at[i]);
        let next = at.get(i + 1).map_or(b, |f| bin(*f));
        let k = (b as usize).min(size.len() - 2);
        let mut v = size[k] + (size[k + 1] - size[k]) * (b - k as f64).min(1.0);
        for s in &size[(k + 1).min(size.len() - 1)..(next as usize).clamp(k + 1, size.len() - 1)] {
            v = v.max(*s);
        }
        20.0 * v.max(1e-6).log10()
    };
    (0..at.len()).map(read).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sine_reads_its_level() {
        let x: Vec<f32> =
            (0..4_096).map(|i| 0.5 * (std::f32::consts::TAU * 1_000.0 * i as f32 / 48_000.0).sin()).collect();
        let at = [100.0, 110.0, 990.0, 1_020.0, 10_000.0];
        let l = super::levels(&x, 48_000.0, &at);
        assert!((l[2] + 6.0).abs() < 1.5 && l[0] < -60.0 && l[4] < -60.0, "{l:?}");
    }
}
