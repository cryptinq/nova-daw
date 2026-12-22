//! What the browser lists, and how it is searched.

use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Instruments with their settings: presets and racks.
    Sound,
    Drum,
    Instrument,
    AudioEffect,
    MidiEffect,
    PluginInstrument,
    PluginEffect,
    /// Settings of a plug-in, in a format of its own.
    PluginPreset,
    Clip,
    Sample,
    Midi,
    Project,
    Groove,
}

impl Kind {
    pub const ALL: [Kind; 13] = [
        Kind::Sound,
        Kind::Drum,
        Kind::Instrument,
        Kind::AudioEffect,
        Kind::MidiEffect,
        Kind::PluginInstrument,
        Kind::PluginEffect,
        Kind::PluginPreset,
        Kind::Clip,
        Kind::Sample,
        Kind::Midi,
        Kind::Project,
        Kind::Groove,
    ];

    pub(crate) fn number(self) -> i64 {
        Kind::ALL.iter().position(|k| *k == self).unwrap_or(0) as i64
    }

    pub(crate) fn from_number(n: i64) -> Option<Kind> {
        usize::try_from(n).ok().and_then(|n| Kind::ALL.get(n)).copied()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// A file: its path. Otherwise what it is known by.
    pub key: String,
    pub name: String,
    pub kind: Kind,
    /// `None` for what is part of the program, and plug-ins.
    pub path: Option<PathBuf>,
    /// Presets: the device they are for. Plug-ins: who makes them.
    pub of: String,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: i64,
    pub seconds: Option<f64>,
    /// `Group/Name`, sorted.
    pub tags: Vec<String>,
    /// One bit for each colour.
    pub colors: u8,
    /// Name, tags, `of` and folder, in small letters.
    text: String,
}

impl Item {
    pub fn new(key: String, name: String, kind: Kind) -> Item {
        let mut i = Item {
            key,
            name,
            kind,
            path: None,
            of: String::new(),
            size: 0,
            modified: 0,
            seconds: None,
            tags: Vec::new(),
            colors: 0,
            text: String::new(),
        };
        i.ready();
        i
    }

    /// Once its fields are set.
    pub fn ready(&mut self) {
        let mut text = self.name.to_lowercase();
        for t in self.tags.iter().map(|t| t.split_once('/').map_or(t.as_str(), |t| t.1)).chain([self.of.as_str()]) {
            text.push('\n');
            text.push_str(&t.to_lowercase());
        }
        // A search finds a folder by its name: what is in it is shown.
        if let Some(folder) = self.path.as_ref().and_then(|p| p.parent()).and_then(|p| p.file_name()) {
            text.push('\n');
            text.push_str(&folder.to_string_lossy().to_lowercase());
        }
        self.text = text;
    }

    pub fn is_in(&self, folder: &Path) -> bool {
        self.path.as_ref().is_some_and(|p| p.starts_with(folder))
    }
}

/// Where to look.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Place {
    #[default]
    All,
    /// A colour, from 0.
    Color(u8),
    Kinds(Vec<Kind>),
    Folder(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    pub place: Place,
    /// Words that all must be there; `#word`: a tag.
    pub text: String,
    /// Tags that were picked: one of each group must be there.
    pub tags: Vec<String>,
}

impl Query {
    /// Nothing is looked for: the place is shown as it is.
    pub fn is_open(&self) -> bool {
        self.text.trim().is_empty() && self.tags.is_empty()
    }
}

/// What a query keeps, in the order of names; those that start with the first word come first.
pub fn search<'a>(items: impl IntoIterator<Item = &'a Arc<Item>>, q: &Query) -> Vec<Arc<Item>> {
    let text = q.text.to_lowercase();
    let (tags, words): (Vec<&str>, Vec<&str>) = text.split_whitespace().partition(|w| w.starts_with('#'));
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for t in &q.tags {
        let group = t.split('/').next().unwrap_or_default();
        match groups.iter_mut().find(|g| g.0 == group) {
            Some(g) => g.1.push(t),
            None => groups.push((group, vec![t])),
        }
    }
    // `#one_shot` finds "One Shot".
    let has_tag = |i: &Item, word: &str| {
        let name = |t: &String| t.split_once('/').map_or(t.as_str(), |t| t.1).to_lowercase().replace(' ', "_");
        i.tags.iter().any(|t| name(t).starts_with(word))
    };
    let keep = |i: &&Arc<Item>| {
        let there = match &q.place {
            Place::All => true,
            Place::Color(c) => i.colors & (1 << c) != 0,
            Place::Kinds(k) => k.contains(&i.kind),
            Place::Folder(f) => i.is_in(f),
        };
        there
            && words.iter().all(|w| i.text.contains(w))
            && groups.iter().all(|g| i.tags.iter().any(|t| g.1.contains(&t.as_str())))
            && tags.iter().all(|t| has_tag(i, &t[1..]))
    };
    let mut out: Vec<Arc<Item>> = items.into_iter().filter(keep).cloned().collect();
    if let Some(first) = words.first() {
        out.sort_by_cached_key(|i| !i.text.starts_with(first));
    }
    out
}
