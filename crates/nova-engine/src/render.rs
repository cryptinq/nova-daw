//! The renderer: advances the transport and renders the plan, one block at a time.
//!
//! Real-time safe once constructed: `process` never allocates, locks or frees.

use std::sync::Arc;

use nova_core::time::Ticks;

use crate::plan::RenderPlan;

const MAX_VOICES: usize = 8;

#[derive(Debug, Clone, Copy)]
struct Voice {
    accent: bool,
    pos: usize,
}

/// What the interface needs to know about the transport and the output.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Status {
    pub playing: bool,
    /// Song timeline position, samples from tick 0.
    pub song_sample: i64,
    pub position: Ticks,
    /// Peak of the main output since the previous status, per channel (left, right).
    pub peak: [f32; 2],
    pub rate: u32,
}

#[derive(Debug)]
pub struct Renderer {
    plan: Arc<RenderPlan>,
    playing: bool,
    song_sample: i64,
    voices: [Option<Voice>; MAX_VOICES],
    /// Click, added to both channels.
    mix: Vec<f64>,
    /// Clips, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
    peak: [f32; 2],
}

impl Renderer {
    /// `max_frames`: the largest block `process` will be given.
    pub fn new(plan: Arc<RenderPlan>, max_frames: usize) -> Renderer {
        Renderer {
            plan,
            playing: false,
            song_sample: 0,
            voices: [None; MAX_VOICES],
            mix: vec![0.0; max_frames],
            left: vec![0.0; max_frames],
            right: vec![0.0; max_frames],
            peak: [0.0; 2],
        }
    }

    pub fn max_frames(&self) -> usize {
        self.mix.len()
    }

    /// Swaps the plan and returns the previous one, to be freed off the audio thread.
    pub fn set_plan(&mut self, plan: Arc<RenderPlan>) -> Arc<RenderPlan> {
        std::mem::replace(&mut self.plan, plan)
    }

    pub fn plan(&self) -> &RenderPlan {
        &self.plan
    }

    pub fn play(&mut self, from: Ticks) {
        self.song_sample = self.plan.tempo.sample_at(from, self.plan.rate);
        self.voices = [None; MAX_VOICES];
        self.playing = true;
    }

    /// Resumes from the current position.
    pub fn resume(&mut self) {
        self.playing = true;
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.voices = [None; MAX_VOICES];
    }

    pub fn locate(&mut self, to: Ticks) {
        self.song_sample = self.plan.tempo.sample_at(to, self.plan.rate);
        self.voices = [None; MAX_VOICES];
    }

    pub fn position(&self) -> Ticks {
        self.plan.tempo.ticks_at_seconds(self.song_sample as f64 / self.plan.rate as f64)
    }

    /// Status for the interface; resets the peak hold.
    pub fn take_status(&mut self) -> Status {
        let s = Status {
            playing: self.playing,
            song_sample: self.song_sample,
            position: self.position(),
            peak: self.peak,
            rate: self.plan.rate,
        };
        self.peak = [0.0; 2];
        s
    }

