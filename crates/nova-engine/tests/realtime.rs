//! Rendering allocates nothing, whatever the devices, and what each of them costs.

use std::time::Instant;

use assert_no_alloc::assert_no_alloc;
use nova_core::arrangement::{Asset, DeviceId, DeviceKind, Probe, TrackId, TrackKind};
use nova_core::automation::{Envelope, ParamId, Point};
use nova_core::edit::{self, Home};
use nova_core::native::{Model, Native, Role, Sample, sampler};
use nova_core::notes::Note;
use nova_core::project::{Project, TickRange};
use nova_core::rack::{Chain, Rack, RackKind};
use nova_core::time::{TempoPoint, Ticks};
use nova_engine::audio_data::AudioData;
use nova_engine::plan::{Library, PlanUpdate, RenderPlan};
use nova_engine::render::Renderer;

// The guard only exists in debug builds.
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOC: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

const RATE: u32 = 48_000;
const FRAMES: usize = 96_000;

/// A track of chords, in a rack, with a device after or before its instrument.
fn song(model: Option<Model>, automated: bool) -> (Project, TrackId) {
    let mut p = Project::default();
    let file = Asset { path: "tone.wav".into(), rate: RATE, channels: 2, frames: FRAMES as i64 };
    let file = edit::add_asset(&mut p, file);
    let t = edit::add_track(&mut p, TrackKind::Midi, None);
    let q = Ticks::quarters;
    p.tempo.points = (0..8).map(|i| TempoPoint { at: q(i * 2), bpm: 110.0 + 10.0 * (i % 3) as f64 }).collect();
    let c = edit::add_midi_clip(&mut p, t, TickRange { start: q(0), len: q(16) }).unwrap();
    let notes = (0..64).map(|i| Note::new(48 + (i * 5 % 24) as u8, Ticks(q(1).0 / 4 * i), q(1), 100));
    edit::edit_midi(&mut p, c, |m| m.put(notes.collect::<Vec<_>>()));
    let rack = DeviceKind::Rack(Box::new(Rack::new(RackKind::Instrument)));
    let r = edit::insert_device(&mut p, t, 0, rack).unwrap();
    let id = DeviceId(p.alloc_id());
    edit::device_mut(&mut p, r).unwrap().rack_mut().unwrap().chains.push(Chain::new(id, "A".into(), 0));
    edit::insert_device(&mut p, Home::Chain(id), 0, DeviceKind::Probe(Probe::Keys)).unwrap();
    if let Some(m) = model {
        let mut n = Native::new(m);
        if m == Model::Sampler {
            n.sample = Some(Sample::new(file, FRAMES as i64));
            n.set(sampler::LOOP, 1.0);
            n.set(sampler::FILTER, 1.0);
        }
        let d = DeviceKind::Native(Box::new(n));
        let at = if m.role() == Role::Audio { 9 } else { 0 };
        if m.role() == Role::Instrument {
            edit::chain_mut(&mut p, id).unwrap().devices.clear();
        }
        let d = edit::insert_device(&mut p, Home::Chain(id), at, d).unwrap();
        let track = edit::track_mut(&mut p, t).unwrap();
        for k in (0..m.specs().len()).filter(|k| automated && !m.specs()[*k].fixed) {
            let point =
                |i: i64| Point { at: Ticks(q(1).0 / 3 * i + k as i64), value: (i % 3) as f64 / 2.0, curve: 0.0 };
            let e = Envelope { points: (0..24).map(point).collect::<Vec<_>>().into(), stepped: false };
            track.automation.insert(ParamId::Device(d, k as u32), e);
        }
    }
    (p, t)
}

/// Two seconds of a tone in stereo, for the sampler.
fn compile(p: &Project) -> RenderPlan {
    let side = |hz: f64| {
        (0..FRAMES).map(|i| (i as f64 * hz / f64::from(RATE) * std::f64::consts::TAU).sin() as f32 * 0.5).collect()
    };
    let data = AudioData { rate: RATE, frames: FRAMES, channels: vec![side(200.0), side(300.0)] };
    let mut lib = Library { rate: RATE, ..Default::default() };
    let data = std::sync::Arc::new(data);
    lib.files.extend(p.assets.keys().map(|id| (*id, data.clone())));
    RenderPlan::compile_with(p, RATE, &lib, Default::default())
}

/// Seconds that eight seconds of sound take.
fn play(p: &Project) -> f64 {
    let mut r = Renderer::new(PlanUpdate::fresh(compile(p)));
    r.play(Ticks::ZERO);
    let mut out = vec![0.0f32; 2 * 480];
    let start = Instant::now();
    for _ in 0..800 {
        assert_no_alloc(|| r.process(&mut out, 2));
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1e3));
    }
    start.elapsed().as_secs_f64()
}

#[test]
fn no_device_allocates_nor_blows_up() {
    let alone = play(&song(None, false).0);
    for m in Model::ALL {
        let still = play(&song(Some(m), false).0) - alone;
        play(&song(Some(m), true).0);
        println!("{}: {:.2} % of the time", m.name(), still / 8.0 * 100.0);
    }
}
