//! Audio files in use: decoded on a background thread, converted to the engine rate, with
//! their peaks for drawing. A clip shows at once; it plays once its file is decoded
//! (`docs/spec/04-audio-warp.md` §1).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use nova_core::arrangement::{Asset, AssetId};
use nova_core::project::Project;
use nova_dsp::analysis::Analysis;
use nova_engine::audio_data::{AudioData, Peaks};
use nova_engine::plan::Library;

struct Job {
    asset: AssetId,
    path: PathBuf,
    rate: u32,
}

/// The samples at the rate of the engine; the rest in the frames of the file.
pub type Decoded = (Arc<AudioData>, Arc<Peaks>, Arc<Analysis>);

struct Done {
    asset: AssetId,
    path: PathBuf,
    rate: u32,
    result: Result<Decoded, String>,
}

pub struct Media {
    library: Library,
    peaks: HashMap<AssetId, Arc<Peaks>>,
    /// Those of the files being recorded.
    pub live: HashMap<AssetId, Arc<Peaks>>,
    errors: HashMap<AssetId, String>,
    /// Files being read, and from where.
    pending: HashMap<AssetId, PathBuf>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    /// Bumped when a file finishes decoding: the plan and the waveform store follow it.
    version: u64,
}

impl std::fmt::Debug for Media {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Media").field("files", &self.library.files.len()).field("pending", &self.pending).finish()
    }
}

impl Default for Media {
    fn default() -> Self {
        Self::new(48_000)
    }
}

/// What a new file is played and drawn with, at the rate of the engine.
pub fn ready(data: &AudioData, rate: u32) -> Result<Decoded, String> {
    let sounds = Analysis::build(&data.channels, data.rate);
    Ok((Arc::new(nova_io::decode::resample(data, rate)?), Arc::new(Peaks::build(data)), Arc::new(sounds)))
}

fn run(j: &Job) -> Result<Decoded, String> {
    read(&j.path, j.rate)
}

/// Reads a file, for the engine at `rate`.
pub fn read(path: &Path, rate: u32) -> Result<Decoded, String> {
    let d = nova_io::decode::decode(path)?;
    let peaks = Arc::new(nova_io::decode::peaks(path, &d));
    let data = Arc::new(nova_io::decode::resample(&d, rate)?);
    let sounds = Arc::new(nova_io::decode::analysis(path, &d));
    Ok((data, peaks, sounds))
}

impl Media {
    pub fn new(rate: u32) -> Media {
        let (jt, jr) = channel::<Job>();
        let (dt, dr) = channel::<Done>();
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
        let jr = Arc::new(std::sync::Mutex::new(jr));
        for i in 0..workers {
            let (jr, dt) = (jr.clone(), dt.clone());
            let _ = std::thread::Builder::new().name(format!("nova-decode-{i}")).spawn(move || {
                loop {
                    // The lock is only held while waiting for the next job.
                    let job = match jr.lock() {
                        Ok(rx) => rx.recv(),
                        Err(_) => break,
                    };
                    let Ok(j) = job else { break };
                    let result = run(&j);
                    if dt.send(Done { asset: j.asset, path: j.path, rate: j.rate, result }).is_err() {
                        break;
                    }
                }
            });
        }
        Media {
            library: Library { rate, ..Default::default() },
            peaks: HashMap::new(),
            live: HashMap::new(),
            errors: HashMap::new(),
            pending: HashMap::new(),
            jobs: jt,
            done: dr,
            version: 0,
        }
    }

