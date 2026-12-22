//! Decodes a project's files for the engine.

use std::path::Path;
use std::sync::Arc;

use nova_core::arrangement::AssetId;
use nova_core::project::Project;
use nova_engine::audio_data::AudioData;
use nova_engine::plan::Library;

use crate::decode;

/// Decodes `path` and converts it to `rate`.
pub fn load_file(path: &Path, rate: u32) -> Result<Arc<AudioData>, String> {
    let data = decode::decode(path)?;
    Ok(Arc::new(decode::resample(&data, rate)?))
}

/// Decodes every file of the project at `rate`. Files that fail are listed with the error.
pub fn load_all(project: &Project, rate: u32) -> (Library, Vec<(AssetId, String)>) {
    let mut lib = Library { rate, ..Default::default() };
    let mut errors = Vec::new();
    for (id, a) in &project.assets {
        match load_file(Path::new(&a.path), rate) {
            Ok(d) => {
                lib.files.insert(*id, d);
            }
            Err(e) => errors.push((*id, e)),
        }
    }
    (lib, errors)
}
