//! The browser: what it lists, from the index of the files, the devices of Nova and the
//! plug-ins (`docs/spec/11-navigateur-projets-export.md`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use egui::Context;
use nova_core::arrangement::{DeviceId, DeviceKind, PlacementId, TrackId};
use nova_core::edit;
use nova_core::native::{Model, Native, Role};
use nova_core::plugin::{Plugin, PluginFormat};
use nova_core::project::Project;
use nova_core::rack::{Rack, RackKind};
use nova_library::{Index, Item, Kind, Place, Query, Snapshot, search};
use serde::{Deserialize, Serialize};

use crate::app::Nova;
use crate::keymap::Action;
use crate::load::{self, Load};
use crate::plugins::{settings_file, write_settings};
use crate::preview::{self, Preview};
use crate::strings as s;

/// Choices kept between runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Items are heard when they are picked.
    pub preview: bool,
    /// At their own tempo, at once.
    pub raw: bool,
    pub gain_db: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { preview: true, raw: false, gain_db: 0.0 }
    }
}

pub const MIN_GAIN: f32 = -60.0;
pub const MAX_GAIN: f32 = 6.0;

impl Prefs {
    pub fn gain(&self) -> f32 {
        if self.gain_db <= MIN_GAIN { 0.0 } else { 10f32.powf(self.gain_db / 20.0) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Name,
    Type,
    Length,
    Modified,
}

/// A line of the list.
#[derive(Debug, Clone)]
pub enum Node {
    Folder(PathBuf),
    /// Plug-ins by what they are, then by who makes them.
    Group {
        key: String,
        name: String,
    },
    Item(Arc<Item>),
    /// Of another project.
    Track {
        file: PathBuf,
        id: TrackId,
        name: String,
        color: u8,
    },
    Clip {
        file: PathBuf,
        id: PlacementId,
        name: String,
        color: u8,
    },
}

impl Node {
    pub fn key(&self) -> String {
        match self {
            Node::Folder(p) => p.to_string_lossy().into_owned(),
            Node::Group { key, .. } => key.clone(),
            Node::Item(i) => i.key.clone(),
            Node::Track { file, id, .. } => format!("{}#track{}", file.display(), id.0),
            Node::Clip { file, id, .. } => format!("{}#clip{}", file.display(), id.0),
        }
    }

    pub fn name(&self) -> String {
        match self {
            Node::Folder(p) => file_name(p),
            Node::Item(i) => i.name.clone(),
            Node::Group { name, .. } | Node::Track { name, .. } | Node::Clip { name, .. } => name.clone(),
        }
    }

    pub fn item(&self) -> Option<&Arc<Item>> {
        if let Node::Item(i) = self { Some(i) } else { None }
    }
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[derive(Debug, Clone)]
pub struct Row {
    pub node: Node,
    pub depth: u8,
    /// Whether it is unfolded; `None`: there is nothing inside.
    pub open: Option<bool>,
}

/// Something that asks for its name before it is written.
#[derive(Debug, Clone, PartialEq)]
pub enum Naming {
    Preset(DeviceId, String),
    Clip(PlacementId, String),
    Groove(nova_core::groove::GrooveId, String),
    /// A search, kept.
    Label(String),
    Color(u8, String),
}

/// A project as the browser unfolds it, with the date of its file.
type Unfolded = (i64, Option<Arc<Project>>);

pub struct Browser {
    pub open: bool,
    pub width: f32,
    pub index: Option<Index>,
    pub prefs: Prefs,
    saved: Option<(PathBuf, Prefs)>,
    pub query: Query,
    past: Vec<Query>,
    future: Vec<Query>,
    /// The last change of the query was typed: the next one is part of it.
    typing: bool,
    unfolded: HashSet<String>,
    pub sort: (Sort, bool),
    pub selected: Vec<String>,
    anchor: Option<String>,
    pub filters: bool,
    pub tagging: bool,
    pub new_tag: String,
    pub rows: Arc<Vec<Row>>,
    /// Tags there are where one looks.
    pub all_tags: Vec<String>,
    snapshot: Arc<Snapshot>,
    own: Vec<Arc<Item>>,
    stale: bool,
    seen: Option<(u64, u64)>,
    projects: HashMap<PathBuf, Unfolded>,
    reading: Option<(PathBuf, Receiver<Unfolded>)>,
    roots: Option<Vec<PathBuf>>,
    pub drag: Option<Load>,
    pub drag_name: String,
    /// The device that what is loaded replaces.
    pub swap: Option<DeviceId>,
    /// A plug-in that is coming, and the settings it will take.
    pub preset: Option<(DeviceId, PathBuf, u32)>,
    pub preview: Preview,
    pub naming: Option<Naming>,
    /// The search field takes the keyboard.
    pub to_search: bool,
    /// The selected line comes into view.
    pub reveal: bool,
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser").field("query", &self.query).field("rows", &self.rows.len()).finish_non_exhaustive()
    }
}

pub const DEFAULT_WIDTH: f32 = 85.0 * crate::theme::GRID;
pub const MIN_WIDTH: f32 = 60.0 * crate::theme::GRID;
pub const MAX_WIDTH: f32 = 180.0 * crate::theme::GRID;

impl Default for Browser {
    fn default() -> Self {
        Browser {
            open: false,
            width: DEFAULT_WIDTH,
            index: None,
            prefs: Prefs::default(),
            saved: None,
            query: Query { place: Place::Kinds(INSTRUMENTS.to_vec()), ..Default::default() },
            past: Vec::new(),
            future: Vec::new(),
            typing: false,
            unfolded: HashSet::new(),
            sort: (Sort::Name, false),
            selected: Vec::new(),
            anchor: None,
            filters: false,
            tagging: false,
            new_tag: String::new(),
            rows: Arc::default(),
            all_tags: Vec::new(),
            snapshot: Arc::default(),
            own: Vec::new(),
            stale: true,
            seen: None,
            projects: HashMap::new(),
            reading: None,
            roots: None,
            drag: None,
            drag_name: String::new(),
            swap: None,
            preset: None,
            preview: Preview::default(),
            naming: None,
            to_search: false,
            reveal: false,
        }
    }
}

pub const INSTRUMENTS: [Kind; 1] = [Kind::Instrument];
pub const PLUGINS: [Kind; 3] = [Kind::PluginInstrument, Kind::PluginEffect, Kind::PluginPreset];

/// Categories, in the order they are shown.
pub fn categories() -> [(&'static str, Vec<Kind>); 9] {
    [
        (s::SOUNDS, vec![Kind::Sound]),
        (s::DRUMS, vec![Kind::Drum]),
        (s::INSTRUMENTS, INSTRUMENTS.to_vec()),
        (s::AUDIO_EFFECTS, vec![Kind::AudioEffect]),
        (s::MIDI_EFFECTS, vec![Kind::MidiEffect]),
        (s::PLUGINS, PLUGINS.to_vec()),
        (s::CLIPS, vec![Kind::Clip, Kind::Midi]),
        (s::SAMPLE_FILES, vec![Kind::Sample]),
        (s::GROOVES, vec![Kind::Groove]),
    ]
}

/// What a file is for the browser.
pub fn classify(path: &Path) -> Option<(Kind, String, Vec<String>)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let plain = |k| Some((k, String::new(), Vec::new()));
    if nova_io::decode::is_audio_file(path) {
        return plain(Kind::Sample);
    }
    if crate::files::is_midi(path) {
        return plain(Kind::Midi);
    }
    match ext.as_str() {
        nova_project::EXTENSION => plain(Kind::Project),
        load::GROOVE => plain(Kind::Groove),
        load::PRESET => {
            let p = nova_project::load(path).ok()?;
            let d = p.tracks.first()?.chain.first()?;
            let drum = d.rack().is_some_and(|r| r.kind == RackKind::Drum);
            let kind = match d.kind.role() {
                Role::Instrument if drum => Kind::Drum,
                Role::Instrument => Kind::Sound,
                Role::Audio => Kind::AudioEffect,
                Role::Midi => Kind::MidiEffect,
            };
            Some((kind, device_name(&d.kind), Vec::new()))
        }
        // The settings kept for a sound are not a clip of their own.
        load::CLIP if path.file_stem().is_some_and(|s| nova_io::decode::is_audio_file(Path::new(s))) => None,
        load::CLIP => {
            let p = nova_project::load(path).ok()?;
            let midi = p.tracks.first()?.clips.first()?.clip.midi().is_some();
            Some((Kind::Clip, String::new(), vec![if midi { s::TAG_MIDI_CLIP } else { s::TAG_AUDIO_CLIP }.to_owned()]))
        }
        // In the folder of their plug-in.
        load::PLUGIN_PRESET => Some((Kind::PluginPreset, file_name(path.parent()?), Vec::new())),
        _ => None,
    }
}

/// The name of the device a preset is for.
pub fn device_name(k: &DeviceKind) -> String {
    match k {
        DeviceKind::Native(n) => s::native(n.model.name()).to_owned(),
        DeviceKind::Rack(r) => crate::params::rack_kind(r.kind).to_owned(),
        DeviceKind::Plugin(p) => p.id.name.clone(),
        DeviceKind::Probe(_) => String::new(),
    }
}

impl Browser {
    pub fn from_disk() -> Browser {
        let probe = |p: &Path| nova_io::decode::probe(p).ok().map(|i| i.frames as f64 / f64::from(i.rate.max(1)));
        let file = nova_io::decode::data_dir().join("library.sqlite");
        let index = Index::open(Some(&file), Box::new(classify), Box::new(probe)).ok();
        let mut b = Browser { open: true, index, ..Default::default() };
        if let Some(f) = settings_file("browser.json") {
            let read = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Prefs>(&b).ok());
            b.prefs = read.unwrap_or_default();
            b.saved = Some((f, b.prefs.clone()));
        }
        b
    }

    /// With an index that is forgotten (tests).
    pub fn in_memory() -> Browser {
        let probe = |p: &Path| nova_io::decode::probe(p).ok().map(|i| i.frames as f64 / f64::from(i.rate.max(1)));
        Browser { index: Index::open(None, Box::new(classify), Box::new(probe)).ok(), ..Default::default() }
    }

    pub fn snapshot(&self) -> &Arc<Snapshot> {
        &self.snapshot
    }

    /// Something is still being read.
    pub fn busy(&self) -> bool {
        self.reading.is_some()
            || self.preview.is_reading()
            || self.snapshot.busy
            || self.index.as_ref().is_some_and(|i| self.seen.is_none_or(|s| s.0 != i.version()))
    }

    /// Files that were just written.
    pub fn written(&self, paths: Vec<PathBuf>) {
        if let Some(i) = &self.index {
            i.changed(paths);
        }
    }

    fn remember(&mut self, typed: bool) {
        if !(typed && self.typing) && self.past.last() != Some(&self.query) {
            self.past.push(self.query.clone());
            self.future.clear();
        }
        self.typing = typed;
        self.stale = true;
    }

    /// Looks somewhere else.
    pub fn go(&mut self, place: Place) {
        if self.query.place != place {
            self.remember(false);
            self.query = Query { place, ..Default::default() };
        }
    }

    pub fn type_text(&mut self, text: String) {
        if self.query.text != text {
            self.remember(true);
            self.query.text = text;
        }
    }

    pub fn set_query(&mut self, q: Query) {
        if self.query != q {
            self.remember(false);
            self.query = q;
        }
    }

    pub fn turn_tag(&mut self, tag: &str) {
        self.remember(false);
        let had = self.query.tags.len();
        self.query.tags.retain(|t| t != tag);
        if self.query.tags.len() == had {
            self.query.tags.push(tag.to_owned());
        }
    }

    pub fn can_go(&self, back: bool) -> bool {
        !(if back { &self.past } else { &self.future }).is_empty()
    }

    pub fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.past, &mut self.future) } else { (&mut self.future, &mut self.past) };
        if let Some(q) = from.pop() {
            to.push(std::mem::replace(&mut self.query, q));
        }
        (self.typing, self.stale) = (false, true);
    }

    pub fn set_sort(&mut self, by: Sort) {
        self.sort = (by, self.sort.0 == by && !self.sort.1);
        self.stale = true;
    }

    pub fn unfold(&mut self, key: &str, on: bool) {
        self.stale |= if on { self.unfolded.insert(key.to_owned()) } else { self.unfolded.remove(key) };
    }

    fn position(&self) -> Option<usize> {
        let last = self.selected.last()?;
        self.rows.iter().position(|r| r.node.key() == *last)
    }

    /// Picks a line, with others as the keys that are held say.
    pub fn pick(&mut self, k: usize, more: bool, range: bool) {
        let Some(key) = self.rows.get(k).map(|r| r.node.key()) else { return };
        let from = self.anchor.as_ref().and_then(|a| self.rows.iter().position(|r| r.node.key() == *a));
        match from.filter(|_| range) {
            Some(a) => {
                self.selected = self.rows[a.min(k)..=a.max(k)].iter().map(|r| r.node.key()).collect();
                if k < a {
                    self.selected.reverse();
                }
                return;
            }
            None if more && self.selected.contains(&key) => self.selected.retain(|s| *s != key),
            None if more => self.selected.push(key.clone()),
            None => self.selected = vec![key.clone()],
        }
        self.anchor = Some(key);
    }

    /// The lines that are picked, in the order they are shown.
    pub fn picked(&self) -> Vec<&Node> {
        self.rows.iter().map(|r| &r.node).filter(|n| self.selected.contains(&n.key())).collect()
    }

    /// Keys of what can have tags and colours among them.
    pub fn picked_keys(&self) -> Vec<String> {
        self.picked().into_iter().filter_map(|n| n.item()).map(|i| i.key.clone()).collect()
    }
}

