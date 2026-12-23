//! New, open and save. The interface state that belongs to a project (zoom, track heights)
//! is saved with it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use nova_core::arrangement::{DeviceId, PlacementId, TrackId};
use nova_core::history::History;
use nova_core::project::Project;
use nova_core::time::Ticks;
use nova_project::midi_file::{self, MidiFile};
use serde_json::{Value, json};

use rfd::AsyncFileDialog;

use crate::app::Nova;
use crate::arrange::{ArrangeState, Selection};
use crate::ask::{self, Kind};
use crate::strings as s;

fn view_json(nova: &Nova) -> Value {
    let a = &nova.arrange;
    let m = &nova.mixer;
    let heights: HashMap<String, f32> = a.heights.iter().map(|(k, v)| (k.0.to_string(), *v)).collect();
    let folded: Vec<u64> = a.folded.iter().map(|t| t.0).collect();
    json!({
        "px_per_quarter": a.px_per_quarter,
        "scroll": a.scroll,
        "heights": heights,
        "folded": folded,
        "insert": nova.view.insert.0,
        "clip_view": { "open": nova.clip_view.open, "height": nova.clip_view.height },
        "closed": a.closed.iter().map(|t| t.0).collect::<Vec<u64>>(),
        "mixer": {
            "open": m.open, "height": m.height, "io": m.io, "sends": m.sends, "returns": m.returns,
            "delay": m.delay, "load": m.load,
            "exclusive_solo": m.exclusive_solo, "exclusive_arm": m.exclusive_arm,
            "solo_in_place": nova.view.solo_in_place, "compensation": nova.view.compensation,
        },
        "device_view": {
            "open": nova.device_view.open, "height": nova.device_view.height,
            "folded": nova.device_view.folded.iter().map(|d| d.0).collect::<Vec<u64>>(),
            "compact": nova.device_view.compact.iter().map(|d| d.0).collect::<Vec<u64>>(),
        },
        "windows": nova.plugins.positions.iter().map(|(d, at)| (d.0.to_string(), *at)).collect::<HashMap<_, _>>(),
        "browser": { "open": nova.browser.open, "width": nova.browser.width },
        "follow": a.follow.on,
        "export": nova.export.settings,
        "wave_zoom": a.wave_zoom,
        "grid": { "adaptive": a.grid.adaptive, "level": a.grid.level, "triplet": a.grid.triplet, "snap": a.grid.snap },
    })
}

fn apply_view(nova: &mut Nova, v: &Value) {
    let mut a = ArrangeState::default();
    if let Some(x) = v["px_per_quarter"].as_f64() {
        a.px_per_quarter = x as f32;
    }
    if let Some(x) = v["scroll"].as_f64() {
        a.scroll = x;
    }
    if let Some(h) = v["heights"].as_object() {
        a.heights = h.iter().filter_map(|(k, v)| Some((TrackId(k.parse().ok()?), v.as_f64()? as f32))).collect();
    }
    if let Some(f) = v["folded"].as_array() {
        a.folded = f.iter().filter_map(|x| x.as_u64().map(TrackId)).collect::<HashSet<_>>();
    }
    if let Some(f) = v["closed"].as_array() {
        a.closed = f.iter().filter_map(|x| x.as_u64().map(TrackId)).collect::<HashSet<_>>();
    }
    let m = &v["mixer"];
    let flag = |name: &str, default: bool| m[name].as_bool().unwrap_or(default);
    let (lo, hi) = (crate::mixer_view::MIN_HEIGHT, crate::mixer_view::MAX_HEIGHT);
    let height = m["height"].as_f64().map_or(crate::mixer_view::DEFAULT_HEIGHT, |h| h as f32).clamp(lo, hi);
    nova.mixer = crate::strip::MixerView {
        open: flag("open", false),
        height,
        io: flag("io", true),
        sends: flag("sends", true),
        returns: flag("returns", true),
        delay: flag("delay", false),
        load: flag("load", false),
        exclusive_solo: flag("exclusive_solo", true),
        exclusive_arm: flag("exclusive_arm", true),
        ..Default::default()
    };
    nova.view.solo_in_place = flag("solo_in_place", false);
    nova.view.compensation = flag("compensation", true);
    a.follow.on = v["follow"].as_bool().unwrap_or(true);
    a.wave_zoom = v["wave_zoom"].as_f64().map_or(1.0, |z| z as f32).clamp(1.0, 32.0);
    let g = &v["grid"];
    if g.is_object() {
        a.grid.adaptive = g["adaptive"].as_bool().unwrap_or(true);
        a.grid.level = g["level"].as_u64().unwrap_or(2) as usize;
        a.grid.triplet = g["triplet"].as_bool().unwrap_or(false);
        a.grid.snap = g["snap"].as_bool().unwrap_or(true);
    }
    nova.arrange = a;
    let c = &v["clip_view"];
    nova.clip_view.open = c["open"].as_bool().unwrap_or(false);
    let (lo, hi) = (crate::clip_view::MIN_HEIGHT, crate::clip_view::MAX_HEIGHT);
    nova.clip_view.height = c["height"].as_f64().map_or(crate::clip_view::DEFAULT_HEIGHT, |h| h as f32).clamp(lo, hi);
    let d = &v["device_view"];
    let ids = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_u64().map(DeviceId)).collect();
    let (lo, hi) = (crate::device_view::MIN_HEIGHT, crate::device_view::MAX_HEIGHT);
    let view = &mut nova.device_view;
    view.open = d["open"].as_bool().unwrap_or(false);
    view.height = d["height"].as_f64().map_or(crate::device_view::DEFAULT_HEIGHT, |h| h as f32).clamp(lo, hi);
    (view.folded, view.compact) = (ids(&d["folded"]), ids(&d["compact"]));
    if let Some(w) = v["windows"].as_object() {
        let at = |v: &Value| Some((v[0].as_i64()? as i32, v[1].as_i64()? as i32));
        nova.plugins.positions = w.iter().filter_map(|(k, v)| Some((DeviceId(k.parse().ok()?), at(v)?))).collect();
    }
    let b = &v["browser"];
    if let Some(open) = b["open"].as_bool() {
        let (lo, hi) = (crate::browser::MIN_WIDTH, crate::browser::MAX_WIDTH);
        nova.browser.open = open;
        nova.browser.width = b["width"].as_f64().map_or(crate::browser::DEFAULT_WIDTH, |w| w as f32).clamp(lo, hi);
    }
    nova.export.settings = serde_json::from_value(v["export"].clone()).unwrap_or_default();
    nova.view.insert = Ticks(v["insert"].as_i64().unwrap_or(0));
}

