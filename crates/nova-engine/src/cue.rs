//! Pre-listening: a small song of its own, heard over the other, after Main.

use std::sync::Arc;

use nova_core::project::Project;

use crate::graph::CHUNK;
use crate::plan::{PlanUpdate, RenderPlan};
use crate::render::Renderer;
use nova_core::time::Ticks;

/// It never stops at once: a click would be heard.
const FADE_SECONDS: f64 = 0.005;

/// Something to listen to.
#[derive(Debug, Clone)]
pub struct Listen {
    pub plan: PlanUpdate,
    /// Where to begin in it.
    pub from: Ticks,
    /// Samples after which it is over.
    pub frames: i64,
    /// Where the song must be for it to start; at once when it is stopped, or without this.
    pub at: Option<Ticks>,
}

#[derive(Debug)]
pub struct Cue {
    renderer: Renderer,
    buf: Vec<f32>,
    /// What comes once the last one is silent.
    next: Option<Listen>,
    /// Samples before it starts.
    wait: i64,
    /// Samples given, of how many. `None`: silent.
    playing: Option<(i64, i64)>,
    stopping: bool,
    /// From 0 to 1, while it stops.
    fade: f32,
    gain: f32,
    target: f32,
}

impl Cue {
    /// Allocates; nothing does afterwards.
    pub fn new(rate: u32) -> Cue {
        let empty = Project::default();
        Cue {
            renderer: Renderer::new(PlanUpdate::fresh(RenderPlan::compile(&empty, rate))),
            buf: vec![0.0; 2 * CHUNK],
            next: None,
            wait: 0,
            playing: None,
            stopping: false,
            fade: 1.0,
            gain: 1.0,
            target: 1.0,
        }
    }

    /// Returns what was going to be played instead.
    pub fn listen(&mut self, l: Listen) -> Option<PlanUpdate> {
        self.stopping = true;
        self.next.replace(l).map(|l| l.plan)
    }

    pub fn stop(&mut self) -> Option<PlanUpdate> {
        self.stopping = true;
        self.next.take().map(|l| l.plan)
    }

    pub fn set_gain(&mut self, gain: f32) {
        self.target = gain;
    }

    /// Samples given so far; `None` when nothing is heard or waits.
    pub fn position(&self) -> Option<i64> {
        self.playing.map(|p| p.0).or(self.next.as_ref().map(|_| 0))
    }

    /// Takes the next one once the last is silent. `song`: where the song is, when it plays.
    /// Returns the plan that is no longer used.
    fn turn(&mut self, song: Option<&Renderer>) -> Option<PlanUpdate> {
        let Listen { plan, from, frames, at } = self.next.take()?;
        let old = self.renderer.set_plan(plan);
        self.renderer.play(from);
        self.wait = match (at, song) {
            (Some(at), Some(r)) => {
                let p = r.plan();
                let own = self.renderer.plan().graph.latency as i64;
                (p.tempo.sample_at(at, p.rate) - r.song_sample() + p.graph.latency as i64 - own).max(0)
            }
            _ => 0,
        };
        self.playing = Some((0, frames));
        (self.stopping, self.fade) = (false, 1.0);
        Some(old)
    }

    /// Before the song renders its block. Returns a plan to free.
    pub fn prepare(&mut self, song: &Renderer) -> Option<PlanUpdate> {
        if self.playing.is_none() || self.fade <= 0.0 {
            self.playing = None;
            return self.turn(song.is_playing().then_some(song));
        }
        None
    }

