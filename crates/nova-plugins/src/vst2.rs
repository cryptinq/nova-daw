//! VST2, through the corrected copy of `vst` in `vendor/vst`. Compiled with the `vst2` feature
//! only (`docs/architecture.md`, « Licences »).
//!
//! VST2 lets the interface set parameters, read the state and run the editor beside the audio
//! thread. Only `process` and what stops the plug-in need the lock.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex};

use nova_core::midi::Message;
use nova_core::plugin::{Blob, PluginFormat, PluginId};
use nova_engine::graph::{Block, CHUNK, Hosted, Processor, Transport};
use nova_engine::live::{MAX_EVENTS, SPARE};
use vst::api::{SmpteFrameRate, TimeInfo, TimeInfoFlags};
use vst::buffer::SendEventBuffer;
use vst::editor::Editor;
use vst::event::MidiEvent;
use vst::host::{Host, HostBuffer, PluginInstance, PluginLoader};
use vst::plugin::{Category, Plugin, PluginParameters};

use crate::catalog::Entry;
use crate::instance::{Gesture, Held, Instance, Link, News, Param, silence};
use crate::preset::{self, Content, Preset};

/// What the plug-in calls back, from any thread: only atomics and queues.
#[derive(Debug)]
struct Callbacks {
    link: Link,
    rate: AtomicU32,
    /// Fields of the transport, as bits.
    time: [AtomicU64; 8],
    signature: AtomicU32,
    flags: AtomicU32,
    /// Width and height the editor asks for, packed; negative when none.
    resize: AtomicI64,
    display: AtomicBool,
}

impl Callbacks {
    fn new(rate: u32) -> Callbacks {
        Callbacks {
            link: Link::new(),
            rate: AtomicU32::new(rate),
            time: Default::default(),
            signature: AtomicU32::new(4 << 8 | 4),
            flags: AtomicU32::new(0),
            resize: AtomicI64::new(-1),
            display: AtomicBool::new(false),
        }
    }

    fn set_time(&self, t: &Transport) {
        let (a, b) = t.cycle.unwrap_or_default();
        let values = [t.sample as f64, t.rate, t.position, t.bpm, t.bar, a, b];
        for (slot, v) in self.time.iter().zip(values) {
            slot.store(v.to_bits(), Relaxed);
        }
        self.signature.store((t.signature.0 as u32) << 8 | t.signature.1 as u32, Relaxed);
        let mut f = TimeInfoFlags::PPQ_POS_VALID
            | TimeInfoFlags::TEMPO_VALID
            | TimeInfoFlags::BARS_VALID
            | TimeInfoFlags::TIME_SIG_VALID;
        if t.playing {
            f |= TimeInfoFlags::TRANSPORT_PLAYING;
        }
        if t.cycle.is_some() {
            f |= TimeInfoFlags::TRANSPORT_CYCLE_ACTIVE | TimeInfoFlags::CYCLE_POS_VALID;
        }
        let was = TimeInfoFlags::from_bits_truncate(self.flags.load(Relaxed) as i32);
        if was.contains(TimeInfoFlags::TRANSPORT_PLAYING) != t.playing {
            f |= TimeInfoFlags::TRANSPORT_CHANGED;
        }
        self.flags.store(f.bits() as u32, Relaxed);
    }
}