fn own_items(nova: &Nova) -> Vec<Arc<Item>> {
    let kind = |r: Role| match r {
        Role::Instrument => Kind::Instrument,
        Role::Audio => Kind::AudioEffect,
        Role::Midi => Kind::MidiEffect,
    };
    let given = &nova.browser.snapshot;
    let done = |mut i: Item| {
        i.colors = given.colors.get(&i.key).copied().unwrap_or(0);
        i.tags.extend(given.tags.get(&i.key).into_iter().flatten().cloned());
        i.tags.sort();
        i.tags.dedup();
        i.ready();
        Arc::new(i)
    };
    let natives = Model::ALL
        .into_iter()
        .map(|m| Item::new(format!("native:{}", m.name()), s::native(m.name()).to_owned(), kind(m.role())));
    let racks = RACKS.into_iter().map(|k| {
        let name = crate::params::rack_kind(k);
        Item::new(format!("rack:{name}"), name.to_owned(), kind(k.role()))
    });
    let plugins = nova.plugins.catalog.entries().into_iter().map(|e| {
        let kind = if e.instrument { Kind::PluginInstrument } else { Kind::PluginEffect };
        let mut i = Item::new(plugin_key(e.id.format, &e.id.uid), e.id.name.clone(), kind);
        i.of = e.id.vendor.clone();
        i.tags = vec![s::format_tag(e.id.format.name())];
        let says = |c: &&String| !matches!(c.as_str(), "Fx" | "Instrument");
        i.tags.extend(e.categories.iter().filter(says).map(|c| s::plugin_tag(c)));
        i
    });
    let grooves = crate::grooves::own().into_iter().map(|(key, g)| Item::new(key, g.name, Kind::Groove));
    let mut all: Vec<Arc<Item>> = natives.chain(racks).chain(plugins).chain(grooves).map(done).collect();
    all.sort_by_cached_key(|i| i.name.to_lowercase());
    all
}

