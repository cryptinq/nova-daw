//! Audio devices: listing, opening the output stream and driving the engine from its callback.
//!
//! Under Linux the JACK host is served by PipeWire's JACK layer (`docs/decisions/0003`). Its
//! block size is the server quantum: Nova cannot pick it, it shows it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use nova_engine::realtime::AudioEngine;

/// Largest callback the engine is prepared for; bigger callbacks are rendered in passes.
pub const MAX_FRAMES: usize = 4096;

/// What the user chose in the audio settings. `None` means the system default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioSettings {
    pub host: Option<String>,
    pub output: Option<String>,
    pub rate: Option<u32>,
    pub buffer: Option<u32>,
}

/// What a host offers, for the settings window.
#[derive(Debug, Clone, Default)]
pub struct HostInfo {
    pub name: String,
    pub outputs: Vec<String>,
    pub default_output: Option<String>,
}

/// Rates and buffer sizes an output device accepts.
#[derive(Debug, Clone, Default)]
pub struct DeviceCaps {
    pub rates: Vec<u32>,
    /// Inclusive range, or `None` when the device or server imposes its own size.
    pub buffer: Option<(u32, u32)>,
    pub default_rate: u32,
}

const COMMON_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

pub fn hosts() -> Vec<String> {
    cpal::available_hosts().iter().map(|h| h.name().to_owned()).collect()
}

fn host_by_name(name: Option<&str>) -> Result<cpal::Host, String> {
    match name {
        None => Ok(default_host()),
        Some(n) => {
            let id = cpal::available_hosts()
                .into_iter()
                .find(|h| h.name() == n)
                .ok_or_else(|| format!("audio driver {n} is not available"))?;
            cpal::host_from_id(id).map_err(|e| e.to_string())
        }
    }
}

/// Linux: JACK (PipeWire) when a server answers, ALSA otherwise. Elsewhere: the system host.
fn default_host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    if let Some(h) = cpal::available_hosts()
        .into_iter()
        .find(|h| *h == cpal::HostId::Jack)
        .and_then(|id| cpal::host_from_id(id).ok())
        && h.default_output_device().is_some()
    {
        return h;
    }
    cpal::default_host()
}

fn device_name(d: &cpal::Device) -> String {
    d.description().map(|x| x.name().to_owned()).unwrap_or_else(|_| "Unknown device".into())
}

pub fn host_info(host: Option<&str>) -> Result<HostInfo, String> {
    let h = host_by_name(host)?;
    let outputs = h.output_devices().map_err(|e| e.to_string())?.map(|d| device_name(&d)).collect();
    Ok(HostInfo {
        name: h.id().name().to_owned(),
        outputs,
        default_output: h.default_output_device().map(|d| device_name(&d)),
    })
}

fn output_device(h: &cpal::Host, name: Option<&str>) -> Result<cpal::Device, String> {
    match name {
        None => h.default_output_device().ok_or_else(|| "no audio output device".to_owned()),
        Some(n) => h
            .output_devices()
            .map_err(|e| e.to_string())?
            .find(|d| device_name(d) == n)
            .ok_or_else(|| format!("output device {n} is not available")),
    }
}

pub fn device_caps(settings: &AudioSettings) -> Result<DeviceCaps, String> {
    let h = host_by_name(settings.host.as_deref())?;
    let d = output_device(&h, settings.output.as_deref())?;
    let ranges: Vec<_> = d
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .filter(|r| r.sample_format() == cpal::SampleFormat::F32)
        .collect();
    let mut rates: Vec<u32> = COMMON_RATES
        .iter()
        .copied()
        .filter(|r| ranges.iter().any(|c| (c.min_sample_rate()..=c.max_sample_rate()).contains(r)))
        .collect();
    rates.dedup();
    let buffer = ranges.iter().find_map(|r| match r.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } if min < max => Some((*min, *max)),
        _ => None,
    });
    let default_rate = d.default_output_config().map(|c| c.sample_rate()).unwrap_or(48_000);
    Ok(DeviceCaps { rates, buffer, default_rate })
}

/// A running output stream. Dropping it stops the audio.
pub struct AudioOutput {
    _stream: cpal::Stream,
    pub host: String,
    pub device: String,
    pub rate: u32,
    pub channels: u16,
    /// Requested size, or `None` when the device decides.
    pub buffer: Option<u32>,
    /// Last callback size seen, in frames.
    pub frames: Arc<AtomicU32>,
    /// Output latency the driver declares, in microseconds.
    pub declared_latency_us: Arc<AtomicU32>,
    /// Callback time over callback period, in thousandths.
    pub load: Arc<AtomicU32>,
    /// Set when the device reports an error (disconnected, xrun, ...).
    pub failed: Arc<AtomicBool>,
    pub xruns: Arc<AtomicU32>,
}

impl std::fmt::Debug for AudioOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioOutput").field("host", &self.host).field("device", &self.device).finish_non_exhaustive()
    }
}

/// Opens the output. `make_engine` receives the actual rate and returns the engine to run.
pub fn open(settings: &AudioSettings, make_engine: impl FnOnce(u32) -> AudioEngine) -> Result<AudioOutput, String> {
    let h = host_by_name(settings.host.as_deref())?;
    let d = output_device(&h, settings.output.as_deref())?;
    let def = d.default_output_config().map_err(|e| e.to_string())?;
    let rate = settings.rate.unwrap_or(def.sample_rate());
    let channels = def.channels().max(1);
    let buffer = match def.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } if min < max => settings.buffer.map(|b| b.clamp(*min, *max)),
        _ => None,
    };
    let config = cpal::StreamConfig {
        channels,
        sample_rate: rate,
        buffer_size: buffer.map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed),
    };
    let mut engine = make_engine(rate);
    let (frames, latency, load) =
        (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (failed, xruns) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
    let (f2, l2, ld2) = (frames.clone(), latency.clone(), load.clone());
    let (fa2, x2) = (failed.clone(), xruns.clone());
    let ch = channels as usize;
    let stream = d
        .build_output_stream::<f32, _, _>(
            config,
            move |out, info| {
                let start = Instant::now();
                assert_no_alloc::assert_no_alloc(|| {
                    nova_dsp::denormals::flush_to_zero(|| engine.process(out, ch));
                });
                let n = (out.len() / ch) as u32;
                f2.store(n, Relaxed);
                let ts = info.timestamp();
                l2.store(ts.playback.saturating_duration_since(ts.callback).as_micros() as u32, Relaxed);
                let period_us = n as u64 * 1_000_000 / rate as u64;
                if let Some(load) = (start.elapsed().as_micros() as u64 * 1000).checked_div(period_us) {
                    ld2.store(load as u32, Relaxed);
                }
            },
            move |e: cpal::Error| {
                if e.kind() == cpal::ErrorKind::Xrun {
                    x2.fetch_add(1, Relaxed);
                } else {
                    fa2.store(true, Relaxed);
                }
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(AudioOutput {
        _stream: stream,
        host: h.id().name().to_owned(),
        device: device_name(&d),
        rate,
        channels,
        buffer,
        frames,
        declared_latency_us: latency,
        load,
        failed,
        xruns,
    })
}
