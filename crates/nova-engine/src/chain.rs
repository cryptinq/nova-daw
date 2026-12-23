//! Devices in a row, and racks of such rows.
//!
//! The devices of a track are in one list, those of a rack right after it: each knows where
//! what it contains ends. Notes travel ahead of the sound: MIDI effects and racks pass them on
//! at once, and each instrument holds them back until the audio it stands behind arrives.

use std::ops::Range;
use std::sync::Arc;

use nova_core::arrangement::{Device, DeviceId, DeviceKind, Probe, Track};
use nova_core::automation::ParamId;
use nova_core::midi::{ALL_SOUND_OFF, Message, SUSTAIN};
use nova_core::mixer::{EdgeKind, MAX_VOLUME_DB, MIN_DB, Pan, db_gain, level_at};
use nova_core::native::{Model, Native, Role};
use nova_core::plugin::PluginId;
use nova_core::rack::{self, Chain, Rack, RackKind, SELECTOR, Zone, items};

use crate::audio_data::AudioData;
use crate::automation::{Curves, Moving, POINTS_PER_CHUNK, ParamPoint, STEP, follow};
use crate::graph::{
    Block, CHUNK, DelayLine, EdgePlan, EdgeState, GraphPlan, GraphState, Hosted, HostedDevices, NodeMeter, NodePlan,
    Processor, Ramp, Stereo, stereo,
};
use crate::live::{HeldKeys, MAX_EVENTS, MidiEvent, SPARE, insert};
use crate::notes::NoteDelay;
use crate::plan::RenderPlan;
use nova_dsp::instrument::Sound;
use nova_dsp::voice::Source;

/// Notes a device in a rack can get in one block, and room for the ends of those that sound.
const NESTED_EVENTS: usize = 768;
const NESTED_SPARE: usize = 256;

/// Compared by identity.
#[derive(Debug, Clone)]
pub struct HostedRef(pub Arc<dyn Hosted>);

