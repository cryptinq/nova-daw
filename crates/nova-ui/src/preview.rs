//! Pre-listening to what the browser shows: with the tempo and the bars of the song, or as it
//! is.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use nova_core::arrangement::{AssetId, PlacementId, TrackKind};
use nova_core::project::Project;
use nova_core::time::{TempoMap, Ticks};
use nova_core::{edit, import};
use nova_engine::cue::{self, Listen};
use nova_engine::plan::{Library, RenderOptions};
use nova_engine::realtime::Command;

use crate::app::Nova;
use crate::load::Load;
use crate::media::Decoded;

/// One clip and its sound.
struct Sound {
    /// A project with this clip alone; `None`: the file as it is.
    clip: Option<Project>,
    file: PathBuf,
    all: Decoded,
}

struct Job {
    asked: u64,
    what: Load,
    rate: u32,
}

struct Done {
    asked: u64,
    rate: u32,
    result: Result<Sound, String>,
}

/// What is heard, or was last.
#[derive(Debug, Clone)]
pub struct Shown {
    pub name: String,
    pub peaks: Arc<nova_engine::audio_data::Peaks>,
    /// The part of the file that is played, from 0 to 1.
    pub part: (f32, f32),
    /// Samples it has, and where it began.
    frames: i64,
    began: i64,
    /// Seconds of the file.
    pub seconds: f64,
}

#[derive(Default)]
pub struct Preview {
    worker: Option<(Sender<Job>, Receiver<Done>)>,
    asked: u64,
    waiting: bool,
    sound: Option<Sound>,
    pub shown: Option<Shown>,
    sent_gain: Option<f32>,
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preview").field("asked", &self.asked).field("shown", &self.shown).finish_non_exhaustive()
    }
}

fn read(j: &Job) -> Result<Sound, String> {
    let (clip, file) = match &j.what {
        Load::Files(f) => (None, f.first().cloned().unwrap_or_default()),
        Load::Clip(path, id) => {
            let from = nova_project::load(path).map_err(|e| e.to_string())?;
            let id =
                id.or_else(|| Some(from.tracks.iter().flat_map(|t| &t.clips).next()?.id)).unwrap_or(PlacementId(0));
            let p = import::saved_clip(&from, id).ok_or("no clip")?;
            let file = p.assets.values().next().map(|a| PathBuf::from(&a.path)).ok_or("no sound")?;
            (Some(p), file)
        }
        _ => return Err(String::new()),
    };
    Ok(Sound { clip, all: crate::media::read(&file, j.rate)?, file })
}

/// Whether there is something to hear.
pub fn can_play(what: &Load) -> bool {
    match what {
        Load::Files(f) => matches!(&f[..], [f] if nova_io::decode::is_audio_file(f)),
        Load::Clip(..) => true,
        _ => false,
    }
}

/// Reads something and plays it. What was heard stops.
pub fn play(nova: &mut Nova, what: &Load) {
    stop(nova);
    if !can_play(what) {
        nova.browser.preview.shown = None;
        return;
    }
    let rate = nova.rate();
    let v = &mut nova.browser.preview;
    let (to, _) = v.worker.get_or_insert_with(|| {
        let (to, jobs) = channel::<Job>();
        let (tell, done) = channel();
        let run = move || {
            while let Ok(mut j) = jobs.recv() {
                // Only the last one that was asked for.
                while let Ok(next) = jobs.try_recv() {
                    j = next;
                }
                if tell.send(Done { asked: j.asked, rate: j.rate, result: read(&j) }).is_err() {
                    break;
                }
            }
        };
        let _ = std::thread::Builder::new().name("nova-preview".into()).spawn(run);
        (to, done)
    });
    v.asked += 1;
    v.waiting = to.send(Job { asked: v.asked, what: what.clone(), rate }).is_ok();
}

pub fn stop(nova: &mut Nova) {
    nova.browser.preview.asked += 1;
    nova.browser.preview.waiting = false;
    nova.browser.preview.sound = None;
    if nova.status.cue.is_some() {
        nova.audio.send(Command::Hush);
    }
}

impl Preview {
    pub fn is_reading(&self) -> bool {
        self.waiting
    }

    /// Where it is, from 0 to 1 of the file.
    pub fn at(&self, cue: Option<i64>) -> Option<f32> {
        let s = self.shown.as_ref()?;
        let k = (s.began + cue?) as f32 / s.frames.max(1) as f32;
        Some(s.part.0 + (s.part.1 - s.part.0) * k.clamp(0.0, 1.0))
    }
}

