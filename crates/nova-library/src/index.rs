//! The thread that keeps the index.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use notify::{RecursiveMode, Watcher};
use rusqlite::{Connection, params};

use crate::item::{Item, Kind};
use crate::tags;

/// Reads the length of a sound, in seconds.
pub type Probe = Box<dyn Fn(&Path) -> Option<f64> + Send>;
/// What a file is, the device it is for and tags of its own; `None`: not shown.
pub type Classify = Box<dyn Fn(&Path) -> Option<(Kind, String, Vec<String>)> + Send>;

/// What a folder has that is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    pub folders: Vec<PathBuf>,
    /// Places in [`Snapshot::items`].
    pub items: Vec<usize>,
}

/// What the browser shows, at one moment.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// In the order of names.
    pub items: Arc<Vec<Arc<Item>>>,
    pub folders: HashMap<PathBuf, Folder>,
    /// Names given to colours.
    pub names: BTreeMap<u8, String>,
    /// Tags given by hand to what is not a file.
    pub tags: HashMap<String, Vec<String>>,
    pub colors: HashMap<String, u8>,
    /// Saved searches: name and text.
    pub labels: Vec<(String, String)>,
    /// Folders are being read.
    pub busy: bool,
}

enum Message {
    Roots(Vec<PathBuf>),
    Changed(Vec<PathBuf>),
    Lost,
    Tag { keys: Vec<String>, tag: String, on: bool },
    Color { keys: Vec<String>, color: u8, on: bool },
    ClearColors(Vec<String>),
    NameColor(u8, String),
    Label { name: String, text: Option<String> },
    Stop,
}

/// Changes are waited for this long, to be read together.
const CALM: Duration = Duration::from_millis(200);
/// New files are shown this often while folders are read.
const SHOW: Duration = Duration::from_millis(400);
/// When a folder cannot be watched, it is read again this often.
const AGAIN: Duration = Duration::from_secs(60);
/// Sounds whose length is read between two messages.
const BATCH: usize = 64;