impl Host for Callbacks {
    fn automate(&self, index: i32, value: f32) {
        let _ = self.link.gestures.push(Gesture::Value(index as u32, value as f64));
    }
    fn begin_edit(&self, index: i32) {
        let _ = self.link.gestures.push(Gesture::Begin(index as u32));
    }
    fn end_edit(&self, index: i32) {
        let _ = self.link.gestures.push(Gesture::End(index as u32));
    }
    fn get_info(&self) -> (isize, String, String) {
        (1, "Nova".into(), "Nova".into())
    }
    fn get_time_info(&self, _mask: i32) -> Option<TimeInfo> {
        let v = |i: usize| f64::from_bits(self.time[i].load(Relaxed));
        let signature = self.signature.load(Relaxed);
        Some(TimeInfo {
            sample_pos: v(0),
            sample_rate: v(1),
            nanoseconds: 0.0,
            ppq_pos: v(2),
            tempo: v(3),
            bar_start_pos: v(4),
            cycle_start_pos: v(5),
            cycle_end_pos: v(6),
            time_sig_numerator: (signature >> 8) as i32,
            time_sig_denominator: (signature & 0xFF) as i32,
            smpte_offset: 0,
            smpte_frame_rate: SmpteFrameRate::Smpte24fps,
            samples_to_next_clock: 0,
            flags: self.flags.load(Relaxed) as i32,
        })
    }
    fn get_block_size(&self) -> isize {
        CHUNK as isize
    }
    fn get_sample_rate(&self) -> f32 {
        self.rate.load(Relaxed) as f32
    }
    fn update_display(&self) {
        self.display.store(true, Release);
    }
    fn size_window(&self, width: i32, height: i32) -> bool {
        self.resize.store(((width.max(1) as i64) << 32) | height.max(1) as i64, Release);
        true
    }
    fn io_changed(&self) -> bool {
        self.link.attention.store(true, Release);
        true
    }
    fn can_do(&self, what: &str) -> bool {
        matches!(what, "sendVstEvents" | "sendVstMidiEvent" | "sizeWindow" | "sendVstTimeInfo" | "startStopProcess")
    }
}

struct Audio {
    plugin: PluginInstance,
    params: Arc<dyn PluginParameters>,
    inputs: Vec<Vec<f32>>,
    outputs: Vec<Vec<f32>>,
    pointers: HostBuffer<f32>,
    notes: SendEventBuffer,
    held: Held,
}

struct Shared {
    host: Arc<Callbacks>,
    audio: Mutex<Option<Audio>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vst2").field("host", &self.host).finish_non_exhaustive()
    }
}

// SAFETY: `Audio` holds the plug-in's pointer and event buffers whose raw pointers refer to
// their own heap memory. It is only reached through the mutex, and VST2 allows `process` and
// the interface's calls (parameters, state, editor) from two threads.
unsafe impl Send for Shared {}
// SAFETY: as above; the callbacks are atomics and queues.
unsafe impl Sync for Shared {}

#[derive(Debug)]
struct Handle(Arc<Shared>);

impl Hosted for Handle {
    fn latency(&self) -> usize {
        self.0.host.link.latency.load(Acquire)
    }
    fn extra_outputs(&self) -> usize {
        self.0.host.link.extra.load(Acquire)
    }
    fn processor(&self) -> Box<dyn Processor> {
        Box::new(Handle(self.0.clone()))
    }
}

impl Processor for Handle {
    fn process(&mut self, [l, r]: [&mut [f32]; 2], block: Block<'_>) {
        let (host, n) = (&self.0.host, l.len());
        let miss = |out, aux| {
            host.link.missed.store(true, Release);
            silence(out, aux);
        };
        let Ok(mut guard) = self.0.audio.try_lock() else { return miss([l, r], block.aux) };
        let Some(a) = guard.as_mut().filter(|_| !host.link.fault.load(Acquire)) else {
            return miss([l, r], block.aux);
        };
        // Inputs by pairs: the main one, then the side-chain. A single one gets the sum.
        let mono = a.inputs.len() == 1;
        for (c, ch) in a.inputs.iter_mut().enumerate() {
            ch.resize(n, 0.0);
            let from: Option<[&[f32]; 2]> = match c / 2 {
                0 => Some([l, r]),
                1 => block.side,
                _ => None,
            };
            match from {
                Some([a, b]) if mono => ch.iter_mut().zip(a.iter().zip(b)).for_each(|(o, (a, b))| *o = 0.5 * (a + b)),
                Some(s) => ch.copy_from_slice(s[c % 2]),
                None => ch.fill(0.0),
            }
        }
        for ch in &mut a.outputs {
            ch.resize(n, 0.0);
            ch.fill(0.0);
        }
        host.set_time(&block.transport);
        // VST2 has no place for a time: each parameter goes where the block ends.
        for (i, p) in block.params.iter().enumerate() {
            if block.params.get(i + 1).is_none_or(|n| n.id != p.id) {
                a.params.set_parameter(p.id as i32, p.value.clamp(0.0, 1.0) as f32);
            }
        }
        let again = block.fresh || host.link.missed.swap(false, AcqRel);
        if again || !block.events.is_empty() {
            let event = |message: Message, channel: u8, offset: usize| MidiEvent {
                data: message.bytes(channel).0,
                delta_frames: offset as i32,
                live: false,
                note_length: None,
                note_offset: None,
                detune: 0,
                note_off_velocity: if let Message::Off { velocity, .. } = message { velocity } else { 0 },
            };
            let mut held = if again { std::mem::take(&mut a.held) } else { Held::default() };
            let ends = held.release();
            let ends = ends.map(|(c, k)| event(Message::Off { key: k, velocity: 0 }, c, 0));
            block.events.iter().for_each(|e| a.held.note(e));
            let notes = block.events.iter().map(|e| event(e.message, e.channel, e.offset));
            a.notes.store_events(ends.chain(notes));
            a.plugin.process_events(a.notes.events());
        }
        // Every channel has `n` samples: `bind` cannot panic.
        a.plugin.process(&mut a.pointers.bind(&a.inputs, &mut a.outputs));
        let give = |pair: usize, [l, r]: [&mut [f32]; 2]| {
            match a.outputs.get(pair * 2..).unwrap_or_default() {
                [a, b, ..] => {
                    l.copy_from_slice(a);
                    r.copy_from_slice(b);
                }
                [a] => {
                    l.copy_from_slice(a);
                    r.copy_from_slice(a);
                }
                [] => {}
            }
            host.link.check([l, r]);
        };
        give(0, [l, r]);
        for (k, [l, r]) in block.aux.iter_mut().enumerate() {
            give(k + 1, [&mut l[..n], &mut r[..n]]);
        }
    }
}

