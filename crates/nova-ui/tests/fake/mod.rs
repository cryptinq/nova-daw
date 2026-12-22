//! A plug-in made for the tests: its first parameter is its gain, its extra output carries the
//! input, and the test moves its controls as if in its window.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use nova_core::plugin::{Blob, PluginFormat, PluginId};
use nova_engine::graph::{Block, Hosted, Processor};
use nova_plugins::catalog::{Catalog, Entry};
use nova_plugins::instance::{Gesture, Instance, News, Param};
use nova_plugins::rack::Rack;

pub fn id(name: &str) -> PluginId {
    PluginId { format: PluginFormat::Vst3, uid: name.into(), name: name.into(), vendor: "Test".into() }
}

pub fn catalog() -> Catalog {
    let mut c = Catalog::default();
    for (name, instrument) in [("Color Box", false), ("Many Knobs", false), ("Test Synth", true)] {
        let path = std::path::PathBuf::from(format!("/nowhere/{name}.vst3"));
        let entry =
            Entry { id: id(name), path: path.clone(), version: "1".into(), instrument, categories: vec!["EQ".into()] };
        c.insert(path, Ok(vec![entry]));
    }
    c
}

/// What the test does in the plug-in's window, by plug-in name.
pub type Hands = Rc<RefCell<Vec<(String, Gesture)>>>;

pub fn rack(hands: &Hands) -> Rack {
    let hands = hands.clone();
    Rack::new(Box::new(move |catalog, id, _| {
        let entry = catalog.find(id).ok_or(nova_plugins::rack::Trouble::Missing)?;
        Ok(Box::new(Fake::new(&entry.id.name, hands.clone())))
    }))
}

#[derive(Debug)]
struct Fake {
    name: String,
    params: Vec<Param>,
    values: Vec<f64>,
    gain: Arc<AtomicU32>,
    open: bool,
    hands: Hands,
}

impl Fake {
    fn new(name: &str, hands: Hands) -> Fake {
        let count = if name == "Many Knobs" { 200 } else { 14 };
        let names = ["Gain", "Frequency", "Resonance", "Mode"];
        let params: Vec<Param> = (0..count)
            .map(|i| Param {
                id: i,
                name: names.get(i as usize).map_or(format!("Parameter {i}"), |n| n.to_string()),
                unit: if i == 1 { "Hz".into() } else { String::new() },
                default: 1.0 / (1 + i) as f64,
                steps: if i == 3 { 2 } else { 0 },
                automatable: true,
                read_only: false,
                program: false,
            })
            .collect();
        let values = params.iter().map(|p| p.default).collect();
        let gain = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        Fake { name: name.into(), params, values, gain, open: false, hands }
    }
}

impl Instance for Fake {
    fn params(&self) -> &[Param] {
        &self.params
    }
    fn value(&self, id: u32) -> f64 {
        self.values[id as usize]
    }
    fn text(&self, id: u32, value: f64) -> String {
        if id == 1 { format!("{:.0}", 20.0 * 1000f64.powf(value)) } else { format!("{:.1} %", value * 100.0) }
    }
    fn set(&mut self, id: u32, value: f64) {
        self.values[id as usize] = value;
        self.gain.store((self.values[0] as f32).to_bits(), Relaxed);
    }
    fn state(&self) -> Result<Blob, String> {
        Ok(Blob(self.values.iter().flat_map(|v| v.to_le_bytes()).collect()))
    }
    fn restore(&mut self, state: &Blob) -> Result<(), String> {
        for (i, b) in state.0.as_chunks::<8>().0.iter().enumerate() {
            self.set(i as u32, f64::from_le_bytes(*b));
        }
        Ok(())
    }
    fn poll(&mut self) -> News {
        let mut news = News::default();
        let name = self.name.clone();
        let mut hands = self.hands.borrow_mut();
        news.gestures = hands.extract_if(.., |(n, _)| *n == name).map(|(_, g)| g).collect();
        drop(hands);
        for g in &news.gestures {
            if let Gesture::Value(k, v) = g {
                self.set(*k, *v);
            }
        }
        news
    }
    fn hosted(&self) -> Arc<dyn Hosted> {
        Arc::new(Audio(self.gain.clone()))
    }
    fn side_input(&self) -> bool {
        self.name == "Color Box"
    }
    fn configure(&mut self, _: u32, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn faulty(&self) -> bool {
        false
    }
    fn clear_fault(&mut self) {}
    fn has_editor(&self) -> bool {
        true
    }
    fn editor_open(&self) -> bool {
        self.open
    }
    fn open_editor(&mut self, _: f32, _: Option<(i32, i32)>) -> Result<(), String> {
        self.open = true;
        Ok(())
    }
    fn editor_position(&self) -> Option<(i32, i32)> {
        None
    }
    fn close_editor(&mut self) {
        self.open = false;
    }
    fn import_preset(&mut self, path: &Path) -> Result<(), String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        self.restore(&Blob(data.into()))
    }
    fn export_preset(&self, path: &Path) -> Result<(), String> {
        std::fs::write(path, &self.state()?.0).map_err(|e| e.to_string())
    }
}

#[derive(Debug)]
struct Audio(Arc<AtomicU32>);

impl Hosted for Audio {
    fn latency(&self) -> usize {
        0
    }
    fn extra_outputs(&self) -> usize {
        1
    }
    fn processor(&self) -> Box<dyn Processor> {
        Box::new(Audio(self.0.clone()))
    }
}

impl Processor for Audio {
    fn process(&mut self, [l, r]: [&mut [f32]; 2], block: Block<'_>) {
        for (aux, io) in block.aux[0].iter_mut().zip([&*l, &*r]) {
            aux[..io.len()].copy_from_slice(io);
        }
        let g = f32::from_bits(self.0.load(Relaxed));
        l.iter_mut().chain(r).for_each(|s| *s *= g);
    }
}
