//! "Export Audio": renders the song, or each of its tracks, to files (`docs/spec/11`).

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use nova_core::arrangement::{TrackId, TrackKind};
use nova_core::mixer::Tap;
use nova_core::project::{Project, TickRange};
use nova_engine::audio_data::AudioData;
use nova_engine::offline::{self, Span};
use nova_engine::plan::{Library, RenderOptions};
use serde::{Deserialize, Serialize};

use crate::encode::{self, Depth, Dither, Format};

/// What is rendered.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Main,
    /// Every track in its own file, with the returns and Main.
    All,
    /// These, each in its own file.
    Tracks(Vec<TrackId>),
    One(TrackId),
}

/// How it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Tracks are heard through the returns they send to and the effects of Main.
    pub effects: bool,
    /// What still sounds at the end goes on at the start.
    pub as_loop: bool,
    pub mono: bool,
    pub normalize: bool,
    /// `None`: the rate of the project.
    pub rate: Option<u32>,
    pub format: Format,
    pub depth: Depth,
    pub dither: Dither,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            effects: false,
            as_loop: false,
            mono: false,
            normalize: false,
            rate: None,
            format: Format::Wav,
            depth: Depth::B24,
            dither: Dither::Triangular,
        }
    }
}

/// Everything an export needs, taken away from the document.
#[derive(Debug)]
pub struct Job {
    pub project: Project,
    pub options: RenderOptions,
    /// The files, at the rate of the project, and the plug-ins at [`Job::render_rate`]. Files at
    /// another rate are read again.
    pub library: Library,
    /// Rate of the project: that of the audio device.
    pub rate: u32,
    pub source: Source,
    pub range: TickRange,
    pub settings: Settings,
    /// The file; the name of the track is added when there are several.
    pub path: PathBuf,
}

/// A file that was written.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub path: PathBuf,
    pub lufs: f64,
    /// Highest true peak, in dB.
    pub peak: f64,
    /// Samples cut because they were over full scale.
    pub cut: usize,
}

/// One rendering of the song, and what is kept of it.
struct Pass {
    project: Project,
    places: Vec<(TrackId, Tap)>,
}

/// Rate the song is rendered at. A lower one is reached by converting afterwards.
pub fn render_rate(project: u32, s: &Settings) -> u32 {
    s.rate.unwrap_or(project).max(project)
}

/// Tracks that make sound: a MIDI track without an instrument does not.
fn sounds(p: &Project) -> Vec<TrackId> {
    let silent =
        |t: &&std::sync::Arc<nova_core::arrangement::Track>| t.kind == TrackKind::Midi && t.instrument().is_none();
    p.all_tracks().filter(|t| !silent(t)).map(|t| t.id).collect()
}

impl Job {
    pub fn render_rate(&self) -> u32 {
        render_rate(self.rate, &self.settings)
    }

    /// The passes, and the name of each file.
    fn passes(&self) -> (Vec<Pass>, Vec<PathBuf>) {
        let mut p = self.project.clone();
        // The song from one end to the other, without what only helps playing it.
        p.metronome.on = false;
        p.loop_on = self.settings.as_loop;
        p.loop_brace = self.range;
        let (tracks, named) = match &self.source {
            Source::Main => (vec![p.main.id], false),
            Source::One(t) => (vec![*t], false),
            Source::Tracks(t) => (t.iter().copied().filter(|t| sounds(&p).contains(t)).collect(), true),
            Source::All => (sounds(&p), true),
        };
        let dir = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = self.settings.format.extension();
        let mut paths: Vec<PathBuf> = Vec::new();
        for t in &tracks {
            let name = p.track(*t).map_or("", |t| &t.name);
            let name = if named { format!("{stem} {}", crate::decode::file_name(name)) } else { stem.clone() };
            // Tracks of the same name; and files of an earlier export are not lost.
            let taken = |f: &PathBuf| paths.contains(f) || (named && f.exists());
            let numbered = (2..).map(|n| dir.join(format!("{name} {n}.{ext}")));
            let first = std::iter::once(dir.join(format!("{name}.{ext}")));
            paths.extend(first.chain(numbered).find(|f| !taken(f)));
        }
        let main = p.main.id;
        if !self.settings.effects || self.source == Source::Main {
            let places = tracks.iter().map(|t| (*t, Tap::PostMixer)).collect();
            return (vec![Pass { project: p, places }], paths);
        }
        let alone = |t: &TrackId| {
            let mut p = p.clone();
            if *t != main {
                for other in p.all_tracks_mut().filter(|o| o.mixer.solo != (o.id == *t)) {
                    let solo = other.id == *t;
                    std::sync::Arc::make_mut(other).mixer.solo = solo;
                }
            }
            Pass { project: p, places: vec![(main, Tap::PostMixer)] }
        };
        (tracks.iter().map(alone).collect(), paths)
    }

