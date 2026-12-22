//! Audio devices: listing, opening the output stream and driving the engine from its callback.
//!
//! Under Linux the JACK host is served by PipeWire's JACK layer (`docs/decisions/0003`). Its
//! block size is the server quantum: Nova cannot pick it, it shows it. Without JACK, the
//! PulseAudio host (PipeWire answers it too) lists what the desktop lists, Bluetooth
//! included; ALSA only knows sound cards (`docs/decisions/0034`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

use crate::duplex::{OutputEnd, duplex};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use nova_engine::pool::{HelperSetup, Pool};
use nova_engine::realtime::AudioEngine;

/// Largest callback the engine is prepared for; bigger callbacks are rendered in passes.
pub const MAX_FRAMES: usize = 4096;

/// What the user chose in the audio settings. `None` means the system default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioSettings {
    pub host: Option<String>,
    pub output: Option<String>,
    pub input: InputDevice,
    pub rate: Option<u32>,
    pub buffer: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InputDevice {
    #[default]
    Default,
    None,
    Named(String),
}

/// What a host offers, for the settings window.
#[derive(Debug, Clone, Default)]
pub struct HostInfo {
    pub name: String,
    pub outputs: Vec<String>,
    pub default_output: Option<String>,
    pub inputs: Vec<String>,
    pub default_input: Option<String>,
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

/// Linux: JACK when a server answers, then PulseAudio, then ALSA. Elsewhere: the system host.
fn default_host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    for id in [cpal::HostId::Jack, cpal::HostId::PulseAudio, cpal::HostId::Alsa] {
        if let Ok(h) = cpal::host_from_id(id)
            && h.default_output_device().is_some()
        {
            return h;
        }
    }
    cpal::default_host()
}

/// Whether the sound server mixes and converts, so that any block size is granted.
fn is_pulse(h: &cpal::Host) -> bool {
    h.id().name() == "PulseAudio"
}

/// Block size when the user chose none. PulseAudio's own default is up to two seconds.
const PULSE_BLOCK: u32 = 512;

fn wanted_buffer(h: &cpal::Host, settings: &AudioSettings) -> Option<u32> {
    settings.buffer.or_else(|| is_pulse(h).then_some(PULSE_BLOCK))
}

/// Names of the sound server's devices as desktops write them, "Speaker - HT-G700": the plug in
/// use, then the card. By device id; empty for other drivers.
#[derive(Debug, Default)]
struct Labels(std::collections::HashMap<String, String>);

impl Labels {
    #[cfg(target_os = "linux")]
    fn of(h: &cpal::Host) -> Labels {
        if is_pulse(h) { Labels::ask().unwrap_or_default() } else { Labels::default() }
    }

    #[cfg(not(target_os = "linux"))]
    fn of(_: &cpal::Host) -> Labels {
        Labels::default()
    }

    /// `cpal` keeps the plug and the card to itself.
    #[cfg(target_os = "linux")]
    fn ask() -> Option<Labels> {
        use futures::executor::block_on;
        let text = |c: &std::ffi::CStr| c.to_string_lossy().into_owned();
        let client = pulseaudio::Client::from_env(c"Nova").ok()?;
        let cards: std::collections::HashMap<u32, String> = block_on(client.list_cards())
            .ok()?
            .into_iter()
            .filter_map(|c| {
                let name = String::from_utf8_lossy(c.props.get_bytes(c"device.description")?).into_owned();
                Some((c.index, name.trim_end_matches('\0').to_owned()))
            })
            .collect();
        let sinks = block_on(client.list_sinks()).ok()?.into_iter();
        let sinks = sinks.map(|s| (s.name, s.card_index, s.ports, s.active_port));
        let sources = block_on(client.list_sources()).ok()?.into_iter();
        let sources = sources.map(|s| (s.name, s.card_index, s.ports, s.active_port));
        let labels = sinks.chain(sources).filter_map(|(name, card, ports, active)| {
            let plug = text(ports.get(active)?.description.as_ref()?);
            Some((text(&name), format!("{plug} - {}", cards.get(&card?)?)))
        });
        Some(Labels(labels.collect()))
    }

    fn name(&self, d: &cpal::Device) -> String {
        let label = d.id().ok().and_then(|i| self.0.get(i.id()).cloned());
        label.unwrap_or_else(|| device_name(d))
    }
}

fn device_name(d: &cpal::Device) -> String {
    d.description().map(|x| x.name().to_owned()).unwrap_or_else(|_| "Unknown device".into())
}