const RACKS: [RackKind; 4] = [RackKind::Audio, RackKind::Drum, RackKind::Instrument, RackKind::Midi];

fn plugin_key(format: PluginFormat, uid: &str) -> String {
    format!("plugin:{}:{uid}", format.name())
}

/// What a line puts in the song.
pub fn load_of(nova: &Nova, n: &Node) -> Option<Load> {
    let i = match n {
        Node::Item(i) => i,
        Node::Track { file, id, .. } => return Some(Load::Tracks(file.clone(), vec![*id])),
        Node::Clip { file, id, .. } => return Some(Load::Clip(file.clone(), Some(*id))),
        Node::Folder(_) | Node::Group { .. } => return None,
    };
    if let Some(path) = i.path.clone() {
        return Some(match i.kind {
            Kind::Sample | Kind::Midi => Load::Files(vec![path]),
            Kind::Project => Load::Tracks(path, Vec::new()),
            Kind::Clip => Load::Clip(path, None),
            Kind::Groove => {
                let mut p = nova_project::load(&path).ok()?;
                Load::Groove(Box::new((!p.grooves.is_empty()).then(|| p.grooves.remove(0))?))
            }
            Kind::PluginPreset => Load::PluginPreset(path),
            _ => Load::Preset(path),
        });
    }
    if i.kind == Kind::Groove {
        let own = crate::grooves::own().into_iter().find(|(key, _)| *key == i.key);
        return own.map(|(_, g)| Load::Groove(Box::new(g)));
    }
    let native = Model::ALL.into_iter().find(|m| i.key.strip_prefix("native:") == Some(m.name()));
    let rack = RACKS.into_iter().find(|k| i.key.strip_prefix("rack:") == Some(crate::params::rack_kind(*k)));
    let entries = nova.plugins.catalog.entries();
    let plugin = entries.into_iter().find(|e| i.key == plugin_key(e.id.format, &e.id.uid));
    let kind = native.map(|m| DeviceKind::Native(Box::new(Native::new(m))));
    let kind = kind.or(rack.map(|k| DeviceKind::Rack(Box::new(Rack::new(k)))));
    let kind = kind.or(plugin.map(|e| DeviceKind::Plugin(Box::new(Plugin::new(e.id.clone(), e.instrument)))));
    kind.map(Load::Device)
}

