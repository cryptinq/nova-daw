//! Project format, migrations, project folders, backups.
//!
//! A `.nova` file is JSON compressed with zstd. The JSON carries `schema_version`; older
//! versions are migrated on load.
#![forbid(unsafe_code)]

pub mod folder;
pub mod midi_file;

use std::io::Write;
use std::path::Path;

use nova_core::project::Project;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;
pub const EXTENSION: &str = "nova";

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Format(String),
    /// Written by a newer Nova.
    TooNew(u32),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Format(e) => write!(f, "not a valid project: {e}"),
            Error::TooNew(v) => write!(f, "project format {v} is newer than this version of Nova ({SCHEMA_VERSION})"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

#[derive(Serialize, Deserialize)]
struct Envelope<P> {
    schema_version: u32,
    project: P,
    /// Interface state saved with the project (panel sizes, zoom, track heights).
    #[serde(default)]
    view: serde_json::Value,
}

/// Serializes to the on-disk bytes. Deterministic: the same project gives the same bytes.
pub fn to_bytes(project: &Project) -> Result<Vec<u8>, Error> {
    to_bytes_with_view(project, &serde_json::Value::Null)
}

pub fn to_bytes_with_view(project: &Project, view: &serde_json::Value) -> Result<Vec<u8>, Error> {
    let json = serde_json::to_vec(&Envelope { schema_version: SCHEMA_VERSION, project, view: view.clone() })
        .map_err(|e| Error::Format(e.to_string()))?;
    zstd::encode_all(&json[..], 3).map_err(Error::Io)
}

pub fn from_bytes(bytes: &[u8]) -> Result<Project, Error> {
    from_bytes_with_view(bytes).map(|(p, _)| p)
}

pub fn from_bytes_with_view(bytes: &[u8]) -> Result<(Project, serde_json::Value), Error> {
    let json = zstd::decode_all(bytes).map_err(|e| Error::Format(e.to_string()))?;
    let value: serde_json::Value = serde_json::from_slice(&json).map_err(|e| Error::Format(e.to_string()))?;
    let version =
        value.get("schema_version").and_then(|v| v.as_u64()).ok_or(Error::Format("no schema_version".into()))? as u32;
    if version > SCHEMA_VERSION {
        return Err(Error::TooNew(version));
    }
    // Migrations from older versions go here, one step at a time.
    let env: Envelope<Project> = serde_json::from_value(value).map_err(|e| Error::Format(e.to_string()))?;
    Ok((env.project, env.view))
}

/// Writes atomically: a temporary file next to the target, then a rename. What the project no
/// longer plays is forgotten.
pub fn save(project: &Project, path: &Path) -> Result<(), Error> {
    save_with_view(project, &serde_json::Value::Null, path)
}

pub fn save_with_view(project: &Project, view: &serde_json::Value, path: &Path) -> Result<(), Error> {
    let mut project = project.clone();
    let used = folder::used(&project);
    project.assets.retain(|id, _| used.contains(id));
    folder::relative(&mut project, path.parent().unwrap_or(Path::new("")));
    let bytes = to_bytes_with_view(&project, view)?;
    let tmp = path.with_extension("nova.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load(path: &Path) -> Result<Project, Error> {
    load_with_view(path).map(|(p, _)| p)
}

pub fn load_with_view(path: &Path) -> Result<(Project, serde_json::Value), Error> {
    let (mut p, view) = from_bytes_with_view(&std::fs::read(path)?)?;
    folder::absolute(&mut p, path.parent().unwrap_or(Path::new("")));
    Ok((p, view))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::arrangement::DeviceId;
    use nova_core::automation::{Envelope, ParamId, Point};
    use nova_core::clip_envelope::ClipParam;
    use nova_core::time::{Signature, SignatureChange, TempoPoint, Ticks};

    fn sample() -> Project {
        let mut p = Project::default();
        p.tempo.points =
            vec![TempoPoint { at: Ticks::ZERO, bpm: 128.5 }, TempoPoint { at: Ticks::quarters(8), bpm: 90.0 }];
        p.meter.changes.push(SignatureChange { at: Ticks::quarters(16), signature: Signature::new(7, 8).unwrap() });
        p.metronome.on = true;
        let t = nova_core::edit::add_track(&mut p, nova_core::arrangement::TrackKind::Audio, None);
        let path = if cfg!(windows) { "C:/tmp/a.wav" } else { "/tmp/a.wav" }.to_owned();
        let asset = nova_core::arrangement::Asset { path, rate: 44_100, channels: 2, frames: 441_000 };
        nova_core::edit::import_audio(&mut p, t, asset, Ticks::quarters(2), "a");
        nova_core::edit::split(&mut p, &[t], Ticks::quarters(5));
        // Of every kind of parameter, in the song and in a clip.
        let line = |v| Envelope::new(vec![Point::new(Ticks::ZERO, v), Point::new(Ticks::quarters(1), 1.0)], false);
        let params = [ParamId::Volume, ParamId::Pan, ParamId::Send(t), ParamId::Device(DeviceId(7), 42)];
        for id in params {
            nova_core::automation::set_envelope(&mut p, t, id, line(0.25));
        }
        let c = p.tracks[0].clips[0].id;
        nova_core::edit::update_clips(&mut p, &[c], |c, _| {
            let own = [ClipParam::Gain, ClipParam::Control(74), ClipParam::Bend, ClipParam::Pressure];
            for id in own.into_iter().chain(params.map(ClipParam::Track)) {
                c.envelopes.set(id, line(0.5));
            }
        });
        p
    }

    #[test]
    fn save_load_save_is_byte_identical() {
        let dir = std::env::temp_dir().join(format!("nova-project-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.nova"), dir.join("b.nova"));
        save(&sample(), &a).unwrap();
        let loaded = load(&a).unwrap();
        assert_eq!(loaded.tracks[0].automation.len(), 4);
        assert_eq!(loaded.tracks[0].clips[0].clip.envelopes.all.len(), 8);
        assert_eq!(loaded, sample());
        save(&loaded, &b).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_newer_formats() {
        let json = br#"{"schema_version": 99, "project": {}}"#;
        let bytes = zstd::encode_all(&json[..], 3).unwrap();
        assert!(matches!(from_bytes(&bytes), Err(Error::TooNew(99))));
    }
}
