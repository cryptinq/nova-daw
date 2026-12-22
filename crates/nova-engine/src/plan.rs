//! The render plan: an immutable snapshot of what the engine must play, compiled from the
//! document on the interface thread.

use nova_core::project::{ClickDivision, Project};
use nova_core::time::{Meter, Signature, TempoMap, Ticks};

/// Click length: 40 ms.
const CLICK_SECONDS: f64 = 0.040;

#[derive(Debug, Clone)]
pub struct ClickPlan {
    /// Pre-rendered click sounds, accented (first beat of a bar) and normal.
    pub accent: Vec<f32>,
    pub normal: Vec<f32>,
    pub division: ClickDivision,
}

#[derive(Debug, Clone)]
pub struct RenderPlan {
    pub rate: u32,
    pub tempo: TempoMap,
    pub meter: Meter,
    /// Loop range on the song timeline, in samples from tick 0, when the loop is on.
    pub loop_samples: Option<(i64, i64)>,
    pub click: Option<ClickPlan>,
}

fn click_wave(rate: u32, freq: f64, gain: f64) -> Vec<f32> {
    let n = (CLICK_SECONDS * rate as f64).round() as usize;
    let tau = 0.008 * rate as f64;
    (0..n)
        .map(|i| {
            let t = i as f64;
            // Starts at full amplitude so the onset sample is exact; short fade at the end.
            let fade = ((n - i) as f64 / (0.004 * rate as f64)).min(1.0);
            (gain * (-t / tau).exp() * (std::f64::consts::TAU * freq * t / rate as f64).cos() * fade) as f32
        })
        .collect()
}

impl RenderPlan {
    /// Compiles `project` for a device running at `rate` Hz.
    pub fn compile(project: &Project, rate: u32) -> RenderPlan {
        let tempo = project.tempo.clone();
        let loop_samples = project.loop_on.then(|| {
            (tempo.sample_at(project.loop_brace.start, rate), tempo.sample_at(project.loop_brace.end(), rate))
        });
        let m = &project.metronome;
        let click = (m.on && !m.only_while_recording).then(|| ClickPlan {
            accent: click_wave(rate, 1_760.0, 0.5),
            normal: click_wave(rate, 1_320.0, 0.35),
            division: m.division,
        });
        RenderPlan { rate, tempo, meter: project.meter.clone(), loop_samples, click }
    }

    /// Length of one click step under `signature`.
    pub fn click_step(division: ClickDivision, signature: Signature) -> Ticks {
        match division {
            ClickDivision::Auto => Ticks::beat(signature.denominator),
            ClickDivision::Note(n) => Ticks::beat(n.max(1)),
        }
    }

    /// First click at or after `t`: its position and whether it starts a bar.
    pub fn next_click(&self, division: ClickDivision, t: Ticks) -> (Ticks, bool) {
        let (start, sig) = self.meter.segment_at(t);
        let step = Self::click_step(division, sig).0;
        let rel = (t - start).0;
        let k = rel.div_euclid(step) + i64::from(rel.rem_euclid(step) != 0);
        let mut at = Ticks(start.0 + k * step);
        if let Some(next) = self.meter.next_change_after(t)
            && at >= next
        {
            at = next;
        }
        let (seg, sig) = self.meter.segment_at(at);
        let accent = (at - seg).0.rem_euclid(sig.bar_len().0) == 0;
        (at, accent)
    }
}
