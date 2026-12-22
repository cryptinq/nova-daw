//! The devices that come with Nova (`docs/spec/13-devices-natifs.md`): what they are, and the
//! parameters each has. Values are kept normalized, like those of plug-ins.
//!
//! The names here are keys as well as texts: the interface passes them through
//! `nova_ui::strings::native`, the one place to translate them.

use serde::{Deserialize, Serialize};

use crate::plugin::Settings;

/// Ids of the parameters: their places in the tables.
macro_rules! ids {
    ($($m:ident: $($id:ident)*;)*) => {$(
        pub mod $m {
            ids!(@ 0usize; $($id)*);
        }
    )*};
    (@ $n:expr; $id:ident $($rest:ident)*) => {
        pub const $id: usize = $n;
        ids!(@ $n + 1; $($rest)*);
    };
    (@ $n:expr;) => {
        pub const COUNT: usize = $n;
    };
}

mod effects;
pub mod instruments;
pub mod notes;

pub use instruments::{Sample, sampler, synth};

pub use effects::{DIVISIONS, QUARTERS, WAVES, compressor, delay, eq, filter, limiter, reverb, saturator, utility};

/// Where a device goes in a chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// Notes in, notes out.
    Midi,
    /// Notes in, sound out.
    Instrument,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Model {
    Utility,
    Eq,
    Compressor,
    Filter,
    Delay,
    Reverb,
    Saturator,
    Limiter,
    Arpeggiator,
    Chord,
    NoteLength,
    Pitch,
    Random,
    Scale,
    Velocity,
    Sampler,
    Synth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    None,
    /// Written "-inf" at the bottom of a range that ends in silence.
    Db,
    Hz,
    Ms,
    /// The value itself is in percent.
    Percent,
    Semitones,
    Cents,
    Degrees,
    /// A compression ratio.
    Ratio,
    Octaves,
    /// A balance: left, centre, right.
    Pan,
    /// A key: C3 is 60.
    Key,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    Linear {
        min: f64,
        max: f64,
    },
    /// Equal ratios for equal moves.
    Log {
        min: f64,
        max: f64,
    },
    /// Finer near the bottom: the place, to this power, gives the value.
    Power {
        min: f64,
        max: f64,
        power: f64,
    },
    /// A level from silence to `max` decibels.
    Level {
        max: f64,
    },
    /// From 1 to infinity: the place is one minus the inverse.
    Inverse,
    /// Whole numbers.
    Whole {
        min: f64,
        max: f64,
    },
    Choice(&'static [&'static str]),
    Switch,
}

/// Bottom of a [`Scale::Level`] above silence.
const FLOOR_DB: f64 = -70.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub name: &'static str,
    pub scale: Scale,
    pub unit: Unit,
    /// In the unit of the parameter.
    pub default: f64,
    /// It changes the latency of the device: automation cannot move it.
    pub fixed: bool,
}

impl Spec {
    const fn new(name: &'static str, scale: Scale, unit: Unit, default: f64) -> Spec {
        Spec { name, scale, unit, default, fixed: false }
    }

    const fn fixed(self) -> Spec {
        Spec { fixed: true, ..self }
    }

    /// Jumps from one value to the next.
    pub fn is_discrete(&self) -> bool {
        matches!(self.scale, Scale::Choice(_) | Scale::Switch)
    }

    /// Number of places, for what is not continuous.
    pub fn steps(&self) -> Option<usize> {
        match self.scale {
            Scale::Choice(all) => Some(all.len()),
            Scale::Switch => Some(2),
            Scale::Whole { min, max } => Some((max - min) as usize + 1),
            _ => None,
        }
    }

    /// The value at a place from 0 to 1.
    pub fn plain(&self, v: f64) -> f64 {
        let v = v.clamp(0.0, 1.0);
        match self.scale {
            Scale::Linear { min, max } => min + (max - min) * v,
            Scale::Log { min, max } => min * (max / min).powf(v),
            Scale::Power { min, max, power } => min + (max - min) * v.powf(power),
            Scale::Inverse if v > 0.999 => f64::INFINITY,
            Scale::Inverse => 1.0 / (1.0 - v),
            Scale::Level { .. } if v <= 0.0 => f64::NEG_INFINITY,
            // A third of the way is spent below -18 dB or so.
            Scale::Level { max } => FLOOR_DB + (max - FLOOR_DB) * v.powf(0.5),
            Scale::Whole { min, max } => (min + (max - min) * v).round(),
            Scale::Choice(all) => (v * (all.len() - 1) as f64).round(),
            Scale::Switch => (v >= 0.5).into(),
        }
    }