impl PartialEq for HostedRef {
    fn eq(&self, o: &HostedRef) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

/// What makes the sound of a device.
#[derive(Debug, Clone, PartialEq)]
pub enum Maker {
    Probe(Probe),
    Plugin(PluginId),
    Native(Model),
    Rack(RackKind),
}

/// What a sampler plays, in frames at the rate of the plan.
#[derive(Debug, Clone)]
pub struct SamplePlan {
    pub data: Arc<AudioData>,
    pub from: i64,
    pub to: i64,
    pub slices: Vec<i64>,
}

impl PartialEq for SamplePlan {
    fn eq(&self, o: &SamplePlan) -> bool {
        Arc::ptr_eq(&self.data, &o.data) && (self.from, self.to, &self.slices) == (o.from, o.to, &o.slices)
    }
}

impl SamplePlan {
    pub(crate) fn sound(&self) -> Sound<'_> {
        let source = Source { left: self.data.channel(0), right: self.data.channel(1) };
        Sound { source, from: self.from, to: self.to, slices: &self.slices }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DevicePlan {
    pub id: DeviceId,
    pub maker: Maker,
    pub role: Role,
    /// Place in the list after what it contains.
    pub end: usize,
    /// Wait for a side-chain that comes later than the track's own signal.
    pub delay: usize,
    pub hosted: Option<HostedRef>,
    /// Latency of the signal that enters it, and what it adds.
    pub at: usize,
    pub latency: usize,
    /// Share of the source in the side-chain; the rest is the device's own input.
    pub mix: f32,
    /// Notes keep their channels.
    pub mpe: bool,
    /// The device is turned on and off by automation.
    pub switch: Option<Moving>,
    /// Automated parameters.
    pub params: Vec<(u32, Moving)>,
    /// Places of the parameters of a device of Nova.
    pub values: Arc<[f64]>,
    pub rate: u32,
    /// Stands for the devices its notes come through: when it changes, what is held must end.
    pub upstream: u64,
    /// It is in a rack.
    pub nested: bool,
    pub rack: Option<RackPlan>,
    pub sample: Option<SamplePlan>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RackPlan {
    kind: RackKind,
    pub chains: Vec<ChainPlan>,
    /// The last of them are returns.
    returns: usize,
    /// The document has no chain: everything passes.
    empty: bool,
    selector: f64,
    select: Option<Moving>,
    filter_controllers: bool,
    /// Chains that something listens to: each has two outputs, before and after its mixer.
    taps: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChainPlan {
    pub id: DeviceId,
    devices: Range<usize>,
    /// Wait for the longest of its neighbours, and before the returns.
    wait: usize,
    send_wait: usize,
    heard: bool,
    matrix: [f32; 4],
    moves: Option<Box<[Moving; 3]>>,
    /// Gains to the returns.
    sends: Vec<(f32, Option<Moving>)>,
    /// Latency at its end.
    out_at: usize,
    key: Zone,
    velocity: Zone,
    select: Zone,
    receive: Option<u8>,
    play: u8,
    choke: Option<u8>,
}

impl DevicePlan {
    /// Whether a processor made for `o` still serves. A plug-in follows its document by itself.
    pub fn same_processor(&self, o: &DevicePlan) -> bool {
        self.id == o.id
            && self.hosted == o.hosted
            && self.maker == o.maker
            && self.latency == o.latency
            && self.rate == o.rate
            && match (&self.sample, &o.sample) {
                (Some(a), Some(b)) => Arc::ptr_eq(&a.data, &b.data),
                (a, b) => a.is_none() && b.is_none(),
            }
            || self.id == o.id && self.hosted.is_some() && self.hosted == o.hosted
    }

    /// Whether what a device needs besides its processor is the same.
    pub fn same_layout(&self, o: &DevicePlan) -> bool {
        self.delay == o.delay
            && self.end == o.end
            && self.nested == o.nested
            && self.switch.is_some() == o.switch.is_some()
            && (self.switch.is_none() || self.latency == o.latency)
            && self.params.iter().map(|p| p.0).eq(o.params.iter().map(|p| p.0))
            && match (&self.rack, &o.rack) {
                (Some(a), Some(b)) => a.same_layout(b),
                (a, b) => a.is_none() && b.is_none(),
            }
    }

    pub fn meter(&self) -> NodeMeter {
        if self.maker == Maker::Native(Model::Eq) { NodeMeter::with_scope() } else { NodeMeter::default() }
    }

    pub fn extra_outputs(&self) -> usize {
        let taps = self.rack.as_ref().map_or(0, |r| 2 * r.taps.len());
        self.hosted.as_ref().map_or(taps, |h| h.0.extra_outputs())
    }
}

impl RackPlan {
    fn same_layout(&self, o: &RackPlan) -> bool {
        let chain = |(a, b): (&ChainPlan, &ChainPlan)| {
            (a.id, &a.devices, a.wait, a.send_wait) == (b.id, &b.devices, b.wait, b.send_wait)
        };
        (self.chains.len(), self.returns, &self.taps) == (o.chains.len(), o.returns, &o.taps)
            && self.chains.iter().zip(&o.chains).all(chain)
    }
}

/// Where the outputs of a device, or of a chain, are.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Extra {
    /// The device that has them, the first one, and how many there are.
    pub device: usize,
    pub first: usize,
    pub n: usize,
    /// Latency there.
    pub at: i64,
}

impl Extra {
    /// Place of one, counted from 1. `None`: there is no such output.
    pub fn bus(&self, bus: u8) -> Option<(usize, usize)> {
        let k = usize::from(bus).checked_sub(1).filter(|k| *k < self.n)?;
        Some((self.device, self.first + k))
    }
}

/// Compiles the chain of a track.
#[allow(missing_debug_implementations)]
pub(crate) struct Compiler<'a> {
    pub t: &'a Track,
    pub curves: &'a Curves,
    pub hosted: &'a HostedDevices,
    pub sounds: &'a dyn Fn(&Native, &[f64]) -> Option<SamplePlan>,
    pub compensation: bool,
    pub rate: u32,
    /// When everything that enters the device at this place in the document has arrived, given
    /// when its own input does.
    pub ready: &'a dyn Fn(usize, i64) -> i64,
    pub devices: Vec<DevicePlan>,
    /// Of each device of the document, when it runs: where it starts, and its place here.
    pub places: Vec<Option<(i64, usize)>>,
    /// Chains that are taken from.
    pub tapped: &'a dyn Fn(DeviceId) -> bool,
    /// Devices and chains with outputs of their own.
    pub extra: Vec<(DeviceId, Extra)>,
}

impl Compiler<'_> {
    /// Adds devices in a row; `at` is the latency where they start. Returns that at their end.
    pub fn row(&mut self, devices: &[Arc<Device>], at: i64, upstream: u64, nested: bool) -> i64 {
        let (mut at, mut upstream) = (at, upstream);
        for d in devices {
            let switch = self.curves.get(self.t, ParamId::DeviceOn(d.id));
            if !(d.on || switch.is_some()) {
                self.skip(std::slice::from_ref(d));
                continue;
            }
            let ready = (self.ready)(self.places.len(), at);
            let k = self.devices.len();
            self.places.push(Some((ready, k)));
            let hosted = self.hosted.get(&d.id).cloned().map(HostedRef);
            let values: Arc<[f64]> = d.native().map(|n| n.values().collect()).unwrap_or_default();
            let maker = match &d.kind {
                DeviceKind::Probe(p) => Maker::Probe(*p),
                DeviceKind::Plugin(p) => Maker::Plugin(p.id.clone()),
                DeviceKind::Native(n) => Maker::Native(n.model),
                DeviceKind::Rack(r) => Maker::Rack(r.kind),
            };
            let latency = match (&hosted, &maker) {
                (Some(h), _) => h.0.latency(),
                (None, Maker::Probe(Probe::Delay(n))) => *n as usize,
                (None, Maker::Native(m)) => crate::native::latency(*m, &values, self.rate),
                _ => 0,
            };
            let sample = d.native().and_then(|n| (self.sounds)(n, &values));
            let params = self.curves.ids().filter_map(|id| match id {
                ParamId::Device(of, k) if of == d.id => Some((k, self.curves.get(self.t, id)?)),
                _ => None,
            });
            self.devices.push(DevicePlan {
                id: d.id,
                role: d.kind.role(),
                maker,
                end: k + 1,
                delay: (ready - at) as usize,
                hosted,
                at: ready.max(0) as usize,
                latency,
                mix: d.sidechain.map_or(1.0, |s| s.mix),
                mpe: d.plugin().is_some_and(|p| p.mpe),
                switch,
                params: params.collect(),
                values,
                rate: self.rate,
                upstream,
                nested,
                rack: None,
                sample,
            });
            at = ready + if self.compensation { latency as i64 } else { 0 };
            if let Some(r) = d.rack() {
                let (plan, end) = self.rack((d.id, k), r, ready, upstream);
                (self.devices[k].rack, self.devices[k].end) = (Some(plan), self.devices.len());
                self.devices[k].latency = (end - ready).max(0) as usize;
                at = end;
            }
            let n = self.devices[k].extra_outputs();
            if n > 0 && d.rack().is_none() {
                self.extra.push((d.id, Extra { device: k, first: 0, n, at }));
            }
            if d.kind.role() == Role::Midi {
                upstream = mixed(upstream, d.id.0);
            }
        }
        at
    }

    /// Devices that do not run keep their place in the document.
    fn skip(&mut self, devices: &[Arc<Device>]) {
        let n = items(devices).iter().filter(|i| i.device().is_some()).count();
        self.places.extend(std::iter::repeat_n(None, n));
    }

