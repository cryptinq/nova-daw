//! Tracks, clips and the files they play (`docs/architecture.md`, « Document et historique »).
//!
//! A [`Clip`] does not know where it sits: the [`Placement`] does. A future Session View can
//! put the same clip type in slots.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::automation::{Envelope, ParamId};
use crate::clip_envelope::ClipEnvelopes;
use crate::freeze::{Freeze, Frozen};
use crate::mixer::{Input, MidiRouting, Mixer, Monitor, Routing, Tap};
use crate::native::{Native, Role};
use crate::notes::Midi;
use crate::plugin::Plugin;
use crate::rack::Rack;
use crate::time::Ticks;
use crate::warp::Warp;

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $name(pub u64);
    };
}

id_type!(TrackId);
id_type!(PlacementId);
id_type!(AssetId);
id_type!(DeviceId);

/// An audio file the project refers to. The file itself is never modified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub path: String,
    pub rate: u32,
    pub channels: u16,
    pub frames: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind {
    Audio,
    Midi,
    /// Sums the tracks whose `parent` it is.
    Group,
    Return,
    Main,
}

/// A device in a track's chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    pub on: bool,
    pub kind: DeviceKind,
    /// Second input of the device: a track, and where it is taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<SideChain>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SideChain {
    pub track: TrackId,
    pub tap: Tap,
    #[serde(default)]
    pub gain_db: f32,
    /// 1: the source alone; 0: the device's own input instead.
    #[serde(default = "one")]
    pub mix: f32,
    /// Cuts the source, to hear what it does.
    #[serde(default)]
    pub muted: bool,
}

fn one() -> f32 {
    1.0
}