    /// Another project is opened: its files have numbers of their own.
    pub fn close_project(&mut self) {
        let version = self.version + 1;
        *self = Media { version, ..Media::new(self.library.rate) };
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn peaks(&self, asset: AssetId) -> Option<&Arc<Peaks>> {
        self.live.get(&asset).or_else(|| self.peaks.get(&asset))
    }

    pub fn all_peaks(&self) -> &HashMap<AssetId, Arc<Peaks>> {
        &self.peaks
    }

    pub fn error(&self, asset: AssetId) -> Option<&str> {
        self.errors.get(&asset).map(String::as_str)
    }

    pub fn is_pending(&self, asset: AssetId) -> bool {
        self.pending.contains_key(&asset)
    }

    pub fn busy(&self) -> usize {
        self.pending.len()
    }

    /// Where the sounds of a file start, and its pitch.
    pub fn analysis(&self, asset: AssetId) -> Option<&Arc<Analysis>> {
        self.library.analysis.get(&asset)
    }

    fn take(&mut self, asset: AssetId, (data, peaks, sounds): Decoded) {
        self.library.files.insert(asset, data);
        self.library.analysis.insert(asset, sounds);
        self.peaks.insert(asset, peaks);
    }

    /// Queues the project's files that are not decoded at `rate` yet. A new rate re-decodes
    /// everything.
    pub fn sync(&mut self, project: &Project, rate: u32) {
        if rate != self.library.rate {
            self.library = Library { rate, ..Default::default() };
            self.pending.clear();
            self.version += 1;
        }
        for (id, a) in &project.assets {
            if self.library.files.contains_key(id) || self.pending.contains_key(id) || self.errors.contains_key(id) {
                continue;
            }
            let path = PathBuf::from(&a.path);
            self.pending.insert(*id, path.clone());
            let _ = self.jobs.send(Job { asset: *id, path, rate });
        }
    }

    /// Takes what was read, unless it is asked for at another rate or from another place since.
    fn receive(&mut self, d: Done) -> bool {
        if d.rate != self.library.rate || self.pending.get(&d.asset) != Some(&d.path) {
            return false;
        }
        self.pending.remove(&d.asset);
        match d.result {
            Ok(all) => self.take(d.asset, all),
            Err(e) => {
                self.errors.insert(d.asset, e);
            }
        }
        true
    }

    /// Takes finished decodes. Returns `true` when something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(d) = self.done.try_recv() {
            changed |= self.receive(d);
        }
        if changed {
            self.version += 1;
        }
        changed
    }

    /// The file is elsewhere now: it is read again.
    pub fn forget(&mut self, asset: AssetId) {
        self.errors.remove(&asset);
        self.pending.remove(&asset);
        self.library.files.remove(&asset);
        self.library.analysis.remove(&asset);
        self.peaks.remove(&asset);
        self.version += 1;
    }

    /// Waits until nothing is pending (tests and offline work).
    pub fn wait(&mut self) {
        while !self.pending.is_empty() {
            match self.done.recv_timeout(std::time::Duration::from_secs(30)) {
                Ok(d) => self.version += u64::from(self.receive(d)),
                Err(_) => break,
            }
        }
    }

    /// Adds already decoded audio (written by Nova itself: consolidation, reverse).
    pub fn insert(&mut self, asset: AssetId, data: &AudioData) {
        if let Ok(all) = ready(data, self.library.rate) {
            self.accept(asset, all);
        }
    }

    /// The same, when it was made [`ready`] apart.
    pub fn accept(&mut self, asset: AssetId, all: Decoded) {
        self.take(asset, all);
        self.version += 1;
    }
}

/// Reads a file's header for a new asset.
pub fn probe_asset(path: &Path) -> Result<Asset, String> {
    let info = nova_io::decode::probe(path)?;
    Ok(Asset {
        path: path.to_string_lossy().into_owned(),
        rate: info.rate,
        channels: info.channels,
        frames: info.frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_answer_from_an_old_place_is_ignored() {
        let mut m = Media::new(48_000);
        let done = |path: &str| {
            let result = Err("gone".to_owned());
            Done { asset: AssetId(1), path: path.into(), rate: 48_000, result }
        };
        m.pending.insert(AssetId(1), "old".into());
        // Found elsewhere before the first reading ends.
        m.forget(AssetId(1));
        m.pending.insert(AssetId(1), "new".into());
        assert!(!m.receive(done("old")));
        assert!(m.is_pending(AssetId(1)) && m.error(AssetId(1)).is_none());
        assert!(m.receive(done("new")));
        assert_eq!(m.error(AssetId(1)), Some("gone"));
    }
}