    fn rack(&mut self, (id, k): (DeviceId, usize), r: &Rack, at: i64, upstream: u64) -> (RackPlan, i64) {
        let mut chains: Vec<(ChainPlan, i64)> = Vec::new();
        let mut end = at;
        // The returns start once every chain is done.
        let mut bottom = at;
        let mut returns = 0;
        let mut taps = Vec::new();
        let running = |c: &Chain| c.on || self.curves.get(self.t, ParamId::DeviceOn(c.id)).is_some();
        let on: Vec<bool> = r.all_chains().map(running).collect();
        let kept: Vec<usize> = (0..r.returns.len()).filter(|i| on[r.chains.len() + i]).collect();
        for (i, c) in r.all_chains().enumerate() {
            if !on[i] {
                self.skip(&c.devices);
                continue;
            }
            let back = i >= r.chains.len();
            if i == r.chains.len() {
                bottom = end;
            }
            returns += usize::from(back);
            let first = self.devices.len();
            let out = self.row(&c.devices, if back { bottom } else { at }, mixed(upstream, c.id.0), true);
            end = end.max(out);
            if r.kind != RackKind::Midi && (self.tapped)(c.id) {
                self.extra.push((c.id, Extra { device: k, first: 2 * taps.len(), n: 2, at: out }));
                taps.push(chains.len());
            }
            let moving = |k: u32| self.curves.get(self.t, ParamId::Device(c.id, k));
            let still = |k: u32| Moving::still(c.value(k).unwrap_or(0.0));
            let parts = [moving(rack::VOLUME), moving(rack::PAN), self.curves.get(self.t, ParamId::DeviceOn(c.id))];
            let moves = parts.iter().any(Option::is_some).then(|| {
                let [volume, pan, on] = parts;
                Box::new([
                    volume.unwrap_or(still(rack::VOLUME)),
                    pan.unwrap_or(still(rack::PAN)),
                    on.unwrap_or(Moving::still(1.0)),
                ])
            });
            let send = |k: &usize| {
                let db = c.sends.get(*k).copied().unwrap_or(MIN_DB);
                (db_gain(db), moving(rack::SEND + *k as u32))
            };
            let plan = ChainPlan {
                id: c.id,
                devices: first..self.devices.len(),
                wait: 0,
                send_wait: 0,
                heard: r.hears(c),
                matrix: Pan::Stereo(c.pan).matrix().map(|g| g * db_gain(c.volume_db)),
                moves,
                sends: if back { Vec::new() } else { kept.iter().map(send).collect() },
                out_at: out.max(0) as usize,
                key: c.key,
                velocity: c.velocity,
                select: c.select,
                receive: c.receive,
                play: c.play,
                choke: c.choke,
            };
            chains.push((plan, out));
        }
        let n = chains.len() - returns;
        let bottom = chains[..n].iter().map(|c| c.1).fold(at, i64::max);
        let chains = chains.into_iter().enumerate().map(|(i, (c, out))| ChainPlan {
            wait: (end - out) as usize,
            send_wait: if i < n { (bottom - out) as usize } else { 0 },
            ..c
        });
        let plan = RackPlan {
            kind: r.kind,
            chains: chains.collect(),
            returns,
            empty: r.chains.is_empty(),
            selector: r.selector,
            select: self.curves.get(self.t, ParamId::Device(id, SELECTOR)),
            filter_controllers: r.filter_controllers,
            taps,
        };
        (plan, end)
    }
}

/// Mixes an id into the mark of what notes come through.
fn mixed(a: u64, id: u64) -> u64 {
    (a ^ id.wrapping_add(1)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(17)
}

// ---- State ----

#[derive(Debug)]
struct Switch {
    /// The input, as late as the output.
    dry: DelayLine,
    wet: Ramp,
    buf: Stereo<f32>,
}

/// How many times each key is down, by channel, and the pedals.
#[derive(Debug)]
struct Down {
    keys: Box<[[u8; 128]; 16]>,
    pedals: u16,
}

impl Default for Down {
    fn default() -> Down {
        Down { keys: Box::new([[0; 128]; 16]), pedals: 0 }
    }
}

impl Down {
    /// Follows an event. `false` for the end of a note that never started.
    fn follow(&mut self, e: &MidiEvent) -> bool {
        let ch = usize::from(e.channel & 15);
        match e.message {
            Message::On { key, .. } => {
                let n = &mut self.keys[ch][usize::from(key & 127)];
                *n = n.saturating_add(1);
            }
            Message::Off { key, .. } => {
                let n = &mut self.keys[ch][usize::from(key & 127)];
                let there = *n > 0;
                *n = n.saturating_sub(1);
                return there;
            }
            Message::Control { controller: SUSTAIN, value } => {
                let bit = 1 << ch;
                self.pedals = if value >= 64 { self.pedals | bit } else { self.pedals & !bit };
            }
            _ => {}
        }
        true
    }

    /// Lets go of everything, at the start of a block.
    fn release(&mut self, out: &mut Vec<MidiEvent>) {
        for (ch, keys) in self.keys.iter_mut().enumerate() {
            let mut end = |message| {
                if out.len() < out.capacity() {
                    out.insert(0, MidiEvent { offset: 0, channel: ch as u8, message });
                }
            };
            for (key, n) in keys.iter_mut().enumerate() {
                (0..std::mem::take(n)).for_each(|_| end(Message::Off { key: key as u8, velocity: 64 }));
            }
            if self.pedals & 1 << ch != 0 {
                end(Message::Control { controller: SUSTAIN, value: 0 });
            }
        }
        self.pedals = 0;
    }
}

/// The notes a device gets.
#[derive(Debug)]
struct Notes {
    late: NoteDelay,
    /// What other tracks hold on the instrument.
    fed: HeldKeys<nova_core::arrangement::TrackId>,
    /// What it was given and has not been told to let go of.
    given: Down,
    upstream: u64,
    /// Those a MIDI effect passes on, and what it holds down.
    out: Vec<MidiEvent>,
    held: Down,
    on: bool,
}

#[derive(Debug)]
pub struct DeviceState {
    switch: Option<Switch>,
    /// Automation of the chunk, and the last value given for each parameter.
    points: Vec<ParamPoint>,
    given: Vec<f64>,
    delay: DelayLine,
    processor: Option<Box<dyn Processor>>,
    fresh: bool,
    pub aux: Vec<Stereo<f32>>,
    notes: Option<Notes>,
    rack: Option<RackState>,
}

#[derive(Debug)]
struct ChainState {
    id: DeviceId,
    buf: Stereo<f32>,
    gain: [Ramp; 4],
    /// Zones of the selector: what gets in, what gets out.
    door: Ramp,
    level: Ramp,
    wait: DelayLine,
    sends: Vec<(Ramp, DelayLine)>,
    /// Keys it holds, a bit each, by channel.
    held: [u128; 16],
    events: Vec<MidiEvent>,
}

#[derive(Debug)]
struct RackState {
    chains: Vec<ChainState>,
    dry: Stereo<f32>,
    sum: Stereo<f64>,
}

impl DeviceState {
    /// Allocates.
    pub fn new(d: &DevicePlan) -> DeviceState {
        let (events, spare) = if d.nested { (NESTED_EVENTS, NESTED_SPARE) } else { (MAX_EVENTS, SPARE) };
        let notes = (d.role != Role::Audio).then(|| Notes {
            late: NoteDelay::new(events, spare),
            fed: HeldKeys::default(),
            given: Down::default(),
            upstream: d.upstream,
            out: Vec::with_capacity(if d.role == Role::Audio { 0 } else { events + spare }),
            held: Down::default(),
            on: true,
        });
        let chain = |c: &ChainPlan| ChainState {
            id: c.id,
            buf: stereo(),
            gain: [Ramp::unset(); 4],
            door: Ramp::unset(),
            level: Ramp::unset(),
            wait: DelayLine::new(c.wait),
            sends: c.sends.iter().map(|_| (Ramp::unset(), DelayLine::new(c.send_wait))).collect(),
            held: [0; 16],
            events: Vec::with_capacity(NESTED_EVENTS + NESTED_SPARE),
        };
        DeviceState {
            switch: d.switch.as_ref().map(|_| Switch {
                dry: DelayLine::new(d.latency),
                wet: Ramp::unset(),
                buf: stereo(),
            }),
            points: Vec::with_capacity(d.params.len() * POINTS_PER_CHUNK),
            given: vec![f64::NAN; d.params.len()],
            delay: DelayLine::new(d.delay),
            processor: d.rack.is_none().then(|| build(d)),
            fresh: true,
            aux: (0..d.extra_outputs()).map(|_| stereo()).collect(),
            notes,
            rack: d.rack.as_ref().map(|r| RackState {
                chains: r.chains.iter().map(chain).collect(),
                dry: stereo(),
                sum: stereo(),
            }),
        }
    }

    /// Takes the running content of the same device before. Only swaps.
    pub fn take_over(&mut self, old: &mut DeviceState) {
        std::mem::swap(&mut self.processor, &mut old.processor);
        self.fresh = old.fresh;
        if let (Some(a), Some(b)) = (&mut self.switch, &mut old.switch) {
            a.wet = b.wet;
            a.dry.take_over(&mut b.dry);
        }
        self.delay.take_over(&mut old.delay);
        if self.notes.is_some() == old.notes.is_some() {
            std::mem::swap(&mut self.notes, &mut old.notes);
        }
        if let (Some(a), Some(b)) = (&mut self.rack, &mut old.rack) {
            for c in &mut a.chains {
                let Some(o) = b.chains.iter_mut().find(|o| o.id == c.id) else { continue };
                (c.gain, c.door, c.level, c.held) = (o.gain, o.door, o.level, o.held);
                c.wait.take_over(&mut o.wait);
                for (s, o) in c.sends.iter_mut().zip(&mut o.sends) {
                    s.0 = o.0;
                    s.1.take_over(&mut o.1);
                }
            }
        }
    }
}

/// Stands in for a plug-in that is missing: the audio passes unchanged.
#[derive(Debug)]
struct Through;

impl Processor for Through {
    fn process(&mut self, _: [&mut [f32]; 2], _: Block<'_>) {}
}

fn build(d: &DevicePlan) -> Box<dyn Processor> {
    if let Some(h) = &d.hosted {
        return h.0.processor();
    }
    match &d.maker {
        Maker::Plugin(_) | Maker::Rack(_) => Box::new(Through),
        Maker::Probe(p) => crate::graph::probe(*p),
        Maker::Native(m) => crate::native::build(*m, &d.values, d.rate),
    }
}

// ---- Running ----

/// What does not change along the devices of a track.
#[derive(Clone, Copy)]
#[allow(missing_debug_implementations)]
pub(crate) struct Pass<'a> {
    pub graph: &'a GraphState,
    pub render: &'a RenderPlan,
    pub plan: &'a GraphPlan,
    pub np: &'a NodePlan,
    pub chunk: &'a crate::graph::Chunk,
    pub meters: &'a crate::graph::ChainMeters,
}

/// What the devices of a track share.
#[allow(missing_debug_implementations)]
pub(crate) struct Shared<'a> {
    pub edges: &'a mut [EdgeState],
    pub side: &'a mut Stereo<f32>,
    /// The notes that instruments make.
    pub made: &'a mut Vec<MidiEvent>,
}

impl Pass<'_> {
    /// Runs the devices at `range`, whose states are `states`. `notes` are those of the row,
    /// before any delay; what MIDI effects make of them goes to `tap`. `after` runs once the
    /// instrument is done.
    pub fn row(
        &self,
        range: Range<usize>,
        states: &mut [DeviceState],
        shared: &mut Shared<'_>,
        io: &mut Stereo<f32>,
        notes: &[MidiEvent],
        ends: (Option<&mut Vec<MidiEvent>>, Option<&mut Ramp>),
    ) {
        let (mut tap, mut gain) = ends;
        let mut notes = notes;
        let mut rest = states;
        let mut k = range.start;
        while k < range.end {
            let dp = &self.np.devices[k];
            let (mine, tail) = rest.split_at_mut(dp.end - k);
            rest = tail;
            let Some((d, inner)) = mine.split_first_mut() else { break };
            if dp.role != Role::Midi
                && let Some(out) = tap.take()
            {
                give(out, notes);
            }
            self.device(k, d, inner, shared, io, notes);
            if dp.role == Role::Instrument
                && let Some(g) = gain.take()
            {
                let [l, r] = io;
                for f in 0..self.chunk.frames {
                    let g = g.next();
                    l[f] *= g;
                    r[f] *= g;
                }
            }
            self.meters.devices[k].1.raise_all(io, self.chunk.frames);
            if dp.role == Role::Midi
                && let Some(n) = &d.notes
            {
                notes = &n.out;
            }
            k = dp.end;
        }
        if let Some(out) = tap {
            give(out, notes);
        }
    }

