//! VST3, through `vst3-host` (`vendor/vst3-host`, with the additions listed in its `NOVA.md`).
//!
//! The audio thread holds the plug-in's lock while it processes and only ever tries to take
//! it. The interface goes through the [`ControlLink`] and takes the lock for what stops the
//! plug-in anyway: a state to restore, a new latency.

use std::path::Path;
use std::sync::atomic::Ordering::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nova_core::midi::{ALL_NOTES_OFF, Message};
use nova_core::plugin::Blob;
use nova_engine::graph::{Block, CHUNK, Hosted, Processor};
use nova_engine::live::insert;
use vst3_host::Vst3Host;
use vst3_host::audio::{BusAudioBuffers, BusDirection, MediaType};
use vst3_host::midi::{MidiChannel, MidiEvent};
use vst3_host::plugin::{
    ControlLink, OutputEventConsumer, ParameterEdit, ParameterEditKind, Plugin, ProcessMode, TransportPosition,
};

use crate::catalog::Entry;
use crate::instance::{Gesture, Held, Instance, Link, News, Param, silence};

struct Audio {
    plugin: Arc<Mutex<Plugin>>,
    buffers: BusAudioBuffers,
    held: Held,
    /// The notes the plug-in makes, in the order it gives them.
    made: Option<OutputEventConsumer>,
}

