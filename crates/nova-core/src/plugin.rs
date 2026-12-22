//! Plug-ins as the document sees them: who they are and what must be restored. The document
//! never knows where a plug-in is installed.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PluginFormat {
    Vst3,
    Vst2,
}

impl PluginFormat {
    pub fn name(self) -> &'static str {
        match self {
            PluginFormat::Vst3 => "VST3",
            PluginFormat::Vst2 => "VST2",
        }
    }
}

/// Identity of a plug-in, the same on every machine.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PluginId {
    pub format: PluginFormat,
    pub uid: String,
    pub name: String,
    pub vendor: String,
}

/// Opaque state, written by the plug-in. Base64 in the file.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Blob(pub Arc<[u8]>);

impl std::fmt::Debug for Blob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Blob({} bytes)", self.0.len())
    }
}

impl Serialize for Blob {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Blob {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Blob, D::Error> {
        let text = String::deserialize(d)?;
        STANDARD.decode(text).map(|v| Blob(v.into())).map_err(serde::de::Error::custom)
    }
}

/// What a plug-in sounds like: its own state, then the parameters moved since.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Settings {
    /// `None`: as the plug-in starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Blob>,
    /// Normalized values, by parameter.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "by_number")]
    pub values: BTreeMap<u32, f64>,
}

/// JSON writes the keys as text, and `serde` does not turn them back into numbers inside a
/// flattened structure.
fn by_number<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<u32, f64>, D::Error> {
    let all = BTreeMap::<String, f64>::deserialize(d)?;
    all.into_iter().map(|(k, v)| Ok((k.parse().map_err(serde::de::Error::custom)?, v))).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plugin {
    pub id: PluginId,
    /// Plays notes rather than processing audio.
    pub instrument: bool,
    #[serde(flatten)]
    pub now: Settings,
    /// The other side of the A/B comparison.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<Settings>,
    /// `now` is side B.
    #[serde(default)]
    pub on_b: bool,
    /// Parameters shown in the Device View, in this order. `None`: all, if there are at most
    /// [`MAX_AUTO_PANEL`], else none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<Vec<u32>>,
    /// Parameters of the X-Y pad.
    #[serde(default)]
    pub xy: [Option<u32>; 2],
    /// Notes keep their channels: one per note, each with its own expression.
    #[serde(default)]
    pub mpe: bool,
}

/// Plug-ins with more parameters start with an empty panel.
pub const MAX_AUTO_PANEL: usize = 64;

impl Plugin {
    pub fn new(id: PluginId, instrument: bool) -> Plugin {
        Plugin {
            id,
            instrument,
            now: Settings::default(),
            other: None,
            on_b: false,
            panel: None,
            xy: [None; 2],
            mpe: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_parameters_are_read_back() {
        let id = PluginId { format: PluginFormat::Vst3, uid: "u".into(), name: "N".into(), vendor: "V".into() };
        let mut p = Plugin::new(id, false);
        p.now.values = [(3, 0.25), (4_000_000_000, 1.0)].into();
        p.other = Some(Settings { state: Some(Blob(vec![1, 2].into())), values: [(7, 0.5)].into() });
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Plugin>(&text).unwrap(), p);
    }
}
