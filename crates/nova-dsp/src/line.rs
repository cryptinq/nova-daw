//! Values that move in straight lines over the samples of a clip.

use std::sync::Arc;

/// Points by sample, straight between them and beyond both ends. Two points at one sample are a
/// jump: the second one holds from there.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    points: Arc<[(i64, f64)]>,
}

impl Line {
    /// Needs two points or more, at growing samples; the first two and the last two apart.
    pub fn new(points: Vec<(i64, f64)>) -> Line {
        debug_assert!(points.len() >= 2 && points.windows(2).all(|w| w[0].0 <= w[1].0), "{points:?}");
        Line { points: points.into() }
    }

    pub fn straight(from: f64, slope: f64) -> Line {
        Line::new(vec![(0, from), (1 << 20, from + slope * (1 << 20) as f64)])
    }

    pub fn points(&self) -> &[(i64, f64)] {
        &self.points
    }

    /// Value and slope at `i`. `near` is the piece found last, to look from.
    #[inline]
    pub fn at(&self, i: f64, near: &mut usize) -> (f64, f64) {
        let p = &*self.points;
        let last = p.len() - 1;
        let mut k = (*near).clamp(1, last);
        let inside = |k: usize| (k == 1 || p[k - 1].0 as f64 <= i) && (k == last || i < p[k].0 as f64);
        if !inside(k) {
            k = if k < last && inside(k + 1) { k + 1 } else { p.partition_point(|q| q.0 as f64 <= i).clamp(1, last) };
        }
        *near = k;
        let ((i0, a), (i1, b)) = (p[k - 1], p[k]);
        let slope = if i1 > i0 { (b - a) / (i1 - i0) as f64 } else { 0.0 };
        (a + (i - i0 as f64) * slope, slope)
    }

    pub fn value(&self, i: f64) -> f64 {
        self.at(i, &mut 1).0
    }
}

/// How fast the file is read for the pitch that is set.
#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    /// Frames per sample.
    Fixed(f64),
    /// Frames read since the start of the clip.
    Moving(Line),
}

impl Turn {
    /// Frames read from the start of the clip to `i`, and frames per sample there.
    #[inline]
    pub fn at(&self, i: f64, near: &mut usize) -> (f64, f64) {
        match self {
            Turn::Fixed(r) => (i * r, *r),
            Turn::Moving(l) => l.at(i, near),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_jump_and_go_on() {
        let l = Line::new(vec![(0, 10.0), (100, 110.0), (100, 10.0), (200, 60.0)]);
        let mut near = 1;
        for (i, v) in [(-5.0, 5.0), (0.0, 10.0), (99.0, 109.0), (100.0, 10.0), (150.0, 35.0), (300.0, 110.0)] {
            assert_eq!(l.at(i, &mut near).0, v, "at {i}");
            assert_eq!(l.value(i), v, "at {i} from the start");
        }
        assert_eq!(l.at(20.0, &mut near), (30.0, 1.0));
    }
}
