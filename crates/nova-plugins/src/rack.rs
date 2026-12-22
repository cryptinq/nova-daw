//! The loaded plug-ins of a project, kept in step with the document.
//!
//! The document rules: what the user changes goes there first, and [`Rack::sync`] passes it
//! on. What a plug-in changes by itself comes back as [`Change`]s for the interface to write.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nova_core::arrangement::{Device, DeviceId};
use nova_core::automation::ParamId;
use nova_core::plugin::{Blob, PluginId, Settings};
use nova_core::project::Project;
use nova_core::rack::each_mut;
use nova_engine::graph::HostedDevices;

use crate::catalog::Catalog;
use crate::instance::{Gesture, Instance};

/// Why a device is silent or passes its audio unchanged.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// Not installed, or not scanned yet.
    Missing,
    Failed(String),
}

const QUIET: Duration = Duration::from_secs(1);

#[derive(Debug)]
struct Loaded {
    id: PluginId,
    instance: Box<dyn Instance>,
    /// What the instance has been given.
    given: Settings,
    /// Values of the parameters right after the state was restored: those the document does not
    /// mention are back to them.
    base: BTreeMap<u32, f64>,
    /// Parameters driven by automation, and those of them the user holds in the window.
    automated: BTreeSet<u32>,
    held: BTreeSet<u32>,
    /// Told when the device was on, to notice when it is turned on again.
    on: bool,
    /// Until then, what the plug-in reports is its answer to a restored state.
    quiet: Instant,
}

/// How plug-ins are made, so that the interface can be tested without any.
pub type Loader = Box<Load>;
type Load = dyn Fn(&Catalog, &PluginId, u32) -> Result<Box<dyn Instance>, Trouble>;

/// Something a plug-in did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Gesture(DeviceId, Gesture),
    /// The plug-in moved its parameters by itself.
    Values(DeviceId),
    /// The space bar, in a window that does not use it.
    Space,
}

pub struct Rack {
    loader: Arc<Load>,
    rate: u32,
    loaded: HashMap<DeviceId, Loaded>,
    trouble: HashMap<DeviceId, (PluginId, Trouble)>,
    /// States of deleted devices, so that undoing brings back what the document cannot know.
    kept: HashMap<DeviceId, (Settings, Blob)>,
    hosted: HostedDevices,
    version: u64,
}

impl std::fmt::Debug for Rack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rack").field("loaded", &self.loaded).field("trouble", &self.trouble).finish_non_exhaustive()
    }
}

impl Default for Rack {
    fn default() -> Self {
        Rack::new(Box::new(|catalog, id, rate| {
            let entry = catalog.find(id).ok_or(Trouble::Missing)?;
            crate::load(entry, rate).map_err(Trouble::Failed)
        }))
    }
}

/// Parameters that the clips of a project modulate.
fn modulated(p: &Project) -> impl Iterator<Item = ParamId> {
    let clips = p.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1);
    clips.flat_map(|c| c.clip.envelopes.all.keys()).filter_map(|k| k.target())
}

impl Rack {
    pub fn new(loader: Loader) -> Rack {
        Rack {
            loader: loader.into(),
            rate: 48_000,
            loaded: HashMap::new(),
            trouble: HashMap::new(),
            kept: HashMap::new(),
            hosted: HashMap::new(),
            version: 0,
        }
    }

    /// Another one, empty, that loads plug-ins the same way.
    pub fn twin(&self) -> Rack {
        Rack { loader: self.loader.clone(), ..Rack::default() }
    }

