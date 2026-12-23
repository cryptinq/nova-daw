//! Mixer strips and routing (`docs/spec/07-mixer-routing.md`).
//!
//! The document can only hold routings without a cycle: every command that changes a route goes
//! through [`try_edit`], which refuses the change otherwise.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::arrangement::{DeviceId, Track, TrackId, TrackKind};
use crate::automation::ParamId;
use crate::project::Project;

pub const MAX_VOLUME_DB: f32 = 6.0;
pub const MAX_SEND_DB: f32 = 0.0;
/// Bottom of faders and sends: silence, shown as "-inf".
pub const MIN_DB: f32 = -70.0;
pub const MAX_RETURNS: usize = 12;
pub const MAX_DELAY_MS: f32 = 1_000.0;
pub const MAX_DELAY_SAMPLES: i32 = 48_000;

/// Position of a level on a fader or send knob, from 0 to 1: finer near the top.
pub fn level_pos(db: f32, max: f32) -> f64 {
    ((db - MIN_DB) as f64 / (max - MIN_DB) as f64).clamp(0.0, 1.0).powi(2)
}

/// Level at a position.
pub fn level_at(pos: f64, max: f32) -> f32 {
    (MIN_DB as f64 + pos.clamp(0.0, 1.0).sqrt() * (max - MIN_DB) as f64) as f32
}