/// ALSA gives one card a dozen names (`hw`, `dmix`, `surround51`…). Kept: the one that
/// converts formats and rates, and the ways to the sound server.
fn is_listed_alsa(id: &str) -> bool {
    id.starts_with("plughw:") || ["pipewire", "pulse"].contains(&id)
}

/// What a sink plays, offered back as an input by the sound server: not a device.
fn is_monitor(id: &str) -> bool {
    id.ends_with(".monitor")
}

/// The devices worth showing, under names that are all different.
fn listed(h: &cpal::Host, devices: impl Iterator<Item = cpal::Device>) -> Vec<(String, cpal::Device)> {
    let (alsa, pulse) = (h.id().name() == "ALSA", is_pulse(h));
    let labels = Labels::of(h);
    let mut all: Vec<(String, cpal::Device)> = Vec::new();
    for d in devices {
        let id = d.id().map(|i| i.id().to_owned()).unwrap_or_default();
        if (alsa && !is_listed_alsa(&id)) || (pulse && is_monitor(&id)) {
            continue;
        }
        let name = labels.name(&d);
        let taken = |n: &str| all.iter().any(|(x, _)| x == n);
        if !taken(&name) {
            all.push((name, d));
        } else if !alsa {
            // Two of the same model. ALSA repeats a card under its number instead.
            let free = (2..).map(|k| format!("{name} ({k})")).find(|n| !taken(n));
            all.extend(free.map(|n| (n, d)));
        }
    }
    all
}

fn outputs(h: &cpal::Host) -> Result<Vec<(String, cpal::Device)>, String> {
    Ok(listed(h, h.output_devices().map_err(|e| e.to_string())?))
}

fn inputs(h: &cpal::Host) -> Result<Vec<(String, cpal::Device)>, String> {
    Ok(listed(h, h.input_devices().map_err(|e| e.to_string())?))
}

fn names(devices: Vec<(String, cpal::Device)>) -> Vec<String> {
    devices.into_iter().map(|(n, _)| n).collect()
}

pub fn host_info(host: Option<&str>) -> Result<HostInfo, String> {
    let h = host_by_name(host)?;
    let outputs = names(outputs(&h)?);
    let labels = Labels::of(&h);
    Ok(HostInfo {
        name: h.id().name().to_owned(),
        outputs,
        default_output: h.default_output_device().map(|d| labels.name(&d)),
        inputs: inputs(&h).map(names).unwrap_or_default(),
        default_input: h.default_input_device().map(|d| labels.name(&d)),
    })
}

fn output_device(h: &cpal::Host, name: Option<&str>) -> Result<cpal::Device, String> {
    match name {
        None => h.default_output_device().ok_or_else(|| "no audio output device".to_owned()),
        Some(n) => outputs(h)?
            .into_iter()
            .find_map(|(name, d)| (name == n).then_some(d))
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

/// Keeps an overloaded project from getting Nova killed: the system ends a process whose
/// real-time thread runs 200 ms without sleeping. After 100 ms without a pause, blocks are
/// silent until the lateness is made up.
#[derive(Debug, Default)]
pub struct Overload {
    late_us: i64,
    /// Time worked since the thread last had time to sleep.
    awake_us: i64,
    recovering: bool,
}

const MAX_AWAKE_US: i64 = 100_000;

impl Overload {
    /// Whether to render the coming block.
    pub fn render(&mut self) -> bool {
        self.recovering = if self.recovering { self.late_us > 0 } else { self.awake_us > MAX_AWAKE_US };
        !self.recovering
    }

    /// Records the time a block took, and the time it had.
    pub fn record(&mut self, took_us: i64, period_us: i64) {
        self.late_us = (self.late_us + took_us - period_us).max(0);
        self.awake_us = if self.late_us == 0 { 0 } else { self.awake_us + took_us };
    }
}

/// Helper threads run like the callback: real-time priority, no denormals, no allocation.
#[derive(Debug)]
pub struct RealTime {
    pub rate: u32,
}

impl HelperSetup for RealTime {
    fn start(&self) -> bool {
        // The "buffer" sets how long a thread of Nova may run without sleeping: 200 ms, the
        // most the system grants. The default is 50 ms.
        audio_thread_priority::promote_current_thread_to_real_time(self.rate / 5, self.rate).is_ok()
    }

    fn block(&self, work: &mut dyn FnMut()) {
        assert_no_alloc::assert_no_alloc(|| nova_dsp::denormals::flush_to_zero(work));
    }
}

/// Gives a stream's thread real-time priority. JACK does it for its own threads; `cpal` does
/// not for PulseAudio and ALSA. Asking the system can block, so the callback only tells which
/// thread it is, once, and another thread asks.
#[derive(Debug)]
struct Promotion {
    #[cfg(target_os = "linux")]
    tell: Option<std::sync::mpsc::SyncSender<audio_thread_priority::RtPriorityThreadInfo>>,
}

#[cfg(target_os = "linux")]
impl Promotion {
    fn new(h: &cpal::Host, rate: u32) -> Promotion {
        if h.id() == cpal::HostId::Jack {
            return Promotion { tell: None };
        }
        let (tell, told) = std::sync::mpsc::sync_channel(1);
        // Ends when the callback has spoken, or when the stream is dropped.
        std::thread::spawn(move || {
            if let Ok(thread) = told.recv()
                && let Err(e) = audio_thread_priority::promote_thread_to_real_time(thread, rate / 5, rate)
            {
                eprintln!("nova: no real-time priority for the audio thread: {e}");
            }
        });
        Promotion { tell: Some(tell) }
    }

    fn run(&mut self) {
        if let Some(tell) = self.tell.take()
            && let Ok(thread) = audio_thread_priority::get_current_thread_info()
        {
            let _ = tell.try_send(thread);
        }
    }
}

#[cfg(not(target_os = "linux"))]
impl Promotion {
    fn new(_: &cpal::Host, _: u32) -> Promotion {
        Promotion {}
    }

    fn run(&mut self) {}
}

impl std::fmt::Debug for AudioInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioInput").field("device", &self.device).finish_non_exhaustive()
    }
}