    fn device(
        &self,
        k: usize,
        d: &mut DeviceState,
        inner: &mut [DeviceState],
        shared: &mut Shared<'_>,
        io: &mut Stereo<f32>,
        notes: &[MidiEvent],
    ) {
        let (n, dp) = (self.chunk.frames, &self.np.devices[k]);
        let audio = dp.role != Role::Midi;
        let mut fed = false;
        if audio {
            for b in shared.side.iter_mut() {
                b[..n].fill(0.0);
            }
            let [l, r] = io;
            for f in 0..n {
                (l[f], r[f]) = d.delay.next(l[f], r[f]);
            }
            let enters = |e: &EdgePlan| e.kind == EdgeKind::SideChain(k);
            for (e, es) in self.np.edges.iter().zip(shared.edges.iter_mut()).filter(|(e, _)| enters(e)) {
                let side = &mut *shared.side;
                fed = true;
                self.graph.read(self.plan, e, es, self.chunk, |f, l, r| {
                    side[0][f] += l;
                    side[1][f] += r;
                });
            }
            if fed && dp.mix < 1.0 {
                for (s, x) in shared.side.iter_mut().zip([&*l, &*r]) {
                    s[..n].iter_mut().zip(x).for_each(|(s, x)| *s = *s * dp.mix + x * (1.0 - dp.mix));
                }
            }
        }
        d.points.clear();
        for ((id, m), last) in dp.params.iter().zip(&mut d.given) {
            follow(*id, m, n, last, |f| self.chunk.behind(f, dp.at), &mut d.points);
        }
        if let Some(s) = &mut d.notes {
            // What a rack gets has yet to wait inside.
            let wait = if dp.rack.is_some() || !audio { 0 } else { dp.at };
            for e in notes {
                let channel = if dp.mpe || !audio || dp.rack.is_some() { e.channel } else { 0 };
                s.late.push(MidiEvent { channel, ..*e }, wait);
            }
            if audio {
                self.graph.feed(self.np, k, dp.at - wait, &mut s.fed, &mut s.late);
            }
            s.late.run(n);
            // When its notes come another way, what it holds ends first.
            let queued = s.late.out.len();
            if s.upstream != dp.upstream {
                s.upstream = dp.upstream;
                s.given.release(&mut s.late.out);
            }
            keep_known(&mut s.late.out, queued, &mut s.given);
        }
        let on = |f: usize, m: &Moving| m.at(self.chunk.behind(f, dp.at)) >= 0.5;
        let mut released = 0;
        if !audio {
            if let Some(s) = &mut d.notes {
                s.out.clear();
                let now = dp.switch.as_ref().is_none_or(|m| on(0, m));
                if now != s.on {
                    s.on = now;
                    s.held.release(&mut s.out);
                    released = s.out.len();
                    d.fresh = true;
                }
            }
        } else if let Some(w) = &mut d.switch {
            for f in 0..n {
                (w.buf[0][f], w.buf[1][f]) = w.dry.next(io[0][f], io[1][f]);
            }
        }
        if let (Some(rp), Some(rs)) = (&dp.rack, &mut d.rack) {
            self.rack(k, (rp, rs, inner, &mut d.aux), shared, io, &mut d.notes);
        } else if let Some(p) = &mut d.processor {
            let mut none = Vec::new();
            let instrument = dp.role == Role::Instrument;
            let (events, out, active) = match &mut d.notes {
                Some(s) if instrument => {
                    s.out.clear();
                    (&s.late.out[..], &mut s.out, true)
                }
                Some(s) if audio => (&s.late.out[..], &mut none, true),
                Some(s) => (&s.late.out[..], &mut s.out, s.on),
                None => (&[][..], &mut none, true),
            };
            if active {
                let [l, r] = io;
                let block = Block {
                    params: &d.points,
                    values: &dp.values,
                    moving: &dp.params,
                    side: fed.then_some([&shared.side[0][..n], &shared.side[1][..n]]),
                    scale: self.np.notes.scale(self.chunk.behind(0, dp.at)).unwrap_or(self.render.scale),
                    groove: self.render.groove,
                    transport: self.render.transport(self.chunk, if audio { dp.at } else { 0 }),
                    events,
                    sound: dp.sample.as_ref().map(SamplePlan::sound),
                    fresh: std::mem::take(&mut d.fresh),
                    aux: &mut d.aux,
                    out,
                    meter: &self.meters.devices[k].1,
                };
                p.process([&mut l[..n], &mut r[..n]], block);
                if instrument && let Some(s) = &mut d.notes {
                    // Off, it starts no note any more: those it has started still end.
                    let off = dp.switch.as_ref().is_some_and(|m| !on(0, m));
                    let heard = |e: &&MidiEvent| !(off && matches!(e.message, Message::On { .. }));
                    s.out.iter().filter(heard).for_each(|e| insert(shared.made, *e));
                }
            } else {
                give(out, events);
            }
        }
        if !audio {
            if let Some(s) = &mut d.notes {
                let made = s.out.len() - released;
                keep_known(&mut s.out, made, &mut s.held);
            }
        } else if let (Some(w), Some(m)) = (&mut d.switch, &dp.switch) {
            let [l, r] = io;
            for f in 0..n {
                if f % STEP == 0 {
                    w.wet.aim(if on(f, m) { 1.0 } else { 0.0 }, self.plan.ramp);
                }
                let g = w.wet.next();
                // An instrument that is off is silent.
                let dry = if dp.role == Role::Instrument { 0.0 } else { 1.0 - g };
                l[f] = l[f] * g + w.buf[0][f] * dry;
                r[f] = r[f] * g + w.buf[1][f] * dry;
            }
        }
    }

