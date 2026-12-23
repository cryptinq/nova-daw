//! The audio graph: one node per track, one delay per connection.
//!
//! [`GraphPlan`] is immutable and compiled on the interface thread. [`GraphState`] holds what
//! lasts between blocks (delay lines, smoothed gains, devices); when the layout of the graph
//! changes, a new state is built off the audio thread and takes over the content of the old one.
//!
//! Every signal carries a latency. A node aligns its inputs on the latest one, so that what
//! was at the same place in the song meets at the same sample, whatever the path.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, RwLock};

use nova_core::arrangement::{DeviceId, Probe, TrackId, TrackKind};
use nova_core::automation::ParamId;
use nova_core::clip_envelope::ClipParam;
use nova_core::midi::Message;
use nova_core::mixer::{self, EdgeKind, Input, MidiSource, MidiTarget, Monitor, Output, Tap, db_gain};
use nova_core::native::{Native, Role};
use nova_core::project::Project;

use nova_dsp::stretch::Stretchers;
use nova_dsp::voice::Voice;

use crate::automation::{Curve, Curves, MixerMoves, Moving, ParamPoint, STEP, send_gain};
use crate::chain::{self, DevicePlan, DeviceState};
use crate::live::{HeldKeys, LiveEvent, MAX_EVENTS, MidiEvent, SPARE, Source, insert, is_panic};
use crate::notes::{NoteDelay, NotePlan, NotePlayer};
use crate::plan::{ClipEvent, Library, RenderOptions, RenderPlan, prepare_events, render_events};

/// Largest number of frames the graph processes at once.
pub const CHUNK: usize = 512;
/// Gain changes are spread over 5 ms.
const RAMP_SECONDS: f64 = 0.005;
/// Level of a connection that nothing opens, not even automation.
const CUT: f32 = f32::NEG_INFINITY;
/// Time constant of the RMS meters.
const RMS_SECONDS: f64 = 0.3;

pub type Stereo<T> = [Vec<T>; 2];

pub(crate) fn stereo<T: Clone + Default>() -> Stereo<T> {
    [vec![T::default(); CHUNK], vec![T::default(); CHUNK]]
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdgePlan {
    pub src: usize,
    pub src_id: TrackId,
    pub tap: Tap,
    pub kind: EdgeKind,
    pub delay: usize,
    pub gain: f32,
    /// Automated sends: their level, and how late the song is where it applies.
    moves: Option<(Moving, usize)>,
    /// Place of the device and of its extra output, when that is what is read.
    aux: Option<(usize, usize)>,
}

impl EdgePlan {
    fn same_layout(&self, o: &EdgePlan) -> bool {
        (self.src, self.tap, self.kind, self.delay, self.aux) == (o.src, o.tap, o.kind, o.delay, o.aux)
            && self.src_id == o.src_id
    }
}

/// What a track's clips play.
#[derive(Debug, Clone, Default)]
pub struct TrackEvents {
    pub clips: Arc<[ClipEvent]>,
    /// Envelope of the gain of the clips.
    pub gain: Option<Curve>,
    pub notes: NotePlan,
    pub curves: Curves,
    /// What the clips do to the controls of the track.
    pub modulation: Arc<[(ParamId, Curve)]>,
}

/// What a MIDI track listens to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Listen {
    #[default]
    Nothing,
    All,
    One(Source),
}

