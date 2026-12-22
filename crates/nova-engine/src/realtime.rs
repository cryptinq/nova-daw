//! The real-time side: the audio callback owns an [`AudioEngine`]; the interface holds the
//! matching [`EngineHandle`]. Commands go through a wait-free queue, plans come back through
//! another one so they are freed on the interface thread, and the status goes through a
//! triple buffer.

use std::time::{Duration, Instant};

use nova_core::time::Ticks;

use crate::live::{LiveEvent, OutEvent};
use crate::plan::PlanUpdate;
use crate::render::{Renderer, Status};

const QUEUE: usize = 256;
const MIDI_QUEUE: usize = 4_096;

#[derive(Debug)]
pub enum Command {
    Plan(PlanUpdate),
    Play(Ticks),
    Resume,
    Stop,
    Locate(Ticks),
    /// Moves playback to `to` when it reaches `at`.
    Jump {
        at: Ticks,
        to: Ticks,
    },
    /// Repeats a range instead of the loop, until `None`.
    Slice(Option<(Ticks, Ticks)>),
}

#[derive(Debug)]
pub struct AudioEngine {
    renderer: Renderer,
    commands: rtrb::Consumer<Command>,
    retired: rtrb::Producer<PlanUpdate>,
    status: triple_buffer::Input<Status>,
    live: rtrb::Consumer<LiveEvent>,
    midi_out: rtrb::Producer<OutEvent>,
    /// Time between the start of a callback and its first sample being heard.
    pub output_latency: Duration,
}

pub struct EngineHandle {
    commands: rtrb::Producer<Command>,
    retired: rtrb::Consumer<PlanUpdate>,
    status: triple_buffer::Output<Status>,
    /// For whoever reads the MIDI ports.
    midi: Option<(rtrb::Producer<LiveEvent>, rtrb::Consumer<OutEvent>)>,
}

impl std::fmt::Debug for EngineHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHandle").finish_non_exhaustive()
    }
}

/// Builds a connected engine and handle.
pub fn engine(plan: PlanUpdate) -> (AudioEngine, EngineHandle) {
    let (cp, cc) = rtrb::RingBuffer::new(QUEUE);
    let (rp, rc) = rtrb::RingBuffer::new(QUEUE);
    let (lp, lc) = rtrb::RingBuffer::new(MIDI_QUEUE);
    let (op, oc) = rtrb::RingBuffer::new(MIDI_QUEUE);
    let (si, so) = triple_buffer::triple_buffer(&Status::default());
    (
        AudioEngine {
            renderer: Renderer::new(plan),
            commands: cc,
            retired: rp,
            status: si,
            live: lc,
            midi_out: op,
            output_latency: Duration::ZERO,
        },
        EngineHandle { commands: cp, retired: rc, status: so, midi: Some((lp, oc)) },
    )
}

impl AudioEngine {
    /// The audio callback body. No allocation, no lock, no free.
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        let now = Instant::now();
        while let Ok(cmd) = self.commands.peek() {
            // A plan is only taken when the old one can be handed back.
            if matches!(cmd, Command::Plan(_)) && self.retired.is_full() {
                break;
            }
            let Ok(cmd) = self.commands.pop() else { break };
            match cmd {
                Command::Plan(p) => {
                    let old = self.renderer.set_plan(p);
                    // Cannot fail: checked above.
                    let _ = self.retired.push(old);
                }
                Command::Play(t) => self.renderer.play(t),
                Command::Resume => self.renderer.resume(),
                Command::Stop => self.renderer.stop(),
                Command::Locate(t) => self.renderer.locate(t),
                Command::Jump { at, to } => self.renderer.jump(at, to),
                Command::Slice(r) => self.renderer.set_slice(r),
            }
        }
        let frames = out.len() / channels.max(1);
        let rate = f64::from(self.renderer.plan().rate);
        while self.renderer.can_play()
            && let Ok(e) = self.live.pop()
        {
            // One block later than played, to the sample: no jitter.
            let age = e.at.map_or(f64::MAX, |t| now.saturating_duration_since(t).as_secs_f64() * rate);
            let frame = (frames as f64 - age).max(0.0) as usize;
            self.renderer.play_live(frame.min(frames.saturating_sub(1)), e);
        }
        self.renderer.process(out, channels);
        let late = self.renderer.plan().graph.latency;
        for e in self.renderer.sent() {
            let at = now + self.output_latency + Duration::from_secs_f64((e.frame + late) as f64 / rate);
            let e = OutEvent { at, port: e.port, channel: e.channel, message: e.message };
            // Full: nobody listens to the ports.
            let _ = self.midi_out.push(e);
        }
        let st = self.renderer.take_status();
        self.status.write(st);
    }

    /// Shares the work with helper threads. Call before the callback starts.
    pub fn set_pool(&mut self, pool: crate::pool::Pool) {
        self.renderer.set_pool(pool);
    }

    /// Moves the transport to `status` (used when the device is reopened).
    pub fn restore(&mut self, status: &Status) {
        self.renderer.locate(status.position);
        if status.playing {
            self.renderer.resume();
        }
    }
}

impl EngineHandle {
    /// Sends a command. Returns `false` if the queue is full.
    pub fn send(&mut self, cmd: Command) -> bool {
        self.commands.push(cmd).is_ok()
    }

    /// The live notes to give, and those to send to the ports. Once per engine.
    pub fn take_midi(&mut self) -> Option<(rtrb::Producer<LiveEvent>, rtrb::Consumer<OutEvent>)> {
        self.midi.take()
    }

    /// Latest status from the audio thread.
    pub fn status(&mut self) -> Status {
        *self.status.read()
    }

    /// Frees the plans the audio thread has handed back. Call once per frame.
    pub fn collect(&mut self) {
        while self.retired.pop().is_ok() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::RenderPlan;
    use nova_core::project::Project;
    use std::sync::Arc;

    #[test]
    fn plans_come_back_to_be_freed() {
        let p = Project::default();
        let (mut eng, mut h) = engine(PlanUpdate::fresh(RenderPlan::compile(&p, 48_000)));
        let next = PlanUpdate::fresh(RenderPlan::compile(&p, 48_000));
        let plan = next.plan.clone();
        assert!(h.send(Command::Plan(next)));
        assert!(h.send(Command::Play(Ticks::ZERO)));
        let mut buf = vec![0.0f32; 512];
        eng.process(&mut buf, 2);
        // The engine holds `plan`; the old plan is in the return queue.
        assert_eq!(Arc::strong_count(&plan), 2);
        h.collect();
        let st = h.status();
        assert!(st.playing);
        assert_eq!(st.song_sample, 256);
    }
}