/// A running input stream.
pub struct AudioInput {
    _stream: cpal::Stream,
    pub device: String,
    pub channels: u16,
    /// Last callback size seen, in frames.
    pub frames: Arc<AtomicU32>,
    /// Input latency the driver declares, in microseconds.
    pub declared_latency_us: Arc<AtomicU32>,
}

fn open_input(
    h: &cpal::Host,
    wanted: &InputDevice,
    rate: u32,
    buffer: cpal::BufferSize,
    failed: Arc<AtomicBool>,
    xruns: Arc<AtomicU32>,
) -> Result<Option<(AudioInput, OutputEnd)>, String> {
    let d = match wanted {
        InputDevice::None => return Ok(None),
        InputDevice::Default => match h.default_input_device() {
            Some(d) => d,
            None => return Ok(None),
        },
        InputDevice::Named(n) => inputs(h)?
            .into_iter()
            .find_map(|(name, d)| (name == *n).then_some(d))
            .ok_or_else(|| format!("input device {n} is not available"))?,
    };
    let channels = d.default_input_config().map_err(|e| e.to_string())?.channels().max(1);
    let config = cpal::StreamConfig { channels, sample_rate: rate, buffer_size: buffer };
    let (mut from, to) = duplex(channels as usize, rate, MAX_FRAMES);
    let (frames, latency) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (f2, l2) = (frames.clone(), latency.clone());
    let mut promotion = Promotion::new(h, rate);
    let stream = d
        .build_input_stream::<f32, _, _>(
            config,
            move |data, info| {
                promotion.run();
                let ts = info.timestamp();
                assert_no_alloc::assert_no_alloc(|| from.push(data, ts.capture.as_nanos() as i64));
                f2.store((data.len() / channels as usize) as u32, Relaxed);
                l2.store(ts.callback.saturating_duration_since(ts.capture).as_micros() as u32, Relaxed);
            },
            move |e: cpal::Error| {
                if e.kind() == cpal::ErrorKind::Xrun {
                    xruns.fetch_add(1, Relaxed);
                } else {
                    failed.store(true, Relaxed);
                }
            },
            None,
        )
        .map_err(|e| format!("input: {e}"))?;
    stream.play().map_err(|e| format!("input: {e}"))?;
    let device = Labels::of(h).name(&d);
    Ok(Some((AudioInput { _stream: stream, device, channels, frames, declared_latency_us: latency }, to)))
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
    pub input: Option<AudioInput>,
    /// Why there is no input, when one was wanted.
    pub input_error: Option<String>,
    /// From the sound that comes in to the sound that goes out with it, in samples.
    pub round_trip: Arc<AtomicU32>,
    /// "Driver Error Compensation", in samples: what the declared latencies leave out.
    pub compensation: Arc<AtomicI32>,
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
        cpal::SupportedBufferSize::Range { min, max } if min < max => {
            wanted_buffer(&h, settings).map(|b| b.clamp(*min, *max))
        }
        _ => None,
    };
    let config = cpal::StreamConfig {
        channels,
        sample_rate: rate,
        buffer_size: buffer.map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed),
    };
    let mut engine = make_engine(rate);
    engine.set_pool(Pool::new(Arc::new(RealTime { rate })));
    let (frames, latency, load) =
        (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (failed, xruns) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
    let (f2, l2, ld2) = (frames.clone(), latency.clone(), load.clone());
    let (fa2, x2, x3) = (failed.clone(), xruns.clone(), xruns.clone());
    let ch = channels as usize;
    // The server keeps two blocks, and `cpal` does not pass on that it ran out.
    let silent_server = is_pulse(&h);
    let size = buffer.map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed);
    let input = open_input(&h, &settings.input, rate, size, failed.clone(), xruns.clone());
    let (input, input_error) = match input {
        Ok(i) => (i, None),
        Err(e) => (None, Some(e)),
    };
    let (input, mut from) = input.map_or((None, None), |(i, end)| (Some(i), Some(end)));
    let (round_trip, compensation) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicI32::new(0)));
    let (rt2, co2) = (round_trip.clone(), compensation.clone());
    let mut overload = Overload::default();
    let mut promotion = Promotion::new(&h, rate);
    let stream = d
        .build_output_stream::<f32, _, _>(
            config,
            move |out, info| {
                promotion.run();
                let start = Instant::now();
                let ts = info.timestamp();
                engine.output_latency = ts.playback.saturating_duration_since(ts.callback);
                assert_no_alloc::assert_no_alloc(|| {
                    if overload.render() {
                        nova_dsp::denormals::flush_to_zero(|| {
                            let Some(end) = &mut from else { return engine.process(out, ch) };
                            // The ring gives as many frames as the engine was made for.
                            for (k, part) in out.chunks_mut(MAX_FRAMES * ch).enumerate() {
                                let heard = (k * MAX_FRAMES) as i64 * 1_000_000_000 / i64::from(rate);
                                end.pull(part.len() / ch, ts.playback.as_nanos() as i64 + heard);
                                engine.input_lag = end.lag() + i64::from(co2.load(Relaxed));
                                engine.process_duplex(end.block(), end.channels(), part, ch);
                            }
                            rt2.store(end.lag().max(0) as u32, Relaxed);
                        });
                    } else {
                        out.fill(0.0);
                    }
                });
                let n = (out.len() / ch) as u32;
                f2.store(n, Relaxed);
                l2.store(engine.output_latency.as_micros() as u32, Relaxed);
                let period_us = n as u64 * 1_000_000 / rate as u64;
                if silent_server && start.elapsed().as_micros() as u64 > 2 * period_us {
                    x3.fetch_add(1, Relaxed);
                }
                overload.record(start.elapsed().as_micros() as i64, period_us as i64);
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
        device: Labels::of(&h).name(&d),
        rate,
        channels,
        buffer,
        frames,
        declared_latency_us: latency,
        load,
        failed,
        xruns,
        input,
        input_error,
        round_trip,
        compensation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_listed_once_and_monitors_are_not() {
        let ids =
            ["hw:CARD=UM1,DEV=0", "plughw:CARD=UM1,DEV=0", "dmix:CARD=UM1,DEV=0", "pipewire", "surround51:CARD=PCH"];
        let kept: Vec<_> = ids.into_iter().filter(|i| is_listed_alsa(i)).collect();
        assert_eq!(kept, ["plughw:CARD=UM1,DEV=0", "pipewire"]);
        assert!(is_monitor("bluez_output.1.a2dp-sink.monitor"));
        assert!(!is_monitor("alsa_input.usb-UM1.mono-fallback"));
    }

    #[test]
    fn overload_goes_silent_until_it_caught_up() {
        let mut o = Overload::default();
        // Twice too slow: 1 000 us late per block.
        let rendered = (0..101).take_while(|_| o.render().then(|| o.record(2_000, 1_000)).is_some()).count();
        assert_eq!(rendered, 51);
        let mut silent = 0;
        while !o.render() {
            o.record(0, 1_000);
            silent += 1;
        }
        assert_eq!(silent, 51);
        // A single late block is nothing, nor is a load just under the limit.
        o.record(50_000, 1_000);
        assert!(o.render());
        let mut o = Overload::default();
        assert!((0..10_000).all(|_| o.render() && {
            o.record(990, 1_000);
            true
        }));
    }
}
