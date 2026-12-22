//! Controls moved from outside: by a MIDI controller or by a key of the computer
//! (`docs/spec/12-raccourcis.md`). Only what a message means is here; who sends it and what is
//! done with it are elsewhere.

use serde::{Deserialize, Serialize};

use crate::arrangement::TrackId;
use crate::automation::ParamId;
use crate::midi::Message;

/// How a controller says its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum How {
    #[default]
    Absolute,
    /// 14 bits: this controller, then the one 32 above it.
    Absolute14,
    /// 1 to 63 go up, 65 to 127 go down.
    SignedBit,
    /// The opposite.
    SignedBit2,
    /// 65 and more go up, 63 and less go down.
    BinOffset,
    /// 1 to 63 go up, 127 to 65 go down.
    TwosComplement,
}

impl How {
    pub const ALL: [How; 6] =
        [How::Absolute, How::Absolute14, How::SignedBit, How::SignedBit2, How::BinOffset, How::TwosComplement];

    /// Steps of a relative controller.
    fn steps(self, v: u8) -> i32 {
        let v = i32::from(v & 0x7F);
        let signed = if v >= 64 { 64 - v } else { v };
        match self {
            How::Absolute | How::Absolute14 => 0,
            How::SignedBit => signed,
            How::SignedBit2 => -signed,
            How::BinOffset => v - 64,
            How::TwosComplement => {
                if v >= 64 {
                    v - 128
                } else {
                    v
                }
            }
        }
    }

    /// What an encoder turned slowly to the left sends again and again. A controller with
    /// absolute values never sends the same one twice in a row.
    pub fn guess(v: u8) -> Option<How> {
        match v {
            127 => Some(How::TwosComplement),
            65 => Some(How::SignedBit),
            63 => Some(How::BinOffset),
            1 => Some(How::SignedBit2),
            _ => None,
        }
    }
}

/// What is touched.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum By {
    /// A key of the computer, by its name.
    Key(String),
    /// Notes from the first to the last.
    Notes(u8, u8, u8),
    Control(u8, u8),
    Bend(u8),
}

impl By {
    /// What a message comes from. The end of a note is that of the same note.
    pub fn of(channel: u8, m: Message) -> Option<By> {
        Some(match m {
            Message::On { key, .. } | Message::Off { key, .. } => By::Notes(channel, key, key),
            Message::Control { controller, .. } if controller < 120 => By::Control(channel, controller),
            Message::Bend(_) => By::Bend(channel),
            _ => return None,
        })
    }

    /// The message comes from it.
    pub fn takes(&self, how: How, channel: u8, m: Message) -> bool {
        match (self, m) {
            (
                By::Notes(c, lo, hi),
                Message::On { key, .. } | Message::Off { key, .. } | Message::KeyPressure { key, .. },
            ) => *c == channel && (*lo..=*hi).contains(&key),
            (By::Control(c, n), Message::Control { controller, .. }) => {
                *c == channel && (*n == controller || how == How::Absolute14 && *n + 32 == controller)
            }
            (By::Bend(c), Message::Bend(_)) => *c == channel,
            _ => false,
        }
    }
}

/// Buttons of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Button {
    Play,
    Stop,
    Record,
    Overdub,
    AutomationArm,
    ReEnable,
    Capture,
    Metronome,
    Tap,
    Loop,
    PunchIn,
    PunchOut,
    PreviousLocator,
    SetLocator,
    NextLocator,
    Follow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum To {
    Param(TrackId, ParamId),
    Solo(TrackId),
    Arm(TrackId),
    Button(Button),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    pub by: By,
    #[serde(default)]
    pub how: How,
    pub to: To,
    /// Part of the parameter that is reached; `min` may be the highest. For a switch: where the
    /// controller turns it on.
    pub min: f64,
    pub max: f64,
}

