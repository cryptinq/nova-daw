//! What comes from the browser goes into the song: files, devices, presets, clips and tracks of
//! other projects.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Pos2, Ui};
use nova_core::arrangement::{DeviceId, DeviceKind, PlacementId, TrackId, TrackKind};
use nova_core::edit;
use nova_core::import;
use nova_core::native::{Model, Role};
use nova_core::plugin::{Plugin, PluginFormat, PluginId};
use nova_core::project::Project;
use nova_core::time::Ticks;

use crate::app::Nova;
use crate::arrange::Selection;
use crate::device_view::{self, New, Spot};
use crate::strings as s;

pub const PRESET: &str = "novapreset";
pub const CLIP: &str = "novaclip";
pub const GROOVE: &str = "novagroove";
pub const PLUGIN_PRESET: &str = "vstpreset";

/// Something of the browser, ready to be put in the song.
#[derive(Debug, Clone)]
pub enum Load {
    Files(Vec<PathBuf>),
    Device(DeviceKind),
    Preset(PathBuf),
    PluginPreset(PathBuf),
    /// The first clip when none is told.
    Clip(PathBuf, Option<PlacementId>),
    /// All of them when none is told.
    Tracks(PathBuf, Vec<TrackId>),
    Groove(Box<nova_core::groove::Groove>),
}

/// Plays with the settings kept beside a sound ("Save Default Clip").
pub fn default_clip(sound: &Path) -> PathBuf {
    let mut name = sound.as_os_str().to_owned();
    name.push(format!(".{CLIP}"));
    name.into()
}

fn read(path: &Path) -> Result<Project, String> {
    nova_project::load(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The plug-in a preset is for, from its header.
fn plugin_of(nova: &Nova, path: &Path) -> Result<Plugin, String> {
    use std::io::Read;
    let fail = |why: &str| format!("{}: {why}", path.display());
    let mut head = [0u8; 40];
    let read = std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head));
    read.map_err(|e| fail(&e.to_string()))?;
    if &head[..4] != b"VST3" {
        return Err(fail(s::NOT_A_PRESET));
    }
    let uid = String::from_utf8_lossy(&head[8..40]).into_owned();
    let same = |id: &PluginId| id.format == PluginFormat::Vst3 && id.uid.eq_ignore_ascii_case(&uid);
    let found = nova.plugins.catalog.entries().into_iter().find(|e| same(&e.id));
    found.map(|e| Plugin::new(e.id.clone(), e.instrument)).ok_or_else(|| fail(s::PLUGIN_MISSING))
}

/// Files at a place of the arrangement. A sound on a MIDI track goes in a sampler.
pub fn files(nova: &mut Nova, paths: &[PathBuf], first: Option<TrackId>, at: Ticks) {
    let track = first.and_then(|l| nova.project().lane(l)).map(|(t, _)| (t.id, t.kind));
    if let (Some((track, TrackKind::Midi)), [path]) = (track, paths)
        && nova_io::decode::is_audio_file(path)
    {
        return sound_in_sampler(nova, track, path);
    }
    crate::commands::import_files(nova, paths, first, at);
}

fn sound_in_sampler(nova: &mut Nova, track: TrackId, path: &Path) {
    nova.arrange.selection = Selection::Tracks(vec![track]);
    nova.history.begin_gesture(s::UNDO_LOAD_SAMPLE);
    // Another sound for the sampler that is there.
    let p = nova.project();
    let is_sampler = |d: &&Arc<nova_core::arrangement::Device>| d.native().is_some_and(|n| n.model == Model::Sampler);
    let there = p.track(track).and_then(|t| t.chain.iter().find(is_sampler)).map(|d| d.id);
    let at = p.track(track).map_or(0, |t| t.chain.iter().take_while(|d| d.kind.role() == Role::Midi).count());
    let id = there.or_else(|| {
        let kind = DeviceKind::Native(Box::new(nova_core::native::Native::new(Model::Sampler)));
        device_view::add_at(nova, Spot::In(edit::Home::Track(track), at), &New::Kind(kind))
    });
    let done = match id {
        Some(id) => crate::sampler_view::load(nova, id, path),
        None => Err(s::DEVICE_REFUSED.to_owned()),
    };
    nova.history.end_gesture();
    nova.view.message = done.err().unwrap_or_default();
}

