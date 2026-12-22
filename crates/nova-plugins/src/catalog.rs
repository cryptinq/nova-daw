//! The plug-ins installed on this machine. Each file is examined in a process of its own: one
//! that crashes or hangs is set aside with the reason, and Nova goes on.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant, UNIX_EPOCH};

use nova_core::plugin::{PluginFormat, PluginId};
use serde::{Deserialize, Serialize};

/// First argument that makes the program examine one file and end.
const PROBE: &str = "--probe-plugin";
const TIMEOUT: Duration = Duration::from_secs(30);
/// Changes when entries written by an older Nova must be read again.
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: PluginId,
    pub path: PathBuf,
    pub version: String,
    pub instrument: bool,
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Failure {
    Crash,
    Timeout,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Scanned {
    /// Date and size when it was examined.
    stamp: (u64, u64),
    result: Result<Vec<Entry>, Failure>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Catalog {
    version: u32,
    files: BTreeMap<PathBuf, Scanned>,
}

/// Where to look, and what to examine again.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    pub folders: Vec<(PluginFormat, PathBuf)>,
    /// Files to examine even if they did not change.
    pub retry: Vec<PathBuf>,
}

/// Where the list is kept between runs.
pub fn default_file() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let cache = if cfg!(target_os = "windows") {
        var("LOCALAPPDATA")?.join("Nova/Cache")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Caches/Nova")
    } else {
        var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")))?.join("nova")
    };
    Some(cache.join("plugins.json"))
}

/// Folders of the system for the formats of this build.
pub fn system_folders() -> Vec<(PluginFormat, PathBuf)> {
    let mut out: Vec<(PluginFormat, PathBuf)> =
        vst3_host::discovery::scan_standard_paths().into_iter().map(|p| (PluginFormat::Vst3, p)).collect();
    if crate::formats().contains(&PluginFormat::Vst2) {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let folders = if cfg!(target_os = "linux") {
            vec![home.join(".vst"), "/usr/lib/vst".into(), "/usr/local/lib/vst".into()]
        } else if cfg!(target_os = "macos") {
            vec![home.join("Library/Audio/Plug-Ins/VST"), "/Library/Audio/Plug-Ins/VST".into()]
        } else {
            // No fixed place on Windows: the folder is chosen in the settings.
            Vec::new()
        };
        out.extend(folders.into_iter().map(|p| (PluginFormat::Vst2, p)));
    }
    out
}

/// Plug-in files under a folder. Bundles are folders themselves and are not entered.
fn files_in(format: PluginFormat, dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let wanted = match format {
        PluginFormat::Vst3 => "vst3",
        PluginFormat::Vst2 if cfg!(target_os = "macos") => "vst",
        PluginFormat::Vst2 if cfg!(target_os = "windows") => "dll",
        PluginFormat::Vst2 => "so",
    };
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for path in read.filter_map(|e| Some(e.ok()?.path())) {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(wanted)) {
            out.push(path);
        } else if depth > 0 && path.is_dir() {
            files_in(format, &path, depth - 1, out);
        }
    }
}

/// Date and size of a file. Of a bundle, those of what it holds that is most recent.
fn stamp(path: &Path) -> (u64, u64) {
    let Ok(m) = std::fs::metadata(path) else { return (0, 0) };
    let date = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    if !m.is_dir() {
        return (date, m.len());
    }
    let inside = std::fs::read_dir(path).into_iter().flatten().filter_map(|e| Some(stamp(&e.ok()?.path())));
    inside.fold((date, 0), |a, b| (a.0.max(b.0), a.1 + b.1))
}

impl Catalog {
    pub fn load(file: &Path) -> Catalog {
        let read = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Catalog>(&b).ok());
        read.filter(|c| c.version == VERSION).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Written aside, then moved: a crash leaves the old one.
        let aside = file.with_extension("new");
        std::fs::write(&aside, serde_json::to_vec(self)?)?;
        std::fs::rename(aside, file)
    }

    /// Every plug-in, by name.
    pub fn entries(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.files.values().filter_map(|f| f.result.as_ref().ok()).flatten().collect();
        v.sort_by_key(|e| (e.id.name.to_lowercase(), e.id.format));
        v
    }

    pub fn failures(&self) -> impl Iterator<Item = (&Path, &Failure)> {
        self.files.iter().filter_map(|(p, f)| Some((p.as_path(), f.result.as_ref().err()?)))
    }

    /// The installed plug-in a project refers to. Its name and vendor may have changed.
    pub fn find(&self, id: &PluginId) -> Option<&Entry> {
        let all = || self.files.values().filter_map(|f| f.result.as_ref().ok()).flatten();
        all().find(|e| e.id == *id).or_else(|| all().find(|e| (e.id.format, &e.id.uid) == (id.format, &id.uid)))
    }

    /// Adds entries by hand, for tests and for a plug-in given by its path.
    pub fn insert(&mut self, path: PathBuf, result: Result<Vec<Entry>, Failure>) {
        self.version = VERSION;
        let stamp = stamp(&path);
        self.files.insert(path, Scanned { stamp, result });
    }

    /// Examines new and changed files, forgets those that are gone. `progress` receives how many
    /// are done, out of how many, and the last one.
    pub fn scan(&self, what: &Scan, stop: &AtomicBool, progress: &(dyn Fn(usize, usize, &Path) + Sync)) -> Catalog {
        let mut found: Vec<(PluginFormat, PathBuf)> = Vec::new();
        for (format, dir) in &what.folders {
            let mut v = Vec::new();
            files_in(*format, dir, 4, &mut v);
            found.extend(v.into_iter().map(|p| (*format, p)));
        }
        found.sort();
        found.dedup();
        let mut next = Catalog { version: VERSION, files: BTreeMap::new() };
        let mut todo = Vec::new();
        for (format, path) in found {
            let now = stamp(&path);
            match self.files.get(&path).filter(|f| f.stamp == now && !what.retry.contains(&path)) {
                Some(f) => {
                    next.files.insert(path, f.clone());
                }
                None => todo.push((format, path, now)),
            }
        }
        let (taken, done, results) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(&mut next.files));
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2)).min(todo.len());
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    while let Some((format, path, stamp)) = todo.get(taken.fetch_add(1, Relaxed)) {
                        if stop.load(Relaxed) {
                            return;
                        }
                        let result = probe(*format, path, TIMEOUT);
                        progress(done.fetch_add(1, Relaxed) + 1, todo.len(), path);
                        let mut files = results.lock().unwrap_or_else(|e| e.into_inner());
                        files.insert(path.clone(), Scanned { stamp: *stamp, result });
                    }
                });
            }
        });
        next
    }
}

