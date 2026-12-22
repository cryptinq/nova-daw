//! The renderer: advances the transport and renders the plan, one block at a time.
//!
//! Real-time safe once constructed: `process` never allocates, locks or frees.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use nova_core::arrangement::TrackId;
use nova_core::time::{PPQ, Ticks};

use crate::capture::{Entry, Logged, MAX_LOGGED, PACKET, Packed, Packet};
use crate::graph::{CHUNK, Chunk, GraphState, MAX_SEGMENTS, Segment};
use crate::live::{HeldKeys, LiveEvent, MAX_EVENTS, Pulse, SPARE, SentEvent};
use crate::plan::{ClickOn, PlanUpdate, RenderPlan};
use crate::pool::Pool;

const MAX_VOICES: usize = 8;
/// In one call. Beyond, they are lost.
const MAX_PULSES: usize = 256;
/// Between two clocks, and in a sixteenth.
const CLOCK: i64 = PPQ / nova_core::sync::CLOCKS;
const SIXTEENTH: i64 = PPQ / 4;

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
    /// What is heard now: behind the transport by the latency of the graph.
    pub position: Ticks,
    /// Peak of the main output since the previous status, per channel (left, right).
    pub peak: [f32; 2],
    pub rate: u32,
    /// Samples rendered since the engine started.
    pub clock: i64,
    /// How far the player hears the song behind the clock, in samples.
    pub late: i64,
    /// What is left of the count-in.
    pub count_in: Option<Ticks>,
    pub recording: bool,
    /// Samples of what is pre-listened to that were heard.
    pub cue: Option<i64>,
    /// When `position` is heard.
    pub at: Option<std::time::Instant>,
}

#[derive(Debug, Clone, Copy)]
struct CountIn {
    len: Ticks,
    /// Samples left, and in all.
    left: i64,
    of: i64,
}

#[derive(Debug)]
pub struct Renderer {
    plan: Arc<RenderPlan>,
    playing: bool,
    song_sample: i64,
    voices: [Option<Voice>; MAX_VOICES],
    /// Click, added to both main outputs.
    mix: Vec<f64>,
    state: Arc<GraphState>,
    pool: Pool,
    /// Samples played since the position last moved, and where it was before.
    since_move: i64,
    before_move: i64,
    peak: [f32; 2],
    /// Quantized jump: when the position reaches the first sample, it moves to the second.
    jump: Option<(i64, i64)>,
    /// Range repeated while the scrub area is held.
    slice: Option<(i64, i64)>,
    /// Played live during the coming call, by frame.
    live: Vec<(usize, LiveEvent)>,
    /// For the ports, since the last call.
    sent: Vec<SentEvent>,
    /// For those that follow the song, since the last call, by frame.
    pulses: Vec<(usize, Pulse)>,
    /// The song started or moved: they have to be told where it is.
    moved: bool,
    /// Sixteenth where they start again, and first bar.
    go: Option<i64>,
    bar: Option<Ticks>,
    /// They were told that the song goes.
    going: bool,
    /// What the ports still hold, by track and port.
    held: HeldKeys<(TrackId, u16)>,
    clock: i64,
    count_in: Option<CountIn>,
    recording: bool,
    /// Time between a key being pressed and the frame it is played at, in samples, without
    /// the latency of the graph.
    pub lag: i64,
    logged: Vec<Entry>,
    /// Time from the sound that comes in to the sound that goes out in the same frame, in
    /// samples, without the latency of the graph.
    pub input_lag: i64,
    /// To the files of the takes.
    tape: Option<rtrb::Producer<Packet>>,
    /// Peak of each channel of the device.
    inputs: Arc<InputPeaks>,
}

/// Levels of the channels of the device, as bits.
#[derive(Debug)]
pub struct InputPeaks([AtomicU32; MAX_INPUTS]);

impl Default for InputPeaks {
    fn default() -> Self {
        InputPeaks(std::array::from_fn(|_| AtomicU32::new(0)))
    }
}

