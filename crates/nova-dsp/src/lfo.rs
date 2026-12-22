//! Slow oscillators of the effects (`nova_core::native::WAVES`). They are read at any place of
//! any cycle, so that what is synchronized always sounds the same at the same place of the song.

use std::f64::consts::TAU;

use crate::effect::Context;

/// A value from -1 to 1 for each cycle, always the same.
fn draw(cycle: i64) -> f64 {
    let mut x = (cycle as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as f64 / u64::MAX as f64 * 2.0 - 1.0
}

/// From -1 to 1, `at` counting the cycles.
pub fn wave(shape: usize, at: f64) -> f64 {
    let (cycle, p) = (at.floor() as i64, at - at.floor());
    match shape {
        0 => (TAU * p).sin(),
        1 => 1.0 - 4.0 * ((p + 0.25).fract() - 0.5).abs(),
        2 => 2.0 * p - 1.0,
        3 => 1.0 - 2.0 * p,
        4 => {
            if p < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        5 => draw(cycle),
        _ => {
            let t = p * p * (3.0 - 2.0 * p);
            draw(cycle) * (1.0 - t) + draw(cycle + 1) * t
        }
    }
}

/// Where an oscillator is, in cycles.
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock {
    pub at: f64,
}

impl Clock {
    /// Goes on for `n` samples. `quarters`: the length of a cycle that follows the song.
    pub fn run(&mut self, n: usize, hz: f64, quarters: Option<f64>, cx: &Context<'_>) -> f64 {
        let seconds = n as f64 / cx.rate;
        match quarters {
            Some(q) if cx.playing => self.at = cx.position / q,
            Some(q) => self.at += seconds * cx.bpm / 60.0 / q,
            None => self.at += seconds * hz,
        }
        self.at
    }
}
