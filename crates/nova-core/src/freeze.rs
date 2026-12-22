//! Frozen tracks: their devices rest, and what they gave is played from a file
//! (`docs/spec/11-navigateur-projets-export.md`). Clips keep what they are; each knows its
//! place in the file, wherever it goes.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::arrangement::{AssetId, Clip, ClipContent, Fades, Placement, PlacementId, Track, TrackId, TrackKind};
use crate::automation::ParamId;
use crate::clip_envelope::{self, ClipParam};
use crate::edit::track_mut;
use crate::mixer::{Input, MidiSource, MidiTarget, Mixer, Monitor, Tap, clean_references};
use crate::notes::Midi;
use crate::project::{Project, TickRange};
use crate::time::{TempoMap, Ticks};
use crate::warp::{Warp, WarpMap, WarpMarker, WarpMode};

/// How a file follows the tempo when it is not the one it was made at. At that one, it is exact.
const MODE: WarpMode = WarpMode::Beats;

/// What a frozen track plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Freeze {
    pub asset: AssetId,
    /// Where the song was at the start of the file, and its tempo then.
    pub start: Ticks,
    pub tempo: TempoMap,
    /// It was armed: it is again once unfrozen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub armed: bool,
}

/// The part of the file that a clip of a frozen track plays. Positions are those of the song
/// when it was frozen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Frozen {
    pub asset: AssetId,
    /// Heard at the start of the placement.
    pub at: Ticks,
    /// The clip as it was.
    pub from: Ticks,
    pub to: Ticks,
    /// What still sounded after the clip: gone once the track is unfrozen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tail: bool,
    /// Nothing sounds right after it.
    pub ends: bool,
}

/// Where the sound of each clip ends: with what still sounds after it, up to the next one.
pub type Tails = Vec<(PlacementId, Ticks)>;

impl Freeze {
    pub fn frame(&self, rate: u32, t: Ticks) -> i64 {
        self.tempo.sample_at(t, rate) - self.tempo.sample_at(self.start, rate)
    }

    /// Whether the song had one tempo between two places.
    fn steady(&self, rate: u32, a: Ticks, b: Ticks) -> bool {
        let steps = 8;
        let (fa, fb) = (self.frame(rate, a), self.frame(rate, b));
        self.tempo.bpm_at(a) == self.tempo.bpm_at(b)
            && (1..steps).all(|k| {
                let t = a + Ticks((b - a).0 / steps * k);
                let line = fa as f64 + (fb - fa) as f64 * (t - a).0 as f64 / (b - a).0.max(1) as f64;
                (self.frame(rate, t) as f64 - line).abs() <= 1.0
            })
    }

    /// Beats of the file, for it to follow another tempo.
    fn map(&self, rate: u32, frames: i64, a: Ticks, b: Ticks) -> Option<WarpMap> {
        if self.steady(rate, a, b) {
            // On the tempo itself: nothing is lost in rounding.
            let first = self.frame(rate, a);
            let map = WarpMap::constant(frames, rate, self.tempo.bpm_at(a));
            let by = (a - self.start) - map.time_at(first as f64);
            return Some(if by.0.abs() > 1 { map.shifted(by) } else { map });
        }
        let quarters = (b - self.start).0 / Ticks::quarters(1).0 + 2;
        let beats = (0..=quarters).map(|q| (Ticks::quarters(q), self.start + Ticks::quarters(q)));
        WarpMap::new(beats.map(|(at, t)| WarpMarker { frame: self.frame(rate, t), at }).collect())
    }
}

/// Whether a track can be frozen: it has clips.
pub fn can(t: &Track) -> bool {
    t.kind.has_clips() && t.frozen.is_none() && !t.clips.is_empty()
}

fn sound(name: String, color: u8, active: bool, content: ClipContent) -> Clip {
    Clip {
        name,
        color,
        active,
        gain_db: 0.0,
        fades: Fades::default(),
        content,
        warp: None,
        pitch: Default::default(),
        envelopes: Default::default(),
        frozen: None,
        rendered: None,
        groove: None,
    }
}