/// What a device or a preset gives.
fn devices(nova: &Nova, what: &Load) -> Result<Option<(New, Role)>, String> {
    Ok(match what {
        Load::Device(k) => Some((New::Kind(k.clone()), k.role())),
        Load::Preset(path) => {
            let p = read(path)?;
            let d = p.tracks.first().and_then(|t| t.chain.first()).ok_or(s::NOT_A_PRESET)?;
            let role = d.kind.role();
            Some((New::Preset(Box::new(p)), role))
        }
        Load::PluginPreset(path) => {
            let kind = DeviceKind::Plugin(Box::new(plugin_of(nova, path)?));
            let role = kind.role();
            Some((New::Kind(kind), role))
        }
        _ => None,
    })
}

/// Loads on the selected track, at the insert marker; in place of a device while it is
/// swapped.
pub fn selected(nova: &mut Nova, what: &Load) {
    nova.view.message.clear();
    if let Err(e) = try_selected(nova, what) {
        nova.view.message = e;
    }
}

fn try_selected(nova: &mut Nova, what: &Load) -> Result<(), String> {
    if let Some(id) = nova.browser.swap {
        return swap(nova, id, what);
    }
    let at = nova.view.insert;
    let p = nova.project();
    let shown = device_view::shown_track(nova);
    let track = nova.arrange.selection.lanes(p).first().copied().or(shown);
    if let Some((new, role)) = devices(nova, what)? {
        let fits = shown.filter(|t| edit::accepts(p, edit::Home::Track(*t), role));
        let id = match fits {
            Some(_) => device_view::add_new(nova, &new),
            None => on_new_track(nova, &new, role, None),
        };
        return after(nova, what, id);
    }
    place(nova, what, track, at)
}

/// The settings of a plug-in come once it is there.
fn after(nova: &mut Nova, what: &Load, id: Option<DeviceId>) -> Result<(), String> {
    let id = id.ok_or(s::DEVICE_REFUSED)?;
    if let Load::PluginPreset(path) = what {
        nova.browser.preset = Some((id, path.clone(), 0));
    }
    Ok(())
}

/// Frames a plug-in has to load.
const PATIENCE: u32 = 600;

/// Once per frame: presets for plug-ins that just came.
pub fn update(nova: &mut Nova) {
    let Some((id, path, n)) = nova.browser.preset.take() else { return };
    if nova.plugins.rack.get(id).is_some() {
        device_view::load_preset(nova, id, &path);
    } else if n < PATIENCE && edit::find_device(nova.project(), id).is_some() && nova.plugins.rack.trouble(id).is_none()
    {
        nova.browser.preset = Some((id, path, n + 1));
    }
}

fn on_new_track(nova: &mut Nova, new: &New, role: Role, at: Option<usize>) -> Option<DeviceId> {
    let kind = if role == Role::Audio { TrackKind::Audio } else { TrackKind::Midi };
    nova.history.begin_gesture(s::UNDO_ADD_DEVICE);
    let mut track = TrackId(0);
    nova.history.edit(s::UNDO_ADD_DEVICE, |p| track = edit::add_track(p, kind, at));
    let id = device_view::add_at(nova, Spot::In(edit::Home::Track(track), 0), new);
    nova.history.end_gesture();
    nova.arrange.selection = Selection::Tracks(vec![track]);
    id
}

/// Puts files, clips and tracks somewhere in the arrangement.
fn place(nova: &mut Nova, what: &Load, lane: Option<TrackId>, at: Ticks) -> Result<(), String> {
    match what {
        Load::Files(paths) => files(nova, paths, lane, at),
        Load::Clip(path, id) => {
            let from = read(path)?;
            let first = || from.tracks.iter().flat_map(|t| &t.clips).next().map(|c| c.id);
            let id = id.or_else(first).ok_or(s::NOT_A_CLIP)?;
            let midi = edit::find(&from, id).ok_or(s::NOT_A_CLIP)?.1.clip.midi().is_some();
            let kind = if midi { TrackKind::Midi } else { TrackKind::Audio };
            let mut new = None;
            nova.history.edit(s::UNDO_ADD_CLIP, |p| {
                let fits = |p: &Project, l: &TrackId| p.lane(*l).is_some_and(|(t, _)| t.kind == kind);
                let lane = lane.filter(|l| fits(p, l)).unwrap_or_else(|| edit::add_track(p, kind, None));
                new = import::clip(p, &from, id, lane, at);
            });
            nova.arrange.selection = Selection::Clips(vec![new.ok_or(s::TRACK_IS_FROZEN)?]);
        }
        Load::Tracks(path, ids) => {
            let from = read(path)?;
            let all = if ids.is_empty() { from.tracks.iter().map(|t| t.id).collect() } else { ids.clone() };
            let index = lane.and_then(|l| nova.project().lane(l)).and_then(|(t, _)| nova.project().track_index(t.id));
            let mut new = Vec::new();
            nova.history.edit(s::UNDO_IMPORT_TRACKS, |p| new = import::tracks(p, &from, &all, index));
            nova.arrange.selection = Selection::Tracks(new);
            crate::missing::check(nova);
        }
        Load::Device(_) | Load::Preset(_) | Load::PluginPreset(_) | Load::Groove(_) => {}
    }
    Ok(())
}

