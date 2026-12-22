//! The folder of a project (`docs/spec/11`): its file, its sounds, earlier versions.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use nova_core::arrangement::AssetId;
use nova_core::project::Project;

pub const SAMPLES: &str = "Samples";
pub const IMPORTED: &str = "Imported";
pub const BACKUP: &str = "Backup";
const SUFFIX: &str = " Project";
/// Earlier versions kept.
const KEPT: usize = 10;

/// Where a project saved as `chosen` goes: in a folder of its own, unless it is one already.
pub fn place(chosen: &Path) -> PathBuf {
    let dir = chosen.parent().unwrap_or(Path::new(""));
    let named = dir.file_name().is_some_and(|n| n.to_string_lossy().ends_with(SUFFIX));
    if named || dir.join(BACKUP).is_dir() || dir.join(SAMPLES).is_dir() {
        return chosen.to_path_buf();
    }
    let stem = chosen.file_stem().unwrap_or_default().to_string_lossy();
    dir.join(format!("{stem}{SUFFIX}")).join(chosen.file_name().unwrap_or_default())
}

/// Files of the folder are written by their place in it: it can be moved.
pub fn relative(p: &mut Project, dir: &Path) {
    for a in p.assets.values_mut() {
        if let Ok(inside) = Path::new(&a.path).strip_prefix(dir)
            && !dir.as_os_str().is_empty()
        {
            let parts = inside.components().map(|c| c.as_os_str().to_string_lossy());
            a.path = parts.collect::<Vec<_>>().join("/");
        }
    }
}

pub fn absolute(p: &mut Project, dir: &Path) {
    let dir = std::path::absolute(dir).unwrap_or(dir.to_path_buf());
    for a in p.assets.values_mut().filter(|a| Path::new(&a.path).is_relative()) {
        a.path = dir.join(&a.path).to_string_lossy().into_owned();
    }
}

/// Files the project plays. Those that were removed stay known until it is saved.
pub fn used(p: &Project) -> BTreeSet<AssetId> {
    let clips = p.tracks.iter().flat_map(|t| t.all_lanes()).flat_map(|l| l.1);
    let sampled = p.all_tracks().flat_map(|t| t.devices()).filter_map(|d| d.native()?.sample.as_ref());
    let frozen = p.tracks.iter().filter_map(|t| Some(t.frozen.as_ref()?.asset));
    clips.filter_map(|c| c.clip.audio()).map(|a| a.0).chain(sampled.map(|s| s.asset)).chain(frozen).collect()
}

/// Files it plays that are not there.
pub fn missing(p: &Project) -> Vec<AssetId> {
    let gone = |id: &AssetId| p.assets.get(id).is_some_and(|a| !Path::new(&a.path).is_file());
    used(p).into_iter().filter(gone).collect()
}

/// Files it plays from elsewhere.
pub fn external(p: &Project, dir: &Path) -> Vec<AssetId> {
    let outside = |id: &AssetId| p.assets.get(id).is_some_and(|a| !Path::new(&a.path).starts_with(dir));
    used(p).into_iter().filter(outside).collect()
}

fn same(a: &Path, b: &Path) -> bool {
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    size(a).is_some() && size(a) == size(b) && std::fs::read(a).ok() == std::fs::read(b).ok()
}

/// Copies a file to a folder, under another name if its own is taken by something else.
/// Whole or not at all.
pub fn copy_into(from: &Path, dir: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stem = from.file_stem().unwrap_or_default().to_string_lossy();
    let ext = from.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    let names = std::iter::once(format!("{stem}{ext}")).chain((2..).map(|n| format!("{stem} {n}{ext}")));
    for name in names {
        let to = dir.join(name);
        if to.exists() {
            if same(from, &to) {
                return Ok(to);
            }
            continue;
        }
        let tmp = dir.join(format!(".{stem}{ext}.part"));
        let done = std::fs::copy(from, &tmp).and_then(|_| {
            // The date of the recording is worth keeping, and what is known of the file.
            if let Ok(t) = std::fs::metadata(from).and_then(|m| m.modified()) {
                let _ = std::fs::File::options().write(true).open(&tmp).and_then(|f| f.set_modified(t));
            }
            std::fs::rename(&tmp, &to)
        });
        if done.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return done.map(|()| to);
    }
    unreachable!("an unused file name always exists")
}

/// Copies files to the project folder. `to`: the folder of each, inside it. Stops when `go`
/// says so. The files that are not there are left out.
pub fn collect(
    p: &Project,
    ids: &[AssetId],
    dir: &Path,
    to: &dyn Fn(&Path) -> PathBuf,
    go: &dyn Fn(f32) -> bool,
) -> io::Result<BTreeMap<AssetId, String>> {
    let mut out = BTreeMap::new();
    for (k, id) in ids.iter().enumerate() {
        if !go(k as f32 / ids.len() as f32) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let Some(path) = p.assets.get(id).map(|a| PathBuf::from(&a.path)).filter(|f| f.is_file()) else { continue };
        let new = copy_into(&path, &dir.join(to(&path)))?;
        out.insert(*id, new.to_string_lossy().into_owned());
    }
    Ok(out)
}

/// Gives files their new places.
pub fn moved(p: &mut Project, to: &BTreeMap<AssetId, String>) {
    for (id, path) in to {
        if let Some(a) = p.assets.get_mut(id) {
            a.path.clone_from(path);
        }
    }
}

