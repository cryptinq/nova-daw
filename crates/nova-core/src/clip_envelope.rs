//! Envelopes of clips (`docs/spec/06-automation.md`, last part): they modulate the controls of
//! the track, on top of their value or of their automation, or send MIDI controllers.
//!
//! Values are normalized as in [`crate::automation`]. Times are those of the clip's content,
//! and may be before its zero.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::arrangement::Placement;
use crate::automation::{Envelope, ParamId, Point};
use crate::midi::{BEND_CENTER, Message};
use crate::notes::Window;
use crate::project::TickRange;
use crate::time::{PPQ, Ticks};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ClipParam {
    /// Of an audio clip, before the devices.
    Gain,
    /// Added to the transposition of an audio clip: 0 to 1 is −48 to +48 semitones.
    Transpose,
    /// Warped clips in Beats mode: 0 to 1 moves what is played by −8 to +8 sixteenths.
    SampleOffset,
    /// MIDI clips: a controller, up to [`MAX_CONTROLLER`].
    Control(u8),
    Bend,
    Pressure,
    /// Modulates a control of the track the clip is on.
    Track(ParamId),
}

/// Those above are commands to the instrument, not controllers.
pub const MAX_CONTROLLER: u8 = 119;
const BEND_MAX: f64 = 16_383.0;

/// Reach of [`ClipParam::SampleOffset`], in sixteenths.
pub const MAX_SAMPLE_OFFSET: f64 = 8.0;

/// How a modulation acts on the control it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// A share of the level that is set, never above.
    Share,
    /// Moves a pan, as far as its knob leaves room on both sides.
    Pan,
    /// Added to the value, down to its bottom and up to its top.
    Offset,
}

impl ParamId {
    /// `None`: clips do not modulate it.
    pub fn modulation(self) -> Option<Effect> {
        match self {
            ParamId::Volume | ParamId::Send(_) => Some(Effect::Share),
            ParamId::Pan | ParamId::PanLeft | ParamId::PanRight => Some(Effect::Pan),
            ParamId::Device(..) => Some(Effect::Offset),
            ParamId::TrackOn | ParamId::DeviceOn(_) | ParamId::Tempo => None,
        }
    }
}

impl Effect {
    /// The value heard for a control at `base` under a modulation of `m`. Levels are not on a
    /// scale that shares apply to: the caller multiplies the gain.
    pub fn apply(self, base: f64, m: f64) -> f64 {
        let by = m * 2.0 - 1.0;
        match self {
            Effect::Share => base,
            Effect::Pan => base + by * base.min(1.0 - base),
            Effect::Offset => (base + by).clamp(0.0, 1.0),
        }
    }
}

impl ClipParam {
    /// The value that changes nothing, or that a controller rests at.
    pub fn neutral(self) -> f64 {
        let seven = |v: u8| f64::from(v) / 127.0;
        match self {
            ClipParam::Gain => 1.0,
            ClipParam::Transpose | ClipParam::SampleOffset => 0.5,
            ClipParam::Control(7) => seven(100),
            ClipParam::Control(8 | 10) => seven(64),
            ClipParam::Control(11) => 1.0,
            ClipParam::Control(_) | ClipParam::Pressure => 0.0,
            ClipParam::Bend => f64::from(BEND_CENTER) / BEND_MAX,
            ClipParam::Track(id) => match id.modulation() {
                Some(Effect::Share) => 1.0,
                _ => 0.5,
            },
        }
    }

    /// MIDI message for a value. `None` for what is not sent as MIDI.
    pub fn message(self, v: f64) -> Option<Message> {
        let seven = (v * 127.0).round() as u8;
        match self {
            ClipParam::Control(controller) => Some(Message::Control { controller, value: seven }),
            ClipParam::Bend => Some(Message::Bend((v * BEND_MAX).round() as u16)),
            ClipParam::Pressure => Some(Message::Pressure(seven)),
            _ => None,
        }
    }

    /// The envelope a message belongs to, and its value there.
    pub fn of_message(m: Message) -> Option<(ClipParam, f64)> {
        match m {
            Message::Control { controller, value } if controller <= MAX_CONTROLLER => {
                Some((ClipParam::Control(controller), f64::from(value) / 127.0))
            }
            Message::Bend(v) => Some((ClipParam::Bend, f64::from(v) / BEND_MAX)),
            Message::Pressure(v) => Some((ClipParam::Pressure, f64::from(v) / 127.0)),
            _ => None,
        }
    }

