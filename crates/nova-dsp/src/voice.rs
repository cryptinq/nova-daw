//! How a clip reads its file.

use crate::grains::Grains;
use crate::line::Line;
use crate::sinc::Sinc;
use crate::slices::Slices;
use crate::stretch::{At, Stretchers, Stretching};

/// A file in memory; both sides are the same slice when it is mono.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub left: &'a [f32],
    pub right: &'a [f32],
}

#[derive(Debug, Clone)]
pub enum Voice {
    /// Frame by frame from this one.
    Plain(i64),
    /// The frame read at each sample: pitch follows speed.
    Path(Line),
    Slices(Slices),
    Grains(Grains),
    Stretch(Stretching),
}

impl Voice {
    /// Writes what the clip plays from there.
    pub fn render(&self, sinc: &Sinc, src: &Source, at: At, stretchers: &mut Stretchers, out: [&mut [f32]; 2]) {
        let from = at.from;
        match self {
            Voice::Plain(first) => {
                for (out, data) in out.into_iter().zip([src.left, src.right]) {
                    for (j, o) in out.iter_mut().enumerate() {
                        let i = usize::try_from(first + from + j as i64).ok();
                        *o = i.and_then(|i| data.get(i)).copied().unwrap_or(0.0);
                    }
                }
            }
            Voice::Path(line) => {
                let [l, r] = out;
                let mut near = 1;
                for (j, (l, r)) in l.iter_mut().zip(r).enumerate() {
                    let (pos, speed) = line.at((from + j as i64) as f64, &mut near);
                    (*l, *r) = sinc.read_stereo(src.left, src.right, pos, speed);
                }
            }
            Voice::Slices(s) => s.render(sinc, src, from, out),
            Voice::Grains(g) => g.render(sinc, src, from, out),
            Voice::Stretch(s) => stretchers.render(s, src, at, out),
        }
    }
}
