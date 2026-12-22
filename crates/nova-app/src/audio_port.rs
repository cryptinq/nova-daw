//! The interface's view of the audio device, backed by `nova-io`.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use nova_engine::capture::Entry;
use nova_engine::live::LiveEvent;
use nova_engine::plan::PlanUpdate;
use nova_engine::realtime::{Command, EngineHandle, engine};
use nova_engine::render::Status;
use nova_io::audio::{self, AudioOutput, AudioSettings};
use nova_io::midi::{MidiPorts, Wanted};
use nova_io::tape::{Reel, Setup, Tape};
use nova_ui::app::{AudioChoice, AudioPort, DeviceCaps, DeviceStatus, InputStatus};

#[derive(Debug, Default)]
pub struct LiveAudio {
    out: Option<AudioOutput>,
    handle: Option<EngineHandle>,
    choice: AudioChoice,
    last: Status,
    error: Option<String>,
    midi: MidiPorts,
    tape: Option<Tape>,
    setup: Setup,
    /// Files of the engine before this one.
    kept: Vec<Reel>,
}

fn settings(c: &AudioChoice) -> AudioSettings {
    AudioSettings {
        host: c.host.clone(),
        output: c.output.clone(),
        input: c.input.clone(),
        rate: c.rate,
        buffer: c.buffer,
    }
}

impl LiveAudio {
    /// Opens the device for `choice`; on failure audio stays off and the error is kept.
    /// Where the window can be woken from.
    pub fn midi_wakes(&self, wake: nova_io::midi::Wake) {
        self.midi.wake_with(wake);
    }

    pub fn open(choice: AudioChoice, plan: &dyn Fn(u32) -> PlanUpdate) -> LiveAudio {
        let mut a = LiveAudio { choice, ..Default::default() };
        let Err(e) = a.start(&Status::default(), plan) else { return a };
        // The device may be gone, or saved when another driver was the default one.
        let named = a.choice.output.is_some();
        if named {
            a.choice = AudioChoice { host: a.choice.host.take(), ..Default::default() };
        }
        let other = named && a.start(&Status::default(), plan).is_ok();
        // Without a driver, the name was not one the user chose from this list.
        a.error = (!other || a.choice.host.is_some()).then_some(e);
        a
    }

    fn start(&mut self, resume: &Status, plan: &dyn Fn(u32) -> PlanUpdate) -> Result<(), String> {
        let mut handle = None;
        let out = audio::open(&settings(&self.choice), |rate| {
            let (mut eng, h) = engine(plan(rate));
            eng.restore(resume);
            handle = Some(h);
            eng
        })?;
        if let Some((live, sent)) = handle.as_mut().and_then(EngineHandle::take_midi) {
            self.midi.attach(live, sent);
        }
        self.tape =
            handle.as_mut().and_then(EngineHandle::take_tape).map(|t| Tape::start(t, out.rate, self.setup.clone()));
        self.out = Some(out);
        self.handle = handle;
        self.error = None;
        Ok(())
    }

    fn stop(&mut self) -> Status {
        let st = self.status();
        // The stream owns the engine: drop it first, then free what the engine handed back.
        self.out = None;
        if let Some(h) = &mut self.handle {
            h.collect();
        }
        self.handle = None;
        if let Some(mut t) = self.tape.take() {
            t.close();
            self.kept = t.lock().reels();
        }
        st
    }
}

impl AudioPort for LiveAudio {
    fn send(&mut self, cmd: Command) -> bool {
        self.handle.as_mut().is_some_and(|h| h.send(cmd))
    }

    fn status(&mut self) -> Status {
        if let Some(h) = &mut self.handle {
            self.last = h.status();
        }
        self.last
    }

    fn collect(&mut self) {
        if let Some(h) = &mut self.handle {
            h.collect();
        }
    }

    fn device(&self) -> Option<DeviceStatus> {
        let o = self.out.as_ref()?;
        Some(DeviceStatus {
            host: o.host.clone(),
            device: o.device.clone(),
            rate: o.rate,
            channels: o.channels,
            buffer: o.buffer,
            frames: o.frames.load(Relaxed),
            output_latency_us: o.declared_latency_us.load(Relaxed),
            load: o.load.load(Relaxed) as f32 / 1000.0,
            dropouts: o.xruns.load(Relaxed),
            input: o.input.as_ref().map(|i| InputStatus {
                device: i.device.clone(),
                channels: i.channels,
                frames: i.frames.load(Relaxed),
                latency_us: i.declared_latency_us.load(Relaxed),
                round_trip: o.round_trip.load(Relaxed),
            }),
            input_error: o.input_error.clone(),
            error: o.failed.load(Relaxed).then(|| "the device stopped".to_owned()).or_else(|| self.error.clone()),
        })
    }