impl Listen {
    fn hears(self, s: Source) -> bool {
        match self {
            Listen::Nothing => false,
            Listen::All => matches!(s, Source::Port(_) | Source::Computer),
            Listen::One(o) => o == s,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NodePlan {
    pub id: TrackId,
    pub edges: Vec<EdgePlan>,
    pub devices: Vec<DevicePlan>,
    /// Latency of the node's inputs, applied to its own clips.
    pub clip_delay: usize,
    pub events: Arc<[ClipEvent]>,
    /// Rate of the vocoders some of its clips need.
    pub stretch: Option<u32>,
    pub gain: Option<Curve>,
    pub notes: NotePlan,
    /// Live notes it takes, and from which channel.
    pub listen: Listen,
    pub channel: Option<u8>,
    /// Port and channel its notes go to.
    pub sends_to: Option<(u16, u8)>,
    /// The instrument sounds: heard, or fed by a track that is.
    pub instrument_on: bool,
    /// The track's own sound is not silenced by a solo elsewhere.
    pub heard: bool,
    /// Clips play: heard, and not replaced by the input.
    pub clips_on: bool,
    pub monitor: Monitor,
    pub arm: bool,
    /// Device channels it listens to.
    pub external: Option<(u16, bool)>,
    /// Records Main: silent meanwhile.
    pub resamples: bool,
    /// Volume, pan and activator.
    pub matrix: [f32; 4],
    /// The same when they are automated, and how late the song is there.
    pub moves: Option<MixerMoves>,
    pub out_at: usize,
    /// Latency before the devices, after them and after the mixer.
    pub late: [i64; 3],
}

impl NodePlan {
    /// Allocates.
    pub fn stretchers(&self) -> Stretchers {
        self.stretch.map_or_else(Stretchers::default, Stretchers::new)
    }

    fn instrument(&self) -> Option<usize> {
        self.devices.iter().position(|d| d.role == Role::Instrument && !d.nested)
    }

    /// Whether the track's own sound is heard: its clips, or its instrument.
    fn own_sound(&self) -> bool {
        if self.instrument().is_some() { self.instrument_on } else { self.clips_on }
    }
}

/// A track that leaves through the device.
#[derive(Debug, Clone, PartialEq)]
pub struct OutPlan {
    pub src: usize,
    pub first: u16,
    pub stereo: bool,
    pub delay: usize,
    pub gain: f32,
}

/// Something to record from: a place on a track, and how long it waits for the others.
#[derive(Debug, Clone, PartialEq)]
pub struct TakeSource {
    pub src: usize,
    pub tap: Tap,
    aux: Option<(usize, usize)>,
    pub delay: usize,
}

/// What an armed audio track records.
#[derive(Debug, Clone, PartialEq)]
pub struct TakePlan {
    pub track: TrackId,
    pub external: Option<(u16, bool)>,
    pub sources: Vec<TakeSource>,
    /// How late the song is where the sound is taken; `None`: as late as the musician heard it.
    pub late: Option<usize>,
}

impl TakePlan {
    pub fn mono(&self) -> bool {
        self.sources.is_empty() && matches!(self.external, Some((_, false)))
    }
}

#[derive(Debug, Clone, Default)]
pub struct GraphPlan {
    /// Armed audio tracks.
    pub takes: Vec<TakePlan>,
    /// Channels of the device that are listened to.
    pub inputs: usize,
    pub nodes: Vec<NodePlan>,
    /// Nodes in the order they can be processed; those of one level do not depend on each other.
    pub order: Vec<usize>,
    /// End of each level in `order`.
    pub levels: Vec<usize>,
    pub outs: Vec<OutPlan>,
    /// Latency of the device outputs.
    pub latency: usize,
    /// Smoothing length of the gains, in samples.
    pub ramp: u32,
    /// Starting in the middle of a note plays it.
    pub chase: bool,
    pub auto_reset: bool,
    /// RMS smoothing per sample.
    pub rms: f32,
    /// Node of a track, sorted by track.
    pub index: Vec<(TrackId, usize)>,
}

/// Order of the nodes by level. A loop cannot come from the interface; in a damaged file, the
/// connections that close it are dropped.
fn levels(n: usize, edges: &mut Vec<(usize, usize, mixer::Edge)>) -> Vec<usize> {
    let mut level = vec![None; n];
    let mut placed = 0;
    for depth in 0.. {
        if placed == n {
            break;
        }
        let ready: Vec<usize> = (0..n)
            .filter(|&v| level[v].is_none())
            .filter(|&v| edges.iter().all(|(a, b, _)| *b != v || level[*a].is_some()))
            .collect();
        if ready.is_empty() {
            let Some(v) = (0..n).find(|&v| level[v].is_none()) else { break };
            edges.retain(|(a, b, _)| *b != v || level[*a].is_some());
            continue;
        }
        placed += ready.len();
        for v in ready {
            level[v] = Some(depth);
        }
    }
    level.into_iter().map(|l| l.unwrap_or(0)).collect()
}

impl GraphPlan {
    pub fn node(&self, id: TrackId) -> Option<usize> {
        self.index.binary_search_by_key(&id, |(t, _)| *t).ok().map(|i| self.index[i].1)
    }

    /// `events`: the clips of each track. `library`: files, plug-ins and ports.
    pub fn compile(
        p: &Project,
        rate: u32,
        opts: RenderOptions,
        library: &Library,
        events: impl FnMut(&nova_core::arrangement::Track) -> TrackEvents,
    ) -> GraphPlan {
        let (hosted, ports) = (&library.hosted, &library.ports);
        let sounds = |n: &Native, v: &[f64]| crate::plan::sample_plan(p, library, rate, n, v);
        let tracks: Vec<_> = p.all_tracks().collect();
        let mut index: Vec<(TrackId, usize)> = tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        index.sort_unstable();
        let node = |id: TrackId| index.binary_search_by_key(&id, |(t, _)| *t).ok().map(|i| index[i].1);

        let doc_edges = mixer::edges(p);
        let solo = mixer::solo(p, &doc_edges, opts.solo_in_place);
        let mut edges: Vec<(usize, usize, mixer::Edge)> = Vec::with_capacity(doc_edges.len());
        for (i, e) in doc_edges.iter().enumerate() {
            let (Some(a), Some(b)) = (node(e.from), node(e.to)) else { continue };
            let mut e = *e;
            // The activator cuts what leaves the track, notes included.
            let cut = e.kind.is_midi() && !tracks[a].active;
            if cut || solo.as_ref().is_some_and(|s| !s.edges[i]) {
                e.db = CUT;
            }
            edges.push((a, b, e));
        }
        let level = levels(tracks.len(), &mut edges);
        let mut order: Vec<usize> = (0..tracks.len()).collect();
        order.sort_by_key(|&i| level[i]);
        let ends: Vec<usize> =
            (1..=order.len()).filter(|&i| i == order.len() || level[order[i]] != level[order[i - 1]]).collect();

        // Latency of each node before and after its devices.
        let on = opts.compensation;
        let mut before = vec![0i64; tracks.len()];
        let mut after = vec![0i64; tracks.len()];
        let mut nodes: Vec<Option<NodePlan>> = tracks.iter().map(|_| None).collect();
        // Latency at the output of each device that has extra outputs.
        let mut aux_at: std::collections::HashMap<DeviceId, chain::Extra> = Default::default();
        let taken = |tap: Tap| if let Tap::Aux { device, .. } = tap { Some(device) } else { None };
        let inputs = tracks.iter().filter_map(|t| match t.routing.input {
            Input::Track { tap, .. } => taken(tap),
            _ => None,
        });
        let sides = tracks.iter().flat_map(|t| t.devices()).filter_map(|d| taken(d.sidechain?.tap));
        let tapped: std::collections::HashSet<DeviceId> = inputs.chain(sides).collect();
        // Negative track delays play earlier: the others wait.
        let shift = |i: usize, tap: Tap, kind: EdgeKind| -> i64 {
            let moved = tap == Tap::PostMixer || kind == EdgeKind::Send;
            if on && moved { tracks[i].mixer.delay.samples(rate) } else { 0 }
        };
        let own: Vec<TrackEvents> = tracks.iter().map(|t| &***t).map(events).collect();
        for &v in &order {
            let t = tracks[v];
            let curves = &own[v].curves;
            let incoming: Vec<_> = edges.iter().filter(|(_, b, _)| *b == v).map(|(a, _, e)| (*a, e)).collect();
            let arrives = |a: usize, e: &mixer::Edge, after: &[i64]| -> i64 {
                if e.kind.is_midi() {
                    // Notes are known before any sound; only the track delay moves them.
                    return -shift(a, Tap::PostMixer, e.kind);
                }
                let l = match e.tap {
                    Tap::PreFx => before[a],
                    Tap::Aux { device, .. } => aux_at.get(&device).map_or(after[a], |x| x.at),
                    _ => after[a],
                };
                l - shift(a, e.tap, e.kind)
            };
            let is_side = |e: &mixer::Edge| matches!(e.kind, EdgeKind::SideChain(_)) || e.kind.is_midi();
            let start =
                incoming.iter().filter(|(_, e)| !is_side(e)).map(|(a, e)| arrives(*a, e, &after)).fold(0, i64::max);
            let ready = |i: usize, at: i64| {
                let enters = |k: EdgeKind| matches!(k, EdgeKind::SideChain(j) | EdgeKind::Feed(j, _) if j == i);
                let side = incoming.iter().filter(|(_, e)| enters(e.kind));
                side.map(|(a, e)| arrives(*a, e, &after)).fold(at, i64::max)
            };
            let mut row = chain::Compiler {
                t,
                curves,
                hosted,
                sounds: &sounds,
                compensation: on,
                rate,
                ready: &ready,
                devices: Vec::new(),
                places: Vec::new(),
                tapped: &|id| tapped.contains(&id),
                extra: Vec::new(),
            };
            let at = row.row(&t.chain, start, 0, false);
            let chain::Compiler { devices, places: device_at, extra, .. } = row;
            let plans = incoming.iter().filter_map(|(a, e)| {
                let (target, kind) = match e.kind {
                    EdgeKind::SideChain(i) => device_at[i].map(|(at, k)| (at, EdgeKind::SideChain(k)))?,
                    EdgeKind::Feed(i, c) => device_at[i].map(|(at, k)| (at, EdgeKind::Feed(k, c)))?,
                    // Joins the notes of the track.
                    EdgeKind::Notes | EdgeKind::Made(_) => (arrives(*a, e, &after), e.kind),
                    k => (start, k),
                };
                let aux = match e.tap {
                    // Silent when the device is off, missing, or has fewer outputs.
                    Tap::Aux { device, bus } => Some(aux_at.get(&device)?.bus(bus)?),
                    _ => None,
                };
                let sent = matches!(e.kind, EdgeKind::Send) && e.db != CUT;
                let level = sent.then(|| own[*a].curves.get(tracks[*a], ParamId::Send(t.id))).flatten();
                Some(EdgePlan {
                    moves: level.map(|m| (m, target.max(0) as usize)),
                    aux,
                    src: *a,
                    src_id: e.from,
                    tap: e.tap,
                    kind,
                    delay: (target - arrives(*a, e, &after)).max(0) as usize,
                    gain: db_gain(e.db),
                })
            });
            let edges: Vec<EdgePlan> = plans.collect();
            aux_at.extend(extra);
            let volume = if t.active { db_gain(t.mixer.volume_db) } else { 0.0 };
            let heard = solo.as_ref().is_none_or(|s| s.sources.contains(&t.id));
            let TrackEvents { clips, notes, gain, .. } = own[v].clone();
            let port = |name: &String| ports.iter().position(|p| p == name).map(|i| i as u16);
            let listen = match &t.midi.input {
                _ if t.kind != TrackKind::Midi => Listen::Nothing,
                MidiSource::None => Listen::Nothing,
                MidiSource::All => Listen::All,
                MidiSource::Computer => Listen::One(Source::Computer),
                MidiSource::Port(name) => port(name).map_or(Listen::Nothing, |i| Listen::One(Source::Port(i))),
                MidiSource::Track(id) => Listen::One(Source::Track(*id)),
                // Comes by its edge.
                MidiSource::Plugin(_) => Listen::Nothing,
            };
            let sends_to = match &t.midi.output {
                MidiTarget::Port { name, channel } if t.instrument().is_none() && t.active && heard => {
                    port(name).map(|i| (i, *channel))
                }
                _ => None,
            };
            let fed = edges.iter().any(|e| e.kind.is_midi() && e.gain > 0.0);
            nodes[v] = Some(NodePlan {
                id: t.id,
                listen,
                channel: t.midi.channel,
                sends_to,
                instrument_on: heard || fed,
                edges,
                devices,
                clip_delay: start as usize,
                stretch: clips.iter().any(|c| matches!(c.voice, Voice::Stretch(_))).then_some(rate),
                events: clips,
                gain,
                notes,
                heard,
                clips_on: heard && t.routing.monitor != Monitor::In,
                monitor: t.routing.monitor,
                arm: t.mixer.arm
                    && (t.kind == TrackKind::Midi
                        || t.routing.input != Input::None
                        || tracks.iter().any(|o| o.routing.output == Output::Track(t.id))),
                external: match t.routing.input {
                    Input::External { first, stereo } if t.kind == TrackKind::Audio => Some((first, stereo)),
                    _ => None,
                },
                resamples: t.kind == TrackKind::Audio && t.routing.input == Input::Main,
                matrix: t.mixer.pan.matrix().map(|g| g * volume),
                moves: MixerMoves::compile(t, curves),
                out_at: at.max(0) as usize,
                late: [start, at, at - shift(v, Tap::PostMixer, EdgeKind::Output)],
            });
            before[v] = start;
            after[v] = at;
        }

        // Taken once the whole graph is done: a take depends on no order.
        let armed = tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Audio && t.mixer.arm);
        let take = |(v, t): (usize, &&Arc<nova_core::arrangement::Track>)| -> Option<TakePlan> {
            let place = |src: usize, tap: Tap| {
                let (aux, at) = match tap {
                    Tap::PreFx => (None, before[src]),
                    Tap::Aux { device, bus } => {
                        let x = aux_at.get(&device)?;
                        (Some(x.bus(bus)?), x.at)
                    }
                    _ => (None, after[src]),
                };
                Some((src, tap, aux, at - shift(src, tap, EdgeKind::Input)))
            };
            let chosen = match t.routing.input {
                Input::Track { track, tap } => node(track).and_then(|i| place(i, tap)),
                Input::Main => node(p.main.id).and_then(|i| place(i, Tap::PostMixer)),
                _ => None,
            };
            let sent = (0..tracks.len()).filter(|&i| tracks[i].routing.output == Output::Track(t.id));
            let found: Vec<_> = chosen.into_iter().chain(sent.filter_map(|i| place(i, Tap::PostMixer))).collect();
            let external = nodes[v].as_ref()?.external;
            if external.is_none() && found.is_empty() {
                return None;
            }
            let keeps = t.routing.keep_latency && t.routing.monitor != Monitor::Off;
            // With the input of the device, others are recorded as they are heard with it.
            let least = if external.is_some() { before[v] } else { 0 };
            let late = found.iter().map(|f| f.3).fold(least, i64::max);
            let source =
                |(src, tap, aux, at): (usize, Tap, _, i64)| TakeSource { src, tap, aux, delay: (late - at) as usize };
            Some(TakePlan {
                track: t.id,
                late: (external.is_none() || keeps || !found.is_empty()).then_some(late as usize),
                external,
                sources: found.into_iter().map(source).collect(),
            })
        };
        let takes: Vec<TakePlan> = armed.filter_map(take).collect();
        let listened = nodes.iter().flatten().filter_map(|n| n.external);
        let inputs = listened.map(|(first, stereo)| first as usize + if stereo { 2 } else { 1 }).max().unwrap_or(0);

        let mut outs: Vec<(OutPlan, i64)> = Vec::new();
        for (i, t) in tracks.iter().enumerate() {
            let (first, stereo) = match (t.kind, t.routing.output) {
                (_, Output::External { first, stereo }) => (first, stereo),
                (TrackKind::Main, _) => (0, true),
                _ => continue,
            };
            let heard = t.kind == TrackKind::Main || solo.as_ref().is_none_or(|s| s.outputs.contains(&t.id));
            let gain = if heard { 1.0 } else { 0.0 };
            let at = after[i] - shift(i, Tap::PostMixer, EdgeKind::Output);
            outs.push((OutPlan { src: i, first, stereo, delay: 0, gain }, at));
        }
        let latency = outs.iter().map(|(_, at)| *at).fold(0, i64::max);
        GraphPlan {
            takes,
            inputs,
            nodes: nodes.into_iter().flatten().collect(),
            order,
            levels: ends,
            outs: outs.into_iter().map(|(o, at)| OutPlan { delay: (latency - at) as usize, ..o }).collect(),
            latency: latency as usize,
            chase: opts.chase_notes,
            auto_reset: opts.auto_reset,
            ramp: (RAMP_SECONDS * rate as f64) as u32,
            rms: 1.0 - (-1.0 / (RMS_SECONDS * rate as f64)).exp() as f32,
            index,
        }
    }

    /// Whether a state built for `o` fits this plan: same nodes, connections, delays, devices.
    pub fn same_layout(&self, o: &GraphPlan) -> bool {
        let node = |(a, b): (&NodePlan, &NodePlan)| {
            a.id == b.id
                && a.clip_delay == b.clip_delay
                && a.stretch == b.stretch
                && a.devices.len() == b.devices.len()
                && a.devices.iter().zip(&b.devices).all(|(x, y)| x.same_layout(y) && x.same_processor(y))
                && a.edges.len() == b.edges.len()
                && a.edges.iter().zip(&b.edges).all(|(x, y)| x.same_layout(y))
        };
        self.nodes.len() == o.nodes.len()
            && self.inputs == o.inputs
            && self.takes.len() == o.takes.len()
            && self.takes.iter().zip(&o.takes).all(|(a, b)| a.track == b.track && a.sources == b.sources)
            && self.latency == o.latency
            && self.outs.len() == o.outs.len()
            && self.outs.iter().zip(&o.outs).all(|(a, b)| (a.src, a.delay) == (b.src, b.delay))
            && self.nodes.iter().zip(&o.nodes).all(node)
    }
}

/// A gain that reaches its target in a straight line.
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    now: f32,
    target: f32,
    step: f32,
    left: u32,
}

impl Ramp {
    pub(crate) fn new(v: f32) -> Ramp {
        Ramp { now: v, target: v, step: 0.0, left: 0 }
    }