/// Keeps the version that is about to be replaced.
pub fn backup(file: &Path) -> io::Result<()> {
    if !file.is_file() {
        return Ok(());
    }
    let dir = file.parent().unwrap_or(Path::new("")).join(BACKUP);
    std::fs::create_dir_all(&dir)?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let saved = std::fs::metadata(file).and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::now());
    let when = jiff::Timestamp::try_from(saved).unwrap_or_default().to_zoned(jiff::tz::TimeZone::system());
    let to = dir.join(format!("{stem} [{}].{}", when.strftime("%Y-%m-%d %H%M%S"), crate::EXTENSION));
    std::fs::copy(file, to)?;
    let start = format!("{stem} [");
    let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)?.filter_map(|f| Some(f.ok()?.path())).collect();
    old.retain(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&start)));
    // The names follow the dates.
    old.sort();
    let extra = old.len().saturating_sub(KEPT);
    old[..extra].iter().try_for_each(std::fs::remove_file)
}

/// Every file of a folder and those inside it that `keep` accepts. Hidden ones are left out.
pub fn walk(dir: &Path, keep: &mut dyn FnMut(&Path), go: &dyn Fn() -> bool) {
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        let Ok(all) = std::fs::read_dir(&d) else { continue };
        for f in all.flatten() {
            if !go() {
                return;
            }
            let hidden = f.file_name().to_string_lossy().starts_with('.');
            // Links to folders are not followed: they could go round for ever.
            match f.file_type() {
                _ if hidden => {}
                Ok(t) if t.is_dir() => dirs.push(f.path()),
                Ok(_) => keep(&f.path()),
                Err(_) => {}
            }
        }
    }
}

/// Looks for lost files by their names.
pub fn search(
    p: &Project,
    lost: &[AssetId],
    dirs: &[PathBuf],
    go: &dyn Fn() -> bool,
) -> HashMap<AssetId, Vec<PathBuf>> {
    let name = |path: &str| {
        // A project may come from another system.
        let last = path.rsplit(['/', '\\']).next().unwrap_or_default();
        last.to_lowercase()
    };
    let mut wanted: HashMap<String, Vec<AssetId>> = HashMap::new();
    for id in lost {
        if let Some(a) = p.assets.get(id) {
            wanted.entry(name(&a.path)).or_default().push(*id);
        }
    }
    let mut out: HashMap<AssetId, Vec<PathBuf>> = HashMap::new();
    for dir in dirs {
        let mut keep = |f: &Path| {
            for id in wanted.get(&name(&f.to_string_lossy())).into_iter().flatten() {
                let found = out.entry(*id).or_default();
                if !found.iter().any(|x| x == f) {
                    found.push(f.to_path_buf());
                }
            }
        };
        walk(dir, &mut keep, go);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::arrangement::{Asset, TrackKind};
    use nova_core::edit;
    use nova_core::time::Ticks;

    fn with(files: &[&Path]) -> Project {
        let mut p = Project::default();
        for f in files {
            let t = edit::add_track(&mut p, TrackKind::Audio, None);
            let asset = Asset { path: f.to_string_lossy().into_owned(), rate: 48_000, channels: 1, frames: 48_000 };
            edit::import_audio(&mut p, t, asset, Ticks::ZERO, "x");
        }
        p
    }

    #[test]
    fn a_collected_project_can_be_moved() {
        let dir = std::env::temp_dir().join(format!("nova-folder-{}", std::process::id()));
        let away = dir.join("away");
        std::fs::create_dir_all(away.join("b")).unwrap();
        // Two different files of the same name, and one that is there twice.
        let files = [away.join("kick.wav"), away.join("b/kick.wav"), away.join("b/same.wav")];
        std::fs::write(&files[0], b"one").unwrap();
        std::fs::write(&files[1], b"two").unwrap();
        std::fs::write(&files[2], b"three").unwrap();
        let mut p = with(&[&files[0], &files[1], &files[2]]);
        let at = place(&dir.join("Song.nova"));
        assert_eq!(at, dir.join("Song Project/Song.nova"));
        let home = at.parent().unwrap();
        assert_eq!(external(&p, home).len(), 3);
        let to = |_: &Path| Path::new(SAMPLES).join(IMPORTED);
        for _ in 0..2 {
            let ids = external(&p, home);
            let new = collect(&p, &ids, home, &to, &|_| true).unwrap();
            moved(&mut p, &new);
        }
        assert!(external(&p, home).is_empty());
        crate::save(&p, &at).unwrap();
        // Saved again in the same place, beside the folders that show it is a project.
        assert_eq!(place(&home.join("Other.nova")), home.join("Other.nova"));
        std::fs::remove_dir_all(&away).unwrap();
        std::fs::rename(home, dir.join("Moved")).unwrap();
        let q = crate::load(&dir.join("Moved/Song.nova")).unwrap();
        assert_eq!(missing(&q), []);
        let read: Vec<Vec<u8>> = q.assets.values().map(|a| std::fs::read(&a.path).unwrap()).collect();
        assert_eq!(read, [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]);

        // Lost, then found by its name.
        std::fs::create_dir_all(dir.join("new/deep")).unwrap();
        std::fs::rename(dir.join("Moved/Samples/Imported/same.wav"), dir.join("new/deep/Same.WAV")).unwrap();
        let lost = missing(&q);
        assert_eq!(lost.len(), 1);
        let found = search(&q, &lost, &[dir.join("new")], &|| true);
        assert_eq!(found[&lost[0]], [dir.join("new/deep/Same.WAV")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn earlier_versions_are_kept_up_to_ten() {
        let dir = std::env::temp_dir().join(format!("nova-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("S.nova");
        backup(&file).unwrap();
        for k in 0..13u64 {
            std::fs::write(&file, k.to_string()).unwrap();
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + k);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(t).unwrap();
            backup(&file).unwrap();
        }
        let mut all: Vec<_> = std::fs::read_dir(dir.join(BACKUP)).unwrap().map(|f| f.unwrap().path()).collect();
        all.sort();
        assert_eq!(all.len(), 10);
        assert_eq!(std::fs::read(&all[0]).unwrap(), b"3");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