/// Once per frame.
pub fn update(nova: &mut Nova) {
    let gain = nova.browser.prefs.gain();
    if nova.browser.preview.sent_gain != Some(gain) && nova.audio.send(Command::CueGain(gain)) {
        nova.browser.preview.sent_gain = Some(gain);
    }
    let rate = nova.rate();
    let v = &mut nova.browser.preview;
    let mut last = None;
    while let Some(Ok(d)) = v.worker.as_ref().map(|w| w.1.try_recv()) {
        last = Some(d).filter(|d| d.asked == v.asked).or(last);
    }
    let Some(d) = last else { return };
    v.waiting = false;
    match d.result {
        Ok(sound) if d.rate == rate => {
            nova.browser.preview.sound = Some(sound);
            begin(nova, 0.0);
        }
        // The device was reopened meanwhile.
        Ok(_) => {}
        // A MIDI clip is silent without an instrument.
        Err(e) => {
            v.shown = None;
            if e != "no sound" {
                nova.view.message = e;
            }
        }
    }
}

/// The engine is a new one: it does not know the volume.
pub fn engine_replaced(nova: &mut Nova) {
    nova.browser.preview.sent_gain = None;
    nova.browser.preview.sound = None;
}

/// Start of the next bar.
fn next_bar(p: &Project, t: Ticks) -> Ticks {
    let bar = p.meter.to_bar_beat(t).bar;
    let next = p.meter.from_bar_beat(bar + 1, 1, 1);
    // A change of signature may cut a bar short.
    p.meter.next_change_after(t).map_or(next, |c| c.min(next))
}

/// The song that is heard, and the clip in it.
fn song(nova: &Nova, sound: &Sound, bpm_at: Ticks) -> Option<(Project, PlacementId)> {
    let raw = nova.browser.prefs.raw;
    let (asset, sounds) = (crate::media::probe_asset(&sound.file).ok()?, &sound.all.2);
    if let Some(p) = &sound.clip {
        let mut p = p.clone();
        if !raw {
            p.tempo = TempoMap::constant(nova.project().tempo.bpm_at(bpm_at));
        }
        let id = p.tracks.first()?.clips.first()?.id;
        return Some((p, id));
    }
    let mut p = Project::default();
    let song = crate::commands::song_at(nova.project(), bpm_at);
    p.tempo = TempoMap::constant(song.bpm);
    let t = edit::add_track(&mut p, TrackKind::Audio, None);
    let id = edit::import_audio(&mut p, t, asset.clone(), Ticks::ZERO, "")?;
    if !raw && let Some(w) = (nova_engine::auto_warp::File { asset: &asset, sounds }).import(song, &nova.view.import) {
        edit::warp_import(&mut p, id, &w);
    }
    Some((p, id))
}

/// Plays from a place of the file, from 0 to 1.
pub fn begin(nova: &mut Nova, from: f32) {
    let Some(sound) = nova.browser.preview.sound.take() else { return };
    let playing = nova.status.playing && !nova.browser.prefs.raw && from <= 0.0;
    let now = if nova.status.playing { nova.status.position } else { nova.view.insert };
    let at = playing.then(|| next_bar(nova.project(), now));
    if let Some((p, id)) = song(nova, &sound, at.unwrap_or(now))
        && let Some((_, c)) = edit::find(&p, id)
    {
        let mut lib = Library { rate: nova.rate(), ..Default::default() };
        let used: Vec<AssetId> = p.used_assets().into_iter().collect();
        for a in used {
            lib.files.insert(a, sound.all.0.clone());
            lib.analysis.insert(a, sound.all.2.clone());
        }
        let frames = p.tempo.sample_at(c.end(), lib.rate).max(1);
        let total = p.assets.values().next().map_or(1, |a| a.frames.max(1)) as f64;
        let (a, b) = edit::source_region(&p, c);
        let part = ((a as f64 / total) as f32, (b as f64 / total) as f32);
        let k = ((from - part.0) / (part.1 - part.0).max(1e-6)).clamp(0.0, 1.0);
        let start = Ticks((c.end().0 as f64 * f64::from(k)) as i64);
        let began = p.tempo.sample_at(start, lib.rate);
        let plan = cue::plan(&p, &lib, RenderOptions::default());
        nova.audio.send(Command::Listen(Listen { plan, from: start, frames: frames - began, at }));
        let rate = p.assets.values().next().map_or(1, |a| a.rate);
        nova.browser.preview.shown = Some(Shown {
            name: name(&sound.file),
            peaks: sound.all.1.clone(),
            part,
            frames,
            began,
            seconds: total / f64::from(rate.max(1)),
        });
    }
    nova.browser.preview.sound = Some(sound);
}

fn name(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}