/// What the picked lines put in the song together: several files, or the last of the others.
fn load_picked(nova: &Nova) -> Option<Load> {
    let all: Vec<Load> = nova.browser.picked().into_iter().filter_map(|n| load_of(nova, n)).collect();
    let files = |l: &Load| if let Load::Files(f) = l { Some(f.clone()) } else { None };
    let paths: Vec<PathBuf> = all.iter().filter_map(files).flatten().collect();
    if paths.len() == all.len() && !paths.is_empty() { Some(Load::Files(paths)) } else { all.into_iter().next_back() }
}

/// The folder of the project, once it has one.
pub fn project_folder(nova: &Nova) -> Option<PathBuf> {
    let dir = nova.view.file.as_ref()?.parent()?;
    let own = dir.join("Samples").is_dir() || file_name(dir).ends_with(nova_project::folder::SUFFIX);
    own.then(|| dir.to_path_buf())
}

/// Once per frame, before anything is drawn.
pub fn update(nova: &mut Nova, ctx: &Context) {
    keep_prefs(nova);
    follow_folders(nova);
    if let Some(id) = nova.browser.swap
        && edit::find_device(nova.project(), id).is_none()
    {
        nova.browser.swap = None;
    }
    load::update(nova);
    preview::update(nova);
    drag(nova, ctx);
    let b = &mut nova.browser;
    if let Some((path, done)) = &b.reading
        && let Ok(p) = done.try_recv()
    {
        b.projects.insert(path.clone(), p);
        (b.reading, b.stale) = (None, true);
    }
    if !b.open {
        return;
    }
    let version = (b.index.as_ref().map_or(0, Index::version), nova.plugins.catalog_version());
    if b.seen != Some(version) {
        if let Some(i) = &b.index {
            b.snapshot = i.snapshot();
        }
        b.seen = Some(version);
        nova.browser.own = own_items(nova);
        nova.browser.stale = true;
    }
    if std::mem::take(&mut nova.browser.stale) {
        build(nova);
    }
}