    fn hosts(&self) -> Vec<String> {
        audio::hosts()
    }

    fn outputs(&self, host: &str) -> Result<(Vec<String>, Option<String>), String> {
        let info = audio::host_info(Some(host))?;
        Ok((info.outputs, info.default_output))
    }

    fn inputs(&self, host: &str) -> Result<(Vec<String>, Option<String>), String> {
        let info = audio::host_info(Some(host))?;
        Ok((info.inputs, info.default_input))
    }

    fn input_peak(&self, channel: usize) -> f32 {
        self.handle.as_ref().map_or(0.0, |h| h.input_peaks().take(channel))
    }

    fn set_recording(&mut self, setup: &Setup, error: i32) {
        if self.setup != *setup {
            self.setup = setup.clone();
            if let Some(t) = &self.tape {
                t.lock().setup = setup.clone();
            }
        }
        if let Some(o) = &self.out {
            o.compensation.store(error, Relaxed);
        }
    }

    fn reels(&mut self) -> Vec<Reel> {
        let reels = self.tape.as_ref().map(|t| t.lock().reels()).unwrap_or_default();
        if reels.is_empty() { std::mem::take(&mut self.kept) } else { reels }
    }

    fn take_ended(&self) -> Option<i64> {
        self.tape.as_ref()?.lock().ended()
    }

    fn tape_error(&mut self) -> Option<String> {
        self.tape.as_ref()?.lock().take_error()
    }

    fn caps(&self, choice: &AudioChoice) -> Result<DeviceCaps, String> {
        let mut s = settings(choice);
        if s.host.is_none() {
            s.host = self.out.as_ref().map(|o| o.host.clone());
        }
        let c = audio::device_caps(&s)?;
        Ok(DeviceCaps { rates: c.rates, buffer: c.buffer })
    }

    fn apply(&mut self, choice: AudioChoice, plan: &dyn Fn(u32) -> PlanUpdate) -> Result<(), String> {
        let resume = self.stop();
        let previous = std::mem::replace(&mut self.choice, choice);
        match self.start(&resume, plan) {
            Ok(()) => Ok(()),
            Err(e) => {
                self.choice = previous;
                if let Err(e2) = self.start(&resume, plan) {
                    self.error = Some(e2);
                }
                Err(e)
            }
        }
    }

    fn choice(&self) -> AudioChoice {
        self.choice.clone()
    }

    fn play(&mut self, e: LiveEvent) -> bool {
        self.midi.play(e)
    }

    fn midi_ports(&self) -> (Vec<String>, Vec<String>) {
        (self.midi.inputs(), self.midi.outputs())
    }

    fn midi_names(&self) -> Arc<[String]> {
        self.midi.names()
    }

    fn next_logged(&mut self) -> Option<Entry> {
        self.handle.as_mut()?.next_logged()
    }

    fn want_midi(&mut self, wanted: &Wanted) {
        self.midi.set_wanted(wanted);
    }

    fn remote(&mut self) -> Vec<(u8, nova_core::midi::Message)> {
        self.midi.remote()
    }

    fn sync(&mut self) -> Vec<(std::time::Instant, nova_core::sync::Sync)> {
        self.midi.sync()
    }

    fn feedback(&mut self, channel: u8, m: nova_core::midi::Message) {
        self.midi.feedback(channel, m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_engine::plan::RenderPlan;
    use nova_io::audio::InputDevice;

    /// Needs a sound server: run by hand.
    #[test]
    #[ignore = "needs a sound server"]
    fn a_device_that_is_gone_is_replaced_by_the_default_one() {
        let plan = |rate| PlanUpdate::fresh(RenderPlan::compile(&nova_core::project::Project::default(), rate));
        let gone = |host: Option<&str>| AudioChoice {
            host: host.map(Into::into),
            output: Some("PipeWire Sound Server".into()),
            input: InputDevice::None,
            ..Default::default()
        };
        // Saved without a driver, when another one was the default: nothing to tell.
        let a = LiveAudio::open(gone(None), &plan);
        assert_eq!(a.choice(), AudioChoice::default());
        assert_eq!(a.device().expect("the default device plays").error, None);
        // Chosen by name from this driver: the user is told.
        let a = LiveAudio::open(gone(Some("PulseAudio")), &plan);
        assert_eq!(a.choice().output, None);
        assert!(a.device().expect("the default device plays").error.is_some());
    }
}
