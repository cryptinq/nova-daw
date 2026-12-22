//! The devices that come with Nova (`docs/spec/13-devices-natifs.md`): what they are, and the
//! parameters each has. Values are kept normalized, like those of plug-ins.
//!
//! The names here are keys as well as texts: the interface passes them through
//! `nova_ui::strings::native`, the one place to translate them.

use serde::{Deserialize, Serialize};

use crate::plugin::Settings;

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
}

impl Spec {
    const fn new(name: &'static str, scale: Scale, unit: Unit, default: f64) -> Spec {
        Spec { name, scale, unit, default }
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
            (_, Unit::Hz) if x >= 1000.0 => format!("{} kHz", short(x / 1000.0)),
            (_, Unit::Hz) => format!("{} Hz", short(x)),
            (_, Unit::Ms) if x >= 1000.0 => format!("{} s", short(x / 1000.0)),
            (_, Unit::Ms) => format!("{} ms", short(x)),
            (_, Unit::Percent) => format!("{x:.0} %"),
            (_, Unit::Semitones) => format!("{x:+.0} st"),
            (_, Unit::Cents) => format!("{x:+.0} ct"),
            (_, Unit::Degrees) => format!("{x:.0}°"),
            (_, Unit::Ratio) if x >= 1000.0 => "inf : 1".to_owned(),
            (_, Unit::Ratio) => format!("{} : 1", short(x)),
            (_, Unit::Octaves) => format!("{} oct", short(x)),
            (_, Unit::Pan) if x.abs() < 0.5 => "C".to_owned(),
            (_, Unit::Pan) => format!("{:.0}{}", x.abs(), if x < 0.0 { "L" } else { "R" }),
            (Scale::Whole { .. }, Unit::None) => format!("{x:.0}"),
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

/// Ids of the parameters: places in the tables below.
pub mod utility {
    pub const GAIN: usize = 0;
    pub const BALANCE: usize = 1;
    pub const MODE: usize = 2;
    pub const WIDTH: usize = 3;
    pub const MONO: usize = 4;
    pub const BASS_MONO: usize = 5;
    pub const BASS_FREQ: usize = 6;
    pub const BASS_LISTEN: usize = 7;
    pub const PHASE_L: usize = 8;
    pub const PHASE_R: usize = 9;
    pub const MUTE: usize = 10;
    pub const DC: usize = 11;
    pub const MID_SIDE: usize = 12;
    pub const BY_MID_SIDE: usize = 13;
}

const UTILITY: &[Spec] = &[
    Spec::new("Gain", Scale::Level { max: 35.0 }, Unit::Db, 0.0),
    linear("Balance", -50.0, 50.0, Unit::Pan, 0.0),
    choice("Channels", &["Left", "Right", "Stereo", "Swap"], 2),
    linear("Width", 0.0, 400.0, Unit::Percent, 100.0),
    switch("Mono", false),
    switch("Bass Mono", false),
    log("Bass Frequency", 50.0, 500.0, Unit::Hz, 120.0),
    switch("Bass Audition", false),
    switch("Phase L", false),
    switch("Phase R", false),
    switch("Mute", false),
    switch("DC", false),
    linear("M/S Balance", -100.0, 100.0, Unit::None, 0.0),
    switch("M/S Mode", false),
];

impl Model {
    pub const ALL: [Model; 1] = [Model::Utility];

    pub fn name(self) -> &'static str {
        match self {
            Model::Utility => "Utility",
        }
    }

    pub fn role(self) -> Role {
        match self {
            Model::Utility => Role::Audio,
        }
    }

    pub fn specs(self) -> &'static [Spec] {
        match self {
            Model::Utility => UTILITY,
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
}

impl Native {
    pub fn new(model: Model) -> Native {
        Native { model, now: Settings::default(), other: None, on_b: false }
    }

    /// Place of a parameter. `None`: there is none.
    pub fn value(&self, param: u32) -> Option<f64> {
        let spec = self.model.spec(param)?;
        Some(self.now.values.get(&param).copied().unwrap_or_else(|| spec.start()))
    }

    /// Sets a parameter in its own unit.
    pub fn set(&mut self, param: usize, x: f64) {
        if let Some(s) = self.model.specs().get(param) {
            self.now.values.insert(param as u32, s.place(x));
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
                    assert!((s.plain(s.place(x)) - x).abs() < 1e-6 || x == f64::NEG_INFINITY, "{} {v}", s.name);
                    let typed = s.parse(&s.text(v)).unwrap_or_else(|| panic!("{}: {}", s.name, s.text(v)));
                    assert_eq!(s.text(typed), s.text(v), "{}", s.name);
                }
            }
        }
    }
}