fn keep_prefs(nova: &mut Nova) {
    let b = &mut nova.browser;
    if let Some((file, saved)) = &mut b.saved
        && *saved != b.prefs
    {
        *saved = b.prefs.clone();
        if let Err(e) = write_settings(file, &b.prefs) {
            nova.view.message = format!("{}: {e}", file.display());
        }
    }
}

fn follow_folders(nova: &mut Nova) {
    let Some(index) = &nova.browser.index else { return };
    let mut roots: Vec<PathBuf> = nova.places.library.iter().chain(&nova.places.folders).cloned().collect();
    roots.extend(project_folder(nova));
    roots.extend(nova.places.plugin_presets.clone());
    // Those inside of another one come with it.
    let inside = |r: &PathBuf| roots.iter().any(|o| o != r && r.starts_with(o));
    let mut all: Vec<PathBuf> = roots.iter().filter(|r| !inside(r)).cloned().collect();
    all.sort();
    all.dedup();
    if nova.browser.roots.as_ref() != Some(&all) {
        index.set_roots(all.clone());
        nova.browser.roots = Some(all);
    }
}

/// Files go to what takes those of the system; the rest is dropped once all is drawn.
fn drag(nova: &mut Nova, ctx: &Context) {
    if nova.browser.drag.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        nova.browser.drag = None;
    }
    let (released, pos) = ctx.input(|i| (i.pointer.any_released(), i.pointer.latest_pos()));
    let mut files = Vec::new();
    let over = matches!(nova.browser.drag, Some(Load::Files(_)));
    if over && released {
        // Back over the browser, it is let go of.
        if pos.is_some_and(|p| p.x > nova.browser.width)
            && let Some(Load::Files(f)) = nova.browser.drag.take()
        {
            files = f;
        }
        nova.browser.drag = None;
    }
    crate::drops::offer(ctx, over && !released, files);
}

/// Once all is drawn.
pub fn drop(nova: &mut Nova, ui: &egui::Ui) {
    let Some(what) = nova.browser.drag.clone() else { return };
    let (released, pos) = ui.input(|i| (i.pointer.any_released(), i.pointer.latest_pos()));
    if let Some(pos) = pos.filter(|p| p.x > nova.browser.width) {
        load::drop(nova, ui, &what, pos, released);
    }
    if released {
        nova.browser.drag = None;
    }
}

/// Puts in the song what is picked; unfolds a folder.
pub fn load_selected(nova: &mut Nova) {
    let folder =
        nova.browser.position().filter(|k| matches!(nova.browser.rows[*k].node, Node::Folder(_) | Node::Group { .. }));
    if let Some(k) = folder {
        let r = &nova.browser.rows[k];
        let (key, open) = (r.node.key(), r.open == Some(true));
        return nova.browser.unfold(&key, !open);
    }
    let Some(what) = load_picked(nova) else { return };
    if let Load::Tracks(path, ids) = &what
        && ids.is_empty()
        && nova.browser.swap.is_none()
    {
        // A whole project is opened; dragged, its tracks come into this one.
        let path = path.clone();
        return crate::files::open_asking(nova, &path);
    }
    preview::stop(nova);
    if let Load::Groove(g) = &what {
        return crate::grooves::load(nova, g);
    }
    load::selected(nova, &what);
}

/// What is dragged from now on.
pub fn start_drag(nova: &mut Nova, k: usize) {
    let b = &mut nova.browser;
    let Some(key) = b.rows.get(k).map(|r| r.node.key()) else { return };
    if !b.selected.contains(&key) {
        b.pick(k, false, false);
    }
    nova.browser.drag = load_picked(nova);
    let picked = nova.browser.picked();
    nova.browser.drag_name = match &picked[..] {
        [one] => one.name(),
        all => s::items(all.len()),
    };
    preview::stop(nova);
}

/// Hears what is picked. `always`: even when preview is off.
pub fn listen(nova: &mut Nova, always: bool) {
    if !(always || nova.browser.prefs.preview) {
        return;
    }
    let picked = nova.browser.position().and_then(|k| load_of(nova, &nova.browser.rows[k].node));
    match picked {
        Some(what) => preview::play(nova, &what),
        None => preview::stop(nova),
    }
}