    /// The place of a value.
    pub fn place(&self, x: f64) -> f64 {
        let v = match self.scale {
            Scale::Linear { min, max } | Scale::Whole { min, max } => (x - min) / (max - min),
            Scale::Log { min, max } => (x.max(min) / min).ln() / (max / min).ln(),
            Scale::Power { min, max, power } => ((x - min) / (max - min)).max(0.0).powf(1.0 / power),
            Scale::Inverse => 1.0 - 1.0 / x.max(1.0),
            Scale::Level { max } => ((x - FLOOR_DB) / (max - FLOOR_DB)).max(0.0).powi(2),
            Scale::Choice(all) => x / (all.len() - 1) as f64,
            Scale::Switch => x,
        };
        v.clamp(0.0, 1.0)
    }

    pub fn start(&self) -> f64 {
        self.place(self.default)
    }

    pub fn text(&self, v: f64) -> String {
        let x = self.plain(v);
        // Never "-0".
        let whole = x.round() + 0.0;
        // As many figures as can be told apart.
        let short = |x: f64| match x.abs() {
            a if a >= 99.95 => format!("{x:.0}"),
            a if a >= 9.995 => format!("{x:.1}"),
            _ => format!("{:.2}", if x.abs() < 0.005 { 0.0 } else { x }),
        };
        match (self.scale, self.unit) {
            (Scale::Choice(all), _) => all[x as usize].to_owned(),
            (Scale::Switch, _) => if x > 0.5 { "On" } else { "Off" }.to_owned(),
            (_, Unit::Db) if x == f64::NEG_INFINITY => "-inf dB".to_owned(),
            (_, Unit::Db) => format!("{:.1} dB", if x.abs() < 0.05 { 0.0 } else { x }),
            (_, Unit::Hz) if x >= 999.5 => format!("{} kHz", short(x / 1000.0)),
            (_, Unit::Hz) => format!("{} Hz", short(x)),
            (_, Unit::Ms) if x >= 999.5 => format!("{} s", short(x / 1000.0)),
            (_, Unit::Ms) => format!("{} ms", short(x)),
            (_, Unit::Percent) => format!("{whole:.0} %"),
            // A width has no sign.
            (Scale::Whole { min, .. }, Unit::Semitones) if min >= 0.0 || whole == 0.0 => format!("{whole:.0} st"),
            (_, Unit::Semitones) => format!("{whole:+.0} st"),
            (_, Unit::Cents) => format!("{whole:+.0} ct"),
            (_, Unit::Degrees) => format!("{whole:.0}°"),
            (_, Unit::Ratio) if x.is_infinite() => "inf : 1".to_owned(),
            (_, Unit::Ratio) => format!("{} : 1", short(x)),
            (_, Unit::Octaves) => format!("{} oct", short(x)),
            (_, Unit::Pan) if x.abs() < 0.5 => "C".to_owned(),
            (_, Unit::Pan) => format!("{:.0}{}", x.abs(), if x < 0.0 { "L" } else { "R" }),
            (_, Unit::Key) => crate::midi::key_name(x as u8),
            (Scale::Whole { .. }, Unit::None) => format!("{whole:.0}"),
            (_, Unit::None) => short(x),
        }
    }

    /// The place that what is typed asks for.
    pub fn parse(&self, typed: &str) -> Option<f64> {
        let t = typed.trim().to_lowercase();
        if let Scale::Choice(all) = self.scale {
            let i = all.iter().position(|a| a.to_lowercase() == t)?;
            return Some(self.place(i as f64));
        }
        if self.scale == Scale::Switch {
            return match t.as_str() {
                "on" => Some(1.0),
                "off" => Some(0.0),
                _ => None,
            };
        }
        if t.starts_with("-inf") {
            return Some(self.place(f64::MIN));
        }
        if self.unit == Unit::Pan && t.starts_with('c') {
            return Some(self.place(0.0));
        }
        if t.starts_with("inf") {
            return Some(1.0);
        }
        if self.unit == Unit::Key
            && let Some(k) = (0..128).find(|k| crate::midi::key_name(*k).to_lowercase() == t)
        {
            return Some(self.place(f64::from(k)));
        }
        let end = t.find(|c: char| !(c.is_ascii_digit() || "+-., ".contains(c))).unwrap_or(t.len());
        let x: f64 = t[..end].trim().replace(',', ".").parse().ok()?;
        let unit = t[end..].trim();
        let x = match self.unit {
            Unit::Hz if unit.starts_with('k') => x * 1000.0,
            Unit::Ms if unit == "s" => x * 1000.0,
            Unit::Pan if unit.starts_with('l') => -x,
            _ => x,
        };
        Some(self.place(x))
    }
}

const fn linear(name: &'static str, min: f64, max: f64, unit: Unit, default: f64) -> Spec {
    Spec::new(name, Scale::Linear { min, max }, unit, default)
}

const fn log(name: &'static str, min: f64, max: f64, unit: Unit, default: f64) -> Spec {
    Spec::new(name, Scale::Log { min, max }, unit, default)
}

const fn switch(name: &'static str, on: bool) -> Spec {
    Spec::new(name, Scale::Switch, Unit::None, if on { 1.0 } else { 0.0 })
}