struct Shared {
    link: Link,
    /// Emptied when the instance goes, so that the plug-in ends on the interface thread
    /// whatever the audio side still holds.
    audio: Mutex<Option<Audio>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vst3").field("link", &self.link).finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct Handle(Arc<Shared>);

impl Hosted for Handle {
    fn latency(&self) -> usize {
        self.0.link.latency.load(Acquire)
    }
    fn extra_outputs(&self) -> usize {
        self.0.link.extra.load(Acquire)
    }
    fn processor(&self) -> Box<dyn Processor> {
        Box::new(Handle(self.0.clone()))
    }
}

impl Processor for Handle {
    fn process(&mut self, [l, r]: [&mut [f32]; 2], block: Block<'_>) {
        let link = &self.0.link;
        // Refused only while the interface restores a state or ends the plug-in.
        let miss = |out, aux| {
            link.missed.store(true, Release);
            silence(out, aux);
        };
        let Ok(mut guard) = self.0.audio.try_lock() else { return miss([l, r], block.aux) };
        let Some(Audio { plugin, buffers, held, made }) = guard.as_mut() else { return miss([l, r], block.aux) };
        let Ok(mut plugin) = plugin.try_lock() else { return miss([l, r], block.aux) };
        if link.fault.load(Acquire) {
            // The notes it was making have nobody left to end them.
            for channel in 0..16 {
                let message = Message::Control { controller: ALL_NOTES_OFF, value: 0 };
                insert(block.out, nova_engine::live::MidiEvent { offset: 0, channel, message });
            }
            return miss([l, r], block.aux);
        }
        let n = l.len();
        for (b, bus) in buffers.inputs.iter_mut().enumerate() {
            let mono = bus.channels.len() == 1;
            for (c, ch) in bus.channels.iter_mut().enumerate() {
                // Within the capacity reserved: nothing is allocated.
                ch.resize(n, 0.0);
                let from: Option<[&[f32]; 2]> = match b {
                    0 => Some([l, r]),
                    1 => block.side,
                    _ => None,
                };
                match from {
                    Some([a, b]) if mono => {
                        ch.iter_mut().zip(a.iter().zip(b)).for_each(|(o, (a, b))| *o = 0.5 * (a + b))
                    }
                    Some(s) if c < 2 => ch.copy_from_slice(s[c]),
                    _ => ch.fill(0.0),
                }
            }
        }
        for ch in buffers.outputs.iter_mut().flat_map(|b| &mut b.channels) {
            ch.resize(n, 0.0);
            ch.fill(0.0);
        }
        // Errors here mean an ended plug-in, which `process` reports as well.
        let t = block.transport;
        if t.bpm > 0.0 {
            let _ = plugin.set_tempo(t.bpm);
        }
        let _ = plugin.set_time_signature(t.signature.0 as i32, (t.signature.1 as i32).min(16));
        let _ = plugin.set_playing(t.playing);
        let _ = plugin.set_transport_position(TransportPosition { samples: t.sample, quarter_notes: t.position });
        let _ = plugin.set_song_context(t.bar, t.cycle);
        while let Some((id, v)) = link.sets.pop() {
            let _ = plugin.set_parameter_at(id, v, 0);
        }
        for p in block.params {
            let _ = plugin.set_parameter_at(p.id, p.value.clamp(0.0, 1.0), p.offset as i32);
        }
        if block.fresh || link.missed.swap(false, AcqRel) {
            for (channel, note) in held.release() {
                if let Some(channel) = MidiChannel::from_index(channel) {
                    let _ = plugin.send_midi_event_at(MidiEvent::NoteOff { channel, note, velocity: 0 }, 0);
                }
            }
        }
        for e in block.events {
            held.note(e);
            let Some(channel) = MidiChannel::from_index(e.channel) else { continue };
            let event = match e.message {
                Message::On { key, velocity } => MidiEvent::NoteOn { channel, note: key, velocity },
                Message::Off { key, velocity } => MidiEvent::NoteOff { channel, note: key, velocity },
                Message::Control { controller, value } => MidiEvent::ControlChange { channel, controller, value },
                Message::Bend(value) => MidiEvent::PitchBend { channel, value },
                Message::Pressure(pressure) => MidiEvent::ChannelAftertouch { channel, pressure },
                Message::KeyPressure { key, value } => {
                    MidiEvent::PolyAftertouch { channel, note: key, pressure: value }
                }
            };
            let _ = plugin.send_midi_event_at(event, e.offset as i32);
        }
        if plugin.process_bus_audio(buffers).is_err() {
            drop(plugin);
            return silence([l, r], block.aux);
        }
        while let Some(e) = made.as_ref().and_then(OutputEventConsumer::pop) {
            if let Some((channel, message)) = e.to_midi().and_then(message) {
                let offset = (e.sample_offset.max(0) as usize).min(n.saturating_sub(1));
                insert(block.out, nova_engine::live::MidiEvent { offset, channel, message });
            }
        }
        link.blocks.fetch_add(1, Release);
        plugin.drain_heard_parameter_edits(|_, e| {
            if let Some(g) = gesture(e) {
                let _ = link.gestures.push(g);
            }
        });
        if plugin.take_waiting_messages() {
            link.attention.store(true, Release);
        }
        let give = |bus: usize, [l, r]: [&mut [f32]; 2]| {
            match buffers.outputs.get(bus).map(|b| b.channels.as_slice()) {
                Some([a, b, ..]) => {
                    l.copy_from_slice(a);
                    r.copy_from_slice(b);
                }
                Some([a]) => {
                    l.copy_from_slice(a);
                    r.copy_from_slice(a);
                }
                // No output at all (an analyser): the audio passes.
                _ => {}
            }
            link.check([l, r]);
        };
        give(0, [l, r]);
        for (k, [l, r]) in block.aux.iter_mut().enumerate() {
            give(k + 1, [&mut l[..n], &mut r[..n]]);
        }
    }
}

/// What a plug-in plays, for the tracks that listen to it.
fn message(e: MidiEvent) -> Option<(u8, Message)> {
    let (channel, message) = match e {
        // Started, however softly: a velocity of zero would be an end.
        MidiEvent::NoteOn { channel, note, velocity } => {
            (channel, Message::On { key: note, velocity: velocity.max(1) })
        }
        MidiEvent::NoteOff { channel, note, velocity } => (channel, Message::Off { key: note, velocity }),
        MidiEvent::ControlChange { channel, controller, value } => (channel, Message::Control { controller, value }),
        MidiEvent::PitchBend { channel, value } => (channel, Message::Bend(value)),
        MidiEvent::ChannelAftertouch { channel, pressure } => (channel, Message::Pressure(pressure)),
        MidiEvent::PolyAftertouch { channel, note, pressure } => {
            (channel, Message::KeyPressure { key: note, value: pressure })
        }
        _ => return None,
    };
    Some((channel.as_index(), message))
}

fn gesture(e: &ParameterEdit) -> Option<Gesture> {
    Some(match (&e.kind, e.value) {
        (ParameterEditKind::ValueChange, Some(v)) => Gesture::Value(e.id, v),
        (ParameterEditKind::BeginGesture, _) => Gesture::Begin(e.id),
        (ParameterEditKind::EndGesture, _) => Gesture::End(e.id),
        _ => return None,
    })
}

/// Without a block for this long, the plug-in is not running: the device is off, or the audio.
const STOPPED: Duration = Duration::from_millis(200);

#[cfg(target_os = "linux")]
type Window = crate::x11::Window;
#[cfg(not(target_os = "linux"))]
type Window = vst3_host::PluginWindow;

pub(crate) struct Vst3 {
    name: String,
    shared: Arc<Shared>,
    plugin: Option<Arc<Mutex<Plugin>>>,
    control: ControlLink,
    params: Vec<Param>,
    window: Option<Window>,
    side_input: bool,
    /// Blocks processed at the last poll that saw a new one, and when.
    ran: (u32, Instant),
    /// Keeps the module's host context for as long as the plug-in.
    _host: Vst3Host,
}

impl std::fmt::Debug for Vst3 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vst3").field("name", &self.name).finish_non_exhaustive()
    }
}