/// Looks for what can replace a device; what is loaded takes its place until this ends.
pub fn hot_swap(nova: &mut Nova, id: DeviceId) {
    if nova.browser.swap == Some(id) {
        nova.browser.swap = None;
        return;
    }
    let Some((_, d)) = edit::find_device(nova.project(), id) else { return };
    let is_drum = d.rack().is_some_and(|r| r.kind == RackKind::Drum);
    let (of, plugin, role) = (device_name(&d.kind), d.plugin().map(|p| p.id.clone()), d.kind.role());
    let place = match (&plugin, role) {
        (Some(_), _) => PLUGINS.to_vec(),
        (None, Role::Instrument) if is_drum => vec![Kind::Drum],
        (None, Role::Instrument) => INSTRUMENTS.to_vec(),
        (None, Role::Audio) => vec![Kind::AudioEffect],
        (None, Role::Midi) => vec![Kind::MidiEffect],
    };
    let b = &mut nova.browser;
    b.open = true;
    b.swap = Some(id);
    nova.grooves.swap = None;
    b.go(Place::Kinds(place));
    // What it is now is shown, with its presets.
    if let Some(p) = plugin {
        let part = if role == Role::Instrument { s::INSTRUMENTS } else { s::EFFECTS };
        b.unfold(&format!("group:{part}"), true);
        b.unfold(&format!("group:{part}/{}", p.vendor), true);
        b.selected = vec![plugin_key(p.format, &p.uid)];
    } else {
        let own = own_items(nova).into_iter().find(|i| i.name == of).map(|i| i.key.clone());
        if let Some(key) = own {
            nova.browser.unfold(&key, true);
            nova.browser.selected = vec![key];
        }
    }
    nova.browser.reveal = true;
    nova.view.focus = crate::keymap::Context::Browser;
}

/// Runs an action while the browser has the keyboard. `false`: not for it.
pub fn run(nova: &mut Nova, action: Action) -> bool {
    let b = &mut nova.browser;
    match action {
        Action::Up | Action::Down | Action::ExtendUp | Action::ExtendDown => {
            let down = matches!(action, Action::Down | Action::ExtendDown);
            let last = b.rows.len().saturating_sub(1);
            let to = match b.position() {
                Some(k) if down => (k + 1).min(last),
                Some(k) => k.saturating_sub(1),
                None => 0,
            };
            let more = matches!(action, Action::ExtendUp | Action::ExtendDown);
            b.pick(to, false, more);
            b.reveal = true;
            listen(nova, false);
        }
        Action::Left => {
            let Some(k) = b.position() else { return true };
            if b.rows[k].open == Some(true) {
                let key = b.rows[k].node.key();
                b.unfold(&key, false);
            } else if let Some(up) = b.rows[..k].iter().rposition(|r| r.depth < b.rows[k].depth) {
                b.pick(up, false, false);
                b.reveal = true;
            }
        }
        Action::Right => {
            let Some(k) = b.position() else { return true };
            match b.rows[k].open {
                Some(false) => {
                    let key = b.rows[k].node.key();
                    b.unfold(&key, true);
                }
                Some(true) => return run(nova, Action::Down),
                None => listen(nova, true),
            }
        }
        Action::SelectAll => {
            b.selected = b.rows.iter().filter(|r| r.node.item().is_some()).map(|r| r.node.key()).collect();
        }
        Action::BrowserLoad => load_selected(nova),
        Action::BrowserListen => listen(nova, true),
        Action::ItemColor(c) => {
            let keys = b.picked_keys();
            if let Some(i) = b.index.as_ref().filter(|_| !keys.is_empty()) {
                match c {
                    0 => i.clear_colors(keys),
                    c => {
                        let bit = 1u8 << (c - 1);
                        let on = !b.picked().iter().filter_map(|n| n.item()).all(|i| i.colors & bit != 0);
                        i.color(keys, c - 1, on);
                    }
                }
            }
        }
        Action::HotSwap | Action::BrowserEscape => {
            b.swap = None;
            nova.grooves.swap = None;
            preview::stop(nova);
        }
        _ => return false,
    }
    true
}

fn compare(a: &Item, b: &Item, by: Sort) -> std::cmp::Ordering {
    match by {
        Sort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        Sort::Type => a.kind.cmp(&b.kind),
        Sort::Length => a.seconds.unwrap_or(0.0).total_cmp(&b.seconds.unwrap_or(0.0)),
        Sort::Modified => a.modified.cmp(&b.modified),
    }
}

struct Builder<'a> {
    b: &'a Browser,
    /// Presets, by the name of their device.
    presets: HashMap<&'a str, Vec<&'a Arc<Item>>>,
    rows: Vec<Row>,
    /// A project that is unfolded and not read yet.
    wants: Option<(PathBuf, i64)>,
}

impl<'a> Builder<'a> {
    fn sorted(&self, mut all: Vec<Arc<Item>>) -> Vec<Arc<Item>> {
        let (by, down) = self.b.sort;
        // They come in the order of names, or of what fits best.
        if by != Sort::Name {
            all.sort_by(|a, b| compare(a, b, by));
        }
        if down {
            all.reverse();
        }
        all
    }

    fn open(&self, key: &str) -> bool {
        self.b.unfolded.contains(key)
    }

