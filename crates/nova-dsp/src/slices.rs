//! Warp mode Beats: the file is cut where its sounds start; each piece plays at its own speed
//! from the moment it is due.

use std::sync::Arc;

use crate::line::Turn;
use crate::sinc::Sinc;
use crate::voice::Source;

/// What follows a piece that ends too early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    Silence,
    /// Its second half, again and again.
    Forward,
    /// Its second half, backwards and forwards.
    BackAndForth,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slice {
    /// Sample of the clip where it takes over.
    pub from: i64,
    /// Where its first frame is due: before `from` when the clip starts inside it.
    pub due: f64,
    pub frame: f64,
    /// Frames of the file until the next one.
    pub len: f64,
    /// Samples until the next one is due.
    pub lasts: f64,
    /// Frames from its start to the zero crossing it is filled from.
    pub mid: f64,
}

#[derive(Debug, Clone)]
pub struct Slices {
    /// By `from`; the first one starts with the clip.
    pub all: Arc<[Slice]>,
    pub turn: Turn,
    pub fill: Fill,
    /// 1: no fade. Below, each piece fades sooner and faster.
    pub envelope: f64,
    /// Samples over which one piece gives way to the next.
    pub cross: f64,
}

/// The zero crossing nearest to the middle of a piece, from its start.
pub fn middle(src: &Source, frame: f64, len: f64) -> f64 {
    let half = len / 2.0;
    let at = (frame + half).round() as i64;
    let mono = |i: i64| {
        let get = |c: &[f32]| usize::try_from(i).ok().and_then(|i| c.get(i)).copied().unwrap_or(0.0);
        get(src.left) + get(src.right)
    };
    // Rising: the loop goes on in the same direction.
    let crosses = |i: i64| mono(i - 1) < 0.0 && mono(i) >= 0.0;
    let reach = (half * 0.5) as i64;
    let found = (0..reach).find_map(|d| [at + d, at - d].into_iter().find(|&i| crosses(i)));
    found.map_or(half, |i| (i as f64 - frame).clamp(0.0, len))
}

impl Slices {
    /// The piece at sample `i` of the clip.
    fn piece(&self, i: i64) -> usize {
        self.all.partition_point(|s| s.from <= i).max(1) - 1
    }

    fn read(&self, sinc: &Sinc, src: &Source, s: &Slice, i: f64, near: &mut usize) -> (f32, f32) {
        let (r, ratio) = self.turn.at(i, near);
        let x = r - self.turn.at(s.due, near).0;
        let get = |x: f64| sinc.read_stereo(src.left, src.right, s.frame + x, ratio);
        let mix = |a: (f32, f32), b: (f32, f32), w: f64| {
            let w = w as f32;
            (a.0 + (b.0 - a.0) * w, a.1 + (b.1 - a.1) * w)
        };
        let round = s.len - s.mid;
        // A frame more is the next piece's own start.
        let fills = s.lasts * ratio > s.len + 2.0;
        let mut out = if !fills || round < 1.0 {
            get(x)
        } else {
            let cross = (self.cross * ratio).min(round / 2.0).max(1.0);
            match self.fill {
                Fill::Silence if x >= s.len => (0.0, 0.0),
                Fill::Silence => {
                    let w = ((s.len - x) / cross).min(1.0) as f32;
                    let (l, r) = get(x);
                    (l * w, r * w)
                }
                Fill::Forward => {
                    let y = if x < s.len { x - s.mid } else { (x - s.mid).rem_euclid(round) };
                    let into = y - (round - cross);
                    let here = get(s.mid + y);
                    if into > 0.0 { mix(here, get(s.mid + y - round), into / cross) } else { here }
                }
                Fill::BackAndForth if x < s.len => get(x),
                Fill::BackAndForth => {
                    let y = (x - s.len).rem_euclid(2.0 * round);
                    get(s.len - if y < round { y } else { 2.0 * round - y })
                }
            }
        };
        if self.envelope < 1.0 {
            let u = (i - s.due) / s.lasts;
            let left = ((1.0 - u) / (1.0 - self.envelope)).clamp(0.0, 1.0);
            let g = left.powf(2.0 + 6.0 * (1.0 - self.envelope).powi(2)) as f32;
            out = (out.0 * g, out.1 * g);
        }
        out
    }

    pub fn render(&self, sinc: &Sinc, src: &Source, from: i64, out: [&mut [f32]; 2]) {
        let [l, r] = out;
        let mut k = self.piece(from);
        let mut near = [1usize; 2];
        for (j, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let i = from + j as i64;
            while self.all.get(k + 1).is_some_and(|s| s.from <= i) {
                k += 1;
            }
            let s = &self.all[k];
            let mut v = self.read(sinc, src, s, i as f64, &mut near[0]);
            if let Some(next) = self.all.get(k + 1) {
                let cross = self.cross.min((next.from - s.from) as f64 / 2.0);
                let w = 1.0 - (next.from - i) as f64 / (cross + 1.0);
                if w > 0.0 {
                    let b = self.read(sinc, src, next, i as f64, &mut near[1]);
                    let w = w as f32;
                    v = (v.0 + (b.0 - v.0) * w, v.1 + (b.1 - v.1) * w);
                }
            }
            (*l, *r) = v;
        }
    }
}