    fn rack(
        &self,
        k: usize,
        (rp, rs, inner, aux): (&RackPlan, &mut RackState, &mut [DeviceState], &mut [Stereo<f32>]),
        shared: &mut Shared<'_>,
        io: &mut Stereo<f32>,
        notes: &mut Option<Notes>,
    ) {
        let n = self.chunk.frames;
        let at = self.np.devices[k].at;
        let midi = rp.kind == RackKind::Midi;
        let mut nothing = Vec::new();
        let (events, out) = match notes {
            Some(s) => (&s.late.out[..], &mut s.out),
            None => (&[][..], &mut nothing),
        };
        if rp.empty {
            if midi {
                give(out, events);
            } else if rp.kind != RackKind::Audio {
                io.iter_mut().for_each(|b| b[..n].fill(0.0));
            }
            return;
        }
        let selector = |f: usize| {
            127.0 * rp.select.as_ref().map_or(rp.selector, |m| m.at(self.chunk.behind(f, if midi { 0 } else { at })))
        };
        rp.route(&mut rs.chains, events, selector);
        for c in 0..2 {
            if rp.kind == RackKind::Audio {
                rs.dry[c][..n].copy_from_slice(&io[c][..n]);
            }
            rs.sum[c][..n].fill(0.0);
        }
        let mut rest = inner;
        let first_return = rp.chains.len() - rp.returns;
        for c in &mut rs.chains[first_return..] {
            c.buf.iter_mut().for_each(|b| b[..n].fill(0.0));
        }
        for (i, cp) in rp.chains.iter().enumerate() {
            let (mine, tail) = rest.split_at_mut(cp.devices.len());
            rest = tail;
            let (before, returns) = rs.chains.split_at_mut(first_return.max(i + 1));
            let cs = &mut before[i];
            if midi {
                let ChainState { events, buf, .. } = cs;
                // What comes out takes the place of what came in.
                let given = std::mem::take(events);
                self.row(cp.devices.clone(), mine, shared, buf, &given, (Some(&mut *out), None));
                *events = given;
                continue;
            }
            if rp.kind == RackKind::Audio {
                for f in 0..n {
                    if f % STEP == 0 {
                        cs.door.aim(if cp.select.holds(selector(f)) { 1.0 } else { 0.0 }, self.plan.ramp);
                    }
                    let g = cs.door.next();
                    cs.buf[0][f] = rs.dry[0][f] * g;
                    cs.buf[1][f] = rs.dry[1][f] * g;
                }
            } else if i < first_return {
                cs.buf.iter_mut().for_each(|b| b[..n].fill(0.0));
            }
            let ChainState { events, buf, .. } = cs;
            self.row(cp.devices.clone(), mine, shared, buf, events, (None, None));
            let tap = rp.taps.iter().position(|t| *t == i);
            let mut keep = |k: usize, buf: &Stereo<f32>| {
                if let Some(t) = tap {
                    aux[2 * t + k].iter_mut().zip(buf).for_each(|(a, b)| a[..n].copy_from_slice(&b[..n]));
                }
            };
            keep(0, buf);
            for f in 0..n {
                if f % STEP == 0 {
                    let end = (f + STEP).min(n);
                    let song = self.chunk.behind(end - 1, cp.out_at);
                    let len = if cp.moves.is_some() { (end - f) as u32 } else { self.plan.ramp };
                    let heard = if cp.heard { 1.0 } else { 0.0 };
                    let to = cp.matrix_at(song).map(|g| g * heard);
                    cs.gain.iter_mut().zip(to).for_each(|(g, t)| g.aim(t, len));
                    cs.level.aim(cp.select.level(selector(f)) as f32, self.plan.ramp);
                    for ((ramp, _), (gain, moves)) in cs.sends.iter_mut().zip(&cp.sends) {
                        let to = moves.as_ref().map_or(*gain, |m| db_gain(level_at(m.at(song), rack::MAX_SEND_DB)));
                        ramp.aim(to, (end - f) as u32);
                    }
                }
                let level = cs.level.next();
                let (l, r) = (cs.buf[0][f] * level, cs.buf[1][f] * level);
                let [ll, rl, lr, rr] = [0, 1, 2, 3].map(|k: usize| cs.gain[k].next());
                let (l, r) = (l * ll + r * rl, l * lr + r * rr);
                (cs.buf[0][f], cs.buf[1][f]) = (l, r);
                for ((ramp, wait), back) in cs.sends.iter_mut().zip(returns.iter_mut()) {
                    let g = ramp.next();
                    let (l, r) = wait.next(l * g, r * g);
                    back.buf[0][f] += l;
                    back.buf[1][f] += r;
                }
                let (l, r) = cs.wait.next(l, r);
                rs.sum[0][f] += f64::from(l);
                rs.sum[1][f] += f64::from(r);
            }
            keep(1, &cs.buf);
            if let Some((_, m)) = self.meters.chains.iter().find(|(id, _)| *id == cp.id) {
                m.raise_all(&cs.buf, n);
            }
        }
        if !midi {
            for c in 0..2 {
                io[c][..n].iter_mut().zip(&rs.sum[c]).for_each(|(o, s)| *o = *s as f32);
            }
        }
    }
}

