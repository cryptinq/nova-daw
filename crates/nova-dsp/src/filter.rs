//! Two-pole filters that can be swept without a click: the state-variable structure with
//! trapezoidal integration (A. Simper, "Linear Trapezoidal Integrated SVF"). Its state means
//! the same whatever the coefficients, which glide over each step.

use std::f64::consts::PI;

use crate::effect::Glide;

/// Coefficients: `g` and `k` for the poles, `m` for the mix of the outputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub g: f64,
    pub k: f64,
    pub m: [f64; 3],
}

impl Shape {
    pub const FLAT: Shape = Shape { g: 0.1, k: 1.0, m: [1.0, 0.0, 0.0] };

    fn g(freq: f64, rate: f64) -> f64 {
        // Up to just below half the rate, where the tangent is still small enough.
        (PI * (freq / rate).clamp(1e-5, 0.495)).tan()
    }

    pub fn low_pass(freq: f64, q: f64, rate: f64) -> Shape {
        Shape { g: Self::g(freq, rate), k: 1.0 / q, m: [0.0, 0.0, 1.0] }
    }

    pub fn high_pass(freq: f64, q: f64, rate: f64) -> Shape {
        let k = 1.0 / q;
        Shape { g: Self::g(freq, rate), k, m: [1.0, -k, -1.0] }
    }

    /// Unity gain at its centre.
    pub fn band_pass(freq: f64, q: f64, rate: f64) -> Shape {
        let k = 1.0 / q;
        Shape { g: Self::g(freq, rate), k, m: [0.0, k, 0.0] }
    }

    pub fn notch(freq: f64, q: f64, rate: f64) -> Shape {
        let k = 1.0 / q;
        Shape { g: Self::g(freq, rate), k, m: [1.0, -k, 0.0] }
    }

    pub fn bell(freq: f64, q: f64, db: f64, rate: f64) -> Shape {
        let a = 10f64.powf(db / 40.0);
        let k = 1.0 / (q * a);
        Shape { g: Self::g(freq, rate), k, m: [1.0, k * (a * a - 1.0), 0.0] }
    }

    pub fn low_shelf(freq: f64, q: f64, db: f64, rate: f64) -> Shape {
        let a = 10f64.powf(db / 40.0);
        let k = 1.0 / q;
        Shape { g: Self::g(freq, rate) / a.sqrt(), k, m: [1.0, k * (a - 1.0), a * a - 1.0] }
    }

    pub fn high_shelf(freq: f64, q: f64, db: f64, rate: f64) -> Shape {
        let a = 10f64.powf(db / 40.0);
        let k = 1.0 / q;
        Shape { g: Self::g(freq, rate) * a.sqrt(), k, m: [a * a, k * (1.0 - a) * a, 1.0 - a * a] }
    }

    /// Gain at a frequency.
    pub fn response(&self, freq: f64, rate: f64) -> f64 {
        // With s = j·tan(w/2) / g, the outputs are s² , s and 1 over s² + k·s + 1.
        let x = Self::g(freq, rate) / self.g;
        let [m0, m1, m2] = self.m;
        // Input, then band and low outputs: m0 + (m1·s + m2) / (s² + k·s + 1).
        let (re, im) = (1.0 - x * x, self.k * x);
        let (nr, ni) = (m0 * re + m2, m0 * im + m1 * x);
        ((nr * nr + ni * ni) / (re * re + im * im)).sqrt()
    }
}

/// Both channels through one filter.
#[derive(Debug, Clone, Default)]
pub struct Svf {
    ic: [[f64; 2]; 2],
    g: Glide,
    k: Glide,
    m: [Glide; 3],
}

impl Svf {
    pub fn set(&mut self, s: Shape) {
        self.g.aim(s.g);
        self.k.aim(s.k);
        self.m.iter_mut().zip(s.m).for_each(|(g, v)| g.aim(v));
    }

    #[inline]
    pub fn next(&mut self, x: [f64; 2]) -> [f64; 2] {
        let (g, k) = (self.g.step(), self.k.step());
        let m = [self.m[0].step(), self.m[1].step(), self.m[2].step()];
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let mut out = x;
        for (o, ic) in out.iter_mut().zip(&mut self.ic) {
            let v3 = *o - ic[1];
            let v1 = a1 * ic[0] + a2 * v3;
            let v2 = ic[1] + a2 * ic[0] + a3 * v3;
            *ic = [2.0 * v1 - ic[0], 2.0 * v2 - ic[1]];
            *o = m[0] * *o + m[1] * v1 + m[2] * v2;
        }
        out
    }

    /// The same, with a band that saturates: it sings less the louder it is.
    #[inline]
    pub fn next_saturated(&mut self, x: [f64; 2]) -> [f64; 2] {
        let out = self.next(x);
        for ic in self.ic.iter_mut() {
            ic[0] = 2.0 * (ic[0] / 2.0).tanh();
        }
        out
    }

    pub fn reset(&mut self) {
        self.ic = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_have_the_response_they_say() {
        let rate = 48_000.0;
        let shapes = [
            Shape::low_pass(1_000.0, 0.707, rate),
            Shape::high_pass(300.0, 2.0, rate),
            Shape::band_pass(2_000.0, 3.0, rate),
            Shape::notch(1_500.0, 1.0, rate),
            Shape::bell(800.0, 1.4, 9.0, rate),
            Shape::low_shelf(200.0, 0.7, -12.0, rate),
            Shape::high_shelf(5_000.0, 0.7, 6.0, rate),
        ];
        for s in shapes {
            for f in [100.0, 750.0, 3_000.0, 12_000.0] {
                let mut svf = Svf::default();
                svf.set(s);
                let mut power = 0.0f64;
                for i in 0..48_000 {
                    let y = svf.next([(2.0 * PI * f * i as f64 / rate).sin(); 2])[0];
                    if i >= 24_000 {
                        power += y * y / 24_000.0;
                    }
                }
                let (peak, want) = ((2.0 * power).sqrt(), s.response(f, rate));
                assert!((peak - want).abs() < 1e-3 * want + 1e-5, "{s:?} at {f}: {peak} for {want}");
            }
        }
        // Known points: half power at the cut, the whole gain of a bell at its centre.
        assert!((Shape::low_pass(1_000.0, 0.5f64.sqrt(), rate).response(1_000.0, rate) - 0.5f64.sqrt()).abs() < 1e-9);
        assert!((20.0 * Shape::bell(800.0, 1.4, 9.0, rate).response(800.0, rate).log10() - 9.0).abs() < 1e-9);
    }
}