impl Mapping {
    pub fn new(by: By, to: To, switch: bool) -> Mapping {
        Mapping { by, how: How::Absolute, to, min: if switch { 64.0 / 127.0 } else { 0.0 }, max: 1.0 }
    }

    fn at(&self, x: f64) -> f64 {
        self.min + (self.max - self.min) * x
    }

    /// Where `v` is between the ends, from 0 to 1.
    fn place(&self, v: f64) -> f64 {
        let width = self.max - self.min;
        if width == 0.0 { 0.0 } else { ((v - self.min) / width).clamp(0.0, 1.0) }
    }
}

/// What was done to the control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Signal {
    /// Pressed: the place of the note among those mapped, from 0 to 1, when there are several.
    Press(Option<f64>),
    Release,
    /// Put at a place, from 0 to 1.
    Value(f64),
    Steps(i32),
}

/// First half of 14-bit values, one per mapping.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hand {
    high: Option<u8>,
    /// Where the control was last.
    last: Option<f64>,
    /// What it did last.
    given: Option<f64>,
}

impl Hand {
    /// Reads a message that `m` takes.
    pub fn read(&mut self, m: &Mapping, message: Message) -> Option<Signal> {
        Some(match message {
            Message::On { key, .. } => match m.by {
                By::Notes(_, lo, hi) if hi > lo => {
                    Signal::Press(Some(f64::from(key.saturating_sub(lo)) / f64::from(hi - lo)))
                }
                _ => Signal::Press(None),
            },
            Message::Off { .. } => Signal::Release,
            Message::Bend(v) => Signal::Value(f64::from(v) / 16_383.0),
            Message::Control { controller, value } => match m.how {
                How::Absolute => Signal::Value(f64::from(value) / 127.0),
                How::Absolute14 => match m.by {
                    By::Control(_, n) if n == controller => {
                        self.high = Some(value);
                        return None;
                    }
                    _ => Signal::Value((f64::from(self.high?) * 128.0 + f64::from(value)) / 16_383.0),
                },
                how => Signal::Steps(how.steps(value)),
            },
            _ => return None,
        })
    }
}

/// What happens when a controller is not where its parameter is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Takeover {
    /// The parameter jumps there.
    #[default]
    None,
    /// Nothing, until they meet.
    PickUp,
    /// The parameter goes towards it, and they meet at the end.
    Scaling,
}

impl Takeover {
    pub const ALL: [Takeover; 3] = [Takeover::None, Takeover::PickUp, Takeover::Scaling];
}

/// Values a parameter can take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Continuous,
    /// Choices besides the first.
    Choice(u32),
    /// Activators of tracks and devices.
    Activator,
    /// Other switches.
    Switch,
    /// Does something each time.
    Trigger,
}

/// Smallest move of a relative controller.
const STEP: f64 = 1.0 / 127.0;
const NEAR: f64 = 0.5 / 127.0;