/// Replaces the document. Stops playback first.
fn replace(nova: &mut Nova, project: Project, file: Option<PathBuf>) {
    nova.audio.send(nova_engine::realtime::Command::Stop);
    nova.history = History::new(project);
    nova.arrange = ArrangeState::default();
    nova.arrange.selection = Selection::None;
    nova.automation.close_project();
    nova.clip_view = Default::default();
    let (pitch_lock, preview) = (nova.notes.pitch_lock, nova.notes.preview);
    nova.notes = Default::default();
    (nova.notes.pitch_lock, nova.notes.preview) = (pitch_lock, preview);
    nova.device_view = Default::default();
    nova.export = Default::default();
    nova.missing = Default::default();
    nova.browser.swap = None;
    crate::preview::stop(nova);
    nova.plugins.close_project();
    nova.media.close_project();
    nova.view.insert = Ticks::ZERO;
    nova.view.file = file;
    nova.saved_revision = nova.history.revision();
}

/// Asks to save unsaved changes. `then` runs unless the user cancels.
fn confirm_discard(nova: &mut Nova, then: impl FnOnce(&mut Nova) + 'static) {
    if !nova.is_dirty() {
        return then(nova);
    }
    ask::question(nova, s::SAVE_CHANGES, &[s::SAVE_PROJECT, s::DONT_SAVE, s::CANCEL], |nova, answer| match answer {
        0 => save_then(nova, false, |nova| {
            if !nova.is_dirty() {
                then(nova);
            }
        }),
        1 => then(nova),
        _ => {}
    });
}

/// The window is about to close. `false`: not yet, there is something to ask.
pub fn may_close(nova: &mut Nova) -> bool {
    if nova.view.leaving || !nova.is_dirty() {
        return true;
    }
    if !nova.asking.busy() {
        confirm_discard(nova, |nova| nova.view.leaving = true);
    }
    false
}

/// An empty project, or the default one of the user.
pub fn new(nova: &mut Nova) {
    confirm_discard(nova, start);
}

pub fn start(nova: &mut Nova) {
    match nova.places.default_project().filter(|f| f.is_file()) {
        Some(f) => load(nova, &f, false),
        None => replace(nova, Project::default(), None),
    }
}

/// A project that starts as a template.
pub fn new_from(nova: &mut Nova, template: &Path) {
    let template = template.to_path_buf();
    confirm_discard(nova, move |nova| load(nova, &template, false));
}