/// Examines one file in another process: this same program, which must start with
/// [`run_probe`].
pub fn probe(format: PluginFormat, path: &Path, timeout: Duration) -> Result<Vec<Entry>, Failure> {
    let error = |e: std::io::Error| Failure::Error(e.to_string());
    // A file rather than a pipe: plug-ins print what they like, and a full pipe would block.
    let nonce = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("nova-probe-{}-{nonce}-{}.json", std::process::id(), COUNT.fetch_add(1, Relaxed));
    let report = std::env::temp_dir().join(name);
    let mut child = Command::new(std::env::current_exe().map_err(error)?)
        .args([PROBE, format.name()])
        .args([path, &report])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(error)?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait().map_err(error)? {
            Some(s) => break Some(s),
            None if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let read = std::fs::read(&report).ok();
    let _ = std::fs::remove_file(&report);
    let answer = read.and_then(|b| serde_json::from_slice::<Result<Vec<Entry>, String>>(&b).ok());
    match (status, answer) {
        (None, _) => Err(Failure::Timeout),
        (Some(s), Some(a)) if s.success() => a.map_err(Failure::Error),
        _ => Err(Failure::Crash),
    }
}

/// To call first in `main`: when this process was started to examine a plug-in, does it and
/// returns the exit code.
pub fn run_probe() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != PROBE {
        return None;
    }
    let (format, path, report) = (args.next()?, args.next()?, args.next()?);
    let path = Path::new(&path);
    let answer = match format.to_str() {
        Some("VST3") => examine_vst3(path),
        #[cfg(feature = "vst2")]
        Some("VST2") => crate::vst2::examine(path),
        _ => Err("unknown format".to_owned()),
    };
    let written = serde_json::to_vec(&answer).ok().is_some_and(|b| std::fs::write(report, b).is_ok());
    Some(if written { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn examine_vst3(path: &Path) -> Result<Vec<Entry>, String> {
    // Creates an instance of the first class: a plug-in that cannot start fails here, not in Nova.
    let info = vst3_host::get_detailed_plugin_info(path).map_err(|e| e.to_string())?;
    let factory = info.factory.vendor.clone();
    let classes = info.classes.into_iter().filter(|c| c.category == "Audio Module Class");
    let entries: Vec<Entry> = classes
        .map(|c| Entry {
            instrument: c.sub_categories.iter().any(|s| s == "Instrument"),
            id: PluginId {
                format: PluginFormat::Vst3,
                uid: c.class_id,
                name: c.name,
                vendor: if c.vendor.is_empty() { factory.clone() } else { c.vendor },
            },
            path: path.to_owned(),
            version: c.version,
            categories: c.sub_categories.into_iter().filter(|s| s != "Fx" && s != "Instrument").collect(),
        })
        .collect();
    if entries.is_empty() { Err("no audio plug-in in this file".to_owned()) } else { Ok(entries) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_files_are_kept_and_missing_ones_forgotten() {
        let dir = std::env::temp_dir().join(format!("nova-catalog-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub/a.vst3/Contents")).unwrap();
        std::fs::write(dir.join("sub/a.vst3/Contents/x"), b"1").unwrap();
        let path = dir.join("sub/a.vst3");
        let id = PluginId { format: PluginFormat::Vst3, uid: "1".into(), name: "A".into(), vendor: "V".into() };
        let entry =
            Entry { id: id.clone(), path: path.clone(), version: "1".into(), instrument: false, categories: vec![] };
        let mut c = Catalog::default();
        c.insert(path.clone(), Ok(vec![entry]));
        c.insert(dir.join("gone.vst3"), Err(Failure::Crash));
        let what = Scan { folders: vec![(PluginFormat::Vst3, dir.clone())], retry: vec![] };
        let next = c.scan(&what, &AtomicBool::new(false), &|_, _, _| panic!("nothing to examine"));
        assert_eq!(next.entries().len(), 1);
        assert_eq!(next.failures().count(), 0);
        let renamed = PluginId { name: "A renamed".into(), ..id };
        assert_eq!(next.find(&renamed).unwrap().path, path);
        let file = dir.join("catalog.json");
        next.save(&file).unwrap();
        assert_eq!(Catalog::load(&file), next);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