/// Channels of the device that have a meter.
pub const MAX_INPUTS: usize = 64;

impl InputPeaks {
    fn raise(&self, input: &[f32], channels: usize) {
        for (c, to) in self.0.iter().enumerate().take(channels) {
            let peak = input[c..].iter().step_by(channels).fold(0.0f32, |a, x| a.max(x.abs()));
            to.fetch_max(peak.to_bits(), Relaxed);
        }
    }

    /// Peak since the last call.
    pub fn take(&self, channel: usize) -> f32 {
        self.0.get(channel).map_or(0.0, |x| f32::from_bits(x.swap(0, Relaxed)))
    }
}

impl Renderer {
    /// Allocates; the renderer does not afterwards.
    pub fn new(first: PlanUpdate) -> Renderer {
        crate::plan::warm_up();
        let state = first.state.unwrap_or_else(|| Arc::new(GraphState::new(&first.plan.graph)));
        Renderer {
            playing: false,
            song_sample: 0,
            voices: [None; MAX_VOICES],
            mix: vec![0.0; CHUNK],
            plan: first.plan,
            state,
            pool: Pool::default(),
            since_move: 0,
            before_move: 0,
            peak: [0.0; 2],
            jump: None,
            slice: None,
            live: Vec::with_capacity(MAX_EVENTS),
            sent: Vec::with_capacity(MAX_EVENTS + SPARE),
            pulses: Vec::with_capacity(MAX_PULSES),
            moved: false,
            go: None,
            bar: None,
            going: false,
            held: HeldKeys::default(),
            clock: 0,
            count_in: None,
            recording: false,
            lag: 0,
            logged: Vec::with_capacity(MAX_LOGGED),
            input_lag: 0,
            tape: None,
            inputs: Default::default(),
        }
    }

    /// Room for one more live event.
    pub fn can_play(&self) -> bool {
        self.live.len() < self.live.capacity()
    }

    /// Plays `e` at this frame of the coming call.
    pub fn play_live(&mut self, frame: usize, e: LiveEvent) {
        if self.can_play() {
            let at = self.live.partition_point(|x| x.0 <= frame);
            self.live.insert(at, (frame, e));
        }
    }

    /// What the last call sends to the ports, in the order of each track.
    pub fn sent(&self) -> &[SentEvent] {
        &self.sent
    }

    /// What those that follow the song are told of the last call.
    pub fn pulses(&self) -> &[(usize, Pulse)] {
        &self.pulses
    }

    fn pulse(&mut self, frame: usize, p: Pulse) {
        if self.pulses.len() < self.pulses.capacity() {
            self.pulses.push((frame, p));
        }
    }

    /// Tells about `n` samples of the song from `pos`, heard from `frame`.
    fn tell(&mut self, frame: usize, pos: i64, n: usize) {
        let plan = self.plan.clone();
        let (tempo, rate) = (&plan.tempo, plan.rate);
        let end = pos + n as i64;
        let mut at = tempo.ticks_at_seconds(pos as f64 / self.rate());
        // Rounding may put a grid line just before.
        if tempo.sample_at(at + Ticks(1), rate) >= pos && tempo.sample_at(at, rate) >= pos {
            at = Ticks(at.0 - 1);
        }
        if std::mem::take(&mut self.moved) {
            let six = at.0.div_euclid(SIXTEENTH) + 1;
            self.pulse(frame, Pulse::Place(six.clamp(0, 16_383) as u16));
            self.go = Some(six);
            let bar = plan.meter.to_bar_beat(at).bar + 1;
            self.bar = Some(plan.meter.from_bar_beat(bar, 1, 1));
            self.going = true;
        }
        let mut k = at.0.div_euclid(CLOCK) + 1;
        loop {
            let t = Ticks(k * CLOCK);
            let s = tempo.sample_at(t, rate);
            if s >= end {
                return;
            }
            if s >= pos {
                let frame = frame + (s - pos) as usize;
                if self.go.take_if(|six| *six * SIXTEENTH <= t.0).is_some() {
                    self.pulse(frame, Pulse::Go);
                }
                if self.bar.take_if(|b| *b <= t).is_some() {
                    self.pulse(frame, Pulse::Bar);
                }
                self.pulse(frame, Pulse::Clock);
            }
            k += 1;
        }
    }