pub fn open_dialog(nova: &mut Nova) {
    confirm_discard(nova, |nova| {
        let dialog = AsyncFileDialog::new().add_filter(s::PROJECT_FILES, &[nova_project::EXTENSION]);
        ask::path(nova, Kind::Open, dialog, |nova, path| open(nova, &path));
    });
}

/// The same for a file that is known.
pub fn open_asking(nova: &mut Nova, path: &Path) {
    let path = path.to_path_buf();
    confirm_discard(nova, move |nova| open(nova, &path));
}

pub fn open(nova: &mut Nova, path: &Path) {
    load(nova, path, true);
}

/// `keep`: saving writes to the same file.
fn load(nova: &mut Nova, path: &Path, keep: bool) {
    match nova_project::load_with_view(path) {
        Ok((p, v)) => {
            let path = std::path::absolute(path).unwrap_or(path.to_path_buf());
            replace(nova, p, keep.then_some(path));
            apply_view(nova, &v);
            nova.view.message.clear();
            crate::missing::check(nova);
        }
        Err(e) => nova.view.message = format!("{}: {e}", path.display()),
    }
}

fn ask_where(nova: &mut Nova, then: impl FnOnce(&mut Nova, PathBuf) + 'static) {
    let name = nova.view.file.as_ref().and_then(|f| f.file_name());
    let name =
        name.map_or(format!("{}.{}", s::UNTITLED, nova_project::EXTENSION), |n| n.to_string_lossy().into_owned());
    let mut dialog =
        AsyncFileDialog::new().add_filter(s::PROJECT_FILES, &[nova_project::EXTENSION]).set_file_name(name);
    if let Some(dir) = nova.view.file.as_ref().and_then(|f| f.parent()) {
        dialog = dialog.set_directory(dir);
    }
    ask::path(nova, Kind::Save, dialog, |nova, mut p| {
        if p.extension().is_none_or(|e| e != nova_project::EXTENSION) {
            p = PathBuf::from(format!("{}.{}", p.display(), nova_project::EXTENSION));
        }
        then(nova, nova_project::folder::place(&p));
    });
}

/// Saves to the current file, or asks where (`as_new`, or never saved).
pub fn save(nova: &mut Nova, as_new: bool) {
    save_then(nova, as_new, |_| {});
}

fn save_then(nova: &mut Nova, as_new: bool, then: impl FnOnce(&mut Nova) + 'static) {
    if let Some(path) = nova.view.file.clone().filter(|_| !as_new) {
        save_to(nova, &path);
        return then(nova);
    }
    ask_where(nova, |nova, path| {
        save_to(nova, &path);
        then(nova);
    });
}

/// Saves elsewhere, and goes on with the current file.
pub fn save_copy(nova: &mut Nova) {
    ask_where(nova, |nova, path| {
        nova.view.message = match write(nova, &path) {
            Ok(()) => s::saved(&path.display().to_string()),
            Err(e) => format!("{}: {e}", path.display()),
        };
    });
}

/// Writes the project as it is, keeping the version that was there.
pub fn write(nova: &mut Nova, path: &Path) -> Result<(), nova_project::Error> {
    path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    // The plug-ins give their complete state.
    let project = nova.plugins.rack.stamp(nova.project());
    nova_project::folder::backup(path)?;
    nova_project::save_with_view(&project, &view_json(nova), path)
}

pub fn save_to(nova: &mut Nova, path: &Path) {
    let done = bring_in(nova, path).map_err(nova_project::Error::from).and_then(|old| {
        write(nova, path)?;
        // They are in the project now, and the project is safe.
        old.iter().for_each(|f| _ = std::fs::remove_file(f));
        Ok(())
    });
    match done {
        Ok(()) => {
            nova.view.file = Some(path.to_path_buf());
            nova.saved_revision = nova.history.revision();
            nova.view.message = s::saved(&path.display().to_string());
        }
        Err(e) => nova.view.message = format!("{}: {e}", path.display()),
    }
}

/// Copies what was recorded or made before the first save to the folder of the project.
/// Returns the files that are no longer needed.
fn bring_in(nova: &mut Nova, path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let from = crate::commands::unsaved_dir();
    let p = nova.project();
    let here = |id: &nova_core::arrangement::AssetId| Path::new(&p.assets[id].path).starts_with(&from);
    let ids: Vec<_> =
        nova_project::folder::used(p).into_iter().filter(|id| p.assets.contains_key(id) && here(id)).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let old = ids.iter().map(|id| PathBuf::from(&p.assets[id].path)).collect();
    let to = |f: &Path| f.strip_prefix(&from).ok().and_then(|f| f.parent()).unwrap_or(Path::new("")).to_path_buf();
    let new = nova_project::folder::collect(p, &ids, path.parent().unwrap_or(Path::new("")), &to, &|_| true)?;
    nova.history.amend(|p| nova_project::folder::moved(p, &new));
    Ok(old)
}

