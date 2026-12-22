//! Exports of a small song, against what playing it gives.

use std::path::PathBuf;
use std::sync::Arc;

use nova_core::arrangement::{Asset, DeviceKind, TrackId, TrackKind};
use nova_core::edit::{self, track_mut};
use nova_core::mixer::{Output, TrackDelay};
use nova_core::native::{Model, Native};
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_engine::audio_data::AudioData;
use nova_engine::plan::{Library, RenderOptions};
use nova_io::decode::decode;
use nova_io::encode::{Depth, Format};
use nova_io::export::{Job, Settings, Source};

struct Bench {
    dir: PathBuf,
    p: Project,
    lib: Library,
    tracks: Vec<TrackId>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Two audio tracks of two bars, one of them sent to a return that reverberates.
fn bench(name: &str) -> Bench {
    let dir = std::env::temp_dir().join(format!("nova-export-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut p = Project::default();
    let mut lib = Library { rate: 48_000, ..Default::default() };
    let mut tracks = Vec::new();
    for k in 0..2 {
        let f = |i: usize| (i as f32 * (0.02 + 0.013 * k as f32)).sin() * 0.3;
        let data = AudioData { rate: 48_000, frames: 192_000, channels: vec![(0..192_000).map(f).collect()] };
        let path = dir.join(format!("in{k}.wav"));
        nova_io::decode::write_wav(&path, &data).unwrap();
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let asset = Asset { path: path.to_string_lossy().into_owned(), rate: 48_000, channels: 1, frames: 192_000 };
        let id = edit::import_audio(&mut p, t, asset, Ticks::ZERO, "in").unwrap();
        lib.files.insert(edit::find(&p, id).unwrap().1.clip.audio().unwrap().0, Arc::new(data));
        track_mut(&mut p, t).unwrap().name = "Same: name".into();
        tracks.push(t);
    }
    let r = edit::add_return(&mut p).unwrap();
    edit::insert_device(&mut p, r, 0, DeviceKind::Native(Box::new(Native::new(Model::Reverb)))).unwrap();
    let t = track_mut(&mut p, tracks[0]).unwrap();
    t.mixer.sends.insert(r, -6.0);
    t.mixer.delay = TrackDelay::Ms(-3.0);
    Bench { dir, p, lib, tracks }
}

impl Bench {
    fn job(&self, source: Source, settings: Settings) -> Job {
        let range = TickRange { start: Ticks::quarters(2), len: Ticks::quarters(4) };
        Job {
            project: self.p.clone(),
            options: RenderOptions::default(),
            library: self.lib.clone(),
            rate: 48_000,
            source,
            range,
            path: self.dir.join("out").with_extension(settings.format.extension()),
            settings,
        }
    }
}

fn float() -> Settings {
    Settings { depth: Depth::B32, ..Default::default() }
}

/// Largest difference, in dB.
fn far(a: &AudioData, b: &[Vec<f32>]) -> f32 {
    assert_eq!(a.frames, b[0].len());
    let all = a.channels.iter().zip(b).flat_map(|(a, b)| a.iter().zip(b));
    20.0 * all.map(|(a, b)| (a - b).abs()).fold(1e-12, f32::max).log10()
}

#[test]
fn main_is_what_playing_gives() {
    let b = bench("main");
    let done = b.job(Source::Main, float()).run(&|_| true).unwrap();
    assert_eq!(done[0].path, b.dir.join("out.wav"));
    let opts = RenderOptions::default();
    // A little more, for the last block to be whole.
    let mut played = nova_engine::offline::render_with(&b.p, &b.lib, opts, 256, Ticks::quarters(2), 97_000);
    played.truncate(2 * 96_000);
    let sides: Vec<Vec<f32>> = (0..2).map(|c| played.iter().skip(c).step_by(2).copied().collect()).collect();
    let out = decode(&done[0].path).unwrap();
    assert!(out.channels.iter().zip(&sides).all(|(a, b)| a == b), "{} dB", far(&out, &sides));
    assert!((-30.0..-3.0).contains(&done[0].lufs), "{:?}", done[0]);
}

#[test]
fn the_tracks_add_up_to_the_song() {
    let b = bench("tracks");
    let main = decode(&b.job(Source::Main, float()).run(&|_| true).unwrap()[0].path).unwrap();
    let sum = |files: &[PathBuf]| {
        let mut sum = vec![vec![0.0f32; main.frames]; 2];
        for f in files {
            let d = decode(f).unwrap();
            sum.iter_mut().zip(&d.channels).for_each(|(s, d)| s.iter_mut().zip(d).for_each(|(s, d)| *s += d));
        }
        sum
    };
    // Everything in its own file: the last one is Main, which is not added to itself.
    let all = b.job(Source::All, float()).run(&|_| true).unwrap();
    let paths: Vec<PathBuf> = all.iter().map(|w| w.path.clone()).collect();
    assert_eq!(paths.len(), 4);
    assert_eq!(paths[1], b.dir.join("out Same_ name 2.wav"));
    let d = far(&main, &sum(&paths[..3]));
    assert!(d < -110.0, "{d}");
    // Each through its return and Main.
    let how = Settings { effects: true, ..float() };
    let two = b.job(Source::Tracks(b.tracks.clone()), how).run(&|_| true).unwrap();
    let paths: Vec<PathBuf> = two.iter().map(|w| w.path.clone()).collect();
    assert_eq!(paths.len(), 2);
    let d = far(&main, &sum(&paths));
    assert!(d < -110.0, "{d}");
}

#[test]
fn a_loop_goes_on_where_it_started() {
    let mut b = bench("loop");
    let range = |a, b| TickRange::new(Ticks::quarters(a), Ticks::quarters(b));
    // One clip in the middle of silence: only its reverberation reaches the end.
    edit::clear(&mut b.p, b.tracks[0], range(4, 12));
    edit::clear(&mut b.p, b.tracks[0], range(0, 1));
    track_mut(&mut b.p, b.tracks[0]).unwrap().routing.output = Output::SendsOnly;
    track_mut(&mut b.p, b.tracks[1]).unwrap().active = false;
    let start = |as_loop| {
        let mut job = b.job(Source::Main, Settings { as_loop, ..float() });
        job.range = range(0, 5);
        let d = decode(&job.run(&|_| true).unwrap()[0].path).unwrap();
        assert_eq!(d.frames, 120_000);
        d.channels[0][..2_000].iter().fold(0.0f32, |m, v| m.max(v.abs()))
    };
    assert_eq!(start(false), 0.0);
    let tail = start(true);
    assert!(tail > 1e-4, "{tail}");
}

#[test]
fn options_and_cancelling() {
    let b = bench("options");
    let how = Settings {
        mono: true,
        normalize: true,
        rate: Some(44_100),
        format: Format::Flac,
        depth: Depth::B16,
        ..Default::default()
    };
    let done = b.job(Source::One(b.tracks[1]), how).run(&|_| true).unwrap();
    let d = decode(&done[0].path).unwrap();
    assert_eq!((d.rate, d.channels.len(), d.frames), (44_100, 1, 88_200));
    let top = d.channels[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!((top - 1.0).abs() < 1e-3, "{top}");
    // Rendered at a higher rate, the files are read again.
    let how = Settings { rate: Some(96_000), ..float() };
    let done = b.job(Source::One(b.tracks[1]), how).run(&|_| true).unwrap();
    assert_eq!(decode(&done[0].path).unwrap().frames, 192_000);
    // Stopped, it leaves what was there.
    let before = std::fs::read(&done[0].path).unwrap();
    for at in [0.3, 0.85] {
        assert_eq!(b.job(Source::Main, float()).run(&|x| x < at), Err("cancelled".to_owned()));
        assert_eq!(std::fs::read(&done[0].path).unwrap(), before);
    }
    let names = std::fs::read_dir(&b.dir).unwrap().map(|f| f.unwrap().file_name());
    assert_eq!(names.filter(|n| n.to_string_lossy().ends_with("part")).count(), 0);
}