    /// Where armed tracks send what they take in.
    pub fn set_tape(&mut self, tape: rtrb::Producer<Packet>) {
        self.tape = Some(tape);
    }

    pub fn input_peaks(&self) -> Arc<InputPeaks> {
        self.inputs.clone()
    }

    /// Shares the work with helper threads.
    pub fn set_pool(&mut self, pool: Pool) {
        self.pool = pool;
    }

    /// Swaps the plan, and the graph state when the update has one. Returns what is no longer
    /// used, to be freed off the audio thread.
    pub fn set_plan(&mut self, mut next: PlanUpdate) -> PlanUpdate {
        let id = self.plan.tempo_id;
        let place = (self.plan.tempo != next.plan.tempo)
            .then(|| self.plan.tempo.ticks_at_seconds(self.song_sample as f64 / self.rate()));
        let old = self.swap_plan(&mut next);
        if let Some(t) = place.filter(|_| old) {
            // Another tempo: the song stays on the same beat.
            self.song_sample = self.plan.tempo.sample_at(t, self.plan.rate);
            (self.since_move, self.before_move) = (0, self.song_sample);
        }
        if self.plan.tempo_id != id {
            self.log_move();
        }
        next
    }

    fn swap_plan(&mut self, next: &mut PlanUpdate) -> bool {
        let Some(state) = next.state.as_mut() else {
            if !next.plan.graph.same_layout(&self.plan.graph) {
                debug_assert!(false, "a plan with a new layout must come with its state");
                return false;
            }
            std::mem::swap(&mut self.plan, &mut next.plan);
            return true;
        };
        state.take_over(&next.plan.graph, &self.state, &self.plan.graph);
        std::mem::swap(&mut self.state, state);
        std::mem::swap(&mut self.plan, &mut next.plan);
        true
    }

    /// What a node gave during the last chunk.
    pub fn heard(&self, node: usize, tap: nova_core::mixer::Tap, to: impl FnOnce(&[f32], &[f32])) {
        self.state.heard(node, tap, to);
    }

    pub fn is_playing(&self) -> bool {
        self.running()
    }

    pub fn song_sample(&self) -> i64 {
        self.song_sample
    }

    pub fn plan(&self) -> &RenderPlan {
        &self.plan
    }

    pub fn play(&mut self, from: Ticks) {
        self.song_sample = self.plan.tempo.sample_at(from, self.plan.rate);
        (self.since_move, self.before_move) = (0, self.song_sample);
        self.voices = [None; MAX_VOICES];
        self.jump = None;
        self.count_in = None;
        self.playing = true;
        self.log_move();
    }

    /// Counts this long before the song starts. Call right after [`Renderer::play`].
    pub fn count_in(&mut self, len: Ticks) {
        let bpm = self.plan.tempo.bpm_at(self.plan.tempo.ticks_at_seconds(self.song_sample as f64 / self.rate()));
        let of = (len.as_quarters() * 60.0 / bpm * self.rate()).round() as i64;
        self.count_in = (of > 0).then_some(CountIn { len, left: of, of });
        self.log_move();
    }

    /// Starts or ends a take. While the song plays, both take effect at what is heard now.
    pub fn record(&mut self, on: bool) {
        if self.recording != on {
            self.recording = on;
            let late = if self.running() { self.late() } else { 0 };
            self.log(self.clock - late, Logged::Record(on));
            self.pack(Packet::new(self.clock - late, Packed::Record(on)));
        }
    }

    fn rate(&self) -> f64 {
        f64::from(self.plan.rate)
    }

    fn late(&self) -> i64 {
        self.lag + self.plan.graph.latency as i64
    }

    /// The song moves: playing, and past the count-in.
    fn running(&self) -> bool {
        self.playing && self.count_in.is_none()
    }

