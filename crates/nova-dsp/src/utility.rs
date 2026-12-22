//! Utility: gain, balance, width, and what the channels are made of.

use nova_core::native::utility::*;

use crate::effect::{Context, Effect, Glide, gain};
use crate::filter::{Shape, Svf};

#[derive(Debug, Default)]
pub struct Utility {
    /// Left and right out of left and right in.
    matrix: [Glide; 4],
    bass: Svf,
    bass_on: Glide,
    bass_only: Glide,
    dc: Svf,
    dc_on: Glide,
}

impl Effect for Utility {
    fn set(&mut self, v: &[f64], cx: &Context<'_>) {
        let on = |k: usize| v[k] > 0.5;
        // What each channel takes in.
        let mut m = match v[MODE] as usize {
            0 => [1.0, 0.0, 1.0, 0.0],
            1 => [0.0, 1.0, 0.0, 1.0],
            3 => [0.0, 1.0, 1.0, 0.0],
            _ => [1.0, 0.0, 0.0, 1.0],
        };
        let whole = v[MODE] as usize >= 2;
        let phase = [if on(PHASE_L) { -1.0 } else { 1.0 }, if on(PHASE_R) { -1.0 } else { 1.0 }];
        for (k, g) in m.iter_mut().enumerate() {
            *g *= phase[k % 2];
        }
        let (mid, side) = match (whole, on(BY_MID_SIDE)) {
            (false, _) => (1.0, 1.0),
            (_, false) => (1.0, v[WIDTH] / 100.0),
            // To one end, the other fades away.
            (_, true) => (1.0 - (v[MID_SIDE] / 100.0).max(0.0), 1.0 + (v[MID_SIDE] / 100.0).min(0.0)),
        };
        let side = if on(MONO) { 0.0 } else { side };
        let level = if on(MUTE) { 0.0 } else { gain(v[GAIN]) };
        let pan = v[BALANCE] / 50.0;
        let sides = [level * (1.0 - pan.max(0.0)), level * (1.0 + pan.min(0.0))];
        let [ll, rl, lr, rr] = m;
        let mix = |a: f64, b: f64| (mid * (a + b) / 2.0, side * (a - b) / 2.0);
        let ((ml, sl), (mr, sr)) = (mix(ll, lr), mix(rl, rr));
        let out = [(ml + sl) * sides[0], (mr + sr) * sides[0], (ml - sl) * sides[1], (mr - sr) * sides[1]];
        self.matrix.iter_mut().zip(out).for_each(|(g, t)| g.aim(t));
        self.bass.set(Shape::high_pass(v[BASS_FREQ], 0.5f64.sqrt(), cx.rate));
        self.bass_on.aim(v[BASS_MONO]);
        self.bass_only.aim(v[BASS_MONO] * v[BASS_LISTEN]);
        self.dc.set(Shape::high_pass(5.0, 0.5f64.sqrt(), cx.rate));
        self.dc_on.aim(v[DC]);
    }

    fn run(&mut self, [l, r]: [&mut [f32]; 2], _: &Context<'_>) {
        for (l, r) in l.iter_mut().zip(r) {
            let x = [f64::from(*l), f64::from(*r)];
            let (dc, wet) = (self.dc_on.step(), self.dc.next(x));
            let x = [x[0] + (wet[0] - x[0]) * dc, x[1] + (wet[1] - x[1]) * dc];
            // Only the sides lose their low end; what is left below is the same on both.
            let (mid, side) = ((x[0] + x[1]) / 2.0, (x[0] - x[1]) / 2.0);
            let high = self.bass.next([mid, side]);
            let (on, only) = (self.bass_on.step(), self.bass_only.step());
            let side = side + (high[1] - side) * on;
            let mid = mid - high[0] * only;
            let side = side * (1.0 - only);
            let x = [mid + side, mid - side];
            let [ll, rl, lr, rr] = [0, 1, 2, 3].map(|k: usize| self.matrix[k].step());
            *l = (x[0] * ll + x[1] * rl) as f32;
            *r = (x[0] * lr + x[1] * rr) as f32;
        }
    }
}