struct Vst2 {
    name: String,
    uid: i32,
    version: i32,
    chunks: bool,
    shared: Arc<Shared>,
    /// Set and read beside the audio thread, as VST2 hosts do.
    values: Arc<dyn PluginParameters>,
    params: Vec<Param>,
    side_input: bool,
    editor: Option<Box<dyn Editor>>,
    #[cfg(target_os = "linux")]
    window: Option<crate::x11::Window>,
    #[cfg(target_os = "linux")]
    last_idle: std::time::Instant,
}

impl std::fmt::Debug for Vst2 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vst2").field("name", &self.name).finish_non_exhaustive()
    }
}

fn open(path: &Path, rate: u32) -> Result<(PluginInstance, Arc<Callbacks>), String> {
    let host = Arc::new(Callbacks::new(rate));
    let binary = if cfg!(target_os = "macos") {
        // The executable in the bundle.
        let dir = path.join("Contents/MacOS");
        let inside = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
        inside.filter_map(|e| Some(e.ok()?.path())).next().ok_or("empty bundle")?
    } else {
        path.to_owned()
    };
    let mut loader = PluginLoader::load(&binary, host.clone()).map_err(|e| e.to_string())?;
    let mut plugin = loader.instance().map_err(|e| e.to_string())?;
    plugin.init();
    Ok((plugin, host))
}

pub(crate) fn examine(path: &Path) -> Result<Vec<Entry>, String> {
    let (plugin, _) = open(path, 48_000)?;
    let info = plugin.get_info();
    if matches!(info.category, Category::Shell) {
        return Err("files that hold several VST2 plug-ins are not supported".to_owned());
    }
    let file = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let categories = match info.category {
        Category::Unknown | Category::Effect | Category::Synth | Category::Shell => Vec::new(),
        c => vec![format!("{c:?}")],
    };
    Ok(vec![Entry {
        id: PluginId {
            format: PluginFormat::Vst2,
            uid: format!("{:08x}", info.unique_id),
            name: if info.name.trim().is_empty() { file } else { info.name.trim().to_owned() },
            vendor: info.vendor.trim().to_owned(),
        },
        path: path.to_owned(),
        version: info.version.to_string(),
        // Some synthesizers only say so by taking no audio.
        instrument: matches!(info.category, Category::Synth) || (info.inputs == 0 && info.outputs > 0),
        categories,
    }])
}