const fn choice(name: &'static str, all: &'static [&'static str], default: usize) -> Spec {
    Spec::new(name, Scale::Choice(all), Unit::None, default as f64)
}

impl Model {
    pub const ALL: [Model; 17] = [
        Model::Sampler,
        Model::Synth,
        Model::Arpeggiator,
        Model::Chord,
        Model::NoteLength,
        Model::Pitch,
        Model::Random,
        Model::Scale,
        Model::Velocity,
        Model::Compressor,
        Model::Delay,
        Model::Eq,
        Model::Filter,
        Model::Limiter,
        Model::Reverb,
        Model::Saturator,
        Model::Utility,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Model::Utility => "Utility",
            Model::Eq => "8-Band EQ",
            Model::Compressor => "Compressor",
            Model::Filter => "Filter",
            Model::Delay => "Delay",
            Model::Reverb => "Reverb",
            Model::Saturator => "Saturator",
            Model::Limiter => "Limiter",
            Model::Arpeggiator => "Arpeggiator",
            Model::Chord => "Chord",
            Model::NoteLength => "Note Length",
            Model::Pitch => "Pitch",
            Model::Random => "Random",
            Model::Scale => "Scale",
            Model::Velocity => "Velocity",
            Model::Sampler => "Sampler",
            Model::Synth => "Synth",
        }
    }

    pub fn role(self) -> Role {
        match self {
            Model::Arpeggiator
            | Model::Chord
            | Model::NoteLength
            | Model::Pitch
            | Model::Random
            | Model::Scale
            | Model::Velocity => Role::Midi,
            Model::Sampler | Model::Synth => Role::Instrument,
            _ => Role::Audio,
        }
    }

    /// Takes a side-chain.
    pub fn side_input(self) -> bool {
        matches!(self, Model::Compressor | Model::Filter)
    }

    pub fn specs(self) -> &'static [Spec] {
        match self {
            Model::Utility => effects::UTILITY,
            Model::Eq => effects::EQ,
            Model::Compressor => effects::COMPRESSOR,
            Model::Filter => effects::FILTER,
            Model::Delay => effects::DELAY,
            Model::Reverb => effects::REVERB,
            Model::Saturator => effects::SATURATOR,
            Model::Limiter => effects::LIMITER,
            Model::Arpeggiator => notes::ARPEGGIATOR,
            Model::Chord => notes::CHORD,
            Model::NoteLength => notes::NOTE_LENGTH,
            Model::Pitch => notes::PITCH,
            Model::Random => notes::RANDOM,
            Model::Scale => notes::SCALE,
            Model::Velocity => notes::VELOCITY,
            Model::Sampler => instruments::SAMPLER,
            Model::Synth => instruments::SYNTH,
        }
    }

    pub fn spec(self, param: u32) -> Option<&'static Spec> {
        self.specs().get(param as usize)
    }
}

/// A device of Nova, with its settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Native {
    pub model: Model,
    /// Only what was moved; the rest is where it starts.
    #[serde(flatten)]
    pub now: Settings,
    /// The other side of the A/B comparison.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<Settings>,
    #[serde(default)]
    pub on_b: bool,
    /// What a sampler plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<Sample>,
}

impl Native {
    pub fn new(model: Model) -> Native {
        Native { model, now: Settings::default(), other: None, on_b: false, sample: None }
    }

    /// Place of a parameter. `None`: there is none.
    pub fn value(&self, param: u32) -> Option<f64> {
        let spec = self.model.spec(param)?;
        Some(self.now.values.get(&param).copied().unwrap_or_else(|| spec.start()))
    }

    /// Sets a parameter in its own unit.
    pub fn set(&mut self, param: usize, x: f64) {
        if let Some(s) = self.model.specs().get(param) {
            self.put(param as u32, s.place(x));
        }
    }

    /// Moves a parameter to a place. Back where it starts, nothing is kept of it.
    pub fn put(&mut self, param: u32, v: f64) {
        let Some(s) = self.model.spec(param) else { return };
        if v == s.start() {
            self.now.values.remove(&param);
        } else {
            self.now.values.insert(param, v);
        }
    }

    /// The places of all parameters.
    pub fn values(&self) -> impl Iterator<Item = f64> {
        (0..self.model.specs().len() as u32).map(|k| self.value(k).unwrap_or(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_places_go_both_ways() {
        for m in Model::ALL {
            for s in m.specs() {
                let v = s.start();
                assert!((s.plain(v) - s.default).abs() < 1e-9, "{} {}: {}", m.name(), s.name, s.plain(v));
                for k in 0..=20 {
                    let v = k as f64 / 20.0;
                    let x = s.plain(v);
                    assert!((s.plain(s.place(x)) - x).abs() < 1e-6 || x.is_infinite(), "{} {v}", s.name);
                    let typed = s.parse(&s.text(v)).unwrap_or_else(|| panic!("{}: {}", s.name, s.text(v)));
                    assert_eq!(s.text(typed), s.text(v), "{}", s.name);
                }
            }
        }
    }
}