/// Freezes a track: `asset` holds what its devices gave.
pub fn freeze(p: &mut Project, track: TrackId, f: Freeze, tails: &Tails) {
    let Some(rate) = p.assets.get(&f.asset).map(|a| a.rate) else { return };
    let mut next = p.next_id;
    let Some(t) = track_mut(p, track).filter(|t| can(t)) else { return };
    let mut out = Vec::new();
    let mut clips = std::mem::take(&mut t.clips).into_iter().peekable();
    while let Some(mut c) = clips.next() {
        let next_start = clips.peek().map(|n| n.start);
        let end = tails.iter().find(|x| x.0 == c.id).map_or(c.end(), |x| x.1);
        let part = Frozen {
            asset: f.asset,
            at: c.start,
            from: c.start,
            to: c.end(),
            tail: false,
            ends: end == c.end() && next_start != Some(end),
        };
        let after = Frozen { at: c.end(), from: c.end(), to: end, tail: true, ends: next_start != Some(end), ..part };
        let (start, active, color) = (c.end(), c.clip.active, c.clip.color);
        Arc::make_mut(&mut c.clip).frozen = Some(part);
        out.push(c);
        if end > start {
            let content = match t.kind {
                TrackKind::Audio => ClipContent::Audio { asset: f.asset, offset: f.frame(rate, start) },
                _ => ClipContent::Midi(Midi::new(end - start)),
            };
            let clip = Clip { frozen: Some(after), ..sound(String::new(), color, active, content) };
            next += 1;
            out.push(Placement { id: PlacementId(next), start, len: end - start, clip: Arc::new(clip) });
        }
    }
    t.clips = out;
    let armed = std::mem::take(&mut t.mixer.arm);
    t.frozen = Some(Box::new(Freeze { armed, ..f }));
    p.next_id = next;
}

/// The clip as it is without freezing; `None` for a tail.
pub(crate) fn thawed(mut c: Placement) -> Option<Placement> {
    match c.clip.frozen {
        Some(f) if f.tail => None,
        Some(_) => {
            Arc::make_mut(&mut c.clip).frozen = None;
            Some(c)
        }
        None => Some(c),
    }
}

pub fn unfreeze(p: &mut Project, track: TrackId) {
    if let Some(t) = track_mut(p, track).filter(|t| t.frozen.is_some()) {
        t.clips = std::mem::take(&mut t.clips).into_iter().filter_map(thawed).collect();
        t.mixer.arm = t.frozen.take().is_some_and(|f| f.armed);
    }
}

/// The audio clip that plays what a frozen clip plays. `follow`: it follows the tempo from now
/// on.
pub fn heard(p: &Project, f: &Freeze, c: &Placement, follow: bool) -> Option<Placement> {
    let part = c.clip.frozen.filter(|x| x.asset == f.asset)?;
    let a = p.assets.get(&f.asset)?;
    let (from, to) = (part.at, part.at + c.len);
    let first = f.frame(a.rate, from);
    let mut clip =
        sound(c.clip.name.clone(), c.clip.color, c.clip.active, ClipContent::Audio { asset: f.asset, offset: first });
    clip.rendered = Some((f.frame(a.rate, part.from), if part.ends { f.frame(a.rate, part.to) } else { i64::MAX }));
    // Those of the mixer are still played.
    let mut mixer = c.clone();
    let own = Arc::make_mut(&mut mixer.clip);
    own.active = true;
    own.envelopes.all.retain(|k, _| plays(*k));
    if !own.envelopes.all.is_empty() {
        clip.envelopes = clip_envelope::joined(&[mixer], TickRange { start: c.start, len: c.len });
    }
    let now = |t: Ticks| p.tempo.sample_at(t, a.rate);
    let same = now(c.end()) - now(c.start) == f.frame(a.rate, to) - first;
    // Played through changes of tempo, it is exact as it is.
    if !same || follow && f.steady(a.rate, from, to) {
        let map = f.map(a.rate, a.frames, from, to)?;
        clip.warp = Some(Warp::new(map, MODE, from - f.start));
    }
    Some(Placement { id: c.id, start: c.start, len: c.len, clip: Arc::new(clip) })
}

