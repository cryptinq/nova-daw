//! The index against real folders, and a search in a large one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nova_library::{Index, Item, Kind, Place, Query, Snapshot, search};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("nova-library-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn open(file: Option<&Path>) -> Index {
    let classify = |p: &Path| {
        let ext = p.extension()?.to_str()?;
        (ext == "wav").then(|| (Kind::Sample, String::new(), Vec::new()))
    };
    // As long as it is large.
    let probe = |p: &Path| Some(std::fs::metadata(p).ok()?.len() as f64);
    Index::open(file, Box::new(classify), Box::new(probe)).unwrap()
}

fn wait(i: &Index, what: &str, f: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
    let start = Instant::now();
    loop {
        let s = i.snapshot();
        if !s.busy && f(&s) {
            return s;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{what}: {:?}", s.items);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn names(s: &Snapshot) -> Vec<&str> {
    s.items.iter().map(|i| i.name.as_str()).collect()
}

#[test]
fn it_follows_the_folders() {
    let d = dir("follow");
    let sounds = d.0.join("sounds");
    std::fs::create_dir_all(sounds.join("Drums/.hidden")).unwrap();
    std::fs::write(sounds.join("Drums/Kick 1.wav"), [0]).unwrap();
    std::fs::write(sounds.join("Drums/.hidden/no.wav"), [0]).unwrap();
    std::fs::write(sounds.join("read me.txt"), [0]).unwrap();
    let file = d.0.join("db/index.sqlite");
    let i = open(Some(&file));
    i.set_roots(vec![sounds.clone()]);
    let s = wait(&i, "first", |s| s.items.len() == 1 && s.items[0].seconds.is_some());
    assert_eq!(s.items[0].tags, ["Drums/Kick", "Type/One Shot"]);

    // Added, changed, moved with its folder, removed.
    std::fs::create_dir_all(sounds.join("New/Deep")).unwrap();
    std::fs::write(sounds.join("New/Deep/snare.wav"), [0; 9]).unwrap();
    let s = wait(&i, "added", |s| names(s) == ["Kick 1", "snare"]);
    assert_eq!(s.folders[&sounds].folders, [sounds.join("Drums"), sounds.join("New")]);
    assert_eq!(s.folders[&sounds.join("New")].folders, [sounds.join("New/Deep")]);
    assert_eq!((s.folders[&sounds.join("New/Deep")].items.as_slice(), s.folders.len()), (&[1][..], 4));
    std::fs::write(sounds.join("New/Deep/snare.wav"), [0; 30]).unwrap();
    wait(&i, "changed", |s| s.items.len() == 2 && s.items[1].seconds == Some(30.0));
    std::fs::rename(sounds.join("New"), sounds.join("Old")).unwrap();
    wait(&i, "moved", |s| s.items.len() == 2 && s.items[1].is_in(&sounds.join("Old")));
    std::fs::remove_dir_all(sounds.join("Old")).unwrap();
    wait(&i, "removed", |s| names(s) == ["Kick 1"]);

    // By hand, and kept.
    let key = i.snapshot().items[0].key.clone();
    i.tag(vec![key.clone()], "Mine/Good", true);
    i.tag(vec![key.clone()], "Drums/Kick", false);
    i.color(vec![key.clone(), "device:reverb".into()], 2, true);
    i.color(vec![key.clone()], 4, true);
    i.color(vec![key.clone()], 4, false);
    i.name_color(2, "Best");
    i.label("Short kicks", Some("kick #one"));
    let good = |s: &Snapshot| s.labels.len() == 1;
    let same = |s: &Snapshot| {
        assert_eq!(s.items[0].tags, ["Mine/Good", "Type/One Shot"]);
        assert_eq!((s.items[0].colors, s.colors["device:reverb"]), (4, 4));
        assert_eq!(s.names[&2], "Best");
        assert_eq!(s.labels, [("Short kicks".to_owned(), "kick #one".to_owned())]);
    };
    same(&wait(&i, "by hand", good));
    drop(i);
    let i = open(Some(&file));
    same(&wait(&i, "again", good));
    // Found while it was closed; a folder that is no longer followed goes.
    i.set_roots(vec![sounds.clone()]);
    same(&wait(&i, "same", good));
    i.set_roots(Vec::new());
    wait(&i, "none", |s| s.items.is_empty());
}

#[test]
fn a_broken_file_is_started_again() {
    let d = dir("broken");
    let file = d.0.join("index.sqlite");
    std::fs::write(&file, vec![7u8; 5_000]).unwrap();
    std::fs::write(d.0.join("a.wav"), [0]).unwrap();
    let i = open(Some(&file));
    i.set_roots(vec![d.0.clone()]);
    wait(&i, "again", |s| names(s) == ["a"]);
    assert!(d.0.join("index.broken").is_file());
}

#[test]
fn fifty_thousand_files_are_searched_at_once() {
    let words = ["Kick", "Snare", "Bass", "Pad", "Vocal", "Loop", "Deep", "Analog", "Dusty", "Bright"];
    let items: Vec<Arc<Item>> = (0..50_000usize)
        .map(|k| {
            let name = format!("{} {} {k}", words[k % 10], words[k / 10 % 10]);
            let path = PathBuf::from(format!("/sounds/Pack {}/{name}.wav", k / 200));
            let mut i = Item::new(path.to_string_lossy().into_owned(), name, Kind::Sample);
            i.path = Some(path);
            i.tags = nova_library::tags::of_sound(i.name.trim_end_matches(char::is_numeric), "", Some(1.0));
            i.ready();
            Arc::new(i)
        })
        .collect();
    let look = |text: &str, tags: &[&str], place: Place| {
        let q = Query { place, text: text.to_owned(), tags: tags.iter().map(|t| (*t).to_owned()).collect() };
        let start = Instant::now();
        let n = search(&items, &q).len();
        println!("{text:?} {tags:?}: {n} in {:?}", start.elapsed());
        assert!(start.elapsed() < Duration::from_millis(50));
        n
    };
    assert_eq!(look("", &[], Place::All), 50_000);
    assert_eq!(look("k", &[], Place::All), look("K", &[], Place::All));
    assert_eq!(look("kick dusty 48", &[], Place::All), look("dusty 48 KICK", &[], Place::All));
    assert_eq!(look("nothing like this", &[], Place::All), 0);
    assert_eq!(look("", &["Drums/Kick"], Place::All), 9_500);
    // One of each group.
    assert_eq!(look("", &["Drums/Kick", "Drums/Snare"], Place::All), 18_000);
    assert_eq!(look("", &["Drums/Kick", "Sounds/Bass"], Place::All), 1_000);
    assert_eq!(look("#kick", &["Sounds/Bass"], Place::All), 1_000);
    assert_eq!(look("#one_shot #kick", &["Sounds/Bass"], Place::All), 1_000);
    assert_eq!(look("", &[], Place::Folder("/sounds/Pack 3".into())), 200);
    assert_eq!(look("", &[], Place::Kinds(vec![Kind::Clip])), 0);
}