    /// Starts at the first gain it is given.
    pub(crate) fn unset() -> Ramp {
        Ramp::new(f32::NAN)
    }

    pub(crate) fn aim(&mut self, v: f32, len: u32) {
        if self.target.is_nan() {
            *self = Ramp::new(v);
        } else if v != self.target {
            self.target = v;
            self.left = len.max(1);
            self.step = (v - self.now) / self.left as f32;
        }
    }

    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.now = if self.left == 0 { self.target } else { self.now + self.step };
        }
        self.now
    }

    /// Settled on zero: nothing to add.
    fn silent(&self) -> bool {
        self.left == 0 && self.now == 0.0
    }
}

#[derive(Debug, Default)]
pub struct DelayLine {
    buf: [Vec<f32>; 2],
    pos: usize,
}

impl DelayLine {
    pub fn new(len: usize) -> DelayLine {
        DelayLine { buf: [vec![0.0; len], vec![0.0; len]], pos: 0 }
    }

    #[inline]
    pub fn next(&mut self, l: f32, r: f32) -> (f32, f32) {
        let n = self.buf[0].len();
        if n == 0 {
            return (l, r);
        }
        let out = (self.buf[0][self.pos], self.buf[1][self.pos]);
        self.buf[0][self.pos] = l;
        self.buf[1][self.pos] = r;
        self.pos = if self.pos + 1 == n { 0 } else { self.pos + 1 };
        out
    }