/// Drops the ends of notes that never started among the last `n` events; those before are ends
/// that were just asked for.
fn keep_known(events: &mut Vec<MidiEvent>, n: usize, down: &mut Down) {
    let mut asked = events.len() - n;
    events.retain(|e| {
        let first = asked > 0;
        asked = asked.saturating_sub(1);
        first || down.follow(e)
    });
}

/// Adds events, as many as there is room for.
fn give(out: &mut Vec<MidiEvent>, events: &[MidiEvent]) {
    if out.is_empty() {
        let room = out.capacity().min(events.len());
        out.extend_from_slice(&events[..room]);
    } else {
        events.iter().for_each(|e| insert(out, *e));
    }
}

impl ChainPlan {
    fn matrix_at(&self, song: i64) -> [f32; 4] {
        let Some(m) = &self.moves else { return self.matrix };
        let [volume, pan, on] = &**m;
        let level = if on.at(song) >= 0.5 { db_gain(level_at(volume.at(song), MAX_VOLUME_DB)) } else { 0.0 };
        Pan::Stereo((pan.at(song) * 2.0 - 1.0) as f32).matrix().map(|g| g * level * volume.share(song))
    }

    /// The velocity that gets in, when the note does.
    fn takes(&self, kind: RackKind, key: u8, velocity: u8, selector: f64) -> Option<(u8, u8)> {
        if kind == RackKind::Drum {
            return match self.receive {
                Some(k) => (k == key).then_some((self.play, velocity)),
                None => Some((key, velocity)),
            };
        }
        let (k, v) = (f64::from(key), f64::from(velocity));
        if !(self.key.holds(k) && self.velocity.holds(v) && self.select.holds(selector)) {
            return None;
        }
        let select = if kind == RackKind::Midi { self.select.level(selector) } else { 1.0 };
        let level = self.key.level(k) * self.velocity.level(v) * select;
        Some((key, ((v * level).round() as u8).clamp(1, 127)))
    }
}

impl RackPlan {
    /// Gives each chain the notes that are for it.
    fn route(&self, states: &mut [ChainState], events: &[MidiEvent], selector: impl Fn(usize) -> f64) {
        states.iter_mut().for_each(|c| c.events.clear());
        if self.kind == RackKind::Audio {
            return;
        }
        let n = self.chains.len() - self.returns;
        for e in events {
            let (ch, select) = (usize::from(e.channel & 15), selector(e.offset));
            match e.message {
                Message::On { key, velocity } => {
                    let group = |i: usize| self.chains[i].choke.filter(|_| self.chains[i].receive.is_some());
                    for i in 0..n {
                        let Some((play, velocity)) = self.chains[i].takes(self.kind, key, velocity, select) else {
                            continue;
                        };
                        if let Some(g) = group(i).filter(|_| self.kind == RackKind::Drum) {
                            for j in (0..n).filter(|j| *j != i && group(*j) == Some(g)) {
                                // Nothing left to hear of what it was playing.
                                states[j].held = [0; 16];
                                let message = Message::Control { controller: ALL_SOUND_OFF, value: 0 };
                                let ends = Message::Off { key: self.chains[j].play, velocity: 64 };
                                insert(&mut states[j].events, MidiEvent { message: ends, ..*e });
                                insert(&mut states[j].events, MidiEvent { message, ..*e });
                            }
                        }
                        let c = &mut states[i];
                        if c.events.len() < NESTED_EVENTS {
                            c.held[ch] |= 1 << (key & 127);
                            insert(&mut c.events, MidiEvent { message: Message::On { key: play, velocity }, ..*e });
                        }
                    }
                }
                Message::Off { key, velocity } => {
                    for i in 0..n {
                        let bit = 1u128 << (key & 127);
                        if states[i].held[ch] & bit != 0 {
                            states[i].held[ch] &= !bit;
                            let one = self.kind == RackKind::Drum && self.chains[i].receive.is_some();
                            let key = if one { self.chains[i].play } else { key };
                            insert(&mut states[i].events, MidiEvent { message: Message::Off { key, velocity }, ..*e });
                        }
                    }
                }
                _ => {
                    for i in 0..n {
                        let c = &self.chains[i];
                        let shut = self.filter_controllers && self.kind != RackKind::Drum && !c.select.holds(select);
                        if !shut && states[i].events.len() < NESTED_EVENTS {
                            insert(&mut states[i].events, *e);
                        }
                    }
                }
            }
        }
    }
}