    fn log(&mut self, clock: i64, what: Logged) {
        // Full: nobody reads the log.
        if self.logged.len() < self.logged.capacity() {
            self.logged.push(Entry { clock, what });
        }
    }

    fn pack(&mut self, p: Packet) {
        // Full: the files cannot follow. They keep the place of what is missing.
        if let Some(t) = &mut self.tape {
            let _ = t.push(p);
        }
    }

    /// Sends what the armed tracks took in during the chunk that started at `clock`.
    fn send_takes(&mut self, clock: i64, frames: usize) {
        let Some(tape) = &mut self.tape else { return };
        let heard = self.input_lag + self.plan.graph.latency as i64;
        let mut p = Packet::new(clock, Packed::Tick);
        self.state.take(&self.plan.graph, frames, |t, f, x| {
            if f % PACKET == 0 {
                let late = t.late.map_or(heard, |l| l as i64);
                p = Packet::new(clock + f as i64, Packed::Sound { track: t.track, late, mono: t.mono() });
            }
            p.frames[p.n] = x;
            p.n += 1;
            if p.n == PACKET || f + 1 == frames {
                let _ = tape.push(p);
            }
        });
        let _ = tape.push(Packet::new(clock + frames as i64, Packed::Tick));
    }

    fn log_move(&mut self) {
        let song = self.running().then_some(self.song_sample);
        self.moved = song.is_some();
        self.log(self.clock, Logged::Move { song, tempo: self.plan.tempo_id });
    }

    /// Hands the log over, as long as `take` accepts.
    pub fn drain_log(&mut self, mut take: impl FnMut(Entry) -> bool) {
        let n = self.logged.iter().take_while(|e| take(**e)).count();
        self.logged.drain(..n);
    }

    /// Resumes from the current position.
    pub fn resume(&mut self) {
        self.playing = true;
        self.log_move();
    }

    pub fn stop(&mut self) {
        self.record(false);
        self.playing = false;
        self.count_in = None;
        self.log_move();
        self.jump = None;
        self.slice = None;
        self.voices = [None; MAX_VOICES];
    }

    pub fn locate(&mut self, to: Ticks) {
        self.move_to(self.plan.tempo.sample_at(to, self.plan.rate));
        self.voices = [None; MAX_VOICES];
    }

    fn move_to(&mut self, sample: i64) {
        (self.since_move, self.before_move) = (0, self.song_sample);
        self.song_sample = sample;
        if self.running() {
            self.log_move();
        }
    }

    /// Jumps to `to` when playback reaches `at`; at once if that is already past.
    pub fn jump(&mut self, at: Ticks, to: Ticks) {
        let s = |t| self.plan.tempo.sample_at(t, self.plan.rate);
        let (at, to) = (s(at), s(to));
        self.jump = Some((at.max(self.song_sample), to));
    }

    /// Repeats a range instead of the loop until called with `None`.
    pub fn set_slice(&mut self, range: Option<(Ticks, Ticks)>) {
        let s = |t| self.plan.tempo.sample_at(t, self.plan.rate);
        self.slice = range.map(|(a, b)| (s(a), s(b)));
    }

    /// Position heard now.
    pub fn position(&self) -> Ticks {
        let late = if self.playing { self.plan.graph.latency as i64 } else { 0 };
        // Just after a jump, what comes out was before it.
        let s =
            if self.since_move >= late { self.song_sample - late } else { self.before_move - (late - self.since_move) };
        self.plan.tempo.ticks_at_seconds(s.max(0) as f64 / self.plan.rate as f64)
    }

    /// Status for the interface; resets the peak hold.
    pub fn take_status(&mut self) -> Status {
        let s = Status {
            playing: self.playing,
            song_sample: self.song_sample,
            position: self.position(),
            peak: self.peak,
            rate: self.plan.rate,
            clock: self.clock,
            late: self.late(),
            count_in: self.count_in.map(|c| Ticks((c.len.0 as f64 * c.left as f64 / c.of as f64).ceil() as i64)),
            recording: self.recording,
            cue: None,
            at: None,
        };
        self.peak = [0.0; 2];
        s
    }