    /// Takes the content of `old` when it has the same length.
    pub(crate) fn take_over(&mut self, old: &mut DelayLine) {
        if self.buf[0].len() == old.buf[0].len() {
            std::mem::swap(self, old);
        }
    }
}

/// Whose notes this edge brings to the input of a track.
fn source(e: &EdgePlan) -> Option<Source> {
    match e.kind {
        EdgeKind::Notes => Some(Source::Track(e.src_id)),
        EdgeKind::Made(id) => Some(Source::Instrument(id)),
        _ => None,
    }
}

/// Where the song is, for the first sample of a block.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Transport {
    pub playing: bool,
    pub rate: f64,
    pub sample: i64,
    /// In quarter notes, like the bar and the loop.
    pub position: f64,
    pub bar: f64,
    pub cycle: Option<(f64, f64)>,
    pub bpm: f64,
    pub signature: (u8, u8),
}

/// What a device gets besides its audio.
#[derive(Debug)]
pub struct Block<'a> {
    /// The side-chain, `None` when the device has no source.
    pub side: Option<[&'a [f32]; 2]>,
    /// What a sampler plays.
    pub sound: Option<nova_dsp::instrument::Sound<'a>>,
    pub transport: Transport,
    /// Scale of the clip that plays, or else of the set.
    pub scale: nova_core::scale::Scale,
    /// Global amount of the grooves.
    pub groove: f64,
    /// Notes and controllers for this block, in order.
    pub events: &'a [MidiEvent],
    /// The device was off until now: notes it may still hold must end.
    pub fresh: bool,
    /// Automation, by parameter then by offset: straight lines between the points.
    pub params: &'a [ParamPoint],
    /// Extra outputs, to fill.
    pub aux: &'a mut [Stereo<f32>],
    /// Places of the parameters of a device of Nova, except those that move by themselves.
    pub values: &'a [f64],
    pub moving: &'a [(u32, Moving)],
    /// Notes that a MIDI effect passes on, or that an instrument makes: added in the order of
    /// their offsets, by [`insert`].
    pub out: &'a mut Vec<MidiEvent>,
    pub meter: &'a NodeMeter,
}