/// The value of a parameter after a signal, or `None` if it stays. `now`: where it is. A trigger
/// gives 1.
pub fn apply(m: &Mapping, hand: &mut Hand, s: Signal, now: f64, kind: Kind, takeover: Takeover) -> Option<f64> {
    let on = now >= 0.5;
    let last = hand.last;
    if let Signal::Value(v) = s {
        hand.last = Some(v);
    }
    let v = match (kind, s) {
        (_, Signal::Release) => return None,
        (Kind::Trigger, Signal::Press(_)) => 1.0,
        // Again only after it came back.
        (Kind::Trigger, Signal::Value(v)) => {
            return (v >= 64.0 / 127.0 && last.is_none_or(|l| l < 64.0 / 127.0)).then_some(1.0);
        }
        (Kind::Trigger, Signal::Steps(n)) => return (n > 0).then_some(1.0),
        (Kind::Activator | Kind::Switch, Signal::Press(_)) => f64::from(u8::from(!on)),
        (Kind::Activator | Kind::Switch, Signal::Steps(n)) => f64::from(u8::from(n > 0)),
        (Kind::Switch, Signal::Value(v)) => f64::from(u8::from(v >= 64.0 / 127.0)),
        (Kind::Activator, Signal::Value(v)) => {
            let inside = (m.min.min(m.max)..=m.min.max(m.max)).contains(&v);
            f64::from(u8::from(inside != (m.min > m.max)))
        }
        (Kind::Choice(n), s) => {
            let n = n.max(1);
            // Choices between the ends of the mapping.
            let choice = |v: f64| (v * f64::from(n)).round() as i64;
            let (a, b) = (choice(m.min), choice(m.max));
            let (lo, hi) = (a.min(b), a.max(b));
            let at = choice(now);
            let to = match s {
                Signal::Press(None) => {
                    if at >= hi || at < lo {
                        lo
                    } else {
                        at + 1
                    }
                }
                Signal::Press(Some(x)) | Signal::Value(x) => a + ((b - a) as f64 * x).round() as i64,
                Signal::Steps(k) => (at + i64::from(k.signum()) * if a <= b { 1 } else { -1 }).clamp(lo, hi),
                Signal::Release => return None,
            };
            to as f64 / f64::from(n)
        }
        // One note goes from one end to the other.
        (Kind::Continuous, Signal::Press(None)) => {
            if (now - m.max).abs() < (now - m.min).abs() {
                m.min
            } else {
                m.max
            }
        }
        (Kind::Continuous, Signal::Press(Some(x))) => m.at(x),
        (Kind::Continuous, Signal::Steps(k)) => m.at((m.place(now) + f64::from(k) * STEP).clamp(0.0, 1.0)),
        (Kind::Continuous, Signal::Value(v)) => {
            let here = m.place(now);
            let ours = hand.given.is_some_and(|g| (g - now).abs() < 1e-6);
            let met = ours || (here - v).abs() <= NEAR || last.is_some_and(|l| (l - here) * (v - here) <= 0.0);
            match takeover {
                Takeover::None => m.at(v),
                _ if met => m.at(v),
                Takeover::PickUp => return None,
                Takeover::Scaling => {
                    let l = last?;
                    // What is left to go for the hand, and for the parameter.
                    let (left, room) = if v > l { (1.0 - l, 1.0 - here) } else { (l, here) };
                    if left <= 0.0 {
                        return None;
                    }
                    let to = m.at(here + (v - l) * room / left);
                    return (to != now).then_some(to);
                }
            }
        }
    };
    hand.given = Some(v);
    (v != now || kind == Kind::Trigger).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TO: To = To::Param(TrackId(1), ParamId::Volume);

    fn cc(how: How) -> Mapping {
        Mapping { how, ..Mapping::new(By::Control(0, 7), TO, false) }
    }

    fn run(m: &Mapping, hand: &mut Hand, message: Message, now: f64, kind: Kind, t: Takeover) -> Option<f64> {
        assert!(m.by.takes(m.how, 0, message));
        let s = hand.read(m, message)?;
        apply(m, hand, s, now, kind, t)
    }

    fn value(v: u8) -> Message {
        Message::Control { controller: 7, value: v }
    }

    #[test]
    fn every_way_to_turn() {
        for (how, up, down) in
            [(How::SignedBit, 2, 66), (How::SignedBit2, 66, 2), (How::BinOffset, 66, 62), (How::TwosComplement, 2, 126)]
        {
            assert_eq!((how.steps(up), how.steps(down)), (2, -2), "{how:?}");
            let one = if how == How::TwosComplement {
                127
            } else if how == How::SignedBit {
                65
            } else if how == How::BinOffset {
                63
            } else {
                1
            };
            assert_eq!((how.steps(one), How::guess(one)), (-1, Some(how)));
            let v = run(&cc(how), &mut Hand::default(), value(up), 0.5, Kind::Continuous, Takeover::None).unwrap();
            assert!((v - 0.5 - 2.0 / 127.0).abs() < 1e-9);
        }
        // 14 bits come in two messages.
        let (m, mut hand) = (cc(How::Absolute14), Hand::default());
        assert_eq!(run(&m, &mut hand, value(64), 0.0, Kind::Continuous, Takeover::None), None);
        let low = Message::Control { controller: 39, value: 1 };
        let v = run(&m, &mut hand, low, 0.0, Kind::Continuous, Takeover::None).unwrap();
        assert_eq!(v, 8_193.0 / 16_383.0);
    }

    #[test]
    fn notes_switch_choose_and_jump() {
        let on = |key| Message::On { key, velocity: 100 };
        let one = Mapping { min: 0.2, max: 0.8, ..Mapping::new(By::Notes(0, 36, 36), TO, false) };
        let mut h = Hand::default();
        let mut press = |m: &Mapping, key, now, kind| run(m, &mut h, on(key), now, kind, Takeover::None);
        assert_eq!(press(&one, 36, 0.3, Kind::Continuous), Some(0.8));
        assert_eq!(press(&one, 36, 0.8, Kind::Continuous), Some(0.2));
        assert_eq!(press(&one, 36, 1.0, Kind::Activator), Some(0.0));
        let all = Mapping::new(By::Notes(0, 36, 40), TO, false);
        assert_eq!(press(&all, 37, 0.0, Kind::Continuous), Some(0.25));
        let one = Mapping::new(By::Notes(0, 36, 36), TO, false);
        assert_eq!(press(&one, 36, 0.5, Kind::Choice(2)), Some(1.0));
        assert_eq!(press(&one, 36, 1.0, Kind::Choice(2)), Some(0.0), "round again");
    }

    #[test]
    fn a_switch_is_on_between_its_ends() {
        let mut m = Mapping::new(By::Control(0, 7), TO, true);
        let at = |m: &Mapping, v, now| run(m, &mut Hand::default(), value(v), now, Kind::Activator, Takeover::None);
        assert_eq!((at(&m, 64, 0.0), at(&m, 63, 1.0), at(&m, 100, 1.0)), (Some(1.0), Some(0.0), None));
        (m.min, m.max) = (0.6, 0.2);
        assert_eq!((at(&m, 50, 1.0), at(&m, 100, 0.0)), (Some(0.0), Some(1.0)));
        // A trigger fires once per push.
        let mut h = Hand::default();
        let fired: Vec<bool> = [10, 90, 127, 20, 80]
            .map(|v| run(&m, &mut h, value(v), 0.0, Kind::Trigger, Takeover::None).is_some())
            .to_vec();
        assert_eq!(fired, [false, true, false, false, true]);
    }

    #[test]
    fn controllers_take_over_without_a_jump() {
        let m = cc(How::Absolute);
        // Pick-Up: nothing until the hand passes the parameter, then as it goes.
        let (mut hand, mut now, mut moved) = (Hand::default(), 0.5, Vec::new());
        for v in [10, 30, 60, 70, 90, 20] {
            if let Some(x) = run(&m, &mut hand, value(v), now, Kind::Continuous, Takeover::PickUp) {
                now = x;
                moved.push(v);
            }
        }
        assert_eq!(moved, [70, 90, 20]);
        // Scaling: no jump, and both reach the end together.
        let (mut hand, mut now) = (Hand::default(), 0.5);
        for v in (20..=127).chain((0..127).rev()) {
            if let Some(x) = run(&m, &mut hand, value(v), now, Kind::Continuous, Takeover::Scaling) {
                assert!((x - now).abs() < 0.02, "{v}: {now} to {x}");
                now = x;
            }
            if v == 127 {
                assert_eq!(now, 1.0);
            }
        }
        assert_eq!(now, 0.0);
        // Moved with the mouse: it has to be met again.
        assert_eq!(run(&m, &mut hand, value(5), 0.9, Kind::Continuous, Takeover::PickUp), None);
    }
}