    /// Adds what is heard to the first two channels.
    pub fn add(&mut self, out: &mut [f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let rate = f64::from(self.renderer.plan().rate);
        let step = (1.0 / (FADE_SECONDS * rate)) as f32;
        for block in out.chunks_mut(CHUNK * channels) {
            let Some((at, of)) = self.playing else { return };
            let total = block.len() / channels;
            if self.stopping && self.wait > 0 {
                self.playing = None;
                return;
            }
            let skip = self.wait.min(total as i64) as usize;
            self.wait -= skip as i64;
            let frames = total - skip;
            let buf = &mut self.buf[..2 * frames];
            if frames == 0 {
                continue;
            }
            self.renderer.process(buf, 2);
            let glide = (self.target - self.gain) / frames as f32;
            for (to, from) in block[skip * channels..].chunks_exact_mut(channels).zip(buf.as_chunks::<2>().0) {
                self.gain += glide;
                if self.stopping {
                    self.fade = (self.fade - step).max(0.0);
                }
                let g = self.gain * self.fade;
                if channels == 1 {
                    to[0] += (from[0] + from[1]) * 0.5 * g;
                } else {
                    to[0] += from[0] * g;
                    to[1] += from[1] * g;
                }
            }
            self.gain = self.target;
            let at = at + frames as i64;
            self.playing = (at < of && self.fade > 0.0).then_some((at, of));
        }
    }
}

/// A plan for [`Listen`].
pub fn plan(p: &Project, library: &crate::plan::Library, opts: crate::plan::RenderOptions) -> PlanUpdate {
    let plan = RenderPlan::compile_with(p, library.rate, library, opts);
    let state = Some(Arc::new(crate::graph::GraphState::new(&plan.graph)));
    PlanUpdate { plan: Arc::new(plan), state }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_data::AudioData;
    use crate::plan::{Library, RenderOptions};
    use crate::realtime::{Command, engine};
    use nova_core::arrangement::{Asset, TrackKind};
    use nova_core::edit;

    /// A sound of one second that is always 0.5.
    fn listen(at: Option<Ticks>) -> Listen {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let asset = Asset { path: "/a".into(), rate: 48_000, channels: 1, frames: 48_000 };
        let c = edit::import_audio(&mut p, t, asset, Ticks::ZERO, "a").unwrap();
        let id = edit::find(&p, c).unwrap().1.clip.audio().unwrap().0;
        let data = AudioData { rate: 48_000, frames: 48_000, channels: vec![vec![0.5; 48_000]] };
        let mut lib = Library { rate: 48_000, ..Default::default() };
        lib.files.insert(id, Arc::new(data));
        let opts = RenderOptions { edge_fades: false, ..Default::default() };
        Listen { plan: plan(&p, &lib, opts), from: Ticks::ZERO, frames: 48_000, at }
    }

    #[test]
    fn it_starts_on_the_bar_and_leaves_without_a_click() {
        let song = PlanUpdate::fresh(RenderPlan::compile(&Project::default(), 48_000));
        let (mut e, mut h) = engine(song);
        h.send(Command::Play(Ticks::ZERO));
        h.send(Command::Listen(listen(Some(Ticks::quarters(1)))));
        let mut out = vec![0.0f32; 2 * 60_000];
        assert_no_alloc::assert_no_alloc(|| out.chunks_mut(2 * 700).for_each(|b| e.process(b, 2)));
        let first = out.chunks(2).position(|f| f[0] != 0.0);
        assert_eq!(first, Some(24_000), "one beat at 120");
        assert_eq!(out[2 * 24_000], 0.5);
        assert!(h.status().cue.is_some());
        // Another one takes its place; what was played goes down first.
        h.send(Command::CueGain(0.5));
        h.send(Command::Listen(listen(None)));
        let mut out = vec![0.0f32; 2 * 9_000];
        assert_no_alloc::assert_no_alloc(|| out.chunks_mut(2 * 500).for_each(|b| e.process(b, 2)));
        assert_eq!(out[2 * 8_999], 0.25);
        h.send(Command::Hush);
        let mut end = vec![0.0f32; 2 * 9_000];
        assert_no_alloc::assert_no_alloc(|| end.chunks_mut(2 * 500).for_each(|b| e.process(b, 2)));
        assert_eq!(end[2 * 8_999], 0.0);
        let steps = end.chunks(2).map(|f| f[0]).collect::<Vec<_>>();
        assert!(steps.windows(2).all(|w| (w[1] - w[0]).abs() < 0.01));
        assert_eq!(h.status().cue, None);
        h.collect();
    }
}