fn text(e: vst3_host::Error) -> String {
    e.to_string()
}

/// `ParameterInfo::ParameterFlags`.
const IS_HIDDEN: u32 = 1 << 4;
const IS_PROGRAM_CHANGE: u32 = 1 << 15;

fn list(control: &ControlLink) -> Vec<Param> {
    let all = control.parameters().unwrap_or_default();
    all.into_iter()
        .filter(|p| !p.is_bypass && p.flags & IS_HIDDEN == 0)
        .map(|p| Param {
            id: p.id,
            name: p.name,
            unit: p.unit,
            default: p.default,
            steps: p.step_count.max(0) as u32,
            automatable: p.can_automate,
            read_only: p.is_read_only,
            program: p.flags & IS_PROGRAM_CHANGE != 0,
        })
        .collect()
}

/// Buses can only be turned on while the plug-in is stopped: all are, from the start.
fn start(plugin: &mut Plugin) -> Result<BusAudioBuffers, String> {
    let layout = plugin.audio_bus_layout().map_err(text)?;
    for (dir, buses) in [(BusDirection::Input, &layout.inputs), (BusDirection::Output, &layout.outputs)] {
        for (i, _) in buses.iter().enumerate().filter(|(_, b)| !b.active) {
            plugin.set_bus_active(MediaType::Audio, dir, i as i32, true).map_err(text)?;
        }
    }
    plugin.reserve_output_parameters(256, 64).map_err(text)?;
    plugin.capture_parameter_edits(1_024).map_err(text)?;
    plugin.start_processing().map_err(text)?;
    plugin.create_bus_audio_buffers(CHUNK).map_err(text)
}

pub(crate) fn load(entry: &Entry, rate: u32) -> Result<Box<dyn Instance>, String> {
    let mut host = Vst3Host::builder().sample_rate(rate as f64).block_size(CHUNK).build().map_err(text)?;
    let mut plugin = host.load_plugin_class(&entry.path, &entry.id.uid).map_err(text)?;
    let buffers = start(&mut plugin)?;
    let control = plugin.control_link().ok_or("no control link")?;
    let link = Link::new();
    link.latency.store(plugin.latency_samples() as usize, Release);
    link.extra.store(buffers.outputs.len().saturating_sub(1), Release);
    let side_input = buffers.inputs.len() > 1;
    let made = plugin.output_event_handle();
    let plugin = Arc::new(Mutex::new(plugin));
    let audio = Mutex::new(Some(Audio { plugin: plugin.clone(), buffers, held: Held::default(), made }));
    Ok(Box::new(Vst3 {
        name: entry.id.name.clone(),
        shared: Arc::new(Shared { link, audio }),
        params: list(&control),
        plugin: Some(plugin),
        control,
        window: None,
        side_input,
        ran: (0, Instant::now()),
        _host: host,
    }))
}