    /// Does the work, on any thread. `go` gets the part that is done, from 0 to 1, and says
    /// whether to go on. Stopped, or failed, it leaves no file behind.
    pub fn run(mut self, go: &(dyn Fn(f32) -> bool + Sync)) -> Result<Vec<Written>, String> {
        let rate = self.render_rate();
        if self.library.rate != rate {
            let (files, errors) = crate::library::load_all(&self.project, rate);
            if let Some((_, e)) = errors.into_iter().next() {
                return Err(e);
            }
            self.library = Library { rate, files: files.files, analysis: files.analysis, ..self.library };
        }
        let tempo = &self.project.tempo;
        let frames =
            (tempo.sample_at(self.range.end(), rate) - tempo.sample_at(self.range.start, rate)).max(0) as usize;
        if frames == 0 {
            return Err("nothing to export".to_owned());
        }
        let (passes, paths) = self.passes();
        let dir = crate::decode::cache_dir().join("export").join(format!(
            "{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let done = self.render(rate, frames, &passes, &paths, &dir, go);
        let _ = std::fs::remove_dir_all(&dir);
        done
    }

    fn render(
        &self,
        rate: u32,
        frames: usize,
        passes: &[Pass],
        paths: &[PathBuf],
        dir: &Path,
        go: &(dyn Fn(f32) -> bool + Sync),
    ) -> Result<Vec<Written>, String> {
        const CANCELLED: &str = "cancelled";
        // Rendering is most of the work; writing takes the rest.
        const RENDERING: f32 = 0.85;
        let raw = |k: usize| dir.join(format!("{k}.raw"));
        let mut opts = self.options;
        // The returns of the track that is heard alone.
        opts.solo_in_place |= self.settings.effects && self.source != Source::Main;
        let skip = if self.settings.as_loop { frames } else { 0 };
        let span = Span { from: self.range.start, frames, skip };
        let mut first = 0;
        for (n, pass) in passes.iter().enumerate() {
            // On the disk: every track of a long song would not fit in memory.
            let files = (first..first + pass.places.len()).map(|k| File::create(raw(k)).map(BufWriter::new));
            let mut files: Vec<_> = files.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
            first += files.len();
            let mut given = 0usize;
            let mut failed = None;
            let all = (frames * files.len()) as f32;
            let whole = offline::listen(&pass.project, &self.library, opts, span, &pass.places, &mut |k, l, r| {
                for (l, r) in l.iter().zip(r) {
                    let wrote =
                        files[k].write_all(&l.to_le_bytes()).and_then(|()| files[k].write_all(&r.to_le_bytes()));
                    if let Err(e) = wrote {
                        failed = Some(e.to_string());
                        return false;
                    }
                }
                given += l.len();
                go(RENDERING * (n as f32 + given as f32 / all) / passes.len() as f32)
            });
            if let Some(e) = failed.or((!whole).then(|| CANCELLED.to_owned())) {
                return Err(e);
            }
            for mut f in files {
                f.flush().map_err(|e| e.to_string())?;
            }
        }
        let mut out: Vec<(PathBuf, Written)> = Vec::new();
        for (k, path) in paths.iter().enumerate() {
            let on = || go(RENDERING + (1.0 - RENDERING) * k as f32 / paths.len() as f32);
            let made = self.finish(&raw(k), rate, frames, path, &on);
            let _ = std::fs::remove_file(raw(k));
            match made {
                Ok(w) => out.push(w),
                Err(e) => {
                    for (tmp, _) in &out {
                        let _ = std::fs::remove_file(tmp);
                    }
                    return Err(e);
                }
            }
        }
        // All or nothing, and what was there is replaced only now.
        for (tmp, w) in &out {
            std::fs::rename(tmp, &w.path).map_err(|e| format!("{}: {e}", w.path.display()))?;
        }
        go(1.0);
        Ok(out.into_iter().map(|w| w.1).collect())
    }

    /// Writes one file, aside.
    fn finish(
        &self,
        raw: &Path,
        rate: u32,
        frames: usize,
        path: &Path,
        go: &dyn Fn() -> bool,
    ) -> Result<(PathBuf, Written), String> {
        let s = &self.settings;
        let mut data = read_raw(raw, rate, frames).map_err(|e| e.to_string())?;
        if s.mono {
            let r = data.channels.pop().unwrap_or_default();
            data.channels[0].iter_mut().zip(r).for_each(|(l, r)| *l = (*l + r) * 0.5);
        }
        let to = s.rate.unwrap_or(self.rate);
        if to != rate {
            data = crate::decode::resample(&data, to)?;
        }
        let top = data.channels.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
        if s.normalize && top > 0.0 {
            data.channels.iter_mut().flatten().for_each(|v| *v /= top);
        }
        let float = s.depth == Depth::B32 && s.format != Format::Flac;
        let over = data.channels.iter().flatten().filter(|v| v.abs() > 1.0).count();
        let (lufs, peak) = encode::loudness(&data)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = path.with_file_name(format!(".{name}.part"));
        if let Err(e) = encode::write(&tmp, &data, s.format, s.depth, s.dither, go) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok((tmp, Written { path: path.to_path_buf(), lufs, peak, cut: if float { 0 } else { over } }))
    }
}

fn read_raw(path: &Path, rate: u32, frames: usize) -> std::io::Result<AudioData> {
    let mut f = BufReader::new(File::open(path)?);
    let mut channels = vec![Vec::with_capacity(frames), Vec::with_capacity(frames)];
    let mut b = [0u8; 8];
    for _ in 0..frames {
        f.read_exact(&mut b)?;
        let [a, c, d, e, g, h, i, j] = b;
        channels[0].push(f32::from_le_bytes([a, c, d, e]));
        channels[1].push(f32::from_le_bytes([g, h, i, j]));
    }
    Ok(AudioData { rate, frames, channels })
}