/// A device at work. `process` runs on an audio thread: no allocation, no blocking lock. At
/// most [`CHUNK`] samples at a time.
pub trait Processor: Send + Sync + std::fmt::Debug {
    fn process(&mut self, io: [&mut [f32]; 2], block: Block<'_>);
}

/// A plug-in instance that outlives the plans, owned by the interface thread.
pub trait Hosted: Send + Sync + std::fmt::Debug {
    /// Latency in samples.
    fn latency(&self) -> usize;
    /// Stereo outputs besides the main one.
    fn extra_outputs(&self) -> usize;
    fn processor(&self) -> Box<dyn Processor>;
}

/// The loaded plug-ins, by device.
pub type HostedDevices = std::collections::HashMap<DeviceId, Arc<dyn Hosted>>;

#[derive(Debug)]
enum ProbeState {
    Delay(DelayLine),
    Invert,
    Subtract,
    Keys(u32),
}

impl Processor for ProbeState {
    fn process(&mut self, [l, r]: [&mut [f32]; 2], block: Block<'_>) {
        if let ProbeState::Keys(held) = self {
            l.fill(0.0);
            let mut done = 0;
            for e in block.events {
                r[done..e.offset].fill(*held as f32 * 0.01);
                done = e.offset;
                match e.message {
                    Message::On { velocity, .. } => {
                        l[e.offset] += velocity as f32 / 127.0;
                        *held += 1;
                    }
                    Message::Off { .. } => *held -= 1,
                    _ => {}
                }
            }
            r[done..].fill(*held as f32 * 0.01);
            return;
        }
        let side = |c: usize, i: usize| block.side.map_or(0.0, |s| s[c][i]);
        for i in 0..l.len() {
            (l[i], r[i]) = match self {
                ProbeState::Delay(d) => d.next(l[i], r[i]),
                ProbeState::Invert => (-l[i], -r[i]),
                ProbeState::Subtract => (l[i] - side(0, i), r[i] - side(1, i)),
                ProbeState::Keys(_) => (l[i], r[i]),
            };
        }
    }
}

pub(crate) fn probe(p: Probe) -> Box<dyn Processor> {
    Box::new(match p {
        Probe::Delay(n) => ProbeState::Delay(DelayLine::new(n as usize)),
        Probe::Invert => ProbeState::Invert,
        Probe::Subtract => ProbeState::Subtract,
        Probe::Keys => ProbeState::Keys(0),
    })
}

#[derive(Debug)]
pub struct EdgeState {
    delay: DelayLine,
    gain: Ramp,
}

#[derive(Debug)]
struct NodeState {
    /// Taps, read by the nodes that follow.
    pre: Stereo<f32>,
    fx: Stereo<f32>,
    post: Stereo<f32>,
    sum: Stereo<f64>,
    input: Stereo<f64>,
    side: Stereo<f32>,
    /// Samples where one of the track's clips plays.
    busy: Vec<bool>,
    stretchers: Stretchers,
    edges: Vec<EdgeState>,
    devices: Vec<DeviceState>,
    clip_delay: DelayLine,
    clip_gain: Ramp,
    external_gain: Ramp,
    input_gain: Ramp,
    matrix: [Ramp; 4],
    mean_square: [f32; 2],
    /// The notes of the track: those of its clips, then those that come in.
    player: NotePlayer,
    keys: HeldKeys<Source>,
    /// Keys that reach the track, heard or not, and what is held of them.
    logged: Vec<MidiEvent>,
    taken: HeldKeys<Source>,
    /// Its notes once its MIDI effects are done with them.
    played: Vec<MidiEvent>,
    /// The notes its instrument makes.
    made: Vec<MidiEvent>,
}

/// Levels of one track, written by the audio threads and read by the interface.
#[derive(Debug, Default)]
pub struct NodeMeter {
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
    /// Processing time over the duration of the block, in thousandths.
    load: AtomicU32,
    /// Highest velocity among the notes that started.
    notes: AtomicU32,
    /// What a device of Nova shows of itself.
    shows: [AtomicU32; 4],
    /// Keys held on a MIDI effect, a bit each from the lowest.
    keys: [AtomicU32; 4],
    /// The last samples, for a device that shows a spectrum.
    scope: Option<Box<Scope>>,
}

/// Both channels together, the oldest over-written first.
#[derive(Debug)]
pub struct Scope {
    past: Vec<AtomicU32>,
    at: AtomicU32,
}

pub const SCOPE: usize = 4096;

impl Scope {
    /// The last [`SCOPE`] samples, in order.
    pub fn read(&self) -> Vec<f32> {
        let at = self.at.load(Relaxed) as usize;
        (0..SCOPE).map(|i| f32::from_bits(self.past[(at + i) % SCOPE].load(Relaxed))).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Levels {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    pub load: f32,
    /// 0 when no note started.
    pub velocity: u8,
    pub shows: [f32; 4],
}

impl NodeMeter {
    /// Allocates.
    pub(crate) fn with_scope() -> NodeMeter {
        let past = (0..SCOPE).map(|_| AtomicU32::new(0)).collect();
        NodeMeter { scope: Some(Box::new(Scope { past, at: AtomicU32::new(0) })), ..Default::default() }
    }

    pub fn keys(&self) -> u128 {
        self.keys.iter().rev().fold(0, |k, w| k << 32 | u128::from(w.load(Relaxed)))
    }

    pub(crate) fn hold(&self, keys: u128) {
        self.keys.iter().enumerate().for_each(|(i, w)| w.store((keys >> (32 * i)) as u32, Relaxed));
    }

    pub fn scope(&self) -> Option<&Scope> {
        self.scope.as_deref()
    }

    pub(crate) fn record(&self, l: &[f32], r: &[f32]) {
        let Some(s) = &self.scope else { return };
        let at = s.at.load(Relaxed) as usize;
        for (i, (l, r)) in l.iter().zip(r).enumerate() {
            s.past[(at + i) % SCOPE].store(((l + r) / 2.0).to_bits(), Relaxed);
        }
        s.at.store(((at + l.len()) % SCOPE) as u32, Relaxed);
    }

    pub(crate) fn show(&self, v: [f32; 4]) {
        self.shows.iter().zip(v).for_each(|(s, v)| s.store(v.to_bits(), Relaxed));
    }

    /// Levels since the last call; the peaks start again from zero.
    pub fn take(&self) -> Levels {
        Levels {
            peak: [0, 1].map(|c| f32::from_bits(self.peak[c].swap(0, Relaxed))),
            rms: [0, 1].map(|c| f32::from_bits(self.rms[c].load(Relaxed))),
            load: self.load.load(Relaxed) as f32 / 1_000.0,
            velocity: self.notes.swap(0, Relaxed) as u8,
            shows: [0, 1, 2, 3].map(|k: usize| f32::from_bits(self.shows[k].load(Relaxed))),
        }
    }

    pub(crate) fn raise_all(&self, audio: &Stereo<f32>, n: usize) {
        for (c, ch) in audio.iter().enumerate() {
            self.raise(c, ch[..n].iter().fold(0.0, |a, s| a.max(s.abs())));
        }
    }

    fn raise(&self, c: usize, v: f32) {
        // Positive floats compare like their bits.
        self.peak[c].fetch_max(v.to_bits(), Relaxed);
    }
}

/// Levels at the start of a chain and after each of its devices that is on.
#[derive(Debug, Default)]
pub struct ChainMeters {
    pub input: NodeMeter,
    pub devices: Vec<(DeviceId, NodeMeter)>,
    /// Those of the racks among them.
    pub chains: Vec<(DeviceId, NodeMeter)>,
}

#[derive(Debug)]
struct OutState {
    edges: Vec<EdgeState>,
    /// The metronome waits for the tracks.
    click: DelayLine,
}

#[derive(Debug)]
pub struct GraphState {
    nodes: Vec<RwLock<NodeState>>,
    outs: RwLock<OutState>,
    meters: Vec<(TrackId, NodeMeter)>,
    chains: Vec<ChainMeters>,
    /// What is played during the coming chunk, by sample.
    live: RwLock<Vec<(usize, LiveEvent)>>,
    /// Channels of the device, for the coming chunk.
    device_in: RwLock<Vec<Vec<f32>>>,
    /// Waits of the sources of each take.
    takes: RwLock<Vec<Vec<DelayLine>>>,
}

/// Part of a chunk that plays in one piece: `n` samples at `offset`, from `song` in the song.
#[derive(Debug, Clone, Copy, Default)]
pub struct Segment {
    pub offset: usize,
    pub n: usize,
    pub song: i64,
}

/// What is rendered in one pass: up to [`CHUNK`] samples.
#[derive(Debug, Clone, Copy)]
pub struct Chunk {
    pub list: [Segment; MAX_SEGMENTS],
    pub count: usize,
    pub frames: usize,
    pub playing: bool,
    /// Song position of the first sample.
    pub song: i64,
    /// Samples played since the position last jumped, before this chunk, and where the song
    /// was then.
    pub since: i64,
    pub before: i64,
    /// Part of the song being recorded. Segments do not cross its ends.
    pub recorded: Option<(i64, i64)>,
    /// Clips of the armed tracks are replaced, not added to.
    pub replace: bool,
}

impl Chunk {
    /// Song position of a sample; `None` when stopped.
    pub fn song_at(&self, offset: usize) -> Option<i64> {
        let s = self.segments().iter().find(|s| (s.offset..s.offset + s.n).contains(&offset))?;
        self.playing.then_some(s.song + (offset - s.offset) as i64)
    }

    /// Song position heard `late` samples behind a sample, across the last jumps.
    pub fn behind(&self, offset: usize, late: usize) -> i64 {
        if !self.playing || self.count == 0 {
            return self.song;
        }
        let list = self.segments();
        let mut k = list.partition_point(|s| s.offset <= offset).max(1) - 1;
        let mut left = late as i64;
        let mut into = (offset - list[k].offset) as i64;
        loop {
            let s = &list[k];
            let jumped = k > 0 && list[k - 1].song + list[k - 1].n as i64 != s.song;
            let room = into + if k == 0 { self.since } else { 0 };
            if left <= room || k > 0 && !jumped {
                return s.song + into - left;
            }
            left -= room;
            if k == 0 {
                return self.before - left;
            }
            k -= 1;
            into = list[k].n as i64;
        }
    }

    /// Whether a sample of the song is being recorded.
    pub fn records(&self, song: i64) -> bool {
        self.recorded.is_some_and(|(a, b)| (a..b).contains(&song))
    }

    pub fn segments(&self) -> &[Segment] {
        &self.list[..self.count]
    }
}

/// Moves of the position handled in one chunk; more of them make shorter chunks.
pub const MAX_SEGMENTS: usize = 16;

impl GraphState {
    /// Allocates: not for the audio thread.
    pub fn new(plan: &GraphPlan) -> GraphState {
        let edge = |delay: usize, gain: f32| EdgeState { delay: DelayLine::new(delay), gain: Ramp::new(gain) };
        let input = |e: &EdgePlan| {
            let mut s = edge(if e.kind.is_midi() { 0 } else { e.delay }, e.gain);
            if e.moves.is_some() {
                s.gain = Ramp::unset();
            }
            s
        };
        let node = |n: &NodePlan| {
            RwLock::new(NodeState {
                pre: stereo(),
                fx: stereo(),
                post: stereo(),
                sum: stereo(),
                input: stereo(),
                side: stereo(),
                busy: vec![false; CHUNK],
                stretchers: n.stretchers(),
                edges: n.edges.iter().map(input).collect(),
                devices: n.devices.iter().map(DeviceState::new).collect(),
                clip_delay: DelayLine::new(n.clip_delay),
                clip_gain: Ramp::new(if n.own_sound() { 1.0 } else { 0.0 }),
                external_gain: Ramp::new(if n.heard { 1.0 } else { 0.0 }),
                input_gain: Ramp::new(if n.monitor == Monitor::In || n.arm { 1.0 } else { 0.0 }),
                matrix: n.matrix.map(|g| if n.moves.is_some() { Ramp::unset() } else { Ramp::new(g) }),
                mean_square: [0.0; 2],
                player: NotePlayer::default(),
                keys: HeldKeys::default(),
                logged: Vec::with_capacity(MAX_EVENTS + SPARE),
                taken: HeldKeys::default(),
                played: Vec::with_capacity(MAX_EVENTS + SPARE),
                made: Vec::with_capacity(MAX_EVENTS + SPARE),
            })
        };
        let waits = |t: &TakePlan| t.sources.iter().map(|s| DelayLine::new(s.delay)).collect();
        GraphState {
            device_in: RwLock::new(vec![vec![0.0; CHUNK]; plan.inputs]),
            takes: RwLock::new(plan.takes.iter().map(waits).collect()),
            live: RwLock::new(Vec::with_capacity(MAX_EVENTS + SPARE)),
            nodes: plan.nodes.iter().map(node).collect(),
            outs: RwLock::new(OutState {
                edges: plan.outs.iter().map(|o| edge(o.delay, o.gain)).collect(),
                click: DelayLine::new(plan.latency),
            }),
            // Until it is measured, a node is taken to be heavy enough to share.
            meters: plan
                .nodes
                .iter()
                .map(|n| (n.id, NodeMeter { load: AtomicU32::new(50), ..Default::default() }))
                .collect(),
            chains: plan
                .nodes
                .iter()
                .map(|n| ChainMeters {
                    input: NodeMeter::default(),
                    devices: n.devices.iter().map(|d| (d.id, d.meter())).collect(),
                    chains: chain::chain_meters(&n.devices),
                })
                .collect(),
        }
    }

    pub fn meters(&self) -> &[(TrackId, NodeMeter)] {
        &self.meters
    }

    /// Levels along the devices of a track.
    pub fn chain(&self, track: TrackId) -> Option<&ChainMeters> {
        self.chains.get(self.meters.iter().position(|(id, _)| *id == track)?)
    }

    /// Takes the running content of `old`, by track, connection and device. Runs on the audio
    /// thread between two blocks: only swaps.
    pub fn take_over(&self, plan: &GraphPlan, old: &GraphState, old_plan: &GraphPlan) {
        for (n, state) in plan.nodes.iter().zip(&self.nodes) {
            let Some(k) = old_plan.node(n.id) else { continue };
            let (Ok(mut s), Ok(mut o)) = (state.try_write(), old.nodes[k].try_write()) else { continue };
            let (s, o) = (&mut *s, &mut *o);
            let on = &old_plan.nodes[k];
            for (e, es) in n.edges.iter().zip(&mut s.edges) {
                let same = |x: &EdgePlan| x.src_id == e.src_id && x.tap == e.tap && x.kind == e.kind;
                if let Some(j) = on.edges.iter().position(same) {
                    es.gain = o.edges[j].gain;
                    es.delay.take_over(&mut o.edges[j].delay);
                }
            }
            for (d, ds) in n.devices.iter().zip(&mut s.devices) {
                if let Some(j) = on.devices.iter().position(|x| x.same_processor(d)) {
                    ds.take_over(&mut o.devices[j]);
                }
            }
            s.clip_delay.take_over(&mut o.clip_delay);
            if n.stretch.is_some() && n.stretch == on.stretch {
                std::mem::swap(&mut s.stretchers, &mut o.stretchers);
            }
            (s.clip_gain, s.input_gain, s.matrix) = (o.clip_gain, o.input_gain, o.matrix);
            s.external_gain = o.external_gain;
            s.mean_square = o.mean_square;
            std::mem::swap(&mut s.player, &mut o.player);
            std::mem::swap(&mut s.keys, &mut o.keys);
            std::mem::swap(&mut s.taken, &mut o.taken);
        }
        if let (Ok(mut s), Ok(mut o)) = (self.takes.try_write(), old.takes.try_write()) {
            for (t, waits) in plan.takes.iter().zip(s.iter_mut()) {
                let Some(j) = old_plan.takes.iter().position(|x| x.track == t.track) else { continue };
                waits.iter_mut().zip(&mut o[j]).for_each(|(a, b)| a.take_over(b));
            }
        }
        if let (Ok(mut s), Ok(mut o)) = (self.outs.try_write(), old.outs.try_write()) {
            s.click.take_over(&mut o.click);
            for (p, es) in plan.outs.iter().zip(s.edges.iter_mut()) {
                let id = plan.nodes[p.src].id;
                if let Some(j) = old_plan.outs.iter().position(|x| old_plan.nodes[x.src].id == id) {
                    es.gain = o.edges[j].gain;
                    es.delay.take_over(&mut o.edges[j].delay);
                }
            }
        }
    }

    /// Processes one node; those it listens to must be done.
    ///
    /// The locks are never contended: the order of the levels keeps a node's writer and its
    /// readers apart. `try_*` makes that explicit, and an audio thread never waits.
    pub fn process_node(&self, render: &RenderPlan, i: usize, chunk: &Chunk) {
        let (plan, segments, n) = (&render.graph, chunk.segments(), chunk.frames);
        let np = &plan.nodes[i];
        let Ok(mut guard) = self.nodes[i].try_write() else {
            debug_assert!(false, "node {i} processed twice at once");
            return;
        };
        let s = &mut *guard;
        for b in s.sum.iter_mut().chain(&mut s.input) {
            b[..n].fill(0.0);
        }
        // Everything that comes in, except side-chains.
        let mut monitored = false;
        for (e, es) in np.edges.iter().zip(&mut s.edges) {
            if matches!(e.kind, EdgeKind::SideChain(_)) || e.kind.is_midi() {
                continue;
            }
            let into = if e.kind == EdgeKind::Input {
                monitored = true;
                &mut s.input
            } else {
                &mut s.sum
            };
            self.read(plan, e, es, chunk, |f, l, r| {
                into[0][f] += l as f64;
                into[1][f] += r as f64;
            });
        }
        if let Some((first, stereo)) = np.external.filter(|_| np.monitor != Monitor::Off)
            && let Ok(device) = self.device_in.try_read()
        {
            monitored = true;
            s.external_gain.aim(if np.heard { 1.0 } else { 0.0 }, plan.ramp);
            let first = first as usize;
            let second = if stereo { first + 1 } else { first };
            for f in 0..n {
                let g = s.external_gain.next();
                s.input[0][f] += (device[first][f] * g) as f64;
                s.input[1][f] += (device[second][f] * g) as f64;
            }
        }
        // The track's own clips, late by as much as its inputs.
        s.busy[..n].fill(false);
        let kept = |song: i64| np.clips_on && !(np.arm && chunk.replace && chunk.records(song));
        s.player.play(&np.notes, chunk, kept, plan.chase, plan.auto_reset);
        self.live_notes(np, chunk, s);
        let started = s.player.events.iter().filter_map(|e| match e.message {
            Message::On { velocity, .. } => Some(velocity),
            _ => None,
        });
        if let Some(v) = started.max() {
            self.meters[i].1.notes.fetch_max(v as u32, Relaxed);
        }
        let instrument = np.instrument();
        let silent = np.resamples && np.arm && chunk.recorded.is_some();
        s.clip_gain.aim(if np.own_sound() && !silent { 1.0 } else { 0.0 }, plan.ramp);
        let has_clips = instrument.is_none() && (!np.events.is_empty() || np.clip_delay > 0);
        if has_clips {
            let [l, r] = &mut s.fx;
            l[..n].fill(0.0);
            r[..n].fill(0.0);
            s.stretchers.next_pass();
            // What is recorded replaces what is there.
            for g in segments.iter().filter(|g| !(np.arm && chunk.records(g.song))) {
                render_events(
                    &np.events,
                    np.gain.as_ref(),
                    std::slice::from_ref(g),
                    [l, r],
                    &mut s.busy,
                    &mut s.stretchers,
                );
            }
            if let Some(g) = segments.last().filter(|_| chunk.playing && !s.stretchers.is_empty()) {
                let song = g.song + g.n as i64;
                prepare_events(&np.events, (song, n), render.loop_samples, &mut s.stretchers);
            }
            for f in 0..n {
                let (l, r) = s.clip_delay.next(l[f], r[f]);
                let g = s.clip_gain.next();
                s.sum[0][f] += (l * g) as f64;
                s.sum[1][f] += (r * g) as f64;
            }
        }
        if monitored {
            for f in 0..n {
                let on = match np.monitor {
                    Monitor::In => true,
                    Monitor::Auto => np.arm && !s.busy[f],
                    Monitor::Off => false,
                };
                s.input_gain.aim(if on { 1.0 } else { 0.0 }, plan.ramp);
                let g = s.input_gain.next() as f64;
                s.sum[0][f] += s.input[0][f] * g;
                s.sum[1][f] += s.input[1][f] * g;
            }
        }
        for c in 0..2 {
            for f in 0..n {
                s.pre[c][f] = s.sum[c][f] as f32;
            }
            s.fx[c][..n].copy_from_slice(&s.pre[c][..n]);
        }
        let meters = &self.chains[i];
        if !np.devices.is_empty() {
            meters.input.raise_all(&s.fx, n);
        }
        let pass = chain::Pass { graph: self, render, plan, np, chunk, meters };
        let NodeState { devices, edges, side, fx, player, played, made, clip_gain, .. } = s;
        played.clear();
        made.clear();
        let mut shared = chain::Shared { edges, side, made };
        let ends = (Some(played), Some(clip_gain));
        pass.row(0..np.devices.len(), devices, &mut shared, fx, &player.events, ends);
        if np.moves.is_none() {
            for (g, t) in s.matrix.iter_mut().zip(np.matrix) {
                g.aim(t, plan.ramp);
            }
        }
        let meter = &self.meters[i].1;
        let mut peak = [0.0f32; 2];
        for f in 0..n {
            let (l, r) = (s.fx[0][f], s.fx[1][f]);
            if let Some(m) = np.moves.as_ref().filter(|_| f % STEP == 0) {
                // Reached at the end of the step.
                let end = (f + STEP).min(n);
                let to = m.matrix(chunk.behind(end - 1, np.out_at));
                s.matrix.iter_mut().zip(to).for_each(|(g, t)| g.aim(t, (end - f) as u32));
            }
            let [ll, rl, lr, rr] = [0, 1, 2, 3].map(|k: usize| s.matrix[k].next());
            let (l, r) = (l * ll + r * rl, l * lr + r * rr);
            (s.post[0][f], s.post[1][f]) = (l, r);
            for (c, x) in [l, r].into_iter().enumerate() {
                peak[c] = peak[c].max(x.abs());
                s.mean_square[c] += (x * x - s.mean_square[c]) * plan.rms;
            }
        }
        for (c, p) in peak.into_iter().enumerate() {
            meter.raise(c, p);
            meter.rms[c].store(s.mean_square[c].max(0.0).sqrt().to_bits(), Relaxed);
        }
    }

    /// Adds to the notes of the track those it hears from outside.
    fn live_notes(&self, np: &NodePlan, chunk: &Chunk, s: &mut NodeState) {
        let NodeState { keys, player, logged, taken, .. } = s;
        logged.clear();
        // What the track takes in, heard or not, for recording and Capture MIDI.
        let captures = np.arm || np.monitor == Monitor::In;
        let mut log = |from: Source, offset: usize, channel: u8, message: Message, open: bool| {
            if is_panic(message) {
                let gone = |f, c| f == from && c == channel;
                taken.release(gone, |_, channel, message| {
                    insert(logged, MidiEvent { offset, channel, message });
                });
                return;
            }
            let wanted = match message {
                Message::On { .. } | Message::Off { .. } => taken.pass(from, channel, message, captures && open),
                m => captures && open && ClipParam::of_message(m).is_some(),
            };
            if wanted {
                insert(logged, MidiEvent { offset, channel, message });
            }
        };
        let events = &mut player.events;
        let monitored = |offset: usize| match np.monitor {
            Monitor::In => true,
            Monitor::Auto => np.arm && chunk.song_at(offset).is_none_or(|t| chunk.records(t) || !np.notes.busy(t)),
            Monitor::Off => false,
        };
        let mut take = |from: Source, offset: usize, channel: u8, message: Message, open: bool| {
            if is_panic(message) {
                let gone = |f, c| f == from && c == channel;
                keys.release(gone, |_, channel, message| insert(events, MidiEvent { offset, channel, message }));
                return;
            }
            // Beyond the limit, only ends.
            if keys.pass(from, channel, message, open && events.len() < MAX_EVENTS) {
                insert(events, MidiEvent { offset, channel, message });
            }
        };
        let listens = |from: Source, channel: u8, offset: usize| {
            np.listen.hears(from) && np.channel.is_none_or(|c| c == channel) && monitored(offset)
        };
        if let Ok(live) = self.live.try_read() {
            for (offset, e) in live.iter() {
                let open = match e.from {
                    Source::Preview(id) => id == np.id,
                    from => listens(from, e.channel, *offset),
                };
                take(e.from, *offset, e.channel, e.message, open);
                if !matches!(e.from, Source::Preview(_)) {
                    let taken = np.listen.hears(e.from) && np.channel.is_none_or(|c| c == e.channel);
                    log(e.from, *offset, e.channel, e.message, taken);
                }
            }
        }
        for e in &np.edges {
            let Some(from) = source(e) else { continue };
            let Ok(src) = self.nodes[e.src].try_read() else { continue };
            for x in if e.kind == EdgeKind::Notes { &src.played } else { &src.made } {
                // A track that sends its output here is heard whatever the input menu says.
                let open = e.gain > 0.0 && np.channel.is_none_or(|c| c == x.channel);
                take(from, x.offset, x.channel, x.message, open && monitored(x.offset));
                log(from, x.offset, x.channel, x.message, open);
            }
        }
        let given = |from: Source| np.edges.iter().any(|e| source(e) == Some(from) && e.gain > 0.0);
        let gone = |from: Source, _: u8| matches!(from, Source::Track(_) | Source::Instrument(_)) && !given(from);
        s.keys.release(gone, |_, channel, message| {
            insert(&mut s.player.events, MidiEvent { offset: 0, channel, message })
        });
    }

    /// Notes other tracks send straight to the instrument at `k`, `less` samples sooner:
    /// those it waits for by itself.
    pub(crate) fn feed(&self, np: &NodePlan, k: usize, less: usize, held: &mut HeldKeys<TrackId>, to: &mut NoteDelay) {
        let feeds = |e: &&EdgePlan| matches!(e.kind, EdgeKind::Feed(d, _) if d == k);
        for e in np.edges.iter().filter(feeds) {
            let EdgeKind::Feed(_, channel) = e.kind else { continue };
            let Ok(src) = self.nodes[e.src].try_read() else { continue };
            for x in &src.played {
                if held.pass(e.src_id, channel, x.message, e.gain > 0.0) {
                    to.push(MidiEvent { channel, ..*x }, e.delay.saturating_sub(less));
                }
            }
        }
        let same = |e: &EdgePlan, id: TrackId, c: u8| e.kind == EdgeKind::Feed(k, c) && e.src_id == id && e.gain > 0.0;
        let gone = |id: TrackId, c: u8| !np.edges.iter().any(|e| same(e, id, c));
        held.release(gone, |_, channel, message| to.push(MidiEvent { offset: 0, channel, message }, 0));
    }

    /// Sets what the device gives during the coming chunk, interleaved.
    pub fn set_input(&self, input: &[f32], channels: usize, frames: usize) {
        let Ok(mut device) = self.device_in.try_write() else { return };
        for (c, to) in device.iter_mut().enumerate() {
            if c < channels {
                to.iter_mut().zip(input[c..].iter().step_by(channels)).take(frames).for_each(|(t, x)| *t = *x);
            } else {
                to[..frames].fill(0.0);
            }
        }
    }

    /// What a node gave during the last chunk.
    pub fn heard(&self, node: usize, tap: Tap, to: impl FnOnce(&[f32], &[f32])) {
        let Ok(n) = self.nodes[node].try_read() else { return };
        let [l, r] = match tap {
            Tap::PreFx => &n.pre,
            Tap::PostFx => &n.fx,
            _ => &n.post,
        };
        to(l, r);
    }

    /// What the armed tracks take in during the last chunk, one sample after the other.
    pub fn take(&self, plan: &GraphPlan, frames: usize, mut to: impl FnMut(&TakePlan, usize, [f32; 2])) {
        let (Ok(mut waits), Ok(device)) = (self.takes.try_write(), self.device_in.try_read()) else { return };
        for (t, waits) in plan.takes.iter().zip(waits.iter_mut()) {
            for f in 0..frames {
                let mut sum = t.external.map_or([0.0; 2], |(first, stereo)| {
                    let first = first as usize;
                    [device[first][f], device[if stereo { first + 1 } else { first }][f]]
                });
                for (s, wait) in t.sources.iter().zip(waits.iter_mut()) {
                    let Ok(src) = self.nodes[s.src].try_read() else { continue };
                    let buf = match (s.aux, s.tap) {
                        (Some((d, bus)), _) => &src.devices[d].aux[bus],
                        (None, Tap::PreFx) => &src.pre,
                        (None, Tap::PostFx) => &src.fx,
                        (None, _) => &src.post,
                    };
                    let (l, r) = wait.next(buf[0][f], buf[1][f]);
                    sum = [sum[0] + l, sum[1] + r];
                }
                to(t, f, sum);
            }
        }
    }

    /// Sets what is played during the coming chunk. Allocates nothing.
    pub fn set_live(&self, events: impl Iterator<Item = (usize, LiveEvent)>) {
        if let Ok(mut live) = self.live.try_write() {
            live.clear();
            let room = live.capacity();
            live.extend(events.take(room));
        }
    }

    /// Keys the tracks took in during the last chunk.
    pub fn logged(&self, plan: &GraphPlan, mut f: impl FnMut(TrackId, &MidiEvent)) {
        for (np, s) in plan.nodes.iter().zip(&self.nodes) {
            let Ok(s) = s.try_read() else { continue };
            s.logged.iter().for_each(|e| f(np.id, e));
        }
    }

    /// Notes of the last chunk that go to a port: track, port, channel, event.
    pub fn sent(&self, plan: &GraphPlan, mut f: impl FnMut(TrackId, u16, u8, &MidiEvent)) {
        for (np, s) in plan.nodes.iter().zip(&self.nodes) {
            let Some((port, channel)) = np.sends_to else { continue };
            let Ok(s) = s.try_read() else { continue };
            s.played.iter().for_each(|e| f(np.id, port, channel, e));
        }
    }

    /// Records the time a node took, over the time the block lasts.
    pub fn set_load(&self, i: usize, ratio: f32) {
        self.meters[i].1.load.store((ratio * 1_000.0) as u32, Relaxed);
    }

    /// Time all nodes took in their last block, over its length.
    pub fn total_load(&self) -> f32 {
        self.meters.iter().map(|(_, m)| m.load.load(Relaxed) as f32 / 1_000.0).sum()
    }

    /// Reads a connection: tap, delay, gain.
    pub(crate) fn read(
        &self,
        plan: &GraphPlan,
        e: &EdgePlan,
        es: &mut EdgeState,
        chunk: &Chunk,
        mut to: impl FnMut(usize, f32, f32),
    ) {
        let n = chunk.frames;
        if e.moves.is_none() {
            es.gain.aim(e.gain, plan.ramp);
        }
        if es.gain.silent() && e.delay == 0 && e.moves.is_none() {
            return;
        }
        let Ok(src) = self.nodes[e.src].try_read() else {
            debug_assert!(false, "node {} read before it is done", e.src);
            return;
        };
        let buf = match (e.aux, e.tap) {
            (Some((d, bus)), _) => &src.devices[d].aux[bus],
            (None, Tap::PreFx) => &src.pre,
            (None, Tap::PostFx) => &src.fx,
            (None, _) => &src.post,
        };
        for f in 0..n {
            let (l, r) = es.delay.next(buf[0][f], buf[1][f]);
            if let Some((m, late)) = e.moves.as_ref().filter(|_| f % STEP == 0) {
                let end = (f + STEP).min(n);
                es.gain.aim(send_gain(m, chunk.behind(end - 1, *late)), (end - f) as u32);
            }
            let g = es.gain.next();
            to(f, l * g, r * g);
        }
    }

    /// Adds the tracks that leave through the device to `out` (interleaved), and the metronome
    /// to its first two channels.
    pub fn write_outputs(&self, plan: &GraphPlan, click: &[f64], out: &mut [f32], channels: usize) {
        let Ok(mut outs) = self.outs.try_write() else { return };
        for (frame, c) in out.chunks_exact_mut(channels).zip(click) {
            let (c, _) = outs.click.next(*c as f32, 0.0);
            frame.iter_mut().take(2).for_each(|s| *s += c);
        }
        for (o, es) in plan.outs.iter().zip(outs.edges.iter_mut()) {
            es.gain.aim(o.gain, plan.ramp);
            let Ok(src) = self.nodes[o.src].try_read() else { continue };
            let first = o.first as usize;
            for (f, frame) in out.chunks_exact_mut(channels).enumerate() {
                let (l, r) = es.delay.next(src.post[0][f], src.post[1][f]);
                let g = es.gain.next();
                if o.stereo && first + 1 < channels {
                    frame[first] += l * g;
                    frame[first + 1] += r * g;
                } else if first < channels {
                    // Mono: both channels, 6 dB down.
                    frame[first] += 0.5 * (l + r) * g;
                }
            }
        }
    }
}
