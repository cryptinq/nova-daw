//! Plug-ins as the interface sees them: what is installed, those of the project, their
//! windows (`docs/spec/09-plugins.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use nova_core::arrangement::DeviceId;
use nova_core::automation::ParamId;
use nova_core::edit::{device_mut, find_device};
use nova_core::plugin::{PluginFormat, Settings};
use nova_plugins::catalog::{self, Catalog, Scan};
use nova_plugins::instance::Gesture;
use nova_plugins::rack::{Change, Rack};
use serde::{Deserialize, Serialize};

use crate::app::Nova;
use crate::strings as s;

/// The user's choices, kept between runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Folders searched besides those of the system.
    pub vst3_folder: Option<PathBuf>,
    pub vst2_folder: Option<PathBuf>,
    pub system_folders: bool,
    pub multiple_windows: bool,
    /// Hide the windows of the tracks that are not selected.
    pub hide_windows: bool,
    /// Open the window of a plug-in that is added.
    pub auto_open: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            vst3_folder: None,
            vst2_folder: None,
            system_folders: true,
            multiple_windows: true,
            hide_windows: true,
            auto_open: true,
        }
    }
}

/// A file of the settings of this user.
pub(crate) fn settings_file(name: &str) -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(target_os = "windows") {
        var("APPDATA")?.join("Nova")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support/Nova")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?.join("nova")
    };
    Some(dir.join(name))
}

pub(crate) fn write_settings(file: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    std::fs::write(file, bytes)
}

#[derive(Debug)]
struct Job {
    done: Receiver<Catalog>,
    stop: Arc<AtomicBool>,
    /// Files examined, out of how many.
    progress: Arc<Mutex<(usize, usize)>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Seconds without a new value after which a move that has no end of its own is over.
const IDLE: f64 = 0.5;
const POSITION_EVERY: f64 = 1.0;

#[derive(Debug, Default)]
pub struct PluginHost {
    pub rack: Rack,
    pub catalog: Catalog,
    pub prefs: Prefs,
    saved: Option<(PathBuf, Prefs)>,
    cache: Option<PathBuf>,
    job: Option<Job>,
    /// Frames before the first scan: time for `Alt`, which skips it, to be known.
    start_in: Option<u32>,
    catalog_version: u64,
    synced: Option<(u64, u32, u64, u64)>,
    /// Device whose parameter moves, time of the last value, whether its end will be told.
    gesture: Option<(DeviceId, f64, bool)>,
    /// Windows the user wants open, those that are, and where they were.
    wanted: BTreeSet<DeviceId>,
    shown: BTreeSet<DeviceId>,
    pub positions: BTreeMap<DeviceId, (i32, i32)>,
    located: f64,
    hidden: bool,
    /// Device whose panel is being chosen.
    pub configure: Option<DeviceId>,
}

impl PluginHost {
    /// Reads what is known, and scans once the window is there.
    pub fn from_disk() -> PluginHost {
        let mut h = PluginHost { cache: catalog::default_file(), start_in: Some(5), ..Default::default() };
        if let Some(f) = settings_file("plugins.json") {
            let read = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Prefs>(&b).ok());
            h.prefs = read.unwrap_or_default();
            h.saved = Some((f, h.prefs.clone()));
        }
        if let Some(f) = &h.cache {
            h.catalog = Catalog::load(f);
        }
        h
    }

    /// Another project is opened.
    pub fn close_project(&mut self) {
        self.rack.clear();
        self.synced = None;
        self.gesture = None;
        self.wanted.clear();
        self.shown.clear();
        self.positions.clear();
        self.configure = None;
    }