const MIDI_EXTENSIONS: [&str; 2] = ["mid", "midi"];

pub fn is_midi(path: &Path) -> bool {
    path.extension().is_some_and(|e| MIDI_EXTENSIONS.iter().any(|m| e.eq_ignore_ascii_case(m)))
}

/// Puts MIDI files in the song, one after the other. When one has its own tempo or signatures,
/// the user says whether the song takes them. `errors` are shown at the end, with the new ones.
pub fn import_midi_files(
    nova: &mut Nova,
    files: Vec<PathBuf>,
    first: Option<usize>,
    at: Ticks,
    mut errors: Vec<String>,
) {
    let mut left = files.into_iter();
    while let Some(path) = left.next() {
        let own_time = std::fs::read(&path).ok().and_then(|b| MidiFile::parse(&b).ok());
        if own_time.is_some_and(|f| !f.tracks.is_empty() && f.changes_time(nova.project(), at)) {
            let left: Vec<_> = left.collect();
            return ask::question(nova, s::IMPORT_TIME, &[s::YES, s::NO], move |nova, answer| {
                errors.extend(import_midi(nova, &path, first, at, || answer == 0).err());
                import_midi_files(nova, left, first, at, errors);
            });
        }
        errors.extend(import_midi(nova, &path, first, at, || false).err());
    }
    nova.view.message = errors.join("; ");
}

/// Puts a MIDI file in the song at `at`, from track `first` down. `take_time` is asked only when
/// the file would change the tempo or the signatures.
pub fn import_midi(
    nova: &mut Nova,
    path: &Path,
    first: Option<usize>,
    at: Ticks,
    take_time: impl FnOnce() -> bool,
) -> Result<(), String> {
    let error = |e: String| format!("{}: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| error(e.to_string()))?;
    let file = MidiFile::parse(&bytes).map_err(error)?;
    if file.tracks.is_empty() {
        return Err(error(s::NO_NOTES.to_owned()));
    }
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let time = file.changes_time(nova.project(), at) && take_time();
    let mut made = Vec::new();
    nova.history.edit(s::UNDO_IMPORT_MIDI, |p| made = file.import(p, first, at, &name, time));
    nova.arrange.selection = Selection::Clips(made);
    Ok(())
}

/// "Import MIDI File…": at the insert marker, on the selected track.
pub fn import_midi_dialog(nova: &mut Nova) {
    let dialog = AsyncFileDialog::new().add_filter(s::MIDI_FILES, &MIDI_EXTENSIONS);
    ask::path(nova, Kind::Open, dialog, |nova, path| {
        let p = nova.project();
        let first = nova.arrange.selection.tracks(p).first().and_then(|t| p.track_index(*t));
        import_midi_files(nova, vec![path], first, nova.view.insert, Vec::new());
    });
}

/// The MIDI clip that is selected, alone.
pub fn midi_clip(nova: &Nova) -> Option<PlacementId> {
    let Selection::Clips(ids) = &nova.arrange.selection else { return None };
    let [id] = ids[..] else { return None };
    nova_core::edit::find(nova.project(), id)?.1.clip.midi().map(|_| id)
}

pub fn export_midi_dialog(nova: &mut Nova, id: PlacementId) {
    let Some((_, clip)) = nova_core::edit::find(nova.project(), id) else { return };
    let name = if clip.clip.name.is_empty() { s::UNTITLED } else { &clip.clip.name };
    let name = format!("{}.mid", name.replace(['/', '\\'], "-"));
    let dialog = AsyncFileDialog::new().add_filter(s::MIDI_FILES, &MIDI_EXTENSIONS).set_file_name(name);
    ask::path(nova, Kind::Save, dialog, move |nova, mut path| {
        if path.extension().is_none() {
            path.set_extension("mid");
        }
        export_midi(nova, id, &path);
    });
}

pub fn export_midi(nova: &mut Nova, id: PlacementId, path: &Path) {
    let p = nova.project();
    let Some(bytes) = nova_core::edit::find(p, id).and_then(|(_, c)| midi_file::export(p, c)) else { return };
    nova.view.message = match std::fs::write(path, bytes) {
        Ok(()) => s::saved(&path.display().to_string()),
        Err(e) => format!("{}: {e}", path.display()),
    };
}