    fn item(&mut self, i: &Arc<Item>, depth: u8) {
        let presets = if i.path.is_none() { self.presets.get(i.name.as_str()).cloned() } else { None };
        let unfolds = presets.is_some() || i.kind == Kind::Project;
        let open = unfolds.then(|| self.open(&i.key));
        self.rows.push(Row { node: Node::Item(i.clone()), depth, open });
        if open != Some(true) {
            return;
        }
        for p in presets.into_iter().flatten() {
            self.rows.push(Row { node: Node::Item(p.clone()), depth: depth + 1, open: None });
        }
        if let Some(path) = i.path.as_ref().filter(|_| i.kind == Kind::Project) {
            self.project(path, i.modified, depth + 1);
        }
    }

    fn project(&mut self, file: &Path, modified: i64, depth: u8) {
        let Some((_, p)) = self.b.projects.get(file).filter(|p| p.0 == modified) else {
            self.wants = Some((file.to_path_buf(), modified));
            return;
        };
        for t in p.iter().flat_map(|p| &p.tracks) {
            let inner = depth + t_depth(p.as_deref(), t.id);
            let node = Node::Track { file: file.to_path_buf(), id: t.id, name: t.name.clone(), color: t.color };
            let open = (!t.clips.is_empty()).then(|| self.open(&node.key()));
            self.rows.push(Row { node, depth: inner, open });
            for c in t.clips.iter().filter(|_| open == Some(true)) {
                let (name, color) = (c.clip.name.clone(), c.clip.color);
                let node = Node::Clip { file: file.to_path_buf(), id: c.id, name, color };
                self.rows.push(Row { node, depth: inner + 1, open: None });
            }
        }
    }

    fn folder(&mut self, at: &Path, depth: u8) {
        let Some(f) = self.b.snapshot.folders.get(at) else { return };
        for inner in &f.folders {
            let node = Node::Folder(inner.clone());
            let open = self.open(&node.key());
            self.rows.push(Row { node, depth, open: Some(open) });
            if open {
                self.folder(inner, depth + 1);
            }
        }
        let items = f.items.iter().filter_map(|k| self.b.snapshot.items.get(*k)).cloned().collect();
        for i in self.sorted(items) {
            self.item(&i, depth);
        }
    }

    fn group(&mut self, key: String, name: &str, depth: u8) -> bool {
        let open = self.open(&key);
        self.rows.push(Row { node: Node::Group { key, name: name.to_owned() }, depth, open: Some(open) });
        open
    }

    /// Instruments and effects, then who makes them.
    fn plugins(&mut self) {
        for (name, kind) in [(s::INSTRUMENTS, Kind::PluginInstrument), (s::EFFECTS, Kind::PluginEffect)] {
            let all: Vec<_> = self.b.own.iter().filter(|i| i.kind == kind).cloned().collect();
            if all.is_empty() || !self.group(format!("group:{name}"), name, 0) {
                continue;
            }
            let mut makers: Vec<&str> = all.iter().map(|i| i.of.as_str()).collect();
            makers.sort_by_key(|m| m.to_lowercase());
            makers.dedup();
            for m in makers {
                if self.group(format!("group:{name}/{m}"), if m.is_empty() { s::UNKNOWN_VENDOR } else { m }, 1) {
                    let theirs = all.iter().filter(|i| i.of == m).cloned().collect();
                    for i in self.sorted(theirs) {
                        self.item(&i, 2);
                    }
                }
            }
        }
        let known: HashSet<&str> = self.b.own.iter().map(|i| i.name.as_str()).collect();
        for i in self.b.snapshot.items.iter().filter(|i| i.kind == Kind::PluginPreset) {
            if !known.contains(i.of.as_str()) {
                self.rows.push(Row { node: Node::Item(i.clone()), depth: 0, open: None });
            }
        }
    }
}

fn t_depth(p: Option<&Project>, t: TrackId) -> u8 {
    let mut n = 0;
    let mut at = p.and_then(|p| p.track(t)).and_then(|t| t.parent);
    while let Some(g) = at {
        n += 1;
        at = p.and_then(|p| p.track(g)).and_then(|t| t.parent);
    }
    n
}