    /// Changes when plans must be compiled again: plug-ins that came, went, or have a new
    /// latency.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn hosted(&self) -> &HostedDevices {
        &self.hosted
    }

    /// Value of a parameter the document says nothing of.
    pub fn base(&self, id: DeviceId, param: u32) -> Option<f64> {
        self.loaded.get(&id)?.base.get(&param).copied()
    }

    /// Values of the parameters that clips modulate, where the document does not hold them.
    pub fn bases(&self, p: &Project) -> HashMap<ParamId, f64> {
        let of = |id: ParamId| match id {
            ParamId::Device(d, k) => Some((id, self.base(d, k)?)),
            _ => None,
        };
        modulated(p).filter_map(of).collect()
    }

    pub fn get(&self, id: DeviceId) -> Option<&dyn Instance> {
        self.loaded.get(&id).map(|l| &*l.instance)
    }

    pub fn get_mut(&mut self, id: DeviceId) -> Option<&mut (dyn Instance + 'static)> {
        self.loaded.get_mut(&id).map(|l| &mut *l.instance)
    }

    pub fn trouble(&self, id: DeviceId) -> Option<&Trouble> {
        self.trouble.get(&id).map(|(_, t)| t)
    }

    /// Tries again what could not be loaded, after a scan.
    pub fn retry(&mut self) {
        self.trouble.clear();
    }

    /// Ends every plug-in: another project is opened.
    pub fn clear(&mut self) {
        self.loaded.clear();
        self.trouble.clear();
        self.kept.clear();
        self.hosted.clear();
        self.version += 1;
    }

    /// Loads, ends and sets the plug-ins to match the document. Cheap when nothing changed.
    pub fn sync(&mut self, p: &Project, catalog: &Catalog, rate: u32) {
        let devices: HashMap<DeviceId, &Arc<Device>> =
            p.all_tracks().flat_map(|t| t.devices()).filter(|d| d.plugin().is_some()).map(|d| (d.id, d)).collect();
        let mut automated: HashMap<DeviceId, BTreeSet<u32>> = HashMap::new();
        let modulated = modulated(p);
        for id in p.all_tracks().flat_map(|t| t.active_envelopes()).map(|(id, _)| id).chain(modulated) {
            if let ParamId::Device(d, k) = id {
                automated.entry(d).or_default().insert(k);
            }
        }
        let same = |id: &DeviceId, plugin: &PluginId| {
            devices.get(id).and_then(|d| d.plugin()).is_some_and(|p| p.id == *plugin)
        };
        // Without a state to go back to, a plug-in starts over.
        let restarts = |id: &DeviceId, l: &Loaded| {
            l.given.state.is_some() && devices.get(id).and_then(|d| d.plugin()).is_some_and(|p| p.now.state.is_none())
        };
        let gone: Vec<DeviceId> =
            self.loaded.iter().filter(|(i, l)| !same(i, &l.id) || restarts(i, l)).map(|(i, _)| *i).collect();
        for id in gone {
            if let Some(l) = self.loaded.remove(&id) {
                if let Ok(state) = l.instance.state() {
                    self.kept.insert(id, (l.given, state));
                }
                self.hosted.remove(&id);
                self.version += 1;
            }
        }
        self.trouble.retain(|id, (plugin, _)| same(id, plugin));
        if self.rate != rate {
            self.rate = rate;
            self.version += 1;
            for (id, l) in &mut self.loaded {
                if let Err(e) = l.instance.configure(rate, false) {
                    self.trouble.insert(*id, (l.id.clone(), Trouble::Failed(e)));
                }
            }
        }
        for (id, d) in devices {
            let Some(plugin) = d.plugin() else { continue };
            if !self.loaded.contains_key(&id) {
                if self.trouble.contains_key(&id) {
                    continue;
                }
                match (self.loader)(catalog, &plugin.id, rate) {
                    Ok(mut instance) => {
                        // The document's state, or a newer one if the device was just deleted.
                        let kept = self.kept.remove(&id).filter(|(s, _)| *s == plugin.now).map(|(_, b)| b);
                        let mut given = Settings::default();
                        if let Some(state) = kept.as_ref().or(plugin.now.state.as_ref()) {
                            // It plays anyway, as it starts; the document keeps its state.
                            if let Err(e) = instance.restore(state) {
                                self.trouble.insert(id, (plugin.id.clone(), Trouble::Failed(e)));
                            }
                            given.state = plugin.now.state.clone();
                        }
                        self.hosted.insert(id, instance.hosted());
                        self.version += 1;
                        let base = values(&*instance);
                        let quiet = Instant::now() + QUIET;
                        let l = Loaded {
                            id: plugin.id.clone(),
                            instance,
                            given,
                            base,
                            automated: BTreeSet::new(),
                            held: BTreeSet::new(),
                            on: d.on,
                            quiet,
                        };
                        self.loaded.insert(id, l);
                    }
                    Err(t) => {
                        self.trouble.insert(id, (plugin.id.clone(), t));
                        continue;
                    }
                }
            }
            let Some(l) = self.loaded.get_mut(&id) else { continue };
            if d.on && !l.on {
                l.instance.clear_fault();
            }
            l.on = d.on;
            let driven = automated.remove(&id).unwrap_or_default();
            // Automation left them anywhere: back to the document.
            for k in l.automated.difference(&driven) {
                if let Some(v) = plugin.now.values.get(k).or(l.base.get(k)) {
                    l.instance.set(*k, *v);
                }
            }
            l.automated = driven;
            if l.given == plugin.now {
                continue;
            }
            if l.given.state != plugin.now.state {
                if let Some(Err(e)) = plugin.now.state.as_ref().map(|s| l.instance.restore(s)) {
                    self.trouble.insert(id, (plugin.id.clone(), Trouble::Failed(e)));
                }
                l.quiet = Instant::now() + QUIET;
                l.given = Settings { state: plugin.now.state.clone(), values: BTreeMap::new() };
                l.base = values(&*l.instance);
            }
            for (k, v) in &plugin.now.values {
                if l.given.values.get(k) != Some(v) {
                    l.instance.set(*k, *v);
                }
            }
            for k in l.given.values.keys().filter(|k| !plugin.now.values.contains_key(k)) {
                if let Some(v) = l.base.get(k) {
                    l.instance.set(*k, *v);
                }
            }
            l.given.values = plugin.now.values.clone();
        }
    }

    /// Runs the windows and collects what the plug-ins did. On every frame.
    pub fn poll(&mut self) -> Vec<Change> {
        let mut out = Vec::new();
        for (id, l) in &mut self.loaded {
            let news = l.instance.poll();
            for g in news.gestures {
                match g {
                    Gesture::Begin(k) => drop(l.held.insert(k)),
                    Gesture::End(k) => drop(l.held.remove(&k)),
                    // The answer to a value that automation gave.
                    Gesture::Value(k, _) if l.automated.contains(&k) && !l.held.contains(&k) => continue,
                    Gesture::Value(..) => {}
                }
                if let Gesture::Value(k, v) = g {
                    // Many plug-ins repeat what they were just given: that is no gesture.
                    let known = l.given.values.get(&k).or(l.base.get(&k));
                    if known.is_some_and(|w| (w - v).abs() < 1e-6) {
                        continue;
                    }
                    // Already heard: the document only takes note.
                    l.given.values.insert(k, v);
                }
                out.push(Change::Gesture(*id, g));
            }
            if news.space {
                out.push(Change::Space);
            }
            if news.latency {
                self.version += 1;
            }
            // Some report changes all the time, for their meters.
            if news.values && Instant::now() >= l.quiet {
                let known = |k: &u32| l.given.values.get(k).or(l.base.get(k)).copied();
                let moved =
                    |(k, v): (&u32, &f64)| known(k).is_none_or(|w| (w - v).abs() > 1e-4) && !l.automated.contains(k);
                if values(&*l.instance).iter().any(moved) {
                    out.push(Change::Values(*id));
                }
            }
        }
        out
    }

    /// The current sound of a device, complete.
    pub fn capture(&self, id: DeviceId, now: &Settings) -> Settings {
        match self.loaded.get(&id).and_then(|l| l.instance.state().ok()) {
            // It holds the moved parameters too. Setting them again could undo part of it: a
            // program, for one, moves the others.
            Some(state) => Settings { state: Some(state), values: BTreeMap::new() },
            None => now.clone(),
        }
    }

    /// The project with the current state of every plug-in, to save it. A missing plug-in keeps
    /// what it had.
    pub fn stamp(&self, p: &Project) -> Project {
        let mut p = p.clone();
        let here = |d: &Device| d.plugin().is_some() && self.loaded.contains_key(&d.id);
        for t in p.all_tracks_mut().filter(|t| t.devices().iter().any(|d| here(d))) {
            each_mut(&mut Arc::make_mut(t).chain, &here, &mut |d| {
                let id = d.id;
                if let Some(plugin) = d.plugin_mut() {
                    plugin.now = self.capture(id, &plugin.now);
                }
            });
        }
        p
    }

    /// The document now holds what [`Rack::capture`] or [`Rack::stamp`] gave: nothing to pass on.
    pub fn adopt(&mut self, p: &Project) {
        for d in p.all_tracks().flat_map(|t| t.devices()) {
            if let (Some(l), Some(plugin)) = (self.loaded.get_mut(&d.id), d.plugin()) {
                l.base = values(&*l.instance);
                l.given = plugin.now.clone();
            }
        }
    }

    /// Prepares every plug-in for an export, or back for playing.
    pub fn configure(&mut self, rate: u32, offline: bool) -> Result<(), String> {
        self.rate = rate;
        self.version += 1;
        self.loaded.values_mut().try_for_each(|l| l.instance.configure(rate, offline))
    }

    pub fn close_editors(&mut self) {
        self.loaded.values_mut().for_each(|l| l.instance.close_editor());
    }

    pub fn open_editors(&self) -> Vec<DeviceId> {
        self.loaded.iter().filter(|(_, l)| l.instance.editor_open()).map(|(i, _)| *i).collect()
    }
}

fn values(i: &dyn Instance) -> BTreeMap<u32, f64> {
    i.params().iter().filter(|p| !p.read_only).map(|p| (p.id, i.value(p.id))).collect()
}