impl Vst3 {
    /// Runs `f` with the plug-in taken from the audio thread, then notes what it changed.
    fn with_plugin(&mut self, f: impl FnOnce(&mut Plugin) -> Result<(), String>) -> Result<(), String> {
        let plugin = self.plugin.as_ref().ok_or("ended")?;
        let mut p = plugin.lock().unwrap_or_else(|e| e.into_inner());
        let r = f(&mut p);
        self.shared.link.latency.store(p.latency_samples() as usize, Release);
        r
    }

    fn rebuild_buffers(&mut self) -> Result<(), String> {
        let Some(plugin) = &self.plugin else { return Ok(()) };
        // Same order as the audio thread.
        let mut audio = self.shared.audio.lock().unwrap_or_else(|e| e.into_inner());
        let p = plugin.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = audio.as_mut() {
            a.buffers = p.create_bus_audio_buffers(CHUNK).map_err(text)?;
            self.shared.link.extra.store(a.buffers.outputs.len().saturating_sub(1), Release);
        }
        Ok(())
    }
}

impl Instance for Vst3 {
    fn params(&self) -> &[Param] {
        &self.params
    }

    fn value(&self, id: u32) -> f64 {
        self.control.parameter(id).unwrap_or(0.0)
    }

    fn text(&self, id: u32, value: f64) -> String {
        self.control.format_parameter(id, value).unwrap_or_else(|_| format!("{value:.2}"))
    }

    fn set(&mut self, id: u32, value: f64) {
        let value = value.clamp(0.0, 1.0);
        let _ = self.control.set_controller_parameter(id, value);
        // The newest value matters: with no device running, the oldest is dropped.
        self.shared.link.sets.force_push((id, value));
    }

    fn state(&self) -> Result<Blob, String> {
        self.control.save_state().map(|v| Blob(v.into())).map_err(text)
    }

    fn restore(&mut self, state: &Blob) -> Result<(), String> {
        while self.shared.link.sets.pop().is_some() {}
        self.with_plugin(|p| p.load_state(&state.0).map_err(text))
    }

    fn poll(&mut self) -> News {
        self.control.service();
        let mut news = News { gestures: self.shared.link.take_gestures(), ..Default::default() };
        let blocks = self.shared.link.blocks.load(Acquire);
        if blocks != self.ran.0 {
            self.ran = (blocks, Instant::now());
        } else if self.ran.1.elapsed() > STOPPED {
            // The gestures come with the blocks: with none, they are taken here.
            if let Some(mut p) = self.plugin.as_ref().and_then(|p| p.try_lock().ok()) {
                news.gestures.extend(p.take_parameter_edits().iter().filter_map(gesture));
            }
        }
        if let Some(w) = &self.window {
            #[cfg(target_os = "linux")]
            let closed = {
                self.control.service_run_loop();
                if let Some((x, y)) = self.control.take_editor_resize_request() {
                    w.resize(x, y);
                }
                let asked = w.events();
                news.space = asked.space;
                asked.close
            };
            #[cfg(not(target_os = "linux"))]
            let closed = {
                let _ = w.service_platform_events();
                w.closed_by_user()
            };
            if closed {
                self.close_editor();
            }
        }
        // Drained so that the queue never refuses.
        self.control.take_host_notifications();
        let mut flags = self.control.take_restart_flags();
        let waiting = self.shared.link.attention.swap(false, AcqRel);
        if waiting || flags.latency_changed() || flags.io_changed() || flags.reload_component() {
            let mut more = flags;
            let _ = self.with_plugin(|p| {
                more = p.service_host_requests().map_err(text)?;
                Ok(())
            });
            news.latency = flags.latency_changed() || more.latency_changed();
            if flags.io_changed() || more.io_changed() {
                news.latency = true;
                let _ = self.rebuild_buffers();
            }
            if more.param_titles_changed() || more.param_values_changed() {
                flags = more;
            }
        }
        news.values = flags.param_values_changed();
        if flags.param_titles_changed() || flags.reload_component() {
            self.params = list(&self.control);
            news.params = true;
        }
        news
    }