pub(crate) fn load(entry: &Entry, rate: u32) -> Result<Box<dyn Instance>, String> {
    let (mut plugin, host) = open(&entry.path, rate)?;
    let info = plugin.get_info();
    plugin.set_sample_rate(rate as f32);
    plugin.set_block_size(CHUNK as i64);
    plugin.resume();
    let (inputs, outputs) = (info.inputs.max(0) as usize, info.outputs.max(0) as usize);
    let values = plugin.get_parameter_object();
    let editor = plugin.get_editor().filter(|_| cfg!(target_os = "linux"));
    let params = (0..info.parameters.max(0))
        .map(|i| Param {
            id: i as u32,
            name: values.get_parameter_name(i).trim().to_owned(),
            unit: values.get_parameter_label(i).trim().to_owned(),
            // VST2 does not tell: the value it starts with.
            default: values.get_parameter(i) as f64,
            steps: 0,
            automatable: values.can_be_automated(i),
            read_only: false,
            program: false,
        })
        .collect();
    host.link.latency.store(plugin.latency().max(0) as usize, Release);
    host.link.extra.store((outputs / 2).saturating_sub(1), Release);
    let audio = Audio {
        params: values.clone(),
        plugin,
        inputs: vec![vec![0.0; CHUNK]; inputs],
        outputs: vec![vec![0.0; CHUNK]; outputs],
        pointers: HostBuffer::new(inputs, outputs),
        notes: SendEventBuffer::new(MAX_EVENTS + SPARE + 2_048),
        held: Held::default(),
    };
    Ok(Box::new(Vst2 {
        name: entry.id.name.clone(),
        uid: info.unique_id,
        version: info.version,
        chunks: info.preset_chunks,
        shared: Arc::new(Shared { host, audio: Mutex::new(Some(audio)) }),
        values,
        params,
        side_input: inputs >= 4,
        editor,
        #[cfg(target_os = "linux")]
        window: None,
        #[cfg(target_os = "linux")]
        last_idle: std::time::Instant::now(),
    }))
}

impl Vst2 {
    fn with_plugin(&self, f: impl FnOnce(&mut PluginInstance)) {
        if let Some(a) = self.shared.audio.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            f(&mut a.plugin);
            self.shared.host.link.latency.store(a.plugin.latency().max(0) as usize, Release);
        }
    }

    fn capture(&self) -> Result<Preset, String> {
        let content = if self.chunks {
            Content::Chunk(self.values.get_bank_data())
        } else {
            Content::Params((0..self.params.len()).map(|i| self.values.get_parameter(i as i32)).collect())
        };
        if matches!(&content, Content::Chunk(c) if c.is_empty()) {
            return Err("the plug-in gave an empty state".to_owned());
        }
        Ok(Preset { uid: self.uid, version: self.version, bank: self.chunks, content })
    }

    fn apply(&mut self, p: &Preset) -> Result<(), String> {
        if p.uid != self.uid {
            return Err("this preset belongs to another plug-in".to_owned());
        }
        match &p.content {
            Content::Params(v) => {
                v.iter().zip(0..self.params.len()).for_each(|(v, i)| self.values.set_parameter(i as i32, *v))
            }
            Content::Chunk(c) => self.with_plugin(|_| {
                if p.bank {
                    self.values.load_bank_data(c);
                } else {
                    self.values.load_preset_data(c);
                }
            }),
        }
        Ok(())
    }
}

impl Instance for Vst2 {
    fn params(&self) -> &[Param] {
        &self.params
    }

    fn value(&self, id: u32) -> f64 {
        self.values.get_parameter(id as i32) as f64
    }

    /// VST2 only writes the current value.
    fn text(&self, id: u32, _value: f64) -> String {
        self.values.get_parameter_text(id as i32).trim().to_owned()
    }

    fn set(&mut self, id: u32, value: f64) {
        self.values.set_parameter(id as i32, value.clamp(0.0, 1.0) as f32);
    }

    fn state(&self) -> Result<Blob, String> {
        Ok(Blob(preset::write(&self.capture()?, &self.name, self.params.len()).into()))
    }

    fn restore(&mut self, state: &Blob) -> Result<(), String> {
        self.apply(&preset::read(&state.0)?)
    }

