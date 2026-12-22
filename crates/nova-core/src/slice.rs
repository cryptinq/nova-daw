//! "Slice to New MIDI Track": an audio clip becomes a Drum Rack, one sampler for each slice,
//! and a clip that plays them in their order.

use std::sync::Arc;

use crate::arrangement::{AssetId, Device, DeviceId, DeviceKind, Pitch, Placement, PlacementId, TrackId, TrackKind};
use crate::automation::ParamId;
use crate::edit;

use crate::native::{Model, Native, Sample, sampler};
use crate::notes::{Midi, Note};
use crate::project::{Project, TickRange};
use crate::rack::{Chain, FIRST_PAD, MAX_CHAINS, Mapping, Rack, RackKind};
use crate::time::Ticks;

/// Controls of all the slices at once, one macro each.
const MACROS: [usize; 4] = [sampler::ATTACK, sampler::DECAY, sampler::SUSTAIN, sampler::RELEASE];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// Every so long, from the start of the clip.
    Division(Ticks),
    /// Where sounds start.
    Transients,
    Markers,
}

/// The part of the file, and when it plays from the start of the clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slice {
    pub from: i64,
    pub to: i64,
    pub at: Ticks,
    pub len: Ticks,
}

/// How long a clip plays before it repeats itself.
pub fn once(c: &Placement) -> Ticks {
    match c.clip.warp.as_ref().filter(|w| w.looped && w.start < w.brace.end()) {
        Some(w) => (w.brace.end() - w.start).min(c.len),
        None => c.len,
    }
}

/// Where a clip is cut, from its start, which comes first. `sounds`: the transients of its
/// file.
pub fn cuts(p: &Project, c: &Placement, by: By, sounds: &[i64]) -> Vec<Ticks> {
    let end = once(c);
    let at = |frame: i64| edit::tick_of_frame(p, c, frame as f64) - c.start;
    let mut all: Vec<Ticks> = match by {
        // One more than allowed is enough to refuse.
        By::Division(d) => (1..=MAX_CHAINS as i64).map(|i| Ticks(d.0.max(1) * i)).take_while(|t| *t < end).collect(),
        By::Transients => sounds.iter().map(|f| at(*f)).collect(),
        By::Markers => c.clip.warp.iter().flat_map(|w| w.map.markers()).map(|m| at(m.frame)).collect(),
    };
    all.retain(|t| *t > Ticks::ZERO && *t < end);
    all.push(Ticks::ZERO);
    all.sort_unstable();
    all.dedup();
    all
}

/// The slices of the file itself. They play as they were recorded, so each takes the time
/// that its frames take, whatever the warping did.
pub fn raw(p: &Project, c: &Placement, cuts: &[Ticks]) -> Vec<Slice> {
    let frame = |t: Ticks| edit::frame_at(p, c, c.start + t).round() as i64;
    let mut frames: Vec<i64> = cuts.iter().map(|t| frame(*t)).collect();
    // The end is not where a loop starts again.
    let last = once(c);
    frames.push(match &c.clip.warp {
        Some(w) => w.map.frame_at(w.start + last).round() as i64,
        None => frame(last),
    });
    let mut plain = c.clone();
    let clip = Arc::make_mut(&mut plain.clip);
    (clip.warp, clip.pitch) = (None, Pitch::default());
    if let crate::arrangement::ClipContent::Audio { offset, .. } = &mut clip.content {
        *offset = frames[0];
    }
    let at = |f: i64| edit::tick_of_frame(p, &plain, f as f64) - c.start;
    let pairs = frames.windows(2).filter(|w| w[1] > w[0]);
    pairs.map(|w| Slice { from: w[0], to: w[1], at: at(w[0]), len: at(w[1]) - at(w[0]) }).collect()
}

/// The slices of what the clip sounds like, written to a file at `rate` from its start.
pub fn heard(p: &Project, c: &Placement, cuts: &[Ticks], rate: u32) -> Vec<Slice> {
    let from = p.tempo.sample_at(c.start, rate);
    let frame = |t: Ticks| p.tempo.sample_at(c.start + t, rate) - from;
    let ends = cuts.iter().copied().skip(1).chain([once(c)]);
    let all = cuts.iter().zip(ends).map(|(a, b)| Slice { from: frame(*a), to: frame(b), at: *a, len: b - *a });
    all.filter(|s| s.to > s.from && s.len > Ticks::ZERO).collect()
}

/// Makes the track, under that of the clip. `None`: too many slices, or none.
pub fn build(
    p: &mut Project,
    id: PlacementId,
    asset: AssetId,
    slices: &[Slice],
    name: impl Fn(usize) -> String,
) -> Option<(TrackId, PlacementId)> {
    let (track, c) = edit::find_on_track(p, id)?;
    let (start, title) = (c.start, c.clip.name.clone());
    let (i, color) = (p.track_index(track)?, p.track(track)?.color);
    let last = slices.last()?;
    if slices.len() > MAX_CHAINS {
        return None;
    }
    // From C1, lower when there are not enough notes above.
    let first = FIRST_PAD.min((128 - slices.len()) as u8);
    let mut rack = Rack::new(RackKind::Drum);
    for (k, s) in slices.iter().enumerate() {
        let mut c = Chain::new(DeviceId(p.alloc_id()), name(k + 1), color);
        (c.name_is_auto, c.receive) = (false, Some(first + k as u8));
        let mut n = Native::new(Model::Sampler);
        n.sample = Some(Sample { from: s.from, to: s.to, ..Sample::new(asset, s.to) });
        // Whole and as loud as it was, up to its last sample.
        n.set(sampler::SNAP, 0.0);
        n.set(sampler::ATTACK, n.model.specs()[sampler::ATTACK].plain(0.0));
        n.set(sampler::VEL_VOLUME, 0.0);
        let device = DeviceId(p.alloc_id());
        for (m, k) in MACROS.into_iter().enumerate() {
            let target = ParamId::Device(device, k as u32);
            rack.maps.push(Mapping { index: m as u8, target, min: 0.0, max: 1.0 });
            rack.macros[m].value = n.value(k as u32).unwrap_or(0.0);
            rack.macros[m].name = Some(n.model.specs()[k].name.to_owned());
        }
        let kind = DeviceKind::Native(Box::new(n));
        c.devices.push(Arc::new(Device { id: device, on: true, kind, sidechain: None }));
        rack.chains.push(c);
    }
    let new = edit::add_track(p, TrackKind::Midi, Some(p.subtree_end(i)));
    if let Some(t) = edit::track_mut(p, new) {
        t.color = color;
        if !title.is_empty() {
            (t.name, t.name_is_auto) = (title.clone(), false);
        }
    }
    edit::insert_device(p, new, 0, DeviceKind::Rack(Box::new(rack)))?;
    let len = last.at + last.len;
    let mut midi = Midi { scale: p.scale, ..Midi::new(len) };
    midi.put(slices.iter().enumerate().map(|(k, s)| Note::new(first + k as u8, s.at, s.len, 100)));
    let clip = edit::place_midi(p, new, TickRange { start, len }, midi, title);
    Some((new, clip))
}