/// Every chain of the racks of a track, for the meters.
pub fn chain_meters(devices: &[DevicePlan]) -> Vec<(DeviceId, NodeMeter)> {
    let racks = devices.iter().filter_map(|d| d.rack.as_ref());
    racks.flat_map(|r| &r.chains).map(|c| (c.id, NodeMeter::default())).collect()
}

const _: () = assert!(CHUNK >= STEP);

#[cfg(test)]
mod tests {
    use nova_core::arrangement::{TrackId, TrackKind};
    use nova_core::edit::{self, Home};
    use nova_core::native::{Native, utility};
    use nova_core::notes::Note;
    use nova_core::project::{Project, TickRange};
    use nova_core::rack::Mapping;
    use nova_core::time::Ticks;

    use super::*;
    use crate::offline::render;

    const Q: fn(i64) -> Ticks = Ticks::quarters;

    /// A MIDI track with a rack, and one note on each quarter: key, velocity.
    fn rig(kind: RackKind, notes: &[(u8, u8)]) -> (Project, TrackId, DeviceId) {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let rack = edit::insert_device(&mut p, t, 0, DeviceKind::Rack(Box::new(Rack::new(kind)))).unwrap();
        let c = edit::add_midi_clip(&mut p, t, TickRange { start: Q(0), len: Q(16) }).unwrap();
        let notes = notes.iter().enumerate().map(|(i, (k, v))| Note::new(*k, Q(i as i64), Ticks(Q(1).0 / 2), *v));
        edit::edit_midi(&mut p, c, |m| m.put(notes.collect::<Vec<_>>()));
        (p, t, rack)
    }

    fn chain(p: &mut Project, rack: DeviceId, set: impl FnOnce(&mut Chain)) -> DeviceId {
        let id = DeviceId(p.alloc_id());
        let mut c = Chain::new(id, "Chain".into(), 0);
        c.velocity = Zone::ALL;
        set(&mut c);
        edit::device_mut(p, rack).unwrap().rack_mut().unwrap().chains.push(c);
        id
    }

    fn put(p: &mut Project, home: impl Into<Home>, k: Probe) -> DeviceId {
        edit::insert_device(p, home, 99, DeviceKind::Probe(k)).unwrap()
    }

    /// Of each quarter, the impulse heard at its start, in 127ths, and the notes held then.
    fn heard(p: &Project, n: usize) -> Vec<(i32, i32)> {
        let out = render(p, 48_000, 256, Q(0), n * 24_000);
        let at = |i: usize, c: usize| out[(i * 24_000) * 2 + c];
        (0..n).map(|i| ((at(i, 0) * 127.0).round() as i32, (at(i, 1) * 100.0).round() as i32)).collect()
    }

    #[test]
    fn zones_choose_the_notes_of_each_chain() {
        let (mut p, _, rack) = rig(RackKind::Instrument, &[(40, 100), (60, 100), (61, 20), (80, 127), (62, 100)]);
        let low = chain(&mut p, rack, |c| c.key = Zone { lo: 0, hi: 60, ..Zone::ALL });
        put(&mut p, Home::Chain(low), Probe::Keys);
        assert_eq!(heard(&p, 5), [(100, 1), (100, 1), (0, 0), (0, 0), (0, 0)]);
        // Two chains over the same keys add up; velocities and fades choose too.
        let high = chain(&mut p, rack, |c| {
            c.velocity = Zone { lo: 50, ..Zone::ALL };
            c.key = Zone { lo: 60, hi: 127, fade_lo: 3, fade_hi: 0 };
        });
        put(&mut p, Home::Chain(high), Probe::Keys);
        // 60 is a quarter of the way up the fade, 62 three quarters.
        assert_eq!(heard(&p, 5), [(100, 1), (125, 2), (0, 0), (127, 1), (75, 1)]);
        // The selector keeps one of them.
        let r = |p: &mut Project, v: f64| edit::device_mut(p, rack).unwrap().rack_mut().unwrap().selector = v / 127.0;
        edit::chain_mut(&mut p, high).unwrap().select = Zone::at(5);
        r(&mut p, 5.0);
        assert_eq!(heard(&p, 5), [(0, 0), (25, 1), (0, 0), (127, 1), (75, 1)]);
        r(&mut p, 0.0);
        assert_eq!(heard(&p, 5), [(100, 1), (100, 1), (0, 0), (0, 0), (0, 0)]);
        // Solo, and off.
        r(&mut p, 5.0);
        edit::chain_mut(&mut p, low).unwrap().solo = true;
        assert_eq!(heard(&p, 5), [(0, 0); 5]);
        edit::chain_mut(&mut p, low).unwrap().solo = false;
        edit::chain_mut(&mut p, high).unwrap().on = false;
        assert_eq!(heard(&p, 5), [(0, 0); 5]);
    }

