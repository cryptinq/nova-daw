//! What Nova asks of a loaded plug-in, whatever its format.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

use crossbeam_queue::ArrayQueue;
use nova_core::midi::Message;
use nova_core::plugin::Blob;
use nova_engine::graph::Hosted;
use nova_engine::live::MidiEvent;

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub id: u32,
    pub name: String,
    pub unit: String,
    /// Normalized, like every value.
    pub default: f64,
    /// Number of steps between the ends, 0 for a continuous parameter.
    pub steps: u32,
    pub automatable: bool,
    /// Shown by the plug-in (a meter, say), not set by the host.
    pub read_only: bool,
    /// Chooses a program: it moves the other parameters.
    pub program: bool,
}

/// A gesture in the plug-in's own window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    Begin(u32),
    Value(u32, f64),
    End(u32),
}

/// What changed in a plug-in since the last [`Instance::poll`].
#[derive(Debug, Default)]
pub struct News {
    pub gestures: Vec<Gesture>,
    /// The latency or the outputs: the render plan is out of date.
    pub latency: bool,
    /// Values changed by the plug-in itself, a program change for example.
    pub values: bool,
    /// The list of parameters.
    pub params: bool,
    /// The space bar was pressed in the window, and the plug-in did not want it.
    pub space: bool,
}

/// A loaded plug-in, held by the interface thread. None of these methods makes the audio
/// thread wait; restoring a state gives a few silent blocks.
pub trait Instance: std::fmt::Debug {
    fn params(&self) -> &[Param];
    fn value(&self, id: u32) -> f64;
    /// A value the way the plug-in writes it.
    fn text(&self, id: u32, value: f64) -> String;
    fn set(&mut self, id: u32, value: f64);
    fn state(&self) -> Result<Blob, String>;
    fn restore(&mut self, state: &Blob) -> Result<(), String>;
    /// To call on every frame.
    fn poll(&mut self) -> News;
    fn hosted(&self) -> Arc<dyn Hosted>;
    /// Whether it has a second input for a side-chain.
    fn side_input(&self) -> bool;
    /// Prepares for another sample rate, or for rendering faster than real time.
    fn configure(&mut self, rate: u32, offline: bool) -> Result<(), String>;
    /// It produced invalid samples and is silent since.
    fn faulty(&self) -> bool;
    fn clear_fault(&mut self);
    fn has_editor(&self) -> bool;
    fn editor_open(&self) -> bool;
    /// `scale`: pixels per point, where windows do not scale by themselves. `at`: where the
    /// window was the last time.
    fn open_editor(&mut self, scale: f32, at: Option<(i32, i32)>) -> Result<(), String>;
    fn editor_position(&self) -> Option<(i32, i32)>;
    fn close_editor(&mut self);
    fn import_preset(&mut self, path: &Path) -> Result<(), String>;
    fn export_preset(&self, path: &Path) -> Result<(), String>;
}

/// What a plug-in that cannot process gives.
pub(crate) fn silence(out: [&mut [f32]; 2], aux: &mut [[Vec<f32>; 2]]) {
    out.into_iter().for_each(|c| c.fill(0.0));
    aux.iter_mut().flatten().for_each(|c| c.fill(0.0));
}

/// Keys a plug-in holds, a bit each, by channel.
#[derive(Debug, Default)]
pub(crate) struct Held([u128; 16]);

impl Held {
    pub fn note(&mut self, e: &MidiEvent) {
        let keys = &mut self.0[(e.channel & 15) as usize];
        match e.message {
            Message::On { key, .. } => *keys |= 1u128 << (key & 127),
            Message::Off { key, .. } => *keys &= !(1u128 << (key & 127)),
            _ => {}
        }
    }

    /// Lets go of every key: channel and key.
    pub fn release(&mut self) -> impl Iterator<Item = (u8, u8)> {
        let all = std::mem::take(&mut self.0);
        (0..16u8).flat_map(move |c| (0..128u8).filter(move |k| all[c as usize] & (1 << k) != 0).map(move |k| (c, k)))
    }
}

/// The part both threads see. Everything goes through queues and flags.
#[derive(Debug)]
pub(crate) struct Link {
    /// Values set by the interface, for the audio thread.
    pub sets: ArrayQueue<(u32, f64)>,
    pub gestures: ArrayQueue<Gesture>,
    /// Blocks processed, to know whether the plug-in runs at all.
    pub blocks: AtomicU32,
    pub latency: AtomicUsize,
    pub extra: AtomicUsize,
    pub fault: AtomicBool,
    /// A block was not processed: the plug-in may have missed the end of a note.
    pub missed: AtomicBool,
    /// Something waits for the interface thread.
    pub attention: AtomicBool,
}

impl Link {
    pub fn new() -> Link {
        Link {
            sets: ArrayQueue::new(4_096),
            gestures: ArrayQueue::new(4_096),
            blocks: AtomicU32::new(0),
            latency: AtomicUsize::new(0),
            extra: AtomicUsize::new(0),
            fault: AtomicBool::new(false),
            missed: AtomicBool::new(false),
            attention: AtomicBool::new(false),
        }
    }

    pub fn take_gestures(&self) -> Vec<Gesture> {
        std::iter::from_fn(|| self.gestures.pop()).collect()
    }

    /// Checks what a plug-in just produced. Invalid samples would spread to every track they
    /// reach and stay there: the plug-in is cut until the user turns it on again.
    pub fn check(&self, out: [&mut [f32]; 2]) {
        if out.iter().any(|c| c.iter().any(|s| !s.is_finite())) {
            self.fault.store(true, Release);
        }
        if self.fault.load(Acquire) {
            out.into_iter().for_each(|c| c.fill(0.0));
        }
    }
}
