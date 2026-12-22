//! Frozen and bounced tracks, against what they were made from.

use std::path::PathBuf;
use std::sync::Arc;

use nova_core::arrangement::{DeviceKind, Fades, TrackId, TrackKind};
use nova_core::automation::{Envelope, ParamId, Point};
use nova_core::clip_envelope::ClipParam;
use nova_core::edit::{self, track_mut};
use nova_core::freeze;
use nova_core::mixer::Tap;
use nova_core::native::{Model, Native};
use nova_core::notes::{Midi, Note};
use nova_core::project::{Project, TickRange};
use nova_core::time::{TempoPoint, Ticks};
use nova_dsp::analysis::Analysis;
use nova_engine::offline::render_with;
use nova_engine::plan::{Library, RenderOptions};
use nova_io::bounce::{Piece, Take, render, scene};

const RATE: u32 = 48_000;
const HALF: Ticks = Ticks(Ticks::quarters(1).0 / 2);

struct Bench {
    dir: PathBuf,
    p: Project,
    lib: Library,
    /// A synthesizer in a reverb; a sound in an echo.
    midi: TrackId,
    audio: TrackId,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn native(m: Model) -> DeviceKind {
    DeviceKind::Native(Box::new(Native::new(m)))
}

fn bench(name: &str) -> Bench {
    let dir = std::env::temp_dir().join(format!("nova-bounce-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut p = Project::default();
    let mut lib = Library { rate: RATE, ..Default::default() };
    let f = |i: usize| (i as f32 * 0.031).sin() * 0.4 + (i as f32 * 0.0071).cos() * 0.2;
    let data =
        nova_engine::audio_data::AudioData { rate: RATE, frames: 70_000, channels: vec![(0..70_000).map(f).collect()] };
    let path = dir.join("in.wav");
    nova_io::decode::write_wav(&path, &data).unwrap();
    let r = edit::add_return(&mut p).unwrap();
    edit::insert_device(&mut p, r, 0, native(Model::Saturator)).unwrap();

    let audio = edit::add_track(&mut p, TrackKind::Audio, None);
    for (at, name) in [(1, "a"), (6, "b")] {
        let asset = nova_core::arrangement::Asset {
            path: path.to_string_lossy().into_owned(),
            rate: RATE,
            channels: 1,
            frames: 70_000,
        };
        let id = edit::import_audio(&mut p, audio, asset, Ticks::quarters(at), name).unwrap();
        let (aid, _) = edit::find(&p, id).unwrap().1.clip.audio().unwrap();
        lib.files.insert(aid, Arc::new(data.clone()));
    }
    edit::insert_device(&mut p, audio, 0, native(Model::Delay)).unwrap();

    let midi = edit::add_track(&mut p, TrackKind::Midi, None);
    for (at, len) in [(0, 2), (2, 1), (5, 2)] {
        let mut m = Midi::new(Ticks::quarters(len));
        for k in 0..len * 2 {
            m.put([Note::new(48 + 5 * k as u8, Ticks(k * HALF.0), HALF, 100)]);
        }
        let range = TickRange { start: Ticks::quarters(at), len: Ticks::quarters(len) };
        edit::place_midi(&mut p, midi, range, m, format!("m{at}"));
    }
    edit::insert_device(&mut p, midi, 0, native(Model::Synth)).unwrap();
    edit::insert_device(&mut p, midi, 1, native(Model::Reverb)).unwrap();
    for t in [audio, midi] {
        let t = track_mut(&mut p, t).unwrap();
        t.mixer.sends.insert(r, -9.0);
        let line = vec![Point::new(Ticks::ZERO, 0.2), Point::new(Ticks::quarters(8), 0.8)];
        t.automation.insert(ParamId::Pan, Envelope::new(line, false));
    }
    Bench { dir, p, lib, midi, audio }
}

impl Bench {
    fn take(&mut self, tracks: &[TrackId]) -> Vec<Take> {
        let ranges = |t: &TrackId| {
            let clips = self.p.track(*t).unwrap().clips.iter();
            clips.map(|c| TickRange { start: c.start, len: c.len }).collect()
        };
        let piece = |t: &TrackId| Piece { track: *t, tap: Tap::PostFx, ranges: ranges(t), name: "x".into() };
        let pieces: Vec<Piece> = tracks.iter().map(piece).collect();
        let s = scene(&self.p, tracks);
        render(&s, self.lib.clone(), RenderOptions::default(), RATE, &pieces, &self.dir, &|_| true).unwrap()
    }

    fn freeze(&mut self, tracks: &[TrackId]) {
        for (t, take) in tracks.iter().zip(self.take(tracks)) {
            let id = edit::add_asset(&mut self.p, take.asset.clone());
            let read = nova_io::decode::decode(std::path::Path::new(&take.asset.path)).unwrap();
            assert_eq!(read.channels, take.data.channels);
            self.lib.files.insert(id, take.data.clone());
            self.lib.analysis.insert(id, Arc::new(Analysis::build(&read.channels, read.rate)));
            let tails = self.p.track(*t).unwrap().clips.iter().map(|c| c.id).zip(take.ends.clone()).collect();
            let f = take.freeze(&self.p, id);
            freeze::freeze(&mut self.p, *t, f, &tails);
        }
    }

    fn heard(&self) -> Vec<f32> {
        render_with(&self.p, &self.lib, RenderOptions::default(), 512, Ticks::ZERO, 512 * 1_000)
    }
}

fn far(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    let top = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(top(a) > 0.05);
    20.0 * a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(1e-12, f32::max).log10()
}

fn check(mut b: Bench) {
    let (before, sound) = (b.p.clone(), b.heard());
    let all = [b.midi, b.audio];
    b.freeze(&all);
    let frozen = b.heard();
    println!("frozen: {} dB", far(&sound, &frozen));
    assert!(far(&sound, &frozen) < -120.0);
    let mut back = b.p.clone();
    all.iter().for_each(|t| freeze::unfreeze(&mut back, *t));
    assert_eq!(back.tracks, before.tracks);
    all.iter().for_each(|t| freeze::flatten(&mut b.p, *t));
    let flat = b.heard();
    println!("flat: {} dB", far(&sound, &flat));
    assert!(far(&sound, &flat) < -120.0);
    for t in all {
        let t = b.p.track(t).unwrap();
        assert!(t.kind == TrackKind::Audio && t.chain.is_empty() && t.frozen.is_none());
        assert_eq!(t.clips.len(), if t.id == b.midi { 3 } else { 2 });
    }
}

#[test]
fn frozen_and_flat_tracks_sound_the_same() {
    check(bench("same"));
}

#[test]
fn also_when_the_tempo_moves() {
    let mut b = bench("ramp");
    b.p.tempo.points =
        vec![TempoPoint { at: Ticks::quarters(1), bpm: 90.0 }, TempoPoint { at: Ticks::quarters(6), bpm: 150.0 }];
    check(b);
}

#[test]
fn also_with_envelopes_of_clips_for_the_mixer() {
    let mut b = bench("clips");
    let id = b.p.track(b.midi).unwrap().clips[0].id;
    let line = vec![Point::new(Ticks::ZERO, 1.0), Point::new(Ticks::quarters(2), 0.3)];
    edit::update_clips(&mut b.p, &[id], |c, _| {
        c.envelopes.set(ClipParam::Track(ParamId::Volume), Envelope::new(line.clone(), false));
    });
    check(b);
}

#[test]
fn clips_of_a_frozen_track_are_moved_and_cut() {
    let mut b = bench("cut");
    let mut free = b.p.clone();
    b.freeze(&[b.audio]);
    let ids: Vec<_> = free.track(b.audio).unwrap().clips.iter().map(|c| c.id).collect();
    for p in [&mut free, &mut b.p] {
        edit::split(p, &[b.audio], Ticks::quarters(7));
        edit::move_clips(p, &[ids[0]], Ticks::quarters(10), 0, false);
        edit::resize(p, ids[1], edit::Edge::Start, Ticks::quarters(6) + HALF, Ticks(1));
    }
    let moved = edit::find(&b.p, ids[0]).unwrap().1.clone();
    assert_eq!(moved.clip.frozen.unwrap().at, Ticks::quarters(1));
    // Not beyond what was played.
    edit::resize(&mut b.p, ids[0], edit::Edge::End, Ticks::quarters(40), Ticks(1));
    assert_eq!(edit::find(&b.p, ids[0]).unwrap().1.len, moved.len);
    freeze::unfreeze(&mut b.p, b.audio);
    let bare = |p: &Project| -> Vec<_> {
        p.track(b.audio).unwrap().clips.iter().map(|c| (c.start, c.len, c.clip.clone())).collect()
    };
    assert_eq!(bare(&b.p), bare(&free));
}

#[test]
fn frozen_notes_become_sound_on_an_audio_track() {
    let mut b = bench("across");
    b.freeze(&[b.midi]);
    let c = b.p.track(b.midi).unwrap().clips[0].clone();
    let new = edit::add_track(&mut b.p, TrackKind::Audio, None);
    let mut copy = c.clone();
    copy.id = nova_core::arrangement::PlacementId(0);
    copy.start = Ticks::quarters(20);
    let id = edit::place(&mut b.p, new, copy);
    let there = edit::find(&b.p, id).unwrap().1;
    assert!(there.clip.audio().is_some() && there.clip.warp.is_some() && there.clip.frozen.is_none());
    assert_eq!(there.clip.fades, Fades::default());
    // Notes that were not played do not go on it, nor devices.
    let other = edit::place_midi(
        &mut b.p,
        b.midi,
        TickRange { start: Ticks::quarters(30), len: Ticks::quarters(1) },
        Midi::new(Ticks::quarters(1)),
        String::new(),
    );
    assert!(edit::find(&b.p, other).is_none());
    assert!(edit::insert_device(&mut b.p, b.midi, 0, native(Model::Chord)).is_none());
}

#[test]
fn a_frozen_track_follows_a_new_tempo() {
    let mut b = bench("tempo");
    let reverb = b.p.track(b.midi).unwrap().chain[1].id;
    edit::delete_devices(&mut b.p, &[reverb]);
    edit::delete_tracks(&mut b.p, &[b.audio]);
    b.freeze(&[b.midi]);
    let was = b.p.tempo.bpm;
    b.p.tempo.bpm = was * 0.5;
    let out = b.heard();
    // The third clip starts at beat 5, twice as late as before.
    let at = b.p.tempo.sample_at(Ticks::quarters(5), RATE) as usize;
    let level = |r: std::ops::Range<usize>| out[r.start * 2..r.end * 2].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(
        level(at..at + 4_800) > 4.0 * level(at - 4_800..at - 480),
        "{} {}",
        level(at..at + 4_800),
        level(at - 4_800..at - 480)
    );
}

#[test]
fn a_group_gives_one_clip() {
    let mut b = bench("group");
    let sound = b.heard();
    let g = edit::group_tracks(&mut b.p, &[b.midi, b.audio]).unwrap();
    let range = TickRange { start: Ticks::ZERO, len: Ticks::quarters(9) };
    let piece = Piece { track: g, tap: Tap::PostFx, ranges: vec![range], name: "g".into() };
    let s = scene(&b.p, &[g]);
    let take =
        render(&s, b.lib.clone(), RenderOptions::default(), RATE, &[piece], &b.dir, &|_| true).unwrap().remove(0);
    let id = edit::add_asset(&mut b.p, take.asset.clone());
    b.lib.files.insert(id, take.data.clone());
    let f = take.freeze(&b.p, id);
    let clip = freeze::rendered(&b.p, &f, (range.start, take.ends[0]), "g".into(), 3).unwrap();
    freeze::replace_group(&mut b.p, g, "g".into(), clip).unwrap();
    assert_eq!(b.p.tracks.len(), 1);
    // Without their sends, which were outside of the group.
    let dry = b.heard();
    assert!(far(&sound, &dry) > -60.0);
    let mut b2 = bench("group2");
    for t in [b2.midi, b2.audio] {
        track_mut(&mut b2.p, t).unwrap().mixer.sends.clear();
    }
    println!("group: {} dB", far(&b2.heard(), &dry));
    assert!(far(&b2.heard(), &dry) < -110.0);
}

#[test]
fn stopping_leaves_no_file() {
    let b = bench("stop");
    let range = TickRange { start: Ticks::ZERO, len: Ticks::quarters(4) };
    let piece = Piece { track: b.midi, tap: Tap::PostFx, ranges: vec![range], name: "x".into() };
    let s = scene(&b.p, &[b.midi]);
    let r = render(&s, b.lib.clone(), RenderOptions::default(), RATE, &[piece], &b.dir, &|_| false);
    assert!(r.is_err());
    assert_eq!(std::fs::read_dir(&b.dir).unwrap().count(), 1);
}