impl SideChain {
    pub fn new(track: TrackId, tap: Tap) -> SideChain {
        SideChain { track, tap, gain_db: 0.0, mix: 1.0, muted: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeviceKind {
    /// For the tests of the engine; never offered in the interface.
    Probe(Probe),
    Plugin(Box<Plugin>),
    Native(Box<Native>),
    Rack(Box<Rack>),
}

impl DeviceKind {
    pub fn role(&self) -> Role {
        match self {
            DeviceKind::Probe(p) if *p == Probe::Keys => Role::Instrument,
            DeviceKind::Plugin(p) if p.instrument => Role::Instrument,
            DeviceKind::Probe(_) | DeviceKind::Plugin(_) => Role::Audio,
            DeviceKind::Native(n) => n.model.role(),
            DeviceKind::Rack(r) => r.kind.role(),
        }
    }

    /// Turns notes into sound.
    pub fn is_instrument(&self) -> bool {
        self.role() == Role::Instrument
    }
}

impl Device {
    pub fn native(&self) -> Option<&Native> {
        if let DeviceKind::Native(n) = &self.kind { Some(n) } else { None }
    }

    pub fn native_mut(&mut self) -> Option<&mut Native> {
        if let DeviceKind::Native(n) = &mut self.kind { Some(n) } else { None }
    }

    pub fn rack(&self) -> Option<&Rack> {
        if let DeviceKind::Rack(r) = &self.kind { Some(r) } else { None }
    }

    pub fn rack_mut(&mut self) -> Option<&mut Rack> {
        if let DeviceKind::Rack(r) = &mut self.kind { Some(r) } else { None }
    }

    /// Puts a parameter somewhere; `None` takes back what the document knew.
    pub fn set_value(&mut self, param: u32, v: Option<f64>) {
        let settings = match &mut self.kind {
            DeviceKind::Plugin(p) => &mut p.now,
            DeviceKind::Native(n) => {
                let start = n.model.spec(param).map_or(0.0, |s| s.start());
                return n.put(param, v.unwrap_or(start));
            }
            DeviceKind::Rack(r) => return v.into_iter().for_each(|v| r.set_value(param, v)),
            _ => return,
        };
        match v {
            Some(v) => settings.values.insert(param, v),
            None => settings.values.remove(&param),
        };
    }

    pub fn plugin(&self) -> Option<&Plugin> {
        match &self.kind {
            DeviceKind::Plugin(p) => Some(p),
            _ => None,
        }
    }

    pub fn plugin_mut(&mut self) -> Option<&mut Plugin> {
        match &mut self.kind {
            DeviceKind::Plugin(p) => Some(p),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Probe {
    /// Delays by this many samples and declares it as latency.
    Delay(u32),
    /// Inverts the polarity.
    Invert,
    /// Its input minus its side-chain.
    Subtract,
    /// An instrument: left, an impulse as high as the velocity when a note starts; right,
    /// how many notes are held, in hundredths.
    Keys,
}

/// Number of track colours (`docs/design-ui.md`: 24 OKLCH hues).
pub const COLORS: u8 = 24;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub kind: TrackKind,
    pub name: String,
    /// The name follows the first content dropped in until the user renames the track.
    pub name_is_auto: bool,
    pub color: u8,
    /// Track activator: an inactive track is silent.
    pub active: bool,
    /// The main lane: placements sorted by start, never overlapping.
    #[serde(default)]
    pub clips: Vec<Placement>,
    /// Take lanes, from top to bottom.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<TakeLane>,
    /// The take lane heard instead of the main one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audition: Option<TrackId>,
    /// Group the track is in. A group's tracks follow it in the project's list.
    #[serde(default)]
    pub parent: Option<TrackId>,
    #[serde(default)]
    pub mixer: Mixer,
    #[serde(default)]
    pub routing: Routing,
    /// MIDI tracks: where notes come from, and where they go without an instrument.
    #[serde(default)]
    pub midi: MidiRouting,
    #[serde(default)]
    pub chain: Vec<Arc<Device>>,
    /// Return tracks: sends to it are taken before the mixer of the sending track.
    #[serde(default)]
    pub pre_send: bool,
    #[serde(default, with = "crate::automation::pairs", skip_serializing_if = "BTreeMap::is_empty")]
    pub automation: BTreeMap<ParamId, Envelope>,
    /// Parameters moved by hand since: their automation waits to be enabled again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub suspended: BTreeSet<ParamId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<Box<Freeze>>,
    /// Tracks with the same one are linked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<u64>,
}

/// Clips beside those of the main lane. Its id is of the same kind as those of the tracks: what
/// edits a lane takes either.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeLane {
    pub id: TrackId,
    pub name: String,
    #[serde(default)]
    pub clips: Vec<Placement>,
}

impl Track {
    /// Clips of the lane that is heard.
    pub fn heard_clips(&self) -> &Vec<Placement> {
        self.audition.and_then(|a| self.lane(a)).unwrap_or(&self.clips)
    }

    /// Clips of the main lane or of a take lane.
    pub fn lane(&self, id: TrackId) -> Option<&Vec<Placement>> {
        if id == self.id { Some(&self.clips) } else { self.lanes.iter().find(|l| l.id == id).map(|l| &l.clips) }
    }

    /// The main lane, then the take lanes.
    pub fn all_lanes(&self) -> impl Iterator<Item = (TrackId, &Vec<Placement>)> {
        std::iter::once((self.id, &self.clips)).chain(self.lanes.iter().map(|l| (l.id, &l.clips)))
    }

    pub fn all_lanes_mut(&mut self) -> impl Iterator<Item = (TrackId, &mut Vec<Placement>)> {
        std::iter::once((self.id, &mut self.clips)).chain(self.lanes.iter_mut().map(|l| (l.id, &mut l.clips)))
    }

    /// Place of the device that turns the track's notes into sound.
    pub fn instrument(&self) -> Option<usize> {
        self.chain.iter().position(|d| d.kind.is_instrument())
    }

    pub fn new(id: TrackId, kind: TrackKind, name: String, color: u8) -> Track {
        Track {
            id,
            kind,
            name,
            name_is_auto: true,
            color,
            active: true,
            clips: Vec::new(),
            lanes: Vec::new(),
            audition: None,
            parent: None,
            mixer: Mixer::default(),
            routing: Routing {
                monitor: if kind == TrackKind::Midi { Monitor::Auto } else { Monitor::Off },
                input: match kind {
                    TrackKind::Audio => Input::External { first: 0, stereo: false },
                    _ => Input::None,
                },
                ..Default::default()
            },
            midi: MidiRouting::default(),
            chain: Vec::new(),
            pre_send: false,
            automation: BTreeMap::new(),
            suspended: BTreeSet::new(),
            frozen: None,
            link: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub id: PlacementId,
    pub start: Ticks,
    pub len: Ticks,
    pub clip: Arc<Clip>,
}

impl Placement {
    pub fn end(&self) -> Ticks {
        self.start + self.len
    }
}

/// Fade lengths and shapes. Curvature runs from −1 (fast) to 1 (slow); 0 is linear.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Fades {
    pub fade_in: Ticks,
    pub fade_out: Ticks,
    pub in_curve: f32,
    pub out_curve: f32,
}

/// Transposition of an audio clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pitch {
    /// Within [`MAX_TRANSPOSE`] both ways.
    pub semitones: i8,
    /// Within [`MAX_DETUNE`] both ways.
    pub cents: i8,
}

pub const MAX_TRANSPOSE: i8 = 48;
pub const MAX_DETUNE: i8 = 50;

impl Pitch {
    pub fn is_default(&self) -> bool {
        *self == Pitch::default()
    }

    /// Frequency factor.
    pub fn ratio(self) -> f64 {
        let cents = f64::from(self.semitones) * 100.0 + f64::from(self.cents);
        if cents == 0.0 { 1.0 } else { 2f64.powf(cents / 1_200.0) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub name: String,
    pub color: u8,
    /// Clip activator: a deactivated clip is silent and greyed.
    pub active: bool,
    pub gain_db: f32,
    pub fades: Fades,
    pub content: ClipContent,
    /// Audio only: follows the song's tempo when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp: Option<Warp>,
    /// Audio only.
    #[serde(default, skip_serializing_if = "Pitch::is_default")]
    pub pitch: Pitch,
    #[serde(default, skip_serializing_if = "ClipEnvelopes::is_default")]
    pub envelopes: ClipEnvelopes,
    /// On a frozen track: what is played instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<Frozen>,
    /// Plays the output of a track: the frames where its sound begins and ends. It is not faded
    /// there, nor where it goes on in its neighbour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rendered: Option<(i64, i64)>,
    /// Taken from the pool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groove: Option<crate::groove::GrooveId>,
}

impl TrackKind {
    /// Whether the track has clips of its own.
    pub fn has_clips(self) -> bool {
        matches!(self, TrackKind::Audio | TrackKind::Midi)
    }

    pub fn holds(self, clip: &Clip) -> bool {
        match clip.content {
            ClipContent::Audio { .. } => self == TrackKind::Audio,
            ClipContent::Midi(_) => self == TrackKind::Midi,
        }
    }
}

impl Clip {
    /// The file of an audio clip, and the frame played at its start.
    pub fn audio(&self) -> Option<(AssetId, i64)> {
        match self.content {
            ClipContent::Audio { asset, offset } => Some((asset, offset)),
            ClipContent::Midi(_) => None,
        }
    }

    /// Frames of the file for one frame of time: 1 unless an unwarped clip is transposed.
    pub fn speed(&self) -> f64 {
        if self.warp.is_none() { self.pitch.ratio() } else { 1.0 }
    }

    pub fn midi(&self) -> Option<&Midi> {
        match &self.content {
            ClipContent::Midi(m) => Some(m),
            ClipContent::Audio { .. } => None,
        }
    }

    pub fn midi_mut(&mut self) -> Option<&mut Midi> {
        match &mut self.content {
            ClipContent::Midi(m) => Some(m),
            ClipContent::Audio { .. } => None,
        }
    }

    /// Linear gain; the bottom of the range is silence.
    pub fn gain(&self) -> f32 {
        if self.gain_db <= MIN_CLIP_GAIN_DB { 0.0 } else { 10f32.powf(self.gain_db / 20.0) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipContent {
    /// The file plays from `offset`, its frame at the placement's start. Unwarped, at its own
    /// speed; warped, [`Clip::warp`] rules and `offset` is the nearest whole frame.
    Audio {
        asset: AssetId,
        offset: i64,
    },
    Midi(Midi),
}

/// Highest clip gain (`docs/spec/04-audio-warp.md` §2).
pub const MAX_CLIP_GAIN_DB: f32 = 24.0;
/// Bottom of the clip gain range: silence, shown as "-inf".
pub const MIN_CLIP_GAIN_DB: f32 = -70.0;
/// Fades the "Create Fades on Clip Edges" option puts on every clip edge: 4 ms.
pub const EDGE_FADE_SECONDS: f64 = 0.004;