/// Makes the lines again.
fn build(nova: &mut Nova) {
    let b = &nova.browser;
    let mut presets: HashMap<&str, Vec<&Arc<Item>>> = HashMap::new();
    for i in b.snapshot.items.iter().filter(|i| !i.of.is_empty()) {
        presets.entry(&i.of).or_default().push(i);
    }
    let mut make = Builder { b, presets, rows: Vec::new(), wants: None };
    let everything = || b.own.iter().chain(b.snapshot.items.iter());
    match &b.query.place {
        Place::Folder(f) if b.query.is_open() => make.folder(f, 0),
        Place::Kinds(k) if b.query.is_open() && k[..] == PLUGINS => make.plugins(),
        Place::Kinds(k) if b.query.is_open() => {
            let own: Vec<_> = b.own.iter().filter(|i| k.contains(&i.kind)).cloned().collect();
            let names: HashSet<String> = own.iter().map(|i| i.name.clone()).collect();
            for i in make.sorted(own) {
                make.item(&i, 0);
            }
            // The presets of the devices are inside them.
            let rest = b.snapshot.items.iter().filter(|i| k.contains(&i.kind) && !names.contains(&i.of));
            for i in make.sorted(rest.cloned().collect()) {
                make.item(&i, 0);
            }
        }
        _ => {
            let mut found = search(everything(), &b.query);
            if b.query.text.trim().is_empty() && matches!(b.query.place, Place::All | Place::Color(_)) {
                found.sort_by_cached_key(|i| i.name.to_lowercase());
            }
            for i in make.sorted(found) {
                make.item(&i, 0);
            }
        }
    }
    let (rows, wants) = (make.rows, make.wants);
    let here = Query { place: b.query.place.clone(), ..Default::default() };
    let there = search(everything(), &here);
    let tags: std::collections::BTreeSet<&String> = there.iter().flat_map(|i| &i.tags).collect();
    let tags: Vec<String> = tags.into_iter().cloned().collect();
    let b = &mut nova.browser;
    (b.rows, b.all_tags) = (Arc::new(rows), tags);
    if let Some((path, modified)) = wants.filter(|_| b.reading.is_none()) {
        let (tell, done) = channel();
        let file = path.clone();
        let run = move || {
            let _ = tell.send((modified, nova_project::load(&file).ok().map(Arc::new)));
        };
        if std::thread::Builder::new().name("nova-unfold".into()).spawn(run).is_ok() {
            b.reading = Some((path, done));
        }
    }
}

/// Writes a preset or a clip in the User Library, or keeps a name.
pub fn keep(nova: &mut Nova, what: &Naming) {
    let done = match what {
        Naming::Label(name) => {
            if let Some(i) = &nova.browser.index {
                i.label(name.trim(), Some(&nova.browser.query_text()));
            }
            return;
        }
        Naming::Color(c, name) => {
            if let Some(i) = &nova.browser.index {
                i.name_color(*c, name.trim());
            }
            return;
        }
        Naming::Preset(id, _) => {
            // Plug-ins give their whole state.
            let p = nova.plugins.rack.stamp(nova.project());
            nova_core::import::preset(&p, *id)
        }
        Naming::Clip(id, _) => nova_core::import::saved_clip(nova.project(), *id),
        Naming::Groove(id, name) => {
            let g = nova_core::groove::find(nova.project(), *id).cloned();
            let named = |g| nova_core::groove::Groove { name: name.trim().to_owned(), ..g };
            g.map(|g| Project { grooves: vec![named(g)], ..Project::default() })
        }
    };
    let (Some(p), Some(path)) = (done, keep_path(nova, what)) else { return };
    nova.view.message = match write(&p, &path) {
        Ok(()) => s::saved(&path.display().to_string()),
        Err(e) => format!("{}: {e}", path.display()),
    };
    nova.browser.written(vec![path]);
}

fn write(p: &Project, path: &Path) -> Result<(), nova_project::Error> {
    path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    nova_project::save(p, path)
}

/// Where it is written.
pub fn keep_path(nova: &Nova, what: &Naming) -> Option<PathBuf> {
    let library = nova.places.library.as_ref()?;
    let named = |name: &str, ext: &str| format!("{}.{ext}", nova_io::decode::file_name(name.trim()));
    match what {
        Naming::Preset(id, name) => {
            let of = device_name(&edit::find_device(nova.project(), *id)?.1.kind);
            let dir = library.join("Presets").join(nova_io::decode::file_name(&of));
            Some(dir.join(named(name, load::PRESET)))
        }
        Naming::Clip(_, name) => Some(library.join("Clips").join(named(name, load::CLIP))),
        Naming::Groove(_, name) => Some(library.join("Grooves").join(named(name, load::GROOVE))),
        Naming::Label(_) | Naming::Color(..) => None,
    }
}

/// Keeps the settings of a clip for its file ("Save Default Clip").
pub fn save_default_clip(nova: &mut Nova, id: PlacementId) {
    let p = nova.project();
    let Some((_, c)) = edit::find(p, id) else { return };
    let file = c.clip.audio().and_then(|(a, _)| p.assets.get(&a)).map(|a| load::default_clip(Path::new(&a.path)));
    let (Some(file), Some(kept)) = (file, nova_core::import::saved_clip(p, id)) else { return };
    nova.view.message = match write(&kept, &file) {
        Ok(()) => s::saved(&file.display().to_string()),
        Err(e) => format!("{}: {e}", file.display()),
    };
}

impl Browser {
    /// The search with its tags, as text.
    fn query_text(&self) -> String {
        let tags = self.query.tags.iter().map(|t| format!("#{}", t.split_once('/').map_or(t.as_str(), |t| t.1)));
        let tags = tags.map(|t| t.replace(' ', "_"));
        self.query.text.split_whitespace().map(str::to_owned).chain(tags).collect::<Vec<_>>().join(" ")
    }
}
