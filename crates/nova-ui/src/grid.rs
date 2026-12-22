//! The editing grid (`docs/spec/03-arrangement.md`, « Grille »): adaptive to the zoom or fixed,
//! with triplets and snapping. Lines follow the meter, so bars start on signature changes.

use nova_core::project::Project;
use nova_core::time::{Meter, PPQ, Ticks};

/// Fixed grid steps, widest first: 8, 4, 2, 1 bars, then 1/2 to 1/32 notes.
pub const FIXED: [Step; 9] = [
    Step::Bars(8),
    Step::Bars(4),
    Step::Bars(2),
    Step::Bars(1),
    Step::Note(2),
    Step::Note(4),
    Step::Note(8),
    Step::Note(16),
    Step::Note(32),
];

/// Adaptive densities, from very wide to very narrow: the smallest gap between lines in points.
pub const ADAPTIVE_MIN_PX: [f32; 5] = [96.0, 48.0, 24.0, 12.0, 6.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Bars(u32),
    /// A `1/n` note.
    Note(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub adaptive: bool,
    /// Index in `ADAPTIVE_MIN_PX` or `FIXED`.
    pub level: usize,
    pub triplet: bool,
    pub snap: bool,
}

impl Default for Grid {
    fn default() -> Self {
        Grid { adaptive: true, level: 2, triplet: false, snap: true }
    }
}

impl Step {
    /// Length in ticks; bars use `bar_len`.
    pub fn ticks(self, bar_len: Ticks, triplet: bool) -> Ticks {
        let t = match self {
            Step::Bars(n) => bar_len.0 * n as i64,
            Step::Note(n) => PPQ * 4 / n as i64,
        };
        Ticks(if triplet && matches!(self, Step::Note(_)) { t * 2 / 3 } else { t })
    }

    pub fn label(self, triplet: bool) -> String {
        match self {
            Step::Bars(1) => "1 Bar".to_owned(),
            Step::Bars(n) => format!("{n} Bars"),
            Step::Note(n) if triplet => format!("1/{n}T"),
            Step::Note(n) => format!("1/{n}"),
        }
    }
}

impl Grid {
    /// The step in use at a zoom of `px_per_quarter`.
    pub fn step(&self, px_per_quarter: f32) -> Step {
        if !self.adaptive {
            return FIXED[self.level.min(FIXED.len() - 1)];
        }
        let min_px = ADAPTIVE_MIN_PX[self.level.min(ADAPTIVE_MIN_PX.len() - 1)];
        // Narrowest step whose lines are at least `min_px` apart (4/4 assumed for bar steps).
        for s in FIXED.iter().rev() {
            let q = s.ticks(Ticks::quarters(4), self.triplet).0 as f32 / PPQ as f32;
            if q * px_per_quarter >= min_px {
                return *s;
            }
        }
        Step::Bars(8)
    }

    /// `Ctrl+1`: narrower. `Ctrl+2`: wider.
    pub fn narrower(&mut self) {
        let max = if self.adaptive { ADAPTIVE_MIN_PX.len() } else { FIXED.len() } - 1;
        self.level = (self.level + 1).min(max);
    }

    pub fn wider(&mut self) {
        self.level = self.level.saturating_sub(1);
    }

    /// `Ctrl+5`: switches mode, keeping the step on screen when going to fixed.
    pub fn toggle_mode(&mut self, px_per_quarter: f32) {
        if self.adaptive {
            let s = self.step(px_per_quarter);
            self.level = FIXED.iter().position(|f| *f == s).unwrap_or(3);
            self.adaptive = false;
        } else {
            self.adaptive = true;
            self.level = 2;
        }
    }

    /// Grid lines in `[a, b)`: position and whether it starts a bar.
    pub fn lines(&self, meter: &Meter, px_per_quarter: f32, a: Ticks, b: Ticks) -> Vec<(Ticks, bool)> {
        let step = self.step(px_per_quarter);
        let mut out = Vec::new();
        let first_bar = meter.to_bar_beat(a.max(Ticks::ZERO)).bar;
        let mut bar = first_bar;
        loop {
            let bs = meter.from_bar_beat(bar, 1, 1);
            if bs >= b {
                break;
            }
            let be = meter.from_bar_beat(bar + 1, 1, 1);
            match step {
                Step::Bars(n) => {
                    if (bar - 1).rem_euclid(n as i64) == 0 && bs >= a {
                        out.push((bs, true));
                    }
                }
                Step::Note(_) => {
                    let st = step.ticks(be - bs, self.triplet).0.max(1);
                    let mut t = bs.0;
                    while t < be.0 && t < b.0 {
                        if t >= a.0 {
                            out.push((Ticks(t), t == bs.0));
                        }
                        t += st;
                    }
                }
            }
            bar += 1;
            if out.len() > 4000 {
                break;
            }
        }
        out
    }

    /// The grid line nearest to `t`.
    pub fn snap(&self, meter: &Meter, px_per_quarter: f32, t: Ticks) -> Ticks {
        let step = self.step(px_per_quarter);
        let t = t.max(Ticks::ZERO);
        let bar = meter.to_bar_beat(t).bar;
        let bs = meter.from_bar_beat(bar, 1, 1);
        let be = meter.from_bar_beat(bar + 1, 1, 1);
        match step {
            Step::Bars(n) => {
                let k = (bar - 1).div_euclid(n as i64) * n as i64 + 1;
                let lo = meter.from_bar_beat(k, 1, 1);
                let hi = meter.from_bar_beat(k + n as i64, 1, 1);
                if t.0 - lo.0 <= hi.0 - t.0 { lo } else { hi }
            }
            Step::Note(_) => {
                let st = step.ticks(be - bs, self.triplet).0.max(1);
                let k = ((t.0 - bs.0) as f64 / st as f64).round() as i64;
                Ticks((bs.0 + k * st).min(be.0))
            }
        }
    }

    /// One grid step forward or back from `t` (used by the arrow keys).
    pub fn step_from(&self, meter: &Meter, px_per_quarter: f32, t: Ticks, forward: bool) -> Ticks {
        let s = self.snap(meter, px_per_quarter, t);
        let bar_len = meter.signature_at(t).bar_len();
        let st = self.step(px_per_quarter).ticks(bar_len, self.triplet);
        let next = if forward {
            if s > t { s } else { s + st }
        } else if s < t {
            s
        } else {
            s - st
        };
        next.max(Ticks::ZERO)
    }
}

/// Snap candidates other than the grid: clip edges, signature changes and locators.
pub fn magnets(p: &Project, exclude: &[nova_core::arrangement::PlacementId]) -> Vec<Ticks> {
    let mut v: Vec<Ticks> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().filter(|c| !exclude.contains(&c.id)).flat_map(|c| [c.start, c.end()]))
        .chain(p.meter.changes.iter().map(|c| c.at))
        .chain(p.locators.iter().map(|l| l.at))
        .collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_step_follows_the_zoom() {
        let g = Grid::default();
        // 24 px minimum: at 24 px per quarter, quarters; at 6, one bar.
        assert_eq!(g.step(24.0), Step::Note(4));
        assert_eq!(g.step(6.0), Step::Bars(1));
        assert_eq!(g.step(200.0), Step::Note(32));
    }

    #[test]
    fn snap_and_step_on_quarters() {
        let g = Grid { adaptive: false, level: 5, ..Default::default() };
        let m = Meter::default();
        assert_eq!(g.snap(&m, 1.0, Ticks(PPQ + PPQ / 3)), Ticks(PPQ));
        assert_eq!(g.snap(&m, 1.0, Ticks(PPQ + 2 * PPQ / 3)), Ticks(2 * PPQ));
        assert_eq!(g.step_from(&m, 1.0, Ticks(PPQ), true), Ticks(2 * PPQ));
        assert_eq!(g.step_from(&m, 1.0, Ticks(PPQ + 5), false), Ticks(PPQ));
    }

    #[test]
    fn triplet_lines_divide_the_bar() {
        let g = Grid { adaptive: false, level: 6, triplet: true, ..Default::default() };
        let lines = g.lines(&Meter::default(), 10.0, Ticks::ZERO, Ticks::quarters(4));
        assert_eq!(lines.len(), 12);
    }
}