    #[test]
    fn drum_chains_receive_one_note_and_choke_each_other() {
        let (mut p, _, rack) = rig(RackKind::Drum, &[]);
        let clip = p.tracks[0].clips[0].id;
        let long = [Note::new(42, Q(0), Q(8), 100), Note::new(46, Q(2), Q(8), 90), Note::new(36, Q(3), Q(1), 80)];
        edit::edit_midi(&mut p, clip, |m| m.put(long.to_vec()));
        for (key, choke) in [(42, Some(0)), (46, Some(0)), (36, None)] {
            let c = chain(&mut p, rack, |c| (c.receive, c.choke) = (Some(key), choke));
            put(&mut p, Home::Chain(c), Probe::Keys);
        }
        assert_eq!(heard(&p, 5), [(100, 1), (0, 1), (90, 1), (80, 2), (0, 1)]);
        // Its end, once cut, is not heard twice.
        assert_eq!(heard(&p, 11)[8..], [(0, 1), (0, 1), (0, 0)]);
    }

    #[test]
    fn chains_wait_for_the_slowest_and_returns_for_all() {
        let (mut p, _, rack) = rig(RackKind::Drum, &[(36, 100), (38, 100)]);
        let a = chain(&mut p, rack, |c| (c.receive, c.sends) = (Some(36), vec![0.0]));
        let b = chain(&mut p, rack, |c| (c.receive, c.sends) = (Some(38), vec![nova_core::mixer::MIN_DB]));
        let r = DeviceId(p.alloc_id());
        edit::device_mut(&mut p, rack).unwrap().rack_mut().unwrap().returns.push(Chain::new(r, "Return".into(), 0));
        put(&mut p, Home::Chain(a), Probe::Keys);
        put(&mut p, Home::Chain(a), Probe::Delay(700));
        put(&mut p, Home::Chain(b), Probe::Keys);
        put(&mut p, Home::Chain(r), Probe::Invert);
        put(&mut p, Home::Chain(r), Probe::Delay(90));
        // What the return takes away is on the sample of what it takes it from.
        assert_eq!(heard(&p, 2), [(0, 0), (100, 1)]);
        let plan = RenderPlan::compile(&p, 48_000);
        assert_eq!(plan.graph.latency, 790);
    }

    #[test]
    fn a_macro_moves_its_targets_even_automated() {
        use nova_core::automation::{Envelope, Point};
        let (mut p, t, rack) = rig(RackKind::Instrument, &[(60, 100), (60, 100), (60, 100), (60, 100)]);
        let c = chain(&mut p, rack, |_| {});
        put(&mut p, Home::Chain(c), Probe::Keys);
        let u = Native::new(Model::Utility);
        let u = edit::insert_device(&mut p, Home::Chain(c), 9, DeviceKind::Native(Box::new(u))).unwrap();
        let specs = Model::Utility.specs();
        let target = ParamId::Device(u, utility::GAIN as u32);
        let (min, max) = (specs[utility::GAIN].place(0.0), specs[utility::GAIN].place(-20.0));
        let map = Mapping { index: 2, target, min, max };
        let r = edit::device_mut(&mut p, rack).unwrap().rack_mut().unwrap();
        r.maps.push(map);
        r.macros[2].value = 1.0;
        rack::refresh(&mut p);
        assert_eq!(heard(&p, 2), [(10, 0), (10, 0)]);
        // A jump of the macro at beat 3.
        let id = ParamId::Device(rack, 2);
        let point = |at: Ticks, value: f64| Point { at, value, curve: 0.0 };
        let e = Envelope { points: vec![point(Q(0), 1.0), point(Q(2), 1.0), point(Q(2), 0.0)].into(), stepped: false };
        edit::track_mut(&mut p, t).unwrap().automation.insert(id, e);
        let h = heard(&p, 4);
        assert_eq!((h[0], h[1], h[3]), ((10, 0), (10, 0), (100, 1)));
    }

    #[test]
    fn utility_does_what_its_controls_say() {
        let run = |set: &[(usize, f64)], x: [f32; 2]| {
            let mut n = Native::new(Model::Utility);
            set.iter().for_each(|(k, v)| n.set(*k, *v));
            let values: Vec<f64> = n.values().collect();
            let mut p = crate::native::build(Model::Utility, &values, 48_000);
            let (mut l, mut r) = (vec![x[0]; 512], vec![x[1]; 512]);
            let meter = NodeMeter::default();
            let transport = crate::graph::Transport {
                playing: false,
                rate: 48_000.0,
                sample: 0,
                position: 0.0,
                bar: 0.0,
                cycle: None,
                bpm: 120.0,
                signature: (4, 4),
            };
            for _ in 0..200 {
                l.fill(x[0]);
                r.fill(x[1]);
                let block = Block {
                    scale: Default::default(),
                    groove: 1.0,
                    side: None,
                    sound: None,
                    transport,
                    events: &[],
                    fresh: false,
                    params: &[],
                    aux: &mut [],
                    values: &values,
                    moving: &[],
                    out: &mut Vec::new(),
                    meter: &meter,
                };
                p.process([&mut l, &mut r], block);
            }
            [l[511], r[511]]
        };
        use utility::*;
        let near = |a: [f32; 2], b: [f32; 2]| assert!((a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 2e-4, "{a:?} {b:?}");
        near(run(&[], [0.3, -0.7]), [0.3, -0.7]);
        near(run(&[(GAIN, -6.0)], [1.0, 0.5]), [0.501_187, 0.250_594]);
        near(run(&[(GAIN, f64::NEG_INFINITY)], [1.0, 0.5]), [0.0, 0.0]);
        near(run(&[(WIDTH, 0.0)], [1.0, 0.0]), [0.5, 0.5]);
        near(run(&[(WIDTH, 200.0)], [1.0, 0.0]), [1.5, -0.5]);
        near(run(&[(MODE, 3.0)], [1.0, 0.2]), [0.2, 1.0]);
        near(run(&[(MODE, 0.0)], [1.0, 0.2]), [1.0, 1.0]);
        near(run(&[(PHASE_L, 1.0)], [1.0, 0.2]), [-1.0, 0.2]);
        near(run(&[(BALANCE, -50.0)], [1.0, 0.2]), [1.0, 0.0]);
        near(run(&[(BY_MID_SIDE, 1.0), (MID_SIDE, 100.0)], [1.0, 0.0]), [0.5, -0.5]);
        near(run(&[(MONO, 1.0)], [1.0, 0.0]), [0.5, 0.5]);
        near(run(&[(MUTE, 1.0)], [1.0, 0.0]), [0.0, 0.0]);
        // A steady level is what the DC filter takes away, and what is below the bass is mono.
        near(run(&[(DC, 1.0)], [1.0, 1.0]), [0.0, 0.0]);
        near(run(&[(BASS_MONO, 1.0)], [1.0, 0.0]), [0.5, 0.5]);
    }
}
