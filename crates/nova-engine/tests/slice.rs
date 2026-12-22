//! A clip cut into the pads of a Drum Rack sounds as it did.

use nova_core::arrangement::{Asset, AssetId, PlacementId, TrackKind};
use nova_core::edit;
use nova_core::project::Project;
use nova_core::slice::{self, By};
use nova_core::time::Ticks;
use nova_core::warp::WarpMode;
use nova_engine::audio_data::AudioData;
use nova_engine::offline::{render_clips, render_with};
use nova_engine::plan::Library;

const RATE: u32 = 48_000;
const FRAMES: usize = 96_000;

fn rig() -> (Project, Library, PlacementId, AssetId) {
    let mut p = Project { tempo: nova_core::time::TempoMap::constant(125.0), ..Default::default() };
    let t = edit::add_track(&mut p, TrackKind::Audio, None);
    let file = Asset { path: "tone.wav".into(), rate: RATE, channels: 2, frames: FRAMES as i64 };
    let c = edit::import_audio(&mut p, t, file, Ticks::quarters(1), "Tone").unwrap();
    let asset = *p.assets.keys().next().unwrap();
    let side = |k: usize| (0..FRAMES).map(|i| ((i * i / 700 + i * k) as f32 * 0.01).sin() * 0.4).collect();
    let mut lib = Library { rate: RATE, ..Default::default() };
    lib.files.insert(asset, AudioData { rate: RATE, frames: FRAMES, channels: vec![side(3), side(5)] }.into());
    (p, lib, c, asset)
}

fn play(p: &Project, lib: &Library, solo: usize) -> Vec<f32> {
    let mut p = p.clone();
    let id = p.tracks[1 - solo].id;
    edit::track_mut(&mut p, id).unwrap().active = false;
    render_with(&p, lib, Default::default(), 480, Ticks::ZERO, 130_000)
}

/// Loudest difference, in dB, but for the 2 ms before each cut, where a slice fades out, and
/// the fades at the ends of the clip.
fn gap(p: &Project, cuts: &[Ticks], a: &[f32], b: &[f32]) -> f32 {
    let at = |t: Ticks| p.tempo.sample_at(Ticks::quarters(1) + t, RATE) as usize;
    let ends: Vec<usize> = cuts.iter().copied().skip(1).map(at).collect();
    let (first, last) = (at(Ticks::ZERO) + 200, at(slice::once(&p.tracks[0].clips[0])) - 200);
    let far = |i: &usize| *i > first && *i < last && !ends.iter().any(|e| (e.saturating_sub(100)..=e + 1).contains(i));
    let worst = (0..a.len() / 2).filter(far).flat_map(|i| [a[2 * i] - b[2 * i], a[2 * i + 1] - b[2 * i + 1]]);
    20.0 * worst.fold(1e-9f32, |m, x| m.max(x.abs())).log10()
}

#[test]
fn slices_play_the_file_again() {
    let (mut p, lib, id, asset) = rig();
    let c = edit::find(&p, id).unwrap().1.clone();
    let cuts = slice::cuts(&p, &c, By::Division(Ticks::beat(8)), &[]);
    assert_eq!(cuts.len(), 9);
    let slices = slice::raw(&p, &c, &cuts);
    slice::build(&mut p, id, asset, &slices, |k| format!("Slice {k}")).unwrap();
    assert!(edit::tree_is_valid(&p) && edit::lanes_are_valid(&p));
    let (a, b) = (play(&p, &lib, 0), play(&p, &lib, 1));
    assert!(a.iter().any(|x| x.abs() > 0.1));
    let gap = gap(&p, &cuts, &a, &b);
    println!("{gap} dB");
    assert!(gap < -100.0, "{gap} dB");
}

#[test]
fn warped_timing_is_kept_or_not() {
    let (mut p, mut lib, id, asset) = rig();
    let map = edit::song_map(&p, id).unwrap();
    edit::set_warp(&mut p, id, Some(map.with_marker(48_000).unwrap()), WarpMode::Beats);
    let last = Ticks(map.time_at(48_000.0).0);
    let moved = edit::find(&p, id).unwrap().1.clip.warp.clone().unwrap().map.moved(&[48_000], Ticks::beat(4));
    edit::set_map(&mut p, id, moved);
    let c = edit::find(&p, id).unwrap().1.clone();
    let cuts = slice::cuts(&p, &c, By::Transients, &[0, 24_000, 48_000]);
    assert_eq!(cuts.len(), 3);
    // As recorded: the second half starts after a second, warped or not.
    let raw = slice::raw(&p, &c, &cuts);
    assert_eq!((raw[2].from, raw[2].to), (48_000, 96_000));
    assert!((raw[2].at - last).0.abs() < 20, "{:?} {last:?}", raw[2].at);
    assert_eq!(cuts[2], last + Ticks::beat(4));
    // As heard: what was rendered, cut.
    let len = slice::once(&c);
    let frames = (p.tempo.sample_at(c.start + len, RATE) - p.tempo.sample_at(c.start, RATE)) as usize;
    let sides = render_clips(&p, p.tracks[0].id, &lib, Default::default(), c.start, frames);
    let file = Asset { path: "heard.wav".into(), rate: RATE, channels: 2, frames: frames as i64 };
    let new = edit::add_asset(&mut p, file);
    assert_ne!(new, asset);
    lib.files.insert(new, AudioData { rate: RATE, frames, channels: sides.into() }.into());
    let slices = slice::heard(&p, &c, &cuts, RATE);
    slice::build(&mut p, id, new, &slices, |k| format!("Slice {k}")).unwrap();
    let (a, b) = (play(&p, &lib, 0), play(&p, &lib, 1));
    let gap = gap(&p, &cuts, &a, &b);
    println!("{gap} dB");
    assert!(gap < -80.0, "{gap} dB");
}