/// What stays of a track once its devices are in a file: its mixer.
fn without_devices(t: &Track) -> Track {
    let mixer = |id: &ParamId| matches!(id, ParamId::Volume | ParamId::Pan | ParamId::Send(_));
    let mut new = Track::new(t.id, TrackKind::Audio, t.name.clone(), t.color);
    new.name_is_auto = t.name_is_auto;
    new.active = t.active;
    new.parent = t.parent;
    new.mixer = t.mixer.clone();
    new.mixer.arm = false;
    new.routing.output = t.routing.output;
    new.routing.monitor = Monitor::Off;
    new.automation = t.automation.iter().filter(|(k, _)| mixer(k)).map(|(k, e)| (*k, e.clone())).collect();
    new.suspended = t.suspended.iter().filter(|k| mixer(k)).copied().collect();
    new
}

/// The project as it sounds: each frozen track plays its file. `None` when none is.
pub fn playing(p: &Project) -> Option<Project> {
    if p.tracks.iter().all(|t| t.frozen.is_none()) {
        return None;
    }
    let mut out = p.clone();
    for t in &mut out.tracks {
        let Some(f) = &t.frozen else { continue };
        let mut new = without_devices(t);
        new.clips = t.clips.iter().filter_map(|c| heard(p, f, c, false)).collect();
        *t = Arc::new(new);
    }
    Some(out)
}

/// Envelopes of its clips that a frozen track still plays: those of the mixer.
pub fn plays(id: ClipParam) -> bool {
    matches!(id, ClipParam::Track(ParamId::Volume | ParamId::Pan | ParamId::Send(_)))
}

/// Turns a frozen track into an audio track that plays the same. Its clips keep their tails.
pub fn flatten(p: &mut Project, track: TrackId) {
    let Some(t) = p.track(track).cloned() else { return };
    let Some(f) = &t.frozen else { return };
    let mut new = without_devices(&t);
    let mut last: Option<(Ticks, bool)> = None;
    for c in &t.clips {
        let Some(part) = c.clip.frozen else { continue };
        let next = Some((part.at + c.len, c.clip.active));
        // A tail that is still behind its clip becomes a part of it.
        if part.tail
            && last == Some((part.at, c.clip.active))
            && let Some(before) = new.clips.last_mut().filter(|b| b.end() == c.start)
        {
            before.len = before.len + c.len;
            let end = heard(p, f, c, true).and_then(|t| t.clip.rendered);
            let own = Arc::make_mut(&mut before.clip);
            own.rendered = own.rendered.zip(end).map(|(b, t)| (b.0, t.1));
        } else {
            new.clips.extend(heard(p, f, c, true));
        }
        last = next;
    }
    if let Some(t) = track_mut(p, track) {
        *t = new;
    }
    clean_references(p);
    crate::edit::follow_devices(p);
}

/// A clip that goes on a lane, as it must be there. `None`: it cannot go there.
pub(crate) fn settle(p: &Project, lane: TrackId, c: Placement) -> Option<Placement> {
    let (t, _) = p.lane(lane)?;
    match (c.clip.frozen, &t.frozen) {
        (None, None) => t.kind.holds(&c.clip).then_some(c),
        // A take lane of a frozen track is not heard.
        (Some(x), Some(f)) if x.asset == f.asset && lane == t.id => Some(c),
        (_, Some(_)) => None,
        (Some(x), None) => {
            if t.kind.holds(&c.clip) && !x.tail {
                return thawed(c);
            }
            let from = p.tracks.iter().filter_map(|t| t.frozen.as_deref()).find(|f| f.asset == x.asset);
            let flat = heard(p, from?, &c, true)?;
            t.kind.holds(&flat.clip).then_some(flat)
        }
    }
}