pub struct Index {
    to: Sender<Message>,
    now: Arc<Mutex<Arc<Snapshot>>>,
    version: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Index").field("version", &self.version).finish_non_exhaustive()
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = self.to.send(Message::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Index {
    /// Opens the index kept in `file`, or a new one in memory. A file that cannot be read is
    /// started again: only tags and colours given by hand are lost, and it is kept aside.
    pub fn open(file: Option<&Path>, classify: Classify, probe: Probe) -> Result<Index, String> {
        let db = match file {
            None => prepare(Connection::open_in_memory()),
            Some(f) => {
                if let Some(d) = f.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                prepare(Connection::open(f)).or_else(|_| {
                    let _ = std::fs::rename(f, f.with_extension("broken"));
                    prepare(Connection::open(f))
                })
            }
        };
        let db = db.map_err(|e| e.to_string())?;
        let (to, from) = channel();
        let (now, version) = (Arc::new(Mutex::new(Arc::default())), Arc::new(AtomicU64::new(0)));
        let keeper = Keeper {
            db,
            classify,
            probe,
            items: BTreeMap::new(),
            roots: Vec::new(),
            watcher: None,
            unwatched: false,
            unread: Vec::new(),
            scanning: false,
            sent: to.clone(),
            now: now.clone(),
            version: version.clone(),
            shown: Instant::now(),
        };
        let run = move || keeper.run(&from);
        let thread = std::thread::Builder::new().name("nova-library".into()).spawn(run).map_err(|e| e.to_string())?;
        Ok(Index { to, now, version, thread: Some(thread) })
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.now.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Changes with the snapshot.
    pub fn version(&self) -> u64 {
        self.version.load(Relaxed)
    }

    fn send(&self, m: Message) {
        let _ = self.to.send(m);
    }

    /// Folders to follow, with all they contain.
    pub fn set_roots(&self, roots: Vec<PathBuf>) {
        self.send(Message::Roots(roots));
    }

    /// Files or folders that were just written.
    pub fn changed(&self, paths: Vec<PathBuf>) {
        self.send(Message::Changed(paths));
    }

    pub fn tag(&self, keys: Vec<String>, tag: &str, on: bool) {
        self.send(Message::Tag { keys, tag: tag.to_owned(), on });
    }

    pub fn color(&self, keys: Vec<String>, color: u8, on: bool) {
        self.send(Message::Color { keys, color: color.min(7), on });
    }

    pub fn clear_colors(&self, keys: Vec<String>) {
        self.send(Message::ClearColors(keys));
    }

    pub fn name_color(&self, color: u8, name: &str) {
        self.send(Message::NameColor(color, name.to_owned()));
    }

    /// Keeps a search under a name, or forgets it.
    pub fn label(&self, name: &str, text: Option<&str>) {
        self.send(Message::Label { name: name.to_owned(), text: text.map(str::to_owned) });
    }
}

fn prepare(db: rusqlite::Result<Connection>) -> rusqlite::Result<Connection> {
    let db = db?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS file (
             path TEXT PRIMARY KEY, kind INTEGER NOT NULL, of TEXT NOT NULL, size INTEGER NOT NULL,
             modified INTEGER NOT NULL, seconds REAL, read INTEGER NOT NULL, own TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS tag (
             key TEXT NOT NULL, tag TEXT NOT NULL, has INTEGER NOT NULL, PRIMARY KEY (key, tag)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS color (key TEXT PRIMARY KEY, bits INTEGER NOT NULL) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS color_name (color INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS label (name TEXT PRIMARY KEY, text TEXT NOT NULL) WITHOUT ROWID;",
    )?;
    Ok(db)
}

/// A file as the index knows it.
#[derive(Debug, Clone)]
struct Known {
    item: Arc<Item>,
    /// Its length was looked for.
    read: bool,
    /// Tags it says itself.
    own: Vec<String>,
}

struct Keeper {
    db: Connection,
    classify: Classify,
    probe: Probe,
    items: BTreeMap<PathBuf, Known>,
    roots: Vec<PathBuf>,
    watcher: Option<notify::RecommendedWatcher>,
    unwatched: bool,
    /// Sounds whose length is not read yet.
    unread: Vec<PathBuf>,
    scanning: bool,
    sent: Sender<Message>,
    now: Arc<Mutex<Arc<Snapshot>>>,
    version: Arc<AtomicU64>,
    shown: Instant,
}

/// What was given by hand: tags put on or taken off, colours.
#[derive(Default)]
struct Given {
    tags: HashMap<String, Vec<(String, bool)>>,
    colors: HashMap<String, u8>,
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn tags_of(
    path: &Path,
    kind: Kind,
    seconds: Option<f64>,
    own: &[String],
    given: Option<&Vec<(String, bool)>>,
) -> Vec<String> {
    let mut all: BTreeSet<String> = own.iter().cloned().collect();
    if kind == Kind::Sample {
        let folder = path.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
        all.extend(tags::of_sound(&stem(path), &folder, seconds));
    }
    for (t, on) in given.into_iter().flatten() {
        if *on {
            all.insert(t.clone());
        } else {
            all.remove(t);
        }
    }
    all.into_iter().collect()
}

impl Keeper {
    fn run(mut self, from: &Receiver<Message>) {
        self.load();
        self.publish();
        let mut checked = Instant::now();
        loop {
            let wait = if !self.unread.is_empty() {
                Duration::ZERO
            } else if self.unwatched {
                AGAIN.saturating_sub(checked.elapsed())
            } else {
                Duration::from_secs(3_600)
            };
            match from.recv_timeout(wait) {
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(m) => {
                    if !self.receive(m, from) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) if !self.unread.is_empty() => self.read_lengths(),
                Err(RecvTimeoutError::Timeout) => {
                    checked = Instant::now();
                    if self.unwatched {
                        self.scan(self.roots.clone());
                    }
                }
            }
        }
    }

    /// `false`: stop.
    fn receive(&mut self, m: Message, from: &Receiver<Message>) -> bool {
        match m {
            Message::Stop => return false,
            Message::Roots(r) => self.follow(r),
            Message::Lost => self.scan(self.roots.clone()),
            Message::Changed(paths) => {
                // Many come together.
                let mut all: BTreeSet<PathBuf> = paths.into_iter().collect();
                let mut rest = Vec::new();
                // But a file that is written all the time does not hold the others back.
                let start = Instant::now();
                while start.elapsed() < 5 * CALM
                    && let Ok(m) = from.recv_timeout(CALM)
                {
                    match m {
                        Message::Changed(p) => all.extend(p),
                        other => {
                            rest.push(other);
                            break;
                        }
                    }
                }
                self.scan(all.into_iter().collect());
                return rest.into_iter().all(|m| self.receive(m, from));
            }
            Message::Tag { keys, tag, on } => self.write(keys, |db, k| {
                let q = "INSERT INTO tag VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET has = excluded.has";
                db.execute(q, params![k, tag, on])
            }),
            Message::Color { keys, color, on } => self.write(keys, |db, k| {
                let bit = 1i64 << color;
                let (start, q) = if on {
                    (bit, "INSERT INTO color VALUES (?1, ?2) ON CONFLICT DO UPDATE SET bits = bits | ?3")
                } else {
                    (0, "INSERT INTO color VALUES (?1, ?2) ON CONFLICT DO UPDATE SET bits = bits & ~?3")
                };
                db.execute(q, params![k, start, bit])
            }),
            Message::ClearColors(keys) => {
                self.write(keys, |db, k| db.execute("DELETE FROM color WHERE key = ?1", params![k]));
            }
            Message::NameColor(c, name) => self.write(vec![name], |db, name| {
                db.execute("INSERT OR REPLACE INTO color_name VALUES (?1, ?2)", params![c, name])
            }),
            Message::Label { name, text } => self.write(vec![name], |db, name| match &text {
                Some(t) => db.execute("INSERT OR REPLACE INTO label VALUES (?1, ?2)", params![name, t]),
                None => db.execute("DELETE FROM label WHERE name = ?1", params![name]),
            }),
        }
        true
    }

    /// Writes for each key, then shows it.
    fn write(&mut self, keys: Vec<String>, f: impl Fn(&Connection, &str) -> rusqlite::Result<usize>) {
        let done = self.db.unchecked_transaction().and_then(|t| {
            keys.iter().try_for_each(|k| f(&t, k).map(|_| ()))?;
            t.commit()
        });
        if done.is_ok() {
            let given = self.given();
            for k in keys {
                let path = PathBuf::from(&k);
                if let Some(known) = self.items.get_mut(&path) {
                    known.item = Arc::new(remade(&known.item, &known.own, &given));
                }
            }
        }
        self.publish();
    }

    fn given(&self) -> Given {
        let mut out = Given::default();
        let read = |out: &mut Given| -> rusqlite::Result<()> {
            let mut q = self.db.prepare("SELECT key, tag, has FROM tag")?;
            for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))? {
                let (key, tag, has) = row?;
                out.tags.entry(key).or_default().push((tag, has));
            }
            let mut q = self.db.prepare("SELECT key, bits FROM color WHERE bits != 0")?;
            for row in q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
                let (key, bits) = row?;
                out.colors.insert(key, bits);
            }
            Ok(())
        };
        let _ = read(&mut out);
        out
    }

    /// What was known the last time.
    fn load(&mut self) {
        let given = self.given();
        let mut items = BTreeMap::new();
        let read = |items: &mut BTreeMap<PathBuf, Known>| -> rusqlite::Result<()> {
            let mut q = self.db.prepare("SELECT path, kind, of, size, modified, seconds, read, own FROM file")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let path: String = r.get(0)?;
                let Some(kind) = Kind::from_number(r.get(1)?) else { continue };
                let own: String = r.get(7)?;
                let own: Vec<String> = own.split('\n').filter(|t| !t.is_empty()).map(str::to_owned).collect();
                let path = PathBuf::from(path);
                let mut item = Item::new(path.to_string_lossy().into_owned(), stem(&path), kind);
                item.of = r.get(2)?;
                (item.size, item.modified) = (r.get::<_, i64>(3)?.max(0) as u64, r.get(4)?);
                item.seconds = r.get(5)?;
                item.path = Some(path.clone());
                let item = Arc::new(remade(&item, &own, &given));
                items.insert(path, Known { item, read: r.get(6)?, own });
            }
            Ok(())
        };
        let _ = read(&mut items);
        self.items = items;
    }

    /// Other folders.
    fn follow(&mut self, roots: Vec<PathBuf>) {
        let sent = self.sent.clone();
        let heard = move |e: notify::Result<notify::Event>| {
            let _ = match e {
                Ok(e) if e.need_rescan() => sent.send(Message::Lost),
                Ok(e) if e.kind.is_access() => Ok(()),
                Ok(e) => sent.send(Message::Changed(e.paths)),
                Err(_) => sent.send(Message::Lost),
            };
        };
        self.watcher = notify::recommended_watcher(heard).ok();
        self.unwatched = self.watcher.is_none();
        self.roots = roots;
        // Watched before they are read: nothing falls between.
        if let Some(w) = &mut self.watcher {
            for r in self.roots.iter().filter(|r| r.is_dir()) {
                self.unwatched |= w.watch(r, RecursiveMode::Recursive).is_err();
            }
        }
        let roots = self.roots.clone();
        let gone: Vec<PathBuf> =
            self.items.keys().filter(|p| !roots.iter().any(|r| p.starts_with(r))).cloned().collect();
        self.forget(&gone);
        self.scan(roots);
    }

    fn forget(&mut self, gone: &[PathBuf]) {
        if gone.is_empty() {
            return;
        }
        let _ = self.db.unchecked_transaction().and_then(|t| {
            for p in gone {
                t.execute("DELETE FROM file WHERE path = ?1", params![p.to_string_lossy()])?;
            }
            t.commit()
        });
        for p in gone {
            self.items.remove(p);
        }
    }

    /// Reads these files and folders again.
    fn scan(&mut self, paths: Vec<PathBuf>) {
        let given = self.given();
        self.scanning = true;
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut walked: HashSet<PathBuf> = HashSet::new();
        for start in &paths {
            // Those inside of another one were read with it.
            if !self.roots.iter().any(|r| start.starts_with(r)) || hidden(start, &self.roots) || walked.contains(start)
            {
                continue;
            }
            let mut todo = vec![start.clone()];
            let mut found: Vec<(PathBuf, Known)> = Vec::new();
            while let Some(path) = todo.pop() {
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                if meta.is_dir() {
                    // A link may lead back.
                    let real = std::fs::canonicalize(&path).unwrap_or(path.clone());
                    if !walked.insert(real) && path != *start {
                        continue;
                    }
                    walked.insert(path.clone());
                    let files = std::fs::read_dir(&path).into_iter().flatten().flatten().map(|f| f.path());
                    todo.extend(files.filter(|f| !skipped(f)));
                    continue;
                }
                let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
                let modified = modified.map_or(0, |d| d.as_secs() as i64);
                let same = |k: &Known| k.item.size == meta.len() && k.item.modified == modified;
                if !self.items.get(&path).is_some_and(same)
                    && let Some((kind, of, own)) = (self.classify)(&path)
                {
                    let mut item = Item::new(path.to_string_lossy().into_owned(), stem(&path), kind);
                    (item.of, item.size, item.modified) = (of, meta.len(), modified);
                    item.path = Some(path.clone());
                    let item = Arc::new(remade(&item, &own, &given));
                    found.push((path.clone(), Known { item, read: kind != Kind::Sample, own }));
                }
                seen.insert(path);
                if !found.is_empty() && self.shown.elapsed() > SHOW {
                    self.keep(std::mem::take(&mut found));
                    self.publish();
                }
            }
            self.keep(found);
            // What was there and is no more.
            let inside = self.items.range(start.clone()..).map(|i| i.0).take_while(|p| p.starts_with(start));
            let gone: Vec<PathBuf> = inside.filter(|p| !seen.contains(*p)).cloned().collect();
            self.forget(&gone);
        }
        self.unread = self.items.iter().filter(|i| !i.1.read).map(|i| i.0.clone()).collect();
        self.unread.reverse();
        self.scanning = false;
        self.publish();
    }

    fn keep(&mut self, found: Vec<(PathBuf, Known)>) {
        if found.is_empty() {
            return;
        }
        let _ = self.db.unchecked_transaction().and_then(|t| {
            {
                let mut q = t.prepare("INSERT OR REPLACE INTO file VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
                for (path, k) in &found {
                    let i = &k.item;
                    let (path, own) = (path.to_string_lossy(), k.own.join("\n"));
                    let (kind, size) = (i.kind.number(), i.size as i64);
                    q.execute(params![path, kind, i.of, size, i.modified, i.seconds, k.read, own])?;
                }
            }
            t.commit()
        });
        self.items.extend(found);
    }

    /// Some lengths, then back to the messages.
    fn read_lengths(&mut self) {
        let given = self.given();
        let from = self.unread.len().saturating_sub(BATCH);
        let mut found = Vec::new();
        for path in self.unread.split_off(from).into_iter().rev() {
            let Some(k) = self.items.get(&path).filter(|k| !k.read) else { continue };
            let mut item = (*k.item).clone();
            item.seconds = (self.probe)(&path);
            let own = k.own.clone();
            found.push((path, Known { item: Arc::new(remade(&item, &own, &given)), read: true, own }));
        }
        self.keep(found);
        if self.unread.is_empty() || self.shown.elapsed() > SHOW {
            self.publish();
        }
    }

    fn publish(&mut self) {
        self.shown = Instant::now();
        let mut items: Vec<Arc<Item>> = self.items.values().map(|k| k.item.clone()).collect();
        items.sort_by_cached_key(|i| i.name.to_lowercase());
        let folders = folders(&items, &self.roots);
        let given = self.given();
        let tags = given.tags.into_iter().map(|(k, t)| (k, t.into_iter().filter(|t| t.1).map(|t| t.0).collect()));
        let mut s = Snapshot {
            items: Arc::new(items),
            folders,
            tags: tags.collect(),
            colors: given.colors,
            busy: self.scanning || !self.unread.is_empty(),
            ..Default::default()
        };
        let read = |s: &mut Snapshot| -> rusqlite::Result<()> {
            let mut q = self.db.prepare("SELECT color, name FROM color_name")?;
            s.names = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            let mut q = self.db.prepare("SELECT name, text FROM label ORDER BY name")?;
            s.labels = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            Ok(())
        };
        let _ = read(&mut s);
        if let Ok(mut now) = self.now.lock() {
            *now = Arc::new(s);
        }
        self.version.fetch_add(1, Relaxed);
    }
}

fn folders(items: &[Arc<Item>], roots: &[PathBuf]) -> HashMap<PathBuf, Folder> {
    let mut out: HashMap<PathBuf, Folder> = HashMap::new();
    for (k, i) in items.iter().enumerate() {
        let Some(mut at) = i.path.as_deref().and_then(Path::parent) else { continue };
        let mut known = out.contains_key(at);
        out.entry(at.to_path_buf()).or_default().items.push(k);
        // Up to the folder that is followed.
        while !known
            && !roots.iter().any(|r| r == at)
            && let Some(above) = at.parent()
        {
            known = out.contains_key(above);
            out.entry(above.to_path_buf()).or_default().folders.push(at.to_path_buf());
            at = above;
        }
    }
    for f in out.values_mut() {
        f.folders.sort_by_cached_key(|p| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase());
    }
    out
}

/// An item with all its tags and colours.
fn remade(i: &Item, own: &[String], given: &Given) -> Item {
    let mut new = i.clone();
    new.tags = tags_of(Path::new(&i.key), i.kind, i.seconds, own, given.tags.get(&i.key));
    new.colors = given.colors.get(&i.key).copied().unwrap_or(0);
    new.ready();
    new
}

/// Hidden files, and old versions of projects.
fn skipped(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with('.') || name == "Backup"
}

fn hidden(path: &Path, roots: &[PathBuf]) -> bool {
    let root = roots.iter().filter(|r| path.starts_with(r)).max_by_key(|r| r.as_os_str().len());
    let inside = root.and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path);
    inside.ancestors().filter(|a| a.file_name().is_some()).any(skipped)
}