    fn hosted(&self) -> Arc<dyn Hosted> {
        Arc::new(Handle(self.shared.clone()))
    }

    fn side_input(&self) -> bool {
        self.side_input
    }

    fn configure(&mut self, rate: u32, offline: bool) -> Result<(), String> {
        self.with_plugin(|p| {
            p.stop_processing().map_err(text)?;
            let mode = if offline { ProcessMode::Offline } else { ProcessMode::Realtime };
            let r = p.reconfigure(rate as f64, CHUNK).and_then(|()| p.set_process_mode(mode)).map_err(text);
            p.start_processing().map_err(text)?;
            r
        })?;
        self.rebuild_buffers()
    }

    fn faulty(&self) -> bool {
        self.shared.link.fault.load(Acquire)
    }

    fn clear_fault(&mut self) {
        if self.faulty() {
            // Its filters hold invalid values: start again from silence.
            let _ = self.with_plugin(|p| {
                p.stop_processing().map_err(text)?;
                p.start_processing().map_err(text)
            });
            self.shared.link.fault.store(false, Release);
        }
    }

    fn has_editor(&self) -> bool {
        self.control.has_editor()
    }

    fn editor_open(&self) -> bool {
        self.window.is_some()
    }

    #[cfg(target_os = "linux")]
    fn open_editor(&mut self, scale: f32, at: Option<(i32, i32)>) -> Result<(), String> {
        if self.window.is_some() {
            return Ok(());
        }
        let w = Window::new(&self.name)?;
        let _ = self.control.set_editor_scale_factor(scale);
        self.control.open_editor(vst3_host::plugin::WindowHandle::from_x11(w.id())).map_err(text)?;
        if let Some(Ok((x, y))) = self.control.editor_size() {
            w.resize(x, y);
        }
        w.show(at);
        self.window = Some(w);
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    fn open_editor(&mut self, _scale: f32, _at: Option<(i32, i32)>) -> Result<(), String> {
        if self.window.is_some() {
            return Ok(());
        }
        let plugin = self.plugin.clone().ok_or("ended")?;
        let mut w = Window::with_link(plugin, Some((self.control.clone(), self.name.clone())));
        w.open().map_err(text)?;
        self.window = Some(w);
        Ok(())
    }

    fn editor_position(&self) -> Option<(i32, i32)> {
        #[cfg(target_os = "linux")]
        return self.window.as_ref().and_then(|w| w.position());
        #[cfg(not(target_os = "linux"))]
        None
    }

    fn close_editor(&mut self) {
        // The view goes before the window it sits in.
        #[cfg(target_os = "linux")]
        if self.window.is_some() {
            let _ = self.control.close_editor();
        }
        #[cfg(not(target_os = "linux"))]
        if let Some(w) = &mut self.window {
            w.close();
        }
        self.window = None;
    }

    fn import_preset(&mut self, path: &Path) -> Result<(), String> {
        while self.shared.link.sets.pop().is_some() {}
        self.with_plugin(|p| p.load_vstpreset(path).map_err(text))
    }

    fn export_preset(&self, path: &Path) -> Result<(), String> {
        self.control.save_vstpreset(path).map_err(text)
    }
}

impl Drop for Vst3 {
    fn drop(&mut self) {
        self.close_editor();
        // Waits for the block being processed, at most.
        let audio = self.shared.audio.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(audio);
        if let Some(p) = self.plugin.take() {
            let _ = p.lock().unwrap_or_else(|e| e.into_inner()).stop_processing();
        }
    }
}