/// Whether a lane takes this clip.
pub fn takes(p: &Project, lane: TrackId, c: &Placement) -> bool {
    settle(p, lane, c.clone()).is_some()
}

/// Makes an audio track of a MIDI track that has nothing yet. `false`: it has something.
pub fn become_audio(p: &mut Project, track: TrackId) -> bool {
    let Some(t) = track_mut(p, track) else { return false };
    let empty = t.kind == TrackKind::Midi && t.chain.is_empty() && t.all_lanes().all(|l| l.1.is_empty());
    if empty {
        *t = without_devices(t);
        clean_references(p);
    }
    empty
}

/// A new audio track that plays `clips` of a file rendered from `source`, below it, with the
/// same mixer. `mixed`: the file was taken after its fader; only its sends are left to do.
pub fn add_bounced(
    p: &mut Project,
    source: TrackId,
    name: String,
    clips: Vec<Placement>,
    mixed: bool,
) -> Option<TrackId> {
    let i = p.track_index(source)?;
    let at = p.subtree_end(i);
    let id = TrackId(p.alloc_id());
    let mut new = without_devices(&p.tracks[i]);
    (new.id, new.name, new.name_is_auto) = (id, name, false);
    new.mixer.solo = false;
    if mixed {
        new.mixer = Mixer { sends: new.mixer.sends, ..Default::default() };
        new.automation.retain(|id, _| matches!(id, ParamId::Send(_)));
        new.suspended.retain(|id| matches!(id, ParamId::Send(_)));
    }
    p.tracks.insert(at, Arc::new(new));
    for mut c in clips {
        c.id = PlacementId(0);
        crate::edit::place(p, id, c);
    }
    Some(id)
}

/// Replaces a group and all it has by one audio track that plays `clip`, with its mixer.
pub fn replace_group(p: &mut Project, group: TrackId, name: String, clip: Placement) -> Option<TrackId> {
    let id = add_bounced(p, group, name, vec![clip], false)?;
    crate::edit::delete_tracks(p, &[group]);
    Some(id)
}

/// A clip of a file that was rendered: `[start, to[` of the song.
pub fn rendered(p: &Project, f: &Freeze, (start, to): (Ticks, Ticks), name: String, color: u8) -> Option<Placement> {
    let part = Frozen { asset: f.asset, at: start, from: start, to, tail: false, ends: true };
    let clip = Clip { frozen: Some(part), ..sound(name, color, true, ClipContent::Midi(Midi::new(to - start))) };
    let c = Placement { id: PlacementId(0), start, len: to - start, clip: Arc::new(clip) };
    heard(p, f, &c, true)
}

/// Whether other tracks take something from inside a track, or play its devices: that would be
/// lost once they rest. So would the notes it sends elsewhere.
pub fn tied(p: &Project, track: TrackId) -> bool {
    let Some(t) = p.track(track) else { return false };
    let inside = |id: TrackId, tap: Tap| id == track && matches!(tap, Tap::PreFx | Tap::Aux { .. });
    let sends_notes = t.kind == TrackKind::Midi && t.instrument().is_none() && t.midi.output != MidiTarget::None;
    sends_notes
        || p.all_tracks().filter(|o| o.id != track).any(|o| {
            let plays = match o.midi.output {
                MidiTarget::Track(id) | MidiTarget::Device { track: id, .. } => id == track,
                _ => false,
            };
            plays
                || o.midi.input == MidiSource::Track(track)
                || matches!(o.routing.input, Input::Track { track: id, tap } if inside(id, tap))
                || o.devices().iter().any(|d| d.sidechain.is_some_and(|s| inside(s.track, s.tap)))
        })
}