/// Linear gain of a level; the bottom of the range is silence.
pub fn db_gain(db: f32) -> f32 {
    if db <= MIN_DB {
        0.0
    } else if db == 0.0 {
        1.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// −1 is left, 1 is right.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Pan {
    /// Raises one channel and lowers the other.
    Stereo(f32),
    /// Places each channel on its own.
    Split { left: f32, right: f32 },
}

impl Default for Pan {
    fn default() -> Self {
        Pan::Stereo(0.0)
    }
}

impl Pan {
    pub const SPLIT: Pan = Pan::Split { left: -1.0, right: 1.0 };

    /// Gains `[left→left, right→left, left→right, right→right]`: constant power, 0 dB at the
    /// centre (`docs/decisions/0009-mixer.md`).
    pub fn matrix(self) -> [f32; 4] {
        let law = |x: f32| {
            let a = (x.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
            // Exact at the ends and at the centre.
            match x {
                x if x <= -1.0 => (1.0, 0.0),
                x if x >= 1.0 => (0.0, 1.0),
                _ => (a.cos(), a.sin()),
            }
        };
        match self {
            Pan::Stereo(0.0) => [1.0, 0.0, 0.0, 1.0],
            Pan::Stereo(x) => {
                let (l, r) = law(x);
                [l * std::f32::consts::SQRT_2, 0.0, 0.0, r * std::f32::consts::SQRT_2]
            }
            Pan::Split { left, right } => {
                let ((ll, lr), (rl, rr)) = (law(left), law(right));
                [ll, rl, lr, rr]
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TrackDelay {
    Ms(f32),
    Samples(i32),
}

impl Default for TrackDelay {
    fn default() -> Self {
        TrackDelay::Ms(0.0)
    }
}

impl TrackDelay {
    pub fn samples(self, rate: u32) -> i64 {
        match self {
            TrackDelay::Ms(ms) => (ms as f64 * rate as f64 / 1_000.0).round() as i64,
            TrackDelay::Samples(n) => i64::from(n),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Mixer {
    pub volume_db: f32,
    pub pan: Pan,
    pub delay: TrackDelay,
    /// Levels in dB, by return. Missing means silent; on a return track, disabled.
    pub sends: BTreeMap<TrackId, f32>,
    pub solo: bool,
    pub arm: bool,
}

/// Where a signal is taken on its track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Tap {
    PreFx,
    PostFx,
    #[default]
    PostMixer,
    /// Extra output of a device, counted from 1. Of a chain of a rack, which shares the ids
    /// of devices: 1 before its mixer, 2 after.
    Aux {
        device: DeviceId,
        bus: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Input {
    #[default]
    None,
    /// Device channels from `first`, counted from zero.
    External {
        first: u16,
        stereo: bool,
    },
    Track {
        track: TrackId,
        tap: Tap,
    },
    /// "Resampling": records Main, without the track itself.
    Main,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Output {
    /// The group the track is in, or Main.
    #[default]
    Default,
    Main,
    /// The input of another audio track.
    Track(TrackId),
    /// Device channels from `first`, counted from zero.
    External {
        first: u16,
        stereo: bool,
    },
    SendsOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Monitor {
    In,
    Auto,
    #[default]
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routing {
    pub input: Input,
    pub monitor: Monitor,
    pub output: Output,
    /// "Keep Monitoring Latency": a monitored take is as late as it was heard.
    #[serde(default = "yes")]
    pub keep_latency: bool,
}

fn yes() -> bool {
    true
}

impl Default for Routing {
    fn default() -> Self {
        Routing { input: Input::None, monitor: Monitor::Off, output: Output::Default, keep_latency: true }
    }
}

/// Where a MIDI track takes the notes it plays live and records.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MidiSource {
    None,
    /// Every port, and the computer keyboard.
    #[default]
    All,
    Computer,
    Port(String),
    /// Its notes after its MIDI effects, just before its instrument.
    Track(TrackId),
    /// The notes that the plug-in instrument of a track makes itself, an arpeggiator for example.
    Plugin(TrackId),
}

impl MidiSource {
    /// The track it listens to.
    pub fn track(&self) -> Option<TrackId> {
        match self {
            MidiSource::Track(id) | MidiSource::Plugin(id) => Some(*id),
            _ => None,
        }
    }

    pub fn track_mut(&mut self) -> Option<&mut TrackId> {
        match self {
            MidiSource::Track(id) | MidiSource::Plugin(id) => Some(id),
            _ => None,
        }
    }
}

/// Where the notes of a MIDI track without an instrument go. Channels count from zero.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MidiTarget {
    #[default]
    None,
    Port {
        name: String,
        channel: u8,
    },
    /// The input of another MIDI track.
    Track(TrackId),
    /// Straight to an instrument that listens to several channels.
    Device {
        track: TrackId,
        device: DeviceId,
        channel: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MidiRouting {
    pub input: MidiSource,
    /// Only this channel, counted from zero.
    pub channel: Option<u8>,
    pub output: MidiTarget,
}

/// What a connection is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    /// Output of a track into its group or Main.
    Output,
    /// Into the input of a track: heard when that track monitors.
    Input,
    /// Send to a return; the level in dB.
    Send,
    /// Side-chain of the device at this place in the chain.
    SideChain(usize),
    /// Notes into the input of a MIDI track: heard when that track monitors.
    Notes,
    /// The same, for the notes that this instrument of the other track makes.
    Made(DeviceId),
    /// Notes to the instrument at this place in the chain, on this channel.
    Feed(usize, u8),
}

impl EdgeKind {
    /// Notes into the input of a MIDI track.
    pub fn joins_notes(self) -> bool {
        matches!(self, EdgeKind::Notes | EdgeKind::Made(_))
    }

    /// Carries notes, not sound.
    pub fn is_midi(self) -> bool {
        self.joins_notes() || matches!(self, EdgeKind::Feed(..))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub from: TrackId,
    pub to: TrackId,
    pub tap: Tap,
    pub kind: EdgeKind,
    /// Level of a send, 0 dB for the rest.
    pub db: f32,
}

/// Track that receives the output of `t`, if any.
pub fn output_target(p: &Project, t: &Track) -> Option<TrackId> {
    if t.kind == TrackKind::Main {
        return None;
    }
    match t.routing.output {
        Output::Default => Some(t.parent.unwrap_or(p.main.id)),
        Output::Main => Some(p.main.id),
        Output::Track(id) => Some(id),
        Output::External { .. } | Output::SendsOnly => None,
    }
}

/// Every connection of the project, in a fixed order. An input that is never monitored
/// carries no signal and is left out.
pub fn edges(p: &Project) -> Vec<Edge> {
    let mut out = Vec::new();
    for t in p.all_tracks() {
        if let Some(to) = output_target(p, t) {
            let kind = if matches!(t.routing.output, Output::Track(_)) { EdgeKind::Input } else { EdgeKind::Output };
            out.push(Edge { from: t.id, to, tap: Tap::PostMixer, kind, db: 0.0 });
        }
        for r in &p.returns {
            // Automation can open a send that is closed by hand.
            let automated = || t.active_envelope(ParamId::Send(r.id)).map(|_| MIN_DB);
            if let Some(db) = t.mixer.sends.get(&r.id).copied().or_else(automated) {
                let tap = if r.pre_send { Tap::PostFx } else { Tap::PostMixer };
                out.push(Edge { from: t.id, to: r.id, tap, kind: EdgeKind::Send, db });
            }
        }
        if let Input::Track { track, tap } = t.routing.input {
            out.push(Edge { from: track, to: t.id, tap, kind: EdgeKind::Input, db: 0.0 });
        }
        if t.kind == TrackKind::Midi {
            let notes = |from, to, kind| Edge { from, to, tap: Tap::PostFx, kind, db: 0.0 };
            match t.midi.input {
                MidiSource::Track(from) => out.push(notes(from, t.id, EdgeKind::Notes)),
                MidiSource::Plugin(from) => {
                    let made = p.track(from).and_then(|o| Some(o.chain[o.instrument()?].id));
                    out.extend(made.map(|d| notes(from, t.id, EdgeKind::Made(d))));
                }
                _ => {}
            }
            match t.midi.output {
                _ if t.instrument().is_some() => {}
                MidiTarget::Track(to) => out.push(notes(t.id, to, EdgeKind::Notes)),
                MidiTarget::Device { track, device, channel } => {
                    let place = p.track(track).and_then(|o| o.devices().iter().position(|d| d.id == device));
                    if let Some(i) = place {
                        out.push(notes(t.id, track, EdgeKind::Feed(i, channel)));
                    }
                }
                MidiTarget::None | MidiTarget::Port { .. } => {}
            }
        }
        for (i, d) in t.devices().into_iter().enumerate() {
            if let Some(s) = d.sidechain {
                let db = if s.muted { MIN_DB } else { s.gain_db };
                out.push(Edge { from: s.track, to: t.id, tap: s.tap, kind: EdgeKind::SideChain(i), db });
            }
        }
    }
    out.retain(|e| {
        let input = e.kind == EdgeKind::Input || e.kind.joins_notes();
        let heard = |t: &Arc<Track>| {
            let plays = !e.kind.is_midi() || t.kind == TrackKind::Midi;
            plays && (!input || t.routing.monitor != Monitor::Off)
        };
        let gives = |t: &Arc<Track>| !e.kind.is_midi() || t.kind == TrackKind::Midi;
        p.track(e.from).is_some_and(gives) && p.track(e.to).is_some_and(heard)
    });
    out
}

/// Whether the connections loop back on themselves.
pub fn has_cycle(p: &Project) -> bool {
    let mut left = edges(p);
    let mut nodes: Vec<TrackId> = p.all_tracks().map(|t| t.id).collect();
    loop {
        let before = nodes.len();
        // Remove the tracks nothing feeds any more.
        nodes.retain(|n| left.iter().any(|e| e.to == *n));
        left.retain(|e| nodes.contains(&e.from));
        if nodes.len() == before {
            return !nodes.is_empty();
        }
    }
}

/// Tracks a signal leaving `from` can reach.
pub fn downstream(edges: &[Edge], from: TrackId) -> Vec<TrackId> {
    let mut out: Vec<TrackId> = Vec::new();
    let mut i = 0;
    let mut next = Some(from);
    while let Some(n) = next {
        for e in edges.iter().filter(|e| e.from == n) {
            if !out.contains(&e.to) {
                out.push(e.to);
            }
        }
        next = out.get(i).copied();
        i += 1;
    }
    out
}

/// Applies `f` unless it would close a loop. Returns whether it was applied.
pub fn try_edit(p: &mut Project, f: impl FnOnce(&mut Project)) -> bool {
    let mut q = p.clone();
    f(&mut q);
    if has_cycle(&q) {
        return false;
    }
    *p = q;
    true
}

/// Whether `f` could be applied; for greying out choices.
pub fn allowed(p: &Project, f: impl FnOnce(&mut Project)) -> bool {
    try_edit(&mut p.clone(), f)
}

/// Drops every reference to tracks that no longer exist.
pub fn clean_references(p: &mut Project) {
    crate::automation::clean(p);
    let ids: Vec<TrackId> = p.all_tracks().map(|t| t.id).collect();
    let returns: Vec<TrackId> = p.returns.iter().map(|t| t.id).collect();
    let devices: Vec<DeviceId> = p.all_tracks().flat_map(|t| t.devices()).map(|d| d.id).collect();
    let dead = |id: &TrackId| !ids.contains(id);
    let lost_source = |m: &MidiSource| m.track().is_some_and(|o| dead(&o));
    let lost_target = |m: &MidiTarget| match m {
        MidiTarget::Track(o) => dead(o),
        MidiTarget::Device { track, device, .. } => dead(track) || !devices.contains(device),
        _ => false,
    };
    for t in p.all_tracks_mut() {
        let stale = t.mixer.sends.keys().any(|r| !returns.contains(r))
            || matches!(t.routing.input, Input::Track { track, .. } if dead(&track))
            || matches!(t.routing.output, Output::Track(o) if dead(&o))
            || lost_source(&t.midi.input)
            || lost_target(&t.midi.output)
            || t.devices().iter().any(|d| d.sidechain.is_some_and(|s| dead(&s.track)));
        if !stale {
            continue;
        }
        let t = Arc::make_mut(t);
        t.mixer.sends.retain(|r, _| returns.contains(r));
        if matches!(t.routing.input, Input::Track { track, .. } if dead(&track)) {
            t.routing.input = Input::None;
        }
        if matches!(t.routing.output, Output::Track(o) if dead(&o)) {
            t.routing.output = Output::Default;
        }
        if lost_source(&t.midi.input) {
            t.midi.input = MidiSource::default();
        }
        if lost_target(&t.midi.output) {
            t.midi.output = MidiTarget::None;
        }
        let lost = |d: &crate::arrangement::Device| d.sidechain.is_some_and(|s| dead(&s.track));
        crate::rack::each_mut(&mut t.chain, &lost, &mut |d| d.sidechain = None);
    }
}

/// Which connections sound while something is soloed, and which tracks play their own clips.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Solo {
    /// Same order as [`edges`].
    pub edges: Vec<bool>,
    /// Tracks whose own material and hardware output are heard.
    pub sources: Vec<TrackId>,
    pub outputs: Vec<TrackId>,
}

/// A signal is heard if its path goes through a soloed track. Sends of a soloed track count
/// only with "Solo in Place". `None` when nothing is soloed.
pub fn solo(p: &Project, edges: &[Edge], in_place: bool) -> Option<Solo> {
    let soloed: Vec<TrackId> = p.all_tracks().filter(|t| t.mixer.solo).map(|t| t.id).collect();
    if soloed.is_empty() {
        return None;
    }
    let grow = |mut set: Vec<TrackId>, step: &dyn Fn(&Edge) -> Option<(TrackId, TrackId)>| {
        let mut i = 0;
        while let Some(&n) = set.get(i) {
            for (a, b) in edges.iter().filter_map(step) {
                if a == n && !set.contains(&b) {
                    set.push(b);
                }
            }
            i += 1;
        }
        set
    };
    let onward = |e: &Edge| e.kind != EdgeKind::Send || in_place;
    let after = grow(soloed.clone(), &|e| onward(e).then_some((e.from, e.to)));
    let before = grow(soloed, &|e| Some((e.to, e.from)));
    let pass = |e: &Edge| (after.contains(&e.from) && onward(e)) || before.contains(&e.to);
    Some(Solo { edges: edges.iter().map(pass).collect(), sources: before, outputs: after })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{add_return, add_track, delete_tracks, group_tracks, track_mut};

    fn tracks(n: usize) -> (Project, Vec<TrackId>) {
        let mut p = Project::default();
        let ids = (0..n).map(|_| add_track(&mut p, TrackKind::Audio, None)).collect();
        (p, ids)
    }

    #[test]
    fn pan_law_ends_and_centre() {
        assert_eq!(Pan::Stereo(0.0).matrix(), [1.0, 0.0, 0.0, 1.0]);
        let [ll, _, _, rr] = Pan::Stereo(1.0).matrix();
        assert_eq!((ll, rr), (0.0, std::f32::consts::SQRT_2));
        // The split default leaves the signal alone.
        assert_eq!(Pan::SPLIT.matrix(), [1.0, 0.0, 0.0, 1.0]);
        let both_left = Pan::Split { left: -1.0, right: -1.0 }.matrix();
        assert_eq!(both_left, [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn loops_are_refused() {
        let (mut p, t) = tracks(2);
        let listen = |to: TrackId, from: TrackId| {
            move |p: &mut Project| {
                let r = &mut track_mut(p, to).unwrap().routing;
                r.monitor = Monitor::In;
                r.input = Input::Track { track: from, tap: Tap::PreFx };
            }
        };
        assert!(try_edit(&mut p, listen(t[0], t[1])));
        let before = p.clone();
        assert!(!try_edit(&mut p, listen(t[1], t[0])));
        assert!(!try_edit(&mut p, listen(t[0], t[0])));
        // Main feeds nothing it receives.
        assert!(!try_edit(&mut p, listen(t[1], before.main.id)));
        assert_eq!(p, before);
        // A return cannot send to itself, nor two returns to each other.
        let (a, b) = (add_return(&mut p).unwrap(), add_return(&mut p).unwrap());
        let send = |from: TrackId, to: TrackId| {
            move |p: &mut Project| {
                track_mut(p, from).unwrap().mixer.sends.insert(to, 0.0);
            }
        };
        assert!(!allowed(&p, send(a, a)));
        assert!(try_edit(&mut p, send(a, b)));
        assert!(!allowed(&p, send(b, a)));
    }

    #[test]
    fn deleting_a_track_clears_what_points_to_it() {
        let (mut p, t) = tracks(3);
        let r = add_return(&mut p).unwrap();
        track_mut(&mut p, t[0]).unwrap().routing.output = Output::Track(t[1]);
        track_mut(&mut p, t[0]).unwrap().mixer.sends.insert(r, -6.0);
        track_mut(&mut p, t[2]).unwrap().routing.input = Input::Track { track: t[1], tap: Tap::PostFx };
        delete_tracks(&mut p, &[t[1], r]);
        let a = p.track(t[0]).unwrap();
        assert_eq!((a.routing.output, a.mixer.sends.len()), (Output::Default, 0));
        assert_eq!(p.track(t[2]).unwrap().routing.input, Input::None);
    }

    #[test]
    fn solo_keeps_the_paths_through_the_soloed_track() {
        let (mut p, t) = tracks(4);
        let g = group_tracks(&mut p, &[t[0], t[1]]).unwrap();
        let r = add_return(&mut p).unwrap();
        for id in [t[0], t[2]] {
            track_mut(&mut p, id).unwrap().mixer.sends.insert(r, 0.0);
        }
        let main = p.main.id;
        let heard = |p: &Project, in_place: bool| -> Vec<(TrackId, TrackId)> {
            let e = edges(p);
            let s = solo(p, &e, in_place).unwrap();
            e.iter().zip(&s.edges).filter(|(_, on)| **on).map(|(e, _)| (e.from, e.to)).collect()
        };
        assert!(solo(&p, &edges(&p), false).is_none());

        // A track in a group: only itself, through its group.
        track_mut(&mut p, t[0]).unwrap().mixer.solo = true;
        assert_eq!(heard(&p, false), [(t[0], g), (g, main)].into_iter().rev().collect::<Vec<_>>());
        // Solo in Place adds its returns, not what the others send there.
        let h = heard(&p, true);
        assert!(h.contains(&(t[0], r)) && h.contains(&(r, main)) && !h.contains(&(t[2], r)));
        track_mut(&mut p, t[0]).unwrap().mixer.solo = false;

        // The group: everything in it.
        track_mut(&mut p, g).unwrap().mixer.solo = true;
        let h = heard(&p, false);
        assert!(h.contains(&(t[0], g)) && h.contains(&(t[1], g)) && h.contains(&(g, main)) && h.len() == 3);
        track_mut(&mut p, g).unwrap().mixer.solo = false;

        // The return: what is sent to it, without the dry tracks.
        track_mut(&mut p, r).unwrap().mixer.solo = true;
        let h = heard(&p, false);
        assert!(h.contains(&(t[2], r)) && h.contains(&(r, main)) && !h.contains(&(t[2], main)) && h.len() == 3);
    }
}
