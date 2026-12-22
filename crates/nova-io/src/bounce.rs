//! What tracks give, written to files that are played instead of them: freeze and bounce
//! (`docs/spec/11-navigateur-projets-export.md`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nova_core::arrangement::{Asset, AssetId, TrackId, TrackKind};
use nova_core::edit;
use nova_core::freeze::Freeze;
use nova_core::mixer::{Input, MidiSource, MidiTarget, Output, Tap};
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_engine::audio_data::AudioData;
use nova_engine::offline::{self, Span};
use nova_engine::plan::{Library, RenderOptions};

/// Below, a sound is over: a twentieth of the smallest step of 24 bits.
const SILENCE: f32 = 6e-9;
/// A sound that comes back later than this, an echo, is not waited for.
const WAIT_SECONDS: f64 = 5.0;
const MAX_TAIL_SECONDS: f64 = 60.0;

/// What to take from a track.
#[derive(Debug, Clone)]
pub struct Piece {
    pub track: TrackId,
    pub tap: Tap,
    /// Where it plays, in order. What still sounds after each belongs to it, up to the next.
    pub ranges: Vec<TickRange>,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Take {
    pub asset: Asset,
    pub data: Arc<AudioData>,
    pub start: Ticks,
    /// End of what each range gave.
    pub ends: Vec<Ticks>,
}

impl Take {
    /// The file as the document knows it, once it has this id.
    pub fn freeze(&self, p: &Project, asset: AssetId) -> Freeze {
        Freeze { asset, start: self.start, tempo: p.tempo.clone(), armed: false }
    }
}

/// Tracks whose signal a track needs, itself included. `None`: all of them.
fn needed(p: &Project, tracks: &[TrackId]) -> Option<BTreeSet<TrackId>> {
    let mut out: BTreeSet<TrackId> = BTreeSet::new();
    let mut todo: Vec<TrackId> = tracks.to_vec();
    while let Some(id) = todo.pop() {
        if !out.insert(id) {
            continue;
        }
        let t = p.track(id)?;
        if matches!(t.kind, TrackKind::Return | TrackKind::Main) || t.routing.input == Input::Main {
            return None;
        }
        let mut from: Vec<TrackId> = t.devices().iter().filter_map(|d| Some(d.sidechain?.track)).collect();
        if let Input::Track { track, .. } = t.routing.input {
            from.push(track);
        }
        if let MidiSource::Track(track) = t.midi.input {
            from.push(track);
        }
        let feeds = |o: &nova_core::arrangement::Track| {
            o.parent == Some(id)
                || o.routing.output == Output::Track(id)
                || o.midi.output == MidiTarget::Track(id)
                || matches!(o.midi.output, MidiTarget::Device { track, .. } if track == id)
        };
        from.extend(p.tracks.iter().filter(|o| feeds(o)).map(|o| o.id));
        todo.extend(from);
    }
    Some(out)
}

/// The project with only what these tracks need to be heard.
pub fn scene(p: &Project, tracks: &[TrackId]) -> Project {
    let mut out = p.clone();
    out.metronome.on = false;
    out.loop_on = false;
    for id in tracks {
        let Some(t) = edit::track_mut(&mut out, *id) else { continue };
        t.active = true;
        t.audition = None;
        if t.kind.has_clips() {
            // Its clips only.
            t.routing.input = Input::None;
            t.midi.input = MidiSource::None;
        }
    }
    for t in out.all_tracks_mut().filter(|t| t.mixer.solo || t.mixer.arm) {
        let m = &mut Arc::make_mut(t).mixer;
        (m.solo, m.arm) = (false, false);
    }
    if let Some(keep) = needed(&out, tracks) {
        // A group stays with one of its tracks.
        let mut keep = keep;
        for id in keep.clone() {
            let mut up = out.track(id).and_then(|t| t.parent);
            while let Some(g) = up {
                keep.insert(g);
                up = out.track(g).and_then(|t| t.parent);
            }
        }
        let rest: Vec<TrackId> = out.tracks.iter().map(|t| t.id).filter(|t| !keep.contains(t)).collect();
        edit::delete_tracks(&mut out, &rest);
        for t in out.returns.iter_mut().chain([&mut out.main]) {
            Arc::make_mut(t).chain.clear();
        }
        edit::delete_devices(&mut out, &[]);
    }
    out
}

/// One place that is listened to.
struct Listened {
    from: i64,
    /// Start and end of each range, in samples from the start of the file.
    ranges: Vec<(i64, i64)>,
    sides: [Vec<f32>; 2],
    /// Samples given so far, from the start of the song.
    at: i64,
    loud: i64,
}

impl Listened {
    fn over(&self, wait: i64) -> bool {
        let last = self.ranges.last().map_or(0, |r| r.1);
        self.at - self.from >= last.max(self.loud) + wait
    }
}

/// Renders what `pieces` ask of a [`scene`], and writes a file for each in `dir`.
pub fn render(
    scene: &Project,
    library: Library,
    options: RenderOptions,
    rate: u32,
    pieces: &[Piece],
    dir: &Path,
    go: &(dyn Fn(f32) -> bool + Sync),
) -> Result<Vec<Take>, String> {
    let mut library = library;
    if library.rate != rate {
        let (files, errors) = crate::library::load_all(scene, rate);
        if let Some((_, e)) = errors.into_iter().next() {
            return Err(e);
        }
        library = Library { rate, files: files.files, analysis: files.analysis, ..library };
    }
    let sample = |t: Ticks| scene.tempo.sample_at(t, rate);
    let secs = |s: f64| (s * f64::from(rate)) as i64;
    let mut heard: Vec<Listened> = Vec::new();
    for p in pieces {
        let start = p.ranges.first().ok_or("nothing to render")?.start;
        let from = sample(start);
        let ranges = p.ranges.iter().map(|r| (sample(r.start) - from, sample(r.end()) - from)).collect();
        heard.push(Listened { from, ranges, sides: Default::default(), at: 0, loud: 0 });
    }
    let end = heard.iter().filter_map(|h| Some(h.from + h.ranges.last()?.1)).max().unwrap_or(0);
    let frames = (end + secs(MAX_TAIL_SECONDS)) as usize;
    let places: Vec<(TrackId, Tap)> = pieces.iter().map(|p| (p.track, p.tap)).collect();
    let span = Span { from: Ticks::ZERO, frames, skip: 0 };
    let mut stopped = false;
    // From the start of the song: what sounds before is still heard, and nothing drifts.
    offline::listen(scene, &library, options, span, &places, &mut |k, l, r| {
        let h = &mut heard[k];
        let skip = (h.from - h.at).clamp(0, l.len() as i64) as usize;
        h.sides[0].extend_from_slice(&l[skip..]);
        h.sides[1].extend_from_slice(&r[skip..]);
        h.at += l.len() as i64;
        let loud = l.iter().zip(r).rposition(|(l, r)| l.abs() > SILENCE || r.abs() > SILENCE);
        if let Some(i) = loud.filter(|i| *i >= skip) {
            h.loud = h.at - h.from - (l.len() - i) as i64 + 1;
        }
        let at = h.at;
        stopped = !go(0.95 * (at as f32 / (end as f32 + 1.0)).min(1.0));
        !stopped && !heard.iter().all(|h| h.over(secs(WAIT_SECONDS)))
    });
    if stopped {
        return Err("cancelled".to_owned());
    }
    let mut out: Vec<Take> = Vec::new();
    let mut written: Vec<PathBuf> = Vec::new();
    for (piece, h) in pieces.iter().zip(heard) {
        let [mut left, mut right] = h.sides;
        let mut ends = Vec::new();
        for (k, (r, (_, b))) in piece.ranges.iter().zip(&h.ranges).enumerate() {
            let next = h.ranges.get(k + 1).map_or(left.len() as i64, |n| n.0);
            let gap = (*b).min(next) as usize..next as usize;
            let loud = left[gap.clone()].iter().zip(&right[gap]).rposition(|(l, r)| l.abs().max(r.abs()) > SILENCE);
            ends.push(loud.map_or(r.end(), |i| {
                let t = scene.tempo.ticks_at_seconds((h.from + b + i as i64 + 2) as f64 / f64::from(rate));
                piece.ranges.get(k + 1).map_or(t, |n| t.min(n.start)).max(r.end())
            }));
        }
        let last = ends.last().map_or(0, |t| sample(*t) - h.from).max(1) as usize;
        for side in [&mut left, &mut right] {
            side.resize(last, 0.0);
            side.shrink_to_fit();
        }
        let data = AudioData { rate, frames: last, channels: vec![left, right] };
        let path = crate::decode::unused(dir, &piece.name);
        let wrote = crate::decode::write_wav(&path, &data);
        written.push(path.clone());
        if let Err(e) = wrote {
            // All or nothing.
            written.iter().for_each(|f| drop(std::fs::remove_file(f)));
            return Err(e);
        }
        let asset = Asset { path: path.to_string_lossy().into_owned(), rate, channels: 2, frames: last as i64 };
        out.push(Take { asset, data: Arc::new(data), start: piece.ranges[0].start, ends });
    }
    go(1.0);
    Ok(out)
}
