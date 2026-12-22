//! Offline rendering: the same renderer, driven by a loop instead of a device.

use std::sync::Arc;

use nova_core::project::Project;
use nova_core::time::Ticks;

use crate::plan::RenderPlan;
use crate::render::Renderer;

/// Renders `frames` stereo frames of `project` from `from`, in blocks of `block` frames.
/// Returns interleaved samples.
pub fn render(project: &Project, rate: u32, block: usize, from: Ticks, frames: usize) -> Vec<f32> {
    let plan = Arc::new(RenderPlan::compile(project, rate));
    let mut r = Renderer::new(plan, block.max(1));
    r.play(from);
    let mut out = vec![0.0f32; frames * 2];
    for chunk in out.chunks_mut(block.max(1) * 2) {
        r.process(chunk, 2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::project::TickRange;
    use nova_core::time::{TempoMap, TempoPoint};

    fn click_project() -> Project {
        let mut p = Project::default();
        p.metronome.on = true;
        p
    }

    fn onsets(buf: &[f32]) -> Vec<usize> {
        // An onset is a non-zero frame preceded by at least 100 silent frames.
        let mut v = Vec::new();
        let mut silent = 1_000;
        for (i, f) in buf.chunks(2).enumerate() {
            if f[0] != 0.0 {
                if silent >= 100 {
                    v.push(i);
                }
                silent = 0;
            } else {
                silent += 1;
            }
        }
        v
    }

    #[test]
    fn bar_5_click_is_at_sample_384000() {
        let out = render(&click_project(), 48_000, 512, Ticks::ZERO, 400_000);
        let o = onsets(&out);
        assert!(o.contains(&384_000), "{:?}", &o[..o.len().min(20)]);
        assert_eq!(o[0], 0);
        assert_eq!(o[1], 24_000);
    }

    #[test]
    fn ramp_click_lands_at_sample_532337() {
        let mut p = click_project();
        p.tempo = TempoMap {
            bpm: 120.0,
            points: vec![TempoPoint { at: Ticks::ZERO, bpm: 120.0 }, TempoPoint { at: Ticks::quarters(16), bpm: 60.0 }],
        };
        let out = render(&p, 48_000, 256, Ticks::ZERO, 540_000);
        let o = onsets(&out);
        let bar5 = *o.iter().find(|&&s| s > 520_000).expect("bar 5 click");
        assert!((bar5 as i64 - 532_337).abs() <= 1, "{bar5}");
        assert_eq!(o.len(), 17);
    }

    #[test]
    fn renders_are_bit_identical() {
        let a = render(&click_project(), 48_000, 512, Ticks::ZERO, 200_000);
        let b = render(&click_project(), 48_000, 512, Ticks::ZERO, 200_000);
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    }

    #[test]
    fn block_size_does_not_change_the_result() {
        let mut p = click_project();
        p.loop_on = true;
        p.loop_brace = TickRange { start: Ticks::quarters(2), len: Ticks::quarters(5) };
        p.tempo.points =
            vec![TempoPoint { at: Ticks::ZERO, bpm: 97.0 }, TempoPoint { at: Ticks::quarters(8), bpm: 133.0 }];
        let reference = render(&p, 48_000, 64, Ticks::ZERO, 300_000);
        for block in [128, 512, 2048] {
            let other = render(&p, 48_000, block, Ticks::ZERO, 300_000);
            let worst = reference.iter().zip(&other).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(worst <= 1e-6, "block {block}: {worst}");
        }
    }

    #[test]
    fn loop_jumps_back_to_its_start() {
        let mut p = click_project();
        p.loop_on = true;
        p.loop_brace = TickRange { start: Ticks::quarters(4), len: Ticks::quarters(4) };
        // 4 bars of loop at 120 BPM = 2 s per pass; play from bar 2 for 5 s.
        let out = render(&p, 48_000, 300, Ticks::quarters(4), 240_000);
        let o = onsets(&out);
        // Beats every 24000 samples, the loop restarts every 96000 samples.
        assert_eq!(&o[..6], &[0, 24_000, 48_000, 72_000, 96_000, 120_000]);
    }

    #[test]
    fn metronome_off_is_silent() {
        let out = render(&Project::default(), 48_000, 512, Ticks::ZERO, 50_000);
        assert!(out.iter().all(|&s| s == 0.0));
    }
}