    /// Renders `out.len() / channels` frames of interleaved audio. Large
    /// blocks are rendered in several passes.
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        self.process_duplex(&[], 0, out, channels);
    }

    /// The same with what the device takes in: as many frames as `out`, or nothing.
    pub fn process_duplex(&mut self, input: &[f32], inputs: usize, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let total = out.len() / channels;
        let (input, inputs) = if input.len() >= total * inputs { (input, inputs) } else { (&[][..], 0) };
        if inputs > 0 {
            self.inputs.raise(input, inputs);
        }
        let mut done = 0;
        self.sent.clear();
        self.pulses.clear();
        while done < total {
            done += self.process_chunk(
                (&input[done * inputs..], inputs),
                &mut out[done * channels..],
                channels,
                (total - done).min(CHUNK),
                done,
            );
        }
        self.live.clear();
    }

    /// Renders up to `frames` frames at the start of `out`; returns how many.
    /// `first` is the frame of the call it starts at.
    fn process_chunk(
        &mut self,
        input: (&[f32], usize),
        out: &mut [f32],
        channels: usize,
        frames: usize,
        first: usize,
    ) -> usize {
        self.mix[..frames].fill(0.0);
        let mut segments = [Segment::default(); MAX_SEGMENTS];
        let mut start = None;
        let mut count = 0;
        let mut done = 0;
        let running = self.running();
        if !running && std::mem::take(&mut self.going) {
            self.pulse(first, Pulse::Stop);
        }
        let (since, before) = (self.since_move, self.before_move);
        let frames = match self.count_in {
            Some(c) => frames.min(c.left as usize),
            None => frames,
        };
        if self.count_in.is_some() {
            self.continue_voices(0, frames);
            self.count(frames);
        }
        let punch = self.plan.punch;
        while done < frames && running && count < MAX_SEGMENTS {
            let pos = self.song_sample;
            // Up to the next point where the position moves: a pending jump first, then the
            // scrub slice, which replaces the loop while it lasts.
            let jump = self.jump.filter(|j| j.0 >= pos);
            let wrap = self.slice.or(self.plan.loop_samples).filter(|&(ls, le)| le > ls && pos < le);
            if let Some((at, to)) = jump
                && at == pos
            {
                self.move_to(to);
                self.jump = None;
                continue;
            }
            let mut n = (frames - done) as i64;
            if let Some((at, _)) = jump {
                n = n.min(at - pos);
            }
            if let Some((_, le)) = wrap {
                n = n.min(le - pos);
            }
            for edge in [punch.0, punch.1] {
                if self.recording && edge > pos {
                    n = n.min(edge - pos);
                }
            }
            let n = n as usize;
            self.continue_voices(done, done + n);
            let click = match self.plan.click.on {
                ClickOn::Never => false,
                ClickOn::Recording => self.recording && (punch.0..punch.1).contains(&pos),
                ClickOn::Always => true,
            };
            if click {
                self.start_clicks(done, n);
            }
            start.get_or_insert(pos);
            segments[count] = Segment { offset: done, n, song: pos };
            count += 1;
            self.tell(first + done, pos, n);
            self.song_sample += n as i64;
            self.clock += n as i64;
            self.since_move += n as i64;
            if let Some((ls, le)) = wrap
                && self.song_sample == le
                && jump.is_none_or(|(at, _)| at != le)
            {
                self.move_to(ls);
            }
            done += n;
        }
        // Stopped: the graph still runs, for the delays and the devices to empty.
        let frames = if running { done } else { frames };
        let clock = if running { self.clock - frames as i64 } else { self.clock };
        if !running {
            self.clock += frames as i64;
        }
        let chunk = Chunk {
            list: segments,
            count,
            frames,
            playing: running,
            song: start.unwrap_or(self.song_sample),
            since,
            before,
            recorded: self.recording.then_some(punch),
            replace: !self.plan.overdub,
        };
        let now = self.live.iter().filter(|(f, _)| (first..first + frames).contains(f));
        self.state.set_live(now.map(|(f, e)| (f - first, *e)));
        self.state.set_input(input.0, input.1, frames);
        self.pool.run(&self.plan, &self.state, chunk);
        self.send_takes(clock, frames);
        self.collect_sent(first);
        self.collect_log(clock);
        if let Some(c) = &mut self.count_in {
            c.left -= frames as i64;
            if c.left <= 0 {
                self.count_in = None;
                self.log_move();
            }
        }
        let graph = &self.plan.graph;
        let out = &mut out[..frames * channels];
        out.fill(0.0);
        self.state.write_outputs(graph, &self.mix[..frames], out, channels);
        for frame in out.chunks_exact_mut(channels) {
            for (c, s) in frame.iter_mut().enumerate() {
                if c < 2 {
                    self.peak[c] = self.peak[c].max(s.abs());
                }
                // The outputs of the device are the first place that clips.
                *s = s.clamp(-1.0, 1.0);
            }
        }
        if channels == 1 {
            self.peak[1] = self.peak[0];
        }
        frames
    }

    /// Logs the keys of the chunk that started at `clock`.
    fn collect_log(&mut self, clock: i64) {
        let late = self.late();
        let logged = &mut self.logged;
        self.state.logged(&self.plan.graph, |track, e| {
            if logged.len() < logged.capacity() {
                let what = Logged::Key { track, channel: e.channel, message: e.message };
                logged.push(Entry { clock: clock + e.offset as i64 - late, what });
            }
        });
    }

    /// Starts the clicks of the next `n` samples of the count-in: whole bars, the first beat
    /// of each accented.
    fn count(&mut self, n: usize) {
        let Some(c) = self.count_in else { return };
        let plan = &*self.plan;
        let at = plan.tempo.ticks_at_seconds(self.song_sample as f64 / self.rate());
        let sig = plan.meter.signature_at(at);
        let (step, bar) = (RenderPlan::click_step(plan.click.division, sig).0.max(1), sig.bar_len().0);
        let done = c.of - c.left;
        let mut t = 0;
        while t < c.len.0 {
            let s = (t as f64 * c.of as f64 / c.len.0 as f64).round() as i64 - done;
            if (0..n as i64).contains(&s)
                && let Some(slot) = self.voices.iter_mut().find(|v| v.is_none())
            {
                *slot = Some(Voice { accent: t % bar == 0, pos: 0 });
                Self::render_voice(&mut self.mix, &plan.click, slot, s as usize, n);
            }
            // Each bar starts the count again.
            t = (t + step).min((t / bar + 1) * bar);
        }
    }

    fn collect_sent(&mut self, first: usize) {
        let (plan, held, sent) = (&self.plan.graph, &mut self.held, &mut self.sent);
        // A track that goes elsewhere now lets go of its keys where it was.
        let goes = |(id, port): (TrackId, u16), c: u8| {
            plan.node(id).is_some_and(|i| plan.nodes[i].sends_to == Some((port, c)))
        };
        let mut push = |e: SentEvent| {
            if sent.len() < sent.capacity() {
                sent.push(e);
            }
        };
        held.release(
            |from, c| !goes(from, c),
            |(_, port), channel, message| push(SentEvent { frame: first, port, channel, message }),
        );
        self.state.sent(plan, |id, port, channel, e| {
            if held.pass((id, port), channel, e.message, true) {
                push(SentEvent { frame: first + e.offset, port, channel, message: e.message });
            }
        });
    }

    /// Starts the clicks whose onset lies in the song range `[song_sample, song_sample + n)`,
    /// which maps to mix offsets `[offset, offset + n)`.
    fn start_clicks(&mut self, offset: usize, n: usize) {
        let plan = &*self.plan;
        let click = &plan.click;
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
        let click = &self.plan.click;
        for slot in &mut self.voices {
            Self::render_voice(&mut self.mix, click, slot, from, to);
        }
    }
}