    pub fn scanning(&self) -> Option<(usize, usize)> {
        self.job.as_ref().map(|j| *j.progress.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Looks for plug-ins in the background. `all`: examines every file again; `retry`: this
    /// one.
    pub fn scan(&mut self, all: bool, retry: Option<&Path>) {
        let mut folders = if self.prefs.system_folders { catalog::system_folders() } else { Vec::new() };
        let own = [(PluginFormat::Vst3, &self.prefs.vst3_folder), (PluginFormat::Vst2, &self.prefs.vst2_folder)];
        for (format, dir) in own {
            if nova_plugins::formats().contains(&format) {
                folders.extend(dir.iter().map(|d| (format, d.clone())));
            }
        }
        let what = Scan { folders, retry: retry.map(Path::to_path_buf).into_iter().collect() };
        let known = if all { Catalog::default() } else { self.catalog.clone() };
        let (tx, done) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new((0, 0)));
        let job = Job { done, stop: stop.clone(), progress: progress.clone() };
        let run = move || {
            let next = known.scan(&what, &stop, &|n, of, _| {
                *progress.lock().unwrap_or_else(|e| e.into_inner()) = (n, of);
            });
            let _ = tx.send(next);
        };
        if std::thread::Builder::new().name("nova-scan".into()).spawn(run).is_ok() {
            self.job = Some(job);
        }
    }

    pub fn set_catalog(&mut self, c: Catalog) {
        self.catalog = c;
        self.catalog_version += 1;
        // Those that were missing may be there now.
        self.rack.retry();
    }

    /// Changes with the catalog.
    pub fn catalog_version(&self) -> u64 {
        self.catalog_version
    }

    pub fn window_open(&self, id: DeviceId) -> bool {
        self.shown.contains(&id)
    }

    /// Opens a window, or closes it. `more`: the others stay whatever the setting.
    pub fn toggle_window(&mut self, id: DeviceId, more: bool) {
        if self.shown.contains(&id) {
            self.wanted.remove(&id);
        } else {
            self.want_window(id, more);
        }
    }

    pub fn want_window(&mut self, id: DeviceId, more: bool) {
        if !self.prefs.multiple_windows && !more {
            self.wanted.clear();
        }
        self.wanted.insert(id);
        self.hidden = false;
    }

    pub fn toggle_all_windows(&mut self) {
        self.hidden = !self.hidden;
    }
}

/// Once per frame, before anything is drawn.
pub fn update(nova: &mut Nova, ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    let h = &mut nova.plugins;
    if let Some(n) = &mut h.start_in {
        *n -= 1;
        if *n == 0 {
            h.start_in = None;
            if !ctx.input(|i| i.modifiers.alt) {
                h.scan(false, None);
            }
        }
        ctx.request_repaint();
    }
    if let Some(job) = &h.job {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        match job.done.try_recv() {
            Ok(c) => {
                h.job = None;
                if let Some(e) = h.cache.as_ref().and_then(|f| c.save(f).err()) {
                    nova.view.message = e.to_string();
                }
                h.set_catalog(c);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => h.job = None,
            Err(_) => {}
        }
    }
    let h = &mut nova.plugins;
    if let Some((file, saved)) = h.saved.as_mut().filter(|(_, p)| *p != h.prefs) {
        *saved = h.prefs.clone();
        if let Err(e) = write_settings(file, &h.prefs) {
            nova.view.message = format!("{}: {e}", file.display());
        }
    }
    for change in nova.plugins.rack.poll() {
        apply(nova, ctx, change, now);
    }
    if let Some((_, last, told)) = nova.plugins.gesture {
        if !told && now - last > IDLE {
            nova.history.end_gesture();
            nova.plugins.gesture = None;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    sync(nova);
    windows(nova, ctx, now);
}

/// Passes the document on to the plug-ins.
pub fn sync(nova: &mut Nova) {
    let state = (nova.history.revision(), nova.rate(), nova.plugins.catalog_version, nova.automation.version());
    let held = nova.automation.held();
    let h = &mut nova.plugins;
    if h.synced != Some(state) {
        h.synced = Some(state);
        let p = nova.history.project();
        if held.is_empty() {
            h.rack.sync(p, &h.catalog, state.1);
        } else {
            h.rack.sync(&nova_core::automation::with_held(p, &held), &h.catalog, state.1);
        }
    }
}

fn apply(nova: &mut Nova, ctx: &egui::Context, change: Change, now: f64) {
    match change {
        Change::Space => {
            // The same binding as in the main window.
            let table = &nova.keymap.table;
            let bound = table.iter().find(|b| b.key == egui::Key::Space && b.mods.is_none()).map(|b| b.action);
            if let Some(a) = bound {
                nova.act(a, ctx.input(|i| i.time));
            }
        }
        Change::Gesture(id, Gesture::Begin(_)) => {
            nova.history.begin_gesture(s::UNDO_PARAMETER);
            nova.plugins.gesture = Some((id, now, true));
        }
        Change::Gesture(_, Gesture::End(_)) => {
            nova.history.end_gesture();
            nova.plugins.gesture = None;
        }
        Change::Gesture(id, Gesture::Value(k, v)) => {
            let told = match nova.plugins.gesture {
                Some((open, _, told)) if open == id => told,
                _ => {
                    nova.history.begin_gesture(s::UNDO_PARAMETER);
                    false
                }
            };
            nova.plugins.gesture = Some((id, now, told));
            let touched = nova.plugins.configure == Some(id);
            let shown = if touched { panel(nova, id) } else { Vec::new() };
            crate::automation::control(nova, s::UNDO_PARAMETER, |p| {
                if let Some(plugin) = device_mut(p, id).and_then(|d| d.plugin_mut()) {
                    plugin.now.values.insert(k, v);
                    if touched && !shown.contains(&k) {
                        plugin.panel = Some(shown.iter().copied().chain([k]).collect());
                    }
                }
            });
        }
        Change::Values(id) => take_state(nova, id, s::UNDO_PLUGIN_CHANGE),
    }
}

/// Writes what the plug-in has become in the document, as one step.
pub fn take_state(nova: &mut Nova, id: DeviceId, label: &'static str) {
    let project = nova.history.project();
    let Some(now) = find_device(project, id)
        .and_then(|(_, d)| Some(d.plugin()?.now.clone()))
        .map(|now| nova.plugins.rack.capture(id, &now))
    else {
        return;
    };
    set_now(nova, id, label, now);
    nova.plugins.rack.adopt(nova.history.project());
}

fn set_now(nova: &mut Nova, id: DeviceId, label: &'static str, now: Settings) {
    nova.history.edit(label, |p| {
        if let Some(plugin) = device_mut(p, id).and_then(|d| d.plugin_mut()) {
            plugin.now = now;
        }
    });
}

/// Edits the project after writing the complete state of its plug-ins in it, for what copies
/// devices.
pub fn edit_with_states<R: Default>(
    nova: &mut Nova,
    label: &'static str,
    f: impl FnOnce(&mut nova_core::project::Project) -> R,
) -> R {
    let stamped = nova.plugins.rack.stamp(nova.history.project());
    let mut out = R::default();
    nova.history.edit(label, |p| {
        *p = stamped;
        out = f(p);
    });
    nova.plugins.rack.adopt(nova.history.project());
    out
}

/// Parameters shown for a device, in order.
pub fn panel(nova: &Nova, id: DeviceId) -> Vec<u32> {
    let p = nova.project();
    let chosen = find_device(p, id).and_then(|(_, d)| d.plugin()?.panel.clone());
    let Some(instance) = nova.plugins.rack.get(id) else { return Vec::new() };
    let mut v = match chosen {
        Some(v) => v.into_iter().filter(|k| instance.params().iter().any(|p| p.id == *k)).collect(),
        None => {
            let all: Vec<u32> = instance.params().iter().filter(|p| !p.read_only).map(|p| p.id).collect();
            if all.len() <= nova_core::plugin::MAX_AUTO_PANEL { all } else { Vec::new() }
        }
    };
    // Those that are automated are always there.
    let track = find_device(p, id).and_then(|(t, _)| p.track(t));
    for k in track.iter().flat_map(|t| t.automation.keys()) {
        if let ParamId::Device(d, k) = k
            && *d == id
            && !v.contains(k)
            && instance.params().iter().any(|p| p.id == *k)
        {
            v.push(*k);
        }
    }
    v
}

/// Opens and closes the plug-ins' windows to match what is wanted.
fn windows(nova: &mut Nova, ctx: &egui::Context, now: f64) {
    if nova.plugins.wanted.is_empty() && nova.plugins.shown.is_empty() {
        return;
    }
    let tracks = nova.arrange.selection.tracks(nova.project());
    let p = nova.history.project().clone();
    let h = &mut nova.plugins;
    // Closed by the user, or gone with its device.
    let rack = &h.rack;
    let closed: Vec<DeviceId> =
        h.shown.iter().filter(|i| !rack.get(**i).is_some_and(|x| x.editor_open())).copied().collect();
    for id in closed {
        h.shown.remove(&id);
        h.wanted.remove(&id);
    }
    if now - h.located > POSITION_EVERY {
        h.located = now;
        for id in &h.shown {
            if let Some(at) = h.rack.get(*id).and_then(|i| i.editor_position()) {
                h.positions.insert(*id, at);
            }
        }
    }
    let on_screen = |id: &DeviceId| {
        let track = find_device(&p, *id).map(|(t, _)| t);
        !h.hidden && track.is_some_and(|t| !h.prefs.hide_windows || tracks.is_empty() || tracks.contains(&t))
    };
    let desired: BTreeSet<DeviceId> = h.wanted.iter().filter(|i| on_screen(i)).copied().collect();
    for id in h.shown.difference(&desired).copied().collect::<Vec<_>>() {
        if let Some(i) = h.rack.get_mut(id) {
            if let Some(at) = i.editor_position() {
                h.positions.insert(id, at);
            }
            i.close_editor();
        }
        h.shown.remove(&id);
    }
    for id in desired.difference(&h.shown).copied().collect::<Vec<_>>() {
        let at = h.positions.get(&id).copied();
        let Some(i) = h.rack.get_mut(id).filter(|i| i.has_editor()) else {
            h.wanted.remove(&id);
            continue;
        };
        match i.open_editor(ctx.pixels_per_point(), at) {
            Ok(()) => {
                h.shown.insert(id);
            }
            Err(e) => {
                h.wanted.remove(&id);
                nova.view.message = e;
            }
        }
    }
    // The windows are run by this loop.
    if !h.shown.is_empty() {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
}
