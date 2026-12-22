//! Common plugin trait, VST3 and VST2 hosting, plugin catalog.

pub mod catalog;
pub mod instance;
pub mod preset;
pub mod rack;
#[cfg(feature = "vst2")]
mod vst2;
mod vst3;
#[cfg(target_os = "linux")]
mod x11;

use instance::Instance;
use nova_core::plugin::PluginFormat;

/// Formats this build can load.
pub fn formats() -> &'static [PluginFormat] {
    if cfg!(feature = "vst2") { &[PluginFormat::Vst3, PluginFormat::Vst2] } else { &[PluginFormat::Vst3] }
}

/// Loads a plug-in, ready to process at `rate`. The calling thread becomes its interface
/// thread: every method of the instance must be called there.
pub fn load(entry: &catalog::Entry, rate: u32) -> Result<Box<dyn Instance>, String> {
    match entry.id.format {
        PluginFormat::Vst3 => vst3::load(entry, rate),
        #[cfg(feature = "vst2")]
        PluginFormat::Vst2 => vst2::load(entry, rate),
        #[cfg(not(feature = "vst2"))]
        PluginFormat::Vst2 => Err("this version of Nova does not load VST2 plug-ins".to_owned()),
    }
}