    /// Renders `out.len() / channels` frames of interleaved audio. Frames beyond
    /// `max_frames` are rendered in several passes.
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let total = out.len() / channels;
        let mut done = 0;
        while done < total {
            let n = (total - done).min(self.mix.len());
            self.process_chunk(&mut out[done * channels..(done + n) * channels], channels, n);
            done += n;
        }
    }

    fn process_chunk(&mut self, out: &mut [f32], channels: usize, frames: usize) {
        self.mix[..frames].fill(0.0);
        self.left[..frames].fill(0.0);
        self.right[..frames].fill(0.0);
        let mut done = 0;
        while done < frames {
            let mut n = frames - done;
            if self.playing
                && let Some((_, le)) = self.plan.loop_samples
                && self.song_sample < le
                && self.song_sample + n as i64 > le
            {
                n = (le - self.song_sample) as usize;
            }
            if self.playing {
                self.continue_voices(done, done + n);
                self.start_clicks(done, n);
                self.render_clips(done, n);
                self.song_sample += n as i64;
                if let Some((ls, le)) = self.plan.loop_samples
                    && self.song_sample == le
                    && le > ls
                {
                    self.song_sample = ls;
                }
            }
            done += n;
        }
        for (f, frame) in out.chunks_exact_mut(channels).enumerate() {
            let l = (self.mix[f] + self.left[f]) as f32;
            let r = (self.mix[f] + self.right[f]) as f32;
            if channels == 1 {
                frame[0] = 0.5 * (l + r);
            } else {
                for (c, s) in frame.iter_mut().enumerate() {
                    *s = match c {
                        0 => l,
                        1 => r,
                        _ => 0.0,
                    };
                }
            }
            self.peak[0] = self.peak[0].max(l.abs());
            self.peak[1] = self.peak[1].max(r.abs());
        }
    }

    /// Mixes the clips playing in the song range `[song_sample, song_sample + n)` into
    /// `left`/`right` at offsets `[offset, offset + n)`.
    fn render_clips(&mut self, offset: usize, n: usize) {
        let (s0, s1) = (self.song_sample, self.song_sample + n as i64);
        for tr in &self.plan.tracks {
            // Events are sorted and disjoint: skip those that end before the block.
            let first = tr.events.partition_point(|e| e.end <= s0);
            for ev in &tr.events[first..] {
                if ev.start >= s1 {
                    break;
                }
                let a = ev.start.max(s0);
                let b = ev.end.min(s1);
                let frames = ev.data.frames as i64;
                let (cl, cr) = (ev.data.channel(0), ev.data.channel(1));
                for s in a..b {
                    let i = s - ev.start;
                    let src = ev.src_start + i;
                    if src < 0 || src >= frames {
                        continue;
                    }
                    let g = (ev.gain * ev.envelope(i)) as f64;
                    let o = offset + (s - s0) as usize;
                    self.left[o] += cl[src as usize] as f64 * g;
                    self.right[o] += cr[src as usize] as f64 * g;
                }
            }
        }
    }

    /// Starts the clicks whose onset lies in the song range `[song_sample, song_sample + n)`,
    /// which maps to mix offsets `[offset, offset + n)`.
    fn start_clicks(&mut self, offset: usize, n: usize) {
        let plan = &*self.plan;
        let Some(click) = &plan.click else { return };
        let rate = plan.rate;
        let (s0, s1) = (self.song_sample, self.song_sample + n as i64);
        let mut t = plan.tempo.ticks_at_seconds(s0 as f64 / rate as f64);
        loop {
            let (at, accent) = plan.next_click(click.division, t);
            let cs = plan.tempo.sample_at(at, rate);
            if cs >= s1 {
                break;
            }
            if cs >= s0 {
                let lead = (cs - s0) as usize + offset;
                if let Some(slot) = self.voices.iter_mut().find(|v| v.is_none()) {
                    *slot = Some(Voice { accent, pos: 0 });
                    Self::render_voice(&mut self.mix, click, slot, lead, offset + n);
                }
            }
            t = at + Ticks(1);
        }
    }

    /// Renders one voice into `mix[from..to]`, from its current position.
    fn render_voice(mix: &mut [f64], click: &crate::plan::ClickPlan, slot: &mut Option<Voice>, from: usize, to: usize) {
        let Some(v) = slot else { return };
        let wave = if v.accent { &click.accent } else { &click.normal };
        let mut i = from;
        while i < to && v.pos < wave.len() {
            mix[i] += wave[v.pos] as f64;
            v.pos += 1;
            i += 1;
        }
        if v.pos >= wave.len() {
            *slot = None;
        }
    }

    /// Continues the voices started in earlier segments into `mix[from..to]`.
    fn continue_voices(&mut self, from: usize, to: usize) {
        let Some(click) = &self.plan.click else {
            self.voices = [None; MAX_VOICES];
            return;
        };
        for slot in &mut self.voices {
            Self::render_voice(&mut self.mix, click, slot, from, to);
        }
    }
}
