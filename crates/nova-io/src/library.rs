//! Decodes a project's files for the engine.

use std::path::Path;
use std::sync::Arc;

use nova_core::arrangement::AssetId;
use nova_core::project::Project;
use nova_engine::plan::Library;

use crate::decode;

/// Decodes every file of the project at `rate`. Files that fail are listed with the error.
pub fn load_all(project: &Project, rate: u32) -> (Library, Vec<(AssetId, String)>) {
    let mut lib = Library { rate, ..Default::default() };
    let mut errors = Vec::new();
    // Only some modes of warped clips look into the file.
    let warped = |id: &AssetId| {
        let mut clips = project.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1);
        clips.any(|c| c.clip.warp.is_some() && c.clip.audio().is_some_and(|a| a.0 == *id))
    };
    // A sampler may cut its file at the transients.
    let sampled = |id: &AssetId| {
        let devices = project.all_tracks().flat_map(|t| t.devices());
        devices.filter_map(|d| d.native()?.sample.as_ref()).any(|s| s.asset == *id)
    };
    let frozen = |id: &AssetId| project.tracks.iter().filter_map(|t| t.frozen.as_ref()).any(|f| f.asset == *id);
    for (id, a) in &project.assets {
        let path = Path::new(&a.path);
        match decode::decode(path).and_then(|d| Ok((decode::resample(&d, rate)?, d))) {
            Ok((out, d)) => {
                if warped(id) || sampled(id) || frozen(id) {
                    lib.analysis.insert(*id, Arc::new(decode::analysis(path, &d)));
                }
                lib.files.insert(*id, Arc::new(out));
            }
            Err(e) => errors.push((*id, e)),
        }
    }
    (lib, errors)
}