    pub fn is_midi(self) -> bool {
        matches!(self, ClipParam::Control(_) | ClipParam::Bend | ClipParam::Pressure)
    }

    /// What "MIDI Envelope Auto-Reset" puts back at rest: the controllers of the MIDI
    /// recommendation RP-015. Volume, pan and the choice of sounds stay.
    pub fn resets(self) -> bool {
        matches!(self, ClipParam::Bend | ClipParam::Pressure | ClipParam::Control(1 | 11 | 64..=67))
    }

    /// The control of the track it modulates.
    pub fn target(self) -> Option<ParamId> {
        if let ClipParam::Track(id) = self { Some(id) } else { None }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ClipEnvelope {
    pub envelope: Envelope,
    /// Its own region and loop, when it is unlinked from the clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Window>,
}

/// The envelopes of one clip.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ClipEnvelopes {
    /// Audio clips: time of their content where the clip starts.
    #[serde(default)]
    pub start: Ticks,
    #[serde(default, with = "pairs", skip_serializing_if = "BTreeMap::is_empty")]
    pub all: BTreeMap<ClipParam, ClipEnvelope>,
}

/// Maps cannot have such keys in the file.
mod pairs {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(m: &BTreeMap<ClipParam, ClipEnvelope>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(m)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<ClipParam, ClipEnvelope>, D::Error> {
        Ok(Vec::deserialize(d)?.into_iter().collect())
    }
}

impl ClipEnvelopes {
    pub fn is_default(&self) -> bool {
        self.start == Ticks::ZERO && self.all.is_empty()
    }

    pub fn get(&self, id: ClipParam) -> Option<&ClipEnvelope> {
        self.all.get(&id)
    }

    /// Gives a parameter an envelope, or takes it away when it has no points.
    pub fn set(&mut self, id: ClipParam, e: Envelope) {
        if e.is_empty() {
            self.all.remove(&id);
        } else {
            self.all.entry(id).or_default().envelope = e;
        }
    }

    /// The clip now starts `by` later in its content, around its loop, after `time`.
    pub fn advance(&mut self, by: Ticks, time: Ticks) {
        self.start = self.start + by;
        for w in self.all.values_mut().filter_map(|e| e.window.as_mut()) {
            *w = w.moved(time);
        }
    }

    /// Everything `k` times as long.
    pub fn stretch(&mut self, k: f64) {
        let f = |t: Ticks| Ticks((t.0 as f64 * k).round() as i64);
        self.start = f(self.start);
        for e in self.all.values_mut() {
            let points = e.envelope.points.iter().map(|p| Point { at: f(p.at), ..*p });
            e.envelope = Envelope::new(points.collect(), e.envelope.stepped);
            if let Some(w) = &mut e.window {
                let brace = TickRange { start: f(w.brace.start), len: f(w.brace.len).max(Ticks(1)) };
                *w = Window { start: f(w.start), brace, looped: w.looped };
            }
        }
    }
}

/// The region an envelope of a clip plays when it is linked.
pub fn clip_window(c: &Placement) -> Window {
    match c.clip.midi() {
        Some(m) => m.window,
        None => {
            let start = c.clip.envelopes.start;
            if let Some(w) = c.clip.warp.as_ref().filter(|w| w.looped) {
                let brace = TickRange { start: w.brace.start + (start - w.start), len: w.brace.len };
                return Window { start, brace, looped: true };
            }
            Window { start, brace: TickRange { start, len: c.len }, looped: false }
        }
    }
}

/// What an envelope of a clip plays, loops written out, from the start of the clip to its end.
pub fn written(c: &Placement, e: &ClipEnvelope) -> Vec<Point> {
    let w = e.window.unwrap_or_else(|| clip_window(c));
    let mut out = Vec::new();
    for piece in w.pieces(c.len) {
        let part = e.envelope.slice(TickRange { start: piece.from, len: piece.len });
        out.extend(part.into_iter().map(|p| Point { at: p.at + piece.at, ..p }));
    }
    out
}

/// One parameter of the clips of a track, in song time.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub param: ClipParam,
    /// Neutral outside of the clips that have this envelope.
    pub envelope: Envelope,
    /// Those clips.
    pub ranges: Vec<TickRange>,
}

/// Every envelope that the clips of a track play.
pub fn on_track(clips: &[Placement]) -> Vec<Written> {
    let mut out: BTreeMap<ClipParam, (Vec<Point>, Vec<TickRange>)> = BTreeMap::new();
    for c in clips.iter().filter(|c| c.clip.active) {
        for (id, e) in c.clip.envelopes.all.iter().filter(|(_, e)| !e.envelope.is_empty()) {
            let (points, ranges) = out.entry(*id).or_default();
            points.push(Point::new(c.start, id.neutral()));
            points.extend(written(c, e).into_iter().map(|p| Point { at: p.at + c.start, ..p }));
            points.push(Point::new(c.end(), id.neutral()));
            ranges.push(TickRange { start: c.start, len: c.len });
        }
    }
    let one = |(param, (points, ranges))| Written { param, envelope: Envelope::new(points, false), ranges };
    out.into_iter().map(one).collect()
}

/// The envelopes of clips joined into one that covers `range`, from what they played there.
pub fn joined(clips: &[Placement], range: TickRange) -> ClipEnvelopes {
    let mut all = ClipEnvelopes::default();
    for w in on_track(clips) {
        if w.ranges.iter().any(|r| r.intersect(range).is_some()) {
            all.set(w.param, Envelope::new(w.envelope.slice(range), false));
        }
    }
    all
}

/// Messages of one controller as they were played or read, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Moves {
    pub param: ClipParam,
    /// Where it stood before the first one, when that is known.
    pub before: Option<f64>,
    pub points: Vec<(Ticks, f64)>,
}