fn swap(nova: &mut Nova, id: DeviceId, what: &Load) -> Result<(), String> {
    if let Load::Files(paths) = what {
        let is_sampler = |n: &nova_core::native::Native| n.model == Model::Sampler;
        let sampler = edit::find_device(nova.project(), id).and_then(|(_, d)| d.native()).is_some_and(is_sampler);
        return match paths.iter().find(|p| nova_io::decode::is_audio_file(p)) {
            Some(path) if sampler => crate::sampler_view::load(nova, id, path),
            _ => Err(s::CANNOT_SWAP.to_owned()),
        };
    }
    let Some((new, _)) = devices(nova, what)? else { return Err(s::CANNOT_SWAP.to_owned()) };
    let mut there = None;
    nova.history.edit(s::HOT_SWAP, |p| {
        let new = match &new {
            New::Kind(kind) => {
                let kind = kind.clone();
                vec![Arc::new(nova_core::arrangement::Device { id: DeviceId(0), on: true, kind, sidechain: None })]
            }
            New::Preset(q) => import::devices(p, q),
        };
        there = import::swap(p, id, &new);
    });
    let there = there.ok_or(s::CANNOT_SWAP)?;
    nova.browser.swap = Some(there);
    nova.device_view.selected = vec![there];
    after(nova, what, Some(there))
}

/// What is dragged from the browser, over the window: shows where it would go, and puts it
/// there when it is let go. Files are for what takes them from the system too.
pub fn drop(nova: &mut Nova, ui: &Ui, what: &Load, pos: Pos2, released: bool) {
    if let Err(e) = try_drop(nova, ui, what, pos, released) {
        nova.view.message = e;
    }
}

fn try_drop(nova: &mut Nova, ui: &Ui, what: &Load, pos: Pos2, released: bool) -> Result<(), String> {
    if let Load::Groove(g) = what {
        return crate::grooves::drop(nova, ui, g, pos, released);
    }
    let place_at = crate::arrange::spot_at(nova, pos);
    if matches!(what, Load::Device(_) | Load::Preset(_) | Load::PluginPreset(_)) {
        let spot = device_view::spot_at(nova, ui, pos).or_else(|| {
            // Anywhere on the lanes of a track.
            let lane = place_at.and_then(|p| p.0)?;
            let r = crate::arrange::lane_rect(nova, lane)?;
            let line = egui::Stroke::new(2.0, crate::theme::Theme::current(ui.ctx()).accent);
            ui.painter().rect_stroke(r, 0.0, line, egui::StrokeKind::Inside);
            nova.project().lane(lane).map(|(t, _)| Spot::In(edit::Home::Track(t.id), usize::MAX))
        });
        if !released {
            return Ok(());
        }
        let Some((new, role)) = devices(nova, what)? else { return Ok(()) };
        let id = match (spot, place_at) {
            (Some(spot), _) => device_view::add_at(nova, spot, &new),
            (None, Some((None, _))) => on_new_track(nova, &new, role, None),
            _ => return Ok(()),
        };
        return after(nova, what, id);
    }
    let Some((lane, at)) = place_at else { return Ok(()) };
    if !released {
        let r = nova.arrange.lanes();
        let x = nova.arrange.x_of(r, at);
        let th = crate::theme::Theme::current(ui.ctx());
        ui.painter().vline(x, r.y_range(), egui::Stroke::new(1.0, th.accent));
        return Ok(());
    }
    place(nova, what, lane, at)
}