    fn poll(&mut self) -> News {
        let host = self.shared.host.clone();
        let mut news = News { gestures: host.link.take_gestures(), ..Default::default() };
        #[cfg(target_os = "linux")]
        if let (Some(w), Some(e)) = (&self.window, &mut self.editor) {
            if self.last_idle.elapsed().as_millis() >= 30 {
                self.last_idle = std::time::Instant::now();
                e.idle();
            }
            let size = host.resize.swap(-1, AcqRel);
            if size >= 0 {
                w.resize((size >> 32) as i32, size as i32);
            }
            let asked = w.events();
            news.space = asked.space;
            if asked.close {
                self.close_editor();
            }
        }
        if host.link.attention.swap(false, AcqRel) {
            let before = host.link.latency.load(Acquire);
            self.with_plugin(|_| {});
            news.latency = host.link.latency.load(Acquire) != before;
        }
        news.values = host.display.swap(false, AcqRel);
        news
    }

    fn hosted(&self) -> Arc<dyn Hosted> {
        Arc::new(Handle(self.shared.clone()))
    }

    fn side_input(&self) -> bool {
        self.side_input
    }

    fn configure(&mut self, rate: u32, _offline: bool) -> Result<(), String> {
        self.shared.host.rate.store(rate, Relaxed);
        self.with_plugin(|p| {
            p.suspend();
            p.set_sample_rate(rate as f32);
            p.resume();
        });
        Ok(())
    }

    fn faulty(&self) -> bool {
        self.shared.host.link.fault.load(Acquire)
    }

    fn clear_fault(&mut self) {
        if self.faulty() {
            self.with_plugin(|p| {
                p.suspend();
                p.resume();
            });
            self.shared.host.link.fault.store(false, Release);
        }
    }

    fn has_editor(&self) -> bool {
        self.editor.is_some()
    }

    #[cfg(target_os = "linux")]
    fn editor_open(&self) -> bool {
        self.window.is_some()
    }

    #[cfg(target_os = "linux")]
    fn open_editor(&mut self, _scale: f32, at: Option<(i32, i32)>) -> Result<(), String> {
        let Some(e) = self.editor.as_mut().filter(|_| self.window.is_none()) else { return Ok(()) };
        let w = crate::x11::Window::new(&self.name)?;
        if !e.open(w.id() as usize as *mut std::ffi::c_void) {
            return Err("the plug-in could not open its window".to_owned());
        }
        let (x, y) = e.size();
        w.resize(x, y);
        w.show(at);
        self.window = Some(w);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn editor_position(&self) -> Option<(i32, i32)> {
        self.window.as_ref().and_then(|w| w.position())
    }

    #[cfg(target_os = "linux")]
    fn close_editor(&mut self) {
        if let Some(w) = self.window.take() {
            if let Some(e) = &mut self.editor {
                e.close();
            }
            drop(w);
        }
    }

    // No window for VST2 editors elsewhere yet: `has_editor` says so.
    #[cfg(not(target_os = "linux"))]
    fn editor_open(&self) -> bool {
        false
    }
    #[cfg(not(target_os = "linux"))]
    fn open_editor(&mut self, _: f32, _: Option<(i32, i32)>) -> Result<(), String> {
        Err("VST2 editors only open under Linux".to_owned())
    }
    #[cfg(not(target_os = "linux"))]
    fn editor_position(&self) -> Option<(i32, i32)> {
        None
    }
    #[cfg(not(target_os = "linux"))]
    fn close_editor(&mut self) {}

    fn import_preset(&mut self, path: &Path) -> Result<(), String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        self.apply(&preset::read(&data)?)
    }

    /// `.fxb` for a bank, `.fxp` for the current program.
    fn export_preset(&self, path: &Path) -> Result<(), String> {
        let bank = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("fxb"));
        let mut p = self.capture()?;
        if self.chunks && !bank {
            p = Preset { bank: false, content: Content::Chunk(self.values.get_preset_data()), ..p };
        }
        std::fs::write(path, preset::write(&p, &self.name, self.params.len())).map_err(|e| e.to_string())
    }
}

impl Drop for Vst2 {
    fn drop(&mut self) {
        self.close_editor();
        // The plug-in ends here, on the interface thread, whatever the audio side still holds.
        let audio = self.shared.audio.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut a) = audio {
            a.plugin.suspend();
        }
    }
}
