//! VST2 part of the spike, on the patched copy of `vst` 0.4 in `vendor/vst`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use vst::host::{Host, HostBuffer, PluginLoader};
use vst::plugin::Plugin;

/// Host state shared with the plug-in callbacks without any lock (fix 2).
#[derive(Default)]
pub struct NovaHost {
    sample_rate_bits: AtomicU32,
}

impl Host for NovaHost {
    fn get_info(&self) -> (isize, String, String) {
        (1, "Nova".into(), "Nova".into())
    }
    fn get_sample_rate(&self) -> f32 {
        f32::from_bits(self.sample_rate_bits.load(Relaxed))
    }
    fn get_block_size(&self) -> isize {
        512
    }
    fn can_do(&self, what: &str) -> bool {
        matches!(what, "sendVstEvents" | "sendVstMidiEvent" | "sizeWindow" | "sendVstTimeInfo" | "receiveVstEvents")
    }
}

pub fn libraries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "so")).collect())
        .unwrap_or_default();
    v.sort();
    v
}

pub fn one(path: &Path) -> Result<String, (&'static str, String)> {
    const RATE: f32 = 48_000.0;
    const BLOCK: usize = 512;
    let host = Arc::new(NovaHost::default());
    host.sample_rate_bits.store(RATE.to_bits(), Relaxed);
    let mut loader = PluginLoader::load(path, host.clone()).map_err(|e| ("load", format!("{e:?}")))?;
    let mut plugin = loader.instance().map_err(|e| ("instance", format!("{e:?}")))?;
    let info = plugin.get_info();
    plugin.init();
    plugin.set_sample_rate(RATE);
    plugin.set_block_size(BLOCK as i64);
    plugin.resume();

    let (ni, no) = (info.inputs.max(0) as usize, info.outputs.max(0) as usize);
    let mut inputs = vec![vec![0.0f32; BLOCK]; ni];
    let mut outputs = vec![vec![0.0f32; BLOCK]; no];
    let mut hb: HostBuffer<f32> = HostBuffer::new(ni, no);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut peak = 0.0f32;
    let mut bad = 0usize;
    let blocks = (RATE as usize).div_ceil(BLOCK);
    for _ in 0..blocks {
        for ch in &mut inputs {
            for s in ch.iter_mut() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                *s = ((seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.2;
            }
        }
        let mut buffer = hb.bind(&inputs, &mut outputs);
        plugin.process(&mut buffer);
        for ch in &outputs {
            for &s in ch {
                if s.is_finite() {
                    peak = peak.max(s.abs());
                } else {
                    bad += 1;
                }
            }
        }
    }
    if bad > 0 {
        return Err(("nan", format!("{bad} non-finite samples")));
    }
    let params = plugin.get_parameter_object();
    let state = if info.preset_chunks { params.get_preset_data() } else { Vec::new() };
    let values: Vec<f32> = (0..info.parameters).map(|i| params.get_parameter(i)).collect();
    plugin.suspend();
    drop(params);
    drop(plugin);

    let mut fresh = loader.instance().map_err(|e| ("reload", format!("{e:?}")))?;
    fresh.init();
    let fp = fresh.get_parameter_object();
    if info.preset_chunks {
        fp.load_preset_data(&state);
    } else {
        for (i, v) in values.iter().enumerate() {
            fp.set_parameter(i as i32, *v);
        }
    }
    let differing = values.iter().enumerate().filter(|(i, v)| (fp.get_parameter(*i as i32) - **v).abs() > 1e-6).count();
    if differing > 0 {
        return Err(("restore", format!("{differing} parameters differ after restoring")));
    }
    Ok(format!(
        "{} | in {ni} out {no} | {} params | chunk {} B | peak {:.1} dBFS",
        info.name,
        info.parameters,
        state.len(),
        20.0 * peak.max(1e-12).log10()
    ))
}
