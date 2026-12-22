//! The real-time side: the audio callback owns an [`AudioEngine`]; the interface holds the
//! matching [`EngineHandle`]. Commands go through a wait-free queue, plans come back through
//! another one so they are freed on the interface thread, and the status goes through a
//! triple buffer.

use std::time::{Duration, Instant};

use nova_core::time::Ticks;

use crate::capture::{Entry, Packet};
use crate::cue::{Cue, Listen};
use crate::live::{LiveEvent, Out, OutEvent};
use crate::plan::PlanUpdate;
use crate::render::{InputPeaks, Renderer, Status};

const QUEUE: usize = 256;
const MIDI_QUEUE: usize = 4_096;
/// Minutes of playing: a hidden window reads nothing.
const LOG_QUEUE: usize = 65_536;
/// Seconds of a few tracks, for a disk that stalls.
const TAPE_QUEUE: usize = 16_384;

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
    /// Counts this long before the song starts; follows [`Command::Play`].
    CountIn(Ticks),
    Record(bool),
    /// Pre-listens to something.
    Listen(Listen),
    /// Stops pre-listening.
    Hush,
    CueGain(f32),
}

impl Command {
    /// Does what it says. Returns the plan that is no longer used.
    pub fn run(self, r: &mut Renderer) -> Option<PlanUpdate> {
        match self {
            Command::Plan(p) => return Some(r.set_plan(p)),
            Command::Play(t) => r.play(t),
            Command::Resume => r.resume(),
            Command::Stop => r.stop(),
            Command::Locate(t) => r.locate(t),
            Command::Jump { at, to } => r.jump(at, to),
            Command::Slice(s) => r.set_slice(s),
            Command::CountIn(t) => r.count_in(t),
            Command::Record(on) => r.record(on),
            // Not for the song: see [`AudioEngine`].
            Command::Listen(_) | Command::Hush | Command::CueGain(_) => {}
        }
        None
    }
}

#[derive(Debug)]
pub struct AudioEngine {
    renderer: Renderer,
    cue: Cue,
    commands: rtrb::Consumer<Command>,
    retired: rtrb::Producer<PlanUpdate>,
    status: triple_buffer::Input<Status>,
    live: rtrb::Consumer<LiveEvent>,
    midi_out: rtrb::Producer<OutEvent>,
    log: rtrb::Producer<Entry>,
    /// Time between the start of a callback and its first sample being heard.
    pub output_latency: Duration,
    /// From the sound that comes in to the sound that goes out in the same frame, in samples.
    pub input_lag: i64,
}

pub struct EngineHandle {
    commands: rtrb::Producer<Command>,
    retired: rtrb::Consumer<PlanUpdate>,
    status: triple_buffer::Output<Status>,
    log: rtrb::Consumer<Entry>,
    /// For whoever reads the MIDI ports.
    midi: Option<(rtrb::Producer<LiveEvent>, rtrb::Consumer<OutEvent>)>,
    tape: Option<rtrb::Consumer<Packet>>,
    inputs: std::sync::Arc<InputPeaks>,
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
    let (gp, gc) = rtrb::RingBuffer::new(LOG_QUEUE);
    let (tp, tc) = rtrb::RingBuffer::new(TAPE_QUEUE);
    let cue = Cue::new(plan.plan.rate);
    let mut renderer = Renderer::new(plan);
    renderer.set_tape(tp);
    let inputs = renderer.input_peaks();
    let (si, so) = triple_buffer::triple_buffer(&Status::default());
    (
        AudioEngine {
            renderer,
            cue,
            commands: cc,
            retired: rp,
            status: si,
            live: lc,
            midi_out: op,
            log: gp,
            output_latency: Duration::ZERO,
            input_lag: 0,
        },
        EngineHandle { commands: cp, retired: rc, status: so, log: gc, midi: Some((lp, oc)), tape: Some(tc), inputs },
    )
}

impl AudioEngine {
    /// The audio callback body. No allocation, no lock, no free.
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        self.process_duplex(&[], 0, out, channels);
    }

    /// The same with what the device takes in.
    pub fn process_duplex(&mut self, input: &[f32], inputs: usize, out: &mut [f32], channels: usize) {
        let now = Instant::now();
        let frames = out.len() / channels.max(1);
        let rate = f64::from(self.renderer.plan().rate);
        self.renderer.lag = frames as i64 + (self.output_latency.as_secs_f64() * rate).round() as i64;
        while let Ok(cmd) = self.commands.peek() {
            // A plan is only taken when the old one can be handed back; one more place is for
            // what is pre-listened to.
            if matches!(cmd, Command::Plan(_) | Command::Listen(_) | Command::Hush) && self.retired.slots() < 2 {
                break;
            }
            let Ok(cmd) = self.commands.pop() else { break };
            let old = match cmd {
                Command::Listen(l) => self.cue.listen(l),
                Command::Hush => self.cue.stop(),
                Command::CueGain(g) => {
                    self.cue.set_gain(g);
                    None
                }
                cmd => cmd.run(&mut self.renderer),
            };
            if let Some(old) = old {
                // Cannot fail: checked above.
                let _ = self.retired.push(old);
            }
        }
        while self.renderer.can_play()
            && let Ok(e) = self.live.pop()
        {
            // One block later than played, to the sample: no jitter.
            let age = e.at.map_or(f64::MAX, |t| now.saturating_duration_since(t).as_secs_f64() * rate);
            let frame = (frames as f64 - age).max(0.0) as usize;
            self.renderer.play_live(frame.min(frames.saturating_sub(1)), e);
        }
        self.renderer.input_lag = self.input_lag;
        if !self.retired.is_full()
            && let Some(old) = self.cue.prepare(&self.renderer)
        {
            let _ = self.retired.push(old);
        }
        self.renderer.process_duplex(input, inputs, out, channels);
        self.cue.add(out, channels);
        let log = &mut self.log;
        self.renderer.drain_log(|e| log.push(e).is_ok());
        let late = self.renderer.plan().graph.latency;
        for e in self.renderer.sent() {
            let at = now + self.output_latency + Duration::from_secs_f64((e.frame + late) as f64 / rate);
            let what = Out::Message { port: e.port, channel: e.channel, message: e.message };
            // Full: nobody listens to the ports.
            let _ = self.midi_out.push(OutEvent { at, what });
        }
        for &(frame, p) in self.renderer.pulses() {
            let at = now + self.output_latency + Duration::from_secs_f64((frame + late) as f64 / rate);
            let _ = self.midi_out.push(OutEvent { at, what: Out::Pulse(p) });
        }
        let at = Some(now + self.output_latency + Duration::from_secs_f64(frames as f64 / rate));
        let st = Status { cue: self.cue.position(), at, ..self.renderer.take_status() };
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

    /// The sound of the armed tracks, for the files. Once per engine.
    pub fn take_tape(&mut self) -> Option<rtrb::Consumer<Packet>> {
        self.tape.take()
    }

    pub fn input_peaks(&self) -> std::sync::Arc<InputPeaks> {
        self.inputs.clone()
    }

    /// Latest status from the audio thread.
    pub fn status(&mut self) -> Status {
        *self.status.read()
    }

    /// Next entry of the log of what was played.
    pub fn next_logged(&mut self) -> Option<Entry> {
        self.log.pop().ok()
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