/// A controller that stays longer than this stood still; otherwise it was on its way.
const STILL: Ticks = Ticks(PPQ / 8);
/// A move as large as this in one message is a step.
const JUMP: f64 = 0.1;
/// Half a step of a controller.
const HALF_STEP: f64 = 0.5 / 127.0;

impl Moves {
    /// Adds a message to those of its controller.
    pub fn add(all: &mut Vec<Moves>, at: Ticks, m: Message) {
        let Some((param, v)) = ClipParam::of_message(m) else { return };
        match all.iter_mut().find(|x| x.param == param) {
            Some(x) => x.points.push((at, v)),
            None => all.push(Moves { param, before: None, points: vec![(at, v)] }),
        }
    }

    /// Pedals are switches: they do not pass by the values in between.
    fn is_switch(&self) -> bool {
        matches!(self.param, ClipParam::Control(64..=69))
    }

    /// From `start` on.
    pub fn envelope(&self, start: Ticks) -> Envelope {
        let mut last = Point::new(start, self.before.unwrap_or(self.param.neutral()));
        let mut out = vec![last];
        for &(at, v) in &self.points {
            let at = at.max(start);
            let jumps = (v - last.value).abs() > JUMP || at - last.at > STILL;
            if out.len() == 1 || jumps || self.is_switch() {
                out.push(Point::new(at, last.value));
            }
            last = Point::new(at, v);
            out.push(last);
        }
        let mut e = Envelope::new(out, false);
        if self.param != ClipParam::Bend {
            e.simplify(TickRange::new(start, last.at), HALF_STEP);
        } else {
            e.simplify(TickRange::new(start, last.at), HALF_STEP / 8.0);
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::TrackKind;
    use crate::edit::{self, Edge};
    use crate::project::Project;

    fn q(x: f64) -> Ticks {
        Ticks::from_quarters(x)
    }

    fn ramp(from: f64, to: f64) -> Envelope {
        Envelope::new(vec![Point::new(q(from), 0.0), Point::new(q(to), 1.0)], false)
    }

    /// A one-bar loop repeated over two bars, with a ramp on the modulation wheel.
    fn midi() -> (Project, crate::arrangement::PlacementId) {
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let id = edit::add_midi_clip(&mut p, t, TickRange { start: q(4.0), len: q(4.0) }).unwrap();
        edit::update_clips(&mut p, &[id], |c, _| c.envelopes.set(ClipParam::Control(1), ramp(0.0, 4.0)));
        edit::resize(&mut p, id, Edge::End, q(12.0), Ticks(1));
        (p, id)
    }

    fn at(p: &Project, id: ClipParam, x: f64) -> f64 {
        let all = on_track(&p.tracks[0].clips);
        let w = all.iter().find(|w| w.param == id).unwrap();
        (w.envelope.value_at(q(x)) * 1e6).round() / 1e6
    }

    const WHEEL: ClipParam = ClipParam::Control(1);

    #[test]
    fn an_envelope_loops_with_its_clip_or_on_its_own() {
        let (mut p, id) = midi();
        assert_eq!([3.0, 5.0, 7.0, 9.0, 12.5].map(|x| at(&p, WHEEL, x)), [0.0, 0.25, 0.75, 0.25, 0.0]);
        // Unlinked, with a loop of half a bar.
        edit::update_clips(&mut p, &[id], |c, _| {
            c.envelopes.all.get_mut(&WHEEL).unwrap().window = Some(Window::looping(q(2.0)));
        });
        assert_eq!([5.0, 6.0, 7.0, 11.0].map(|x| at(&p, WHEEL, x)), [0.25, 0.0, 0.25, 0.25]);
    }

    #[test]
    fn cutting_and_stretching_a_clip_keep_its_envelopes_in_place() {
        let (mut p, id) = midi();
        let t = p.tracks[0].id;
        let before: Vec<f64> = (0..32).map(|i| at(&p, WHEEL, 4.1 + f64::from(i) / 4.0)).collect();
        edit::split(&mut p, &[t], q(6.5));
        assert_eq!(p.tracks[0].clips.len(), 2);
        let after: Vec<f64> = (0..32).map(|i| at(&p, WHEEL, 4.1 + f64::from(i) / 4.0)).collect();
        assert_eq!(before, after);
        let all = joined(&p.tracks[0].clips, TickRange { start: q(4.0), len: q(8.0) });
        let one = |x: f64| (all.get(WHEEL).unwrap().envelope.value_at(q(x)) * 1e6).round() / 1e6;
        assert_eq!([1.0, 3.0, 5.0].map(one), [0.25, 0.75, 0.25]);
        edit::resize(&mut p, id, Edge::End, q(6.0), Ticks(1));
        edit::stretch(&mut p, id, Edge::End, q(8.0), Ticks(1));
        assert_eq!(at(&p, WHEEL, 6.0), 0.25);
    }

    #[test]
    fn effects_follow_the_manual() {
        // Never above the level that is set; a pan hard on one side does not move.
        assert_eq!(Effect::Share.apply(0.7, 0.2), 0.7);
        assert_eq!([0.0, 0.5, 1.0].map(|m| Effect::Pan.apply(0.5, m)), [0.0, 0.5, 1.0]);
        assert_eq!([0.0, 0.5, 1.0].map(|m| Effect::Pan.apply(0.0, m)), [0.0, 0.0, 0.0]);
        assert_eq!([0.25, 0.5, 1.0].map(|m| Effect::Offset.apply(0.75, m)), [0.25, 0.75, 1.0]);
        for m in [Message::Bend(0), Message::Bend(BEND_CENTER), Message::Control { controller: 74, value: 3 }] {
            let (id, v) = ClipParam::of_message(m).unwrap();
            assert_eq!(id.message(v), Some(m));
        }
        assert_eq!(ClipParam::Bend.message(ClipParam::Bend.neutral()), Some(Message::Bend(BEND_CENTER)));
        assert_eq!(ClipParam::of_message(Message::Control { controller: 123, value: 0 }), None);
    }

    #[test]
    fn played_controllers_become_few_points() {
        // A wheel pushed over a bar in small steps, held for a bar, then let go at once.
        let mut all = Vec::new();
        let wheel = |value| Message::Control { controller: 1, value };
        (0..=127).for_each(|i| Moves::add(&mut all, q(1.0 + f64::from(i) / 32.0), wheel(i)));
        Moves::add(&mut all, q(9.0), wheel(0));
        for (at, value) in [(1.0, 127), (1.05, 0)] {
            Moves::add(&mut all, q(at), Message::Control { controller: 64, value });
        }
        let e = all[0].envelope(q(0.0));
        assert!(e.points.len() < 8, "{:?}", e.points);
        for (at, want) in [(0.5, 0.0), (3.0, 64.0), (8.9, 127.0), (9.0, 0.0)] {
            assert!((e.value_at(q(at)) * 127.0 - want).abs() <= 1.0, "{at}");
        }
        let pedal = all[1].envelope(q(0.0));
        assert_eq!([0.9, 1.0, 1.04, 1.05].map(|x| pedal.value_at(q(x))), [0.0, 1.0, 1.0, 0.0]);
    }
}
