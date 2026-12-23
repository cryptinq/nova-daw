//! Offline rendering: the same renderer, driven by a loop instead of a device.

use nova_core::arrangement::TrackId;
use nova_core::mixer::Tap;
use nova_core::project::Project;
use nova_core::time::Ticks;

use crate::graph::{CHUNK, Segment};
use crate::plan::{Library, PlanUpdate, RenderOptions, RenderPlan, render_events};
use crate::render::Renderer;

/// Renders `frames` stereo frames of `project` from `from`, in blocks of `block` frames.
/// Returns interleaved samples.
pub fn render(project: &Project, rate: u32, block: usize, from: Ticks, frames: usize) -> Vec<f32> {
    render_with(project, &Library { rate, ..Default::default() }, RenderOptions::default(), block, from, frames)
}

/// Renders with decoded files, at the library's rate.
pub fn render_with(
    project: &Project,
    library: &Library,
    opts: RenderOptions,
    block: usize,
    from: Ticks,
    frames: usize,
) -> Vec<f32> {
    let plan = RenderPlan::compile_with(project, library.rate, library, opts);
    let late = plan.graph.latency;
    let mut r = Renderer::new(PlanUpdate::fresh(plan));
    r.play(from);
    // The first samples only fill the delays.
    let mut out = vec![0.0f32; (late + frames) * 2];
    for chunk in out.chunks_mut(block.max(1) * 2) {
        r.process(chunk, 2);
    }
    out.drain(..late * 2);
    out
}

/// Where in the song to listen, and for how long.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub from: Ticks,
    pub frames: usize,
    /// Played before, and not given: what still sounds of it is heard.
    pub skip: usize,
}

/// Takes a piece of what is heard: at which place, left, right. `false` stops.
pub type Heard<'a> = dyn FnMut(usize, &[f32], &[f32]) -> bool + 'a;

/// Renders the song once and gives what is heard at each of `places`, one piece after the
/// other: which place, left, right. Each starts where the song does, whatever its latency.
/// Stops when `each` says so; returns whether all was rendered.
pub fn listen(
    project: &Project,
    library: &Library,
    opts: RenderOptions,
    span: Span,
    places: &[(TrackId, Tap)],
    each: &mut Heard<'_>,
) -> bool {
    let plan = RenderPlan::compile_with(project, library.rate, library, opts);
    let at: Vec<Option<(usize, Tap, i64)>> = places
        .iter()
        .map(|(track, tap)| {
            let node = plan.graph.node(*track)?;
            let k = match tap {
                Tap::PreFx => 0,
                Tap::PostFx => 1,
                _ => 2,
            };
            Some((node, *tap, plan.graph.nodes[node].late[k] + span.skip as i64))
        })
        .collect();
    // A loop shorter than a block would leave only its last turn in the buffers.
    let turn = plan.loop_samples.map_or(CHUNK as i64, |(a, b)| (b - a).max(1));
    let block = CHUNK.min(turn as usize);
    let frames = span.frames as i64;
    let end = at.iter().flatten().map(|a| a.2).fold(0, i64::max) + frames;
    let silence = [0.0f32; CHUNK];
    for (i, a) in at.iter().enumerate() {
        // Nothing there, or a sound that comes before the song does.
        let mut early = a.map_or(frames, |(_, _, late)| (-late).clamp(0, frames));
        while early > 0 {
            let n = early.min(CHUNK as i64) as usize;
            if !each(i, &silence[..n], &silence[..n]) {
                return false;
            }
            early -= n as i64;
        }
    }
    let mut r = Renderer::new(PlanUpdate::fresh(plan));
    r.set_pool(crate::pool::background());
    r.play(span.from);
    let mut out = vec![0.0f32; block * 2];
    let mut pos = 0i64;
    while pos < end {
        r.process(&mut out, 2);
        let next = pos + block as i64;
        for (i, a) in at.iter().enumerate() {
            let Some((node, tap, late)) = *a else { continue };
            let (from, to) = (pos.max(late), next.min(late + frames));
            if from < to {
                let part = (from - pos) as usize..(to - pos) as usize;
                let mut go = true;
                r.heard(node, tap, |l, r| go = each(i, &l[part.clone()], &r[part]));
                if !go {
                    return false;
                }
            }
        }
        pos = next;
    }
    true
}

/// Renders the clips of one track alone, before its devices and mixer: left and right.
pub fn render_clips(
    project: &Project,
    track: TrackId,
    library: &Library,
    opts: RenderOptions,
    from: Ticks,
    frames: usize,
) -> [Vec<f32>; 2] {
    let plan = RenderPlan::compile_with(project, library.rate, library, opts);
    let mut out = [vec![0.0f32; frames], vec![0.0f32; frames]];
    if let Some(i) = plan.graph.node(track) {
        let all = Segment { offset: 0, n: frames, song: project.tempo.sample_at(from, library.rate) };
        let node = &plan.graph.nodes[i];
        let mut stretchers = node.stretchers();
        let to = out.each_mut().map(|c| &mut c[..]);
        render_events(&node.events, node.gain.as_ref(), &[all], to, &mut vec![false; frames], &mut stretchers);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{LiveEvent, SentEvent, Source};
    use nova_core::midi::Message;
    use nova_core::project::TickRange;
    use nova_core::time::{TempoMap, TempoPoint};
    use nova_core::warp::WarpMode;
    use std::sync::Arc;

    fn click_project() -> Project {
        let mut p = Project::default();
        p.metronome.on = true;
        p
    }

    fn onsets(buf: &[f32]) -> Vec<usize> {
        // An onset is a non-zero frame preceded by at least 100 silent frames.
        let mut v = Vec::new();
        let mut silent = 1_000;
        for (i, f) in buf.chunks(2).enumerate() {
            if f[0] != 0.0 {
                if silent >= 100 {
                    v.push(i);
                }
                silent = 0;
            } else {
                silent += 1;
            }
        }
        v
    }

    #[test]
    fn bar_5_click_is_at_sample_384000() {
        let out = render(&click_project(), 48_000, 512, Ticks::ZERO, 400_000);
        let o = onsets(&out);
        assert!(o.contains(&384_000), "{:?}", &o[..o.len().min(20)]);
        assert_eq!(o[0], 0);
        assert_eq!(o[1], 24_000);
    }

    #[test]
    fn the_clock_follows_the_song() {
        use crate::live::Pulse::{self, *};
        let mut p = Project::default();
        (p.tempo.bpm, p.loop_on) = (125.0, true);
        p.loop_brace = nova_core::project::TickRange { start: Ticks::ZERO, len: Ticks::quarters(4) };
        let mut r = Renderer::new(PlanUpdate::fresh(RenderPlan::compile(&p, 48_000)));
        let mut heard: Vec<(usize, Pulse)> = Vec::new();
        let mut run = |r: &mut Renderer, blocks: usize| {
            heard.clear();
            for b in 0..blocks {
                r.process(&mut [0.0; 2 * 333], 2);
                heard.extend(r.pulses().iter().map(|(f, p)| (b * 333 + f, *p)));
            }
            heard.clone()
        };
        assert_eq!(run(&mut r, 3), []);
        // From the last quarter but a bit: on the next sixteenth, then again with the loop.
        r.play(Ticks::quarters(3) + Ticks(1_000));
        let got = run(&mut r, 90);
        // 960 samples from one clock to the next.
        let first = 960 - 1_000 * 23_040 / nova_core::time::PPQ as usize;
        let near = |a: usize, b: usize| a.abs_diff(b) <= 1;
        assert_eq!(got[0], (0, Place(13)));
        assert!(near(got[1].0, first) && got[1].1 == Clock, "{:?}", got[1]);
        let go = got.iter().position(|x| x.1 == Go).unwrap();
        assert!(near(got[go].0, first + 5 * 960) && got[go + 1] == (got[go].0, Clock));
        let wrap = got.iter().position(|x| x.1 == Place(0)).unwrap();
        assert_eq!(got[wrap + 1..wrap + 4].iter().map(|x| x.1).collect::<Vec<_>>(), [Go, Bar, Clock]);
        assert!(near(got[wrap].0, first + 23 * 960) && got[wrap + 3].0 == got[wrap].0);
        let clocks: Vec<usize> = got.iter().filter(|x| x.1 == Clock).map(|x| x.0).collect();
        assert!(clocks.windows(2).all(|w| near(w[1] - w[0], 960)), "{clocks:?}");
        r.stop();
        assert_eq!(run(&mut r, 3), [(0, Stop)]);
    }

    #[test]
    fn ramp_click_lands_at_sample_532337() {
        let mut p = click_project();
        p.tempo = TempoMap {
            led: Vec::new(),
            external: None,
            bpm: 120.0,
            suspended: false,
            points: vec![TempoPoint { at: Ticks::ZERO, bpm: 120.0 }, TempoPoint { at: Ticks::quarters(16), bpm: 60.0 }],
        };
        let out = render(&p, 48_000, 256, Ticks::ZERO, 540_000);
        let o = onsets(&out);
        let bar5 = *o.iter().find(|&&s| s > 520_000).expect("bar 5 click");
        assert!((bar5 as i64 - 532_337).abs() <= 1, "{bar5}");
        assert_eq!(o.len(), 17);
    }

    #[test]
    fn renders_are_bit_identical() {
        let a = render(&click_project(), 48_000, 512, Ticks::ZERO, 200_000);
        let b = render(&click_project(), 48_000, 512, Ticks::ZERO, 200_000);
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    }

    #[test]
    fn block_size_does_not_change_the_result() {
        let mut p = click_project();
        p.loop_on = true;
        p.loop_brace = TickRange { start: Ticks::quarters(2), len: Ticks::quarters(5) };
        p.tempo.points =
            vec![TempoPoint { at: Ticks::ZERO, bpm: 97.0 }, TempoPoint { at: Ticks::quarters(8), bpm: 133.0 }];
        let reference = render(&p, 48_000, 64, Ticks::ZERO, 300_000);
        for block in [128, 512, 2048] {
            let other = render(&p, 48_000, block, Ticks::ZERO, 300_000);
            let worst = reference.iter().zip(&other).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(worst <= 1e-6, "block {block}: {worst}");
        }
    }

    #[test]
    fn loop_jumps_back_to_its_start() {
        let mut p = click_project();
        p.loop_on = true;
        p.loop_brace = TickRange { start: Ticks::quarters(4), len: Ticks::quarters(4) };
        // 4 bars of loop at 120 BPM = 2 s per pass; play from bar 2 for 5 s.
        let out = render(&p, 48_000, 300, Ticks::quarters(4), 240_000);
        let o = onsets(&out);
        // Beats every 24000 samples, the loop restarts every 96000 samples.
        assert_eq!(&o[..6], &[0, 24_000, 48_000, 72_000, 96_000, 120_000]);
    }

    fn noise(frames: usize) -> crate::audio_data::AudioData {
        let mut x = 0x1234_5678u32;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32) * 1.6 - 0.8
        };
        let l: Vec<f32> = (0..frames).map(|_| next()).collect();
        let r: Vec<f32> = (0..frames).map(|_| next()).collect();
        crate::audio_data::AudioData { rate: 48_000, frames, channels: vec![l, r] }
    }

    fn clip_project(frames: usize) -> (Project, Library, nova_core::arrangement::TrackId) {
        use nova_core::arrangement::{Asset, TrackKind};
        use nova_core::edit;
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let asset = Asset { path: "noise.wav".into(), rate: 48_000, channels: 2, frames: frames as i64 };
        edit::import_audio(&mut p, t, asset, Ticks::quarters(1), "noise");
        let id = *p.assets.keys().next().unwrap();
        let mut lib = Library { rate: 48_000, ..Default::default() };
        lib.files.insert(id, Arc::new(noise(frames)));
        (p, lib, t)
    }

    const NO_FADES: RenderOptions = RenderOptions {
        edge_fades: false,
        solo_in_place: false,
        compensation: true,
        chase_notes: true,
        auto_reset: true,
    };

    /// A two-bar click loop at 120 BPM (one-sample pulses on each beat) and a tone file.
    fn warped(frames: Vec<f32>, bpm: f64) -> (Project, Library) {
        warped_as(frames, bpm, WarpMode::RePitch)
    }

    fn warped_as(frames: Vec<f32>, bpm: f64, mode: WarpMode) -> (Project, Library) {
        use nova_core::arrangement::{Asset, TrackKind};
        use nova_core::edit;
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let n = frames.len();
        let asset = Asset { path: "loop.wav".into(), rate: 48_000, channels: 1, frames: n as i64 };
        let id = edit::import_audio(&mut p, t, asset, Ticks::ZERO, "loop").unwrap();
        // Warped at the song's 120 BPM: the file's own tempo.
        let map = edit::song_map(&p, id);
        edit::set_warp(&mut p, id, map, mode);
        p.tempo.bpm = bpm;
        let aid = *p.assets.keys().next().unwrap();
        let mut lib = Library { rate: 48_000, ..Default::default() };
        let sounds = nova_dsp::analysis::Analysis::build(std::slice::from_ref(&frames), 48_000);
        lib.analysis.insert(aid, Arc::new(sounds));
        lib.files
            .insert(aid, Arc::new(crate::audio_data::AudioData { rate: 48_000, frames: n, channels: vec![frames] }));
        (p, lib)
    }

    fn left(out: &[f32]) -> Vec<f32> {
        out.iter().step_by(2).copied().collect()
    }

    /// Frequency of a tone, from its first and last rising zero crossings.
    fn frequency(x: &[f32], rate: f64) -> f64 {
        let ups: Vec<f64> = x
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
            .map(|(i, w)| i as f64 + (-w[0] / (w[1] - w[0])) as f64)
            .collect();
        (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * rate
    }

    #[test]
    fn re_pitch_at_the_files_tempo_changes_nothing() {
        let src = noise(96_000).channels[0].clone();
        let (p, lib) = warped(src.clone(), 120.0);
        let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 96_000));
        let worst = out.iter().zip(&src).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        // The path is computed from ticks: far below what 16 bits can hold.
        let db = 20.0 * worst.max(1e-12).log10();
        assert!(db < -90.0, "{db}");
    }

    #[test]
    fn re_pitch_from_120_to_90_drops_498_cents() {
        let tone: Vec<f32> =
            (0..192_000).map(|i| (std::f32::consts::TAU * 440.0 / 48_000.0 * i as f32).sin()).collect();
        let (p, lib) = warped(tone, 90.0);
        let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 256_000));
        let cents = 1200.0 * (frequency(&out[1_000..250_000], 48_000.0) / 440.0).log2();
        assert!((cents + 498.045).abs() < 0.1, "{cents}");
    }

    #[test]
    fn re_pitch_follows_a_tempo_ramp() {
        // A smooth pulse on every beat of a 120 BPM file.
        let mut src = vec![0.0f32; 192_000];
        for beat in 0..8usize {
            for k in 0..200 {
                let x = (k as f32 - 100.0) / 30.0;
                if let Some(v) = (beat * 24_000 + k).checked_sub(100).and_then(|i| src.get_mut(i)) {
                    *v += (-x * x).exp() * 0.8;
                }
            }
        }
        let (mut p, lib) = warped(src, 120.0);
        p.tempo.points =
            vec![TempoPoint { at: Ticks::ZERO, bpm: 120.0 }, TempoPoint { at: Ticks::quarters(8), bpm: 60.0 }];
        let len = p.tempo.sample_at(Ticks::quarters(8), 48_000) as usize;
        let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, len));
        for beat in 1..8i64 {
            let want = p.tempo.sample_at(Ticks::quarters(beat), 48_000);
            let near = (want - 2_000).max(0) as usize..((want + 2_000) as usize).min(out.len());
            let at = near.max_by(|&a, &b| out[a].total_cmp(&out[b])).unwrap() as i64;
            // Within a millisecond.
            assert!((at - want).abs() <= 48, "beat {beat}: {at} instead of {want}");
        }
    }

    #[test]
    fn splitting_a_warped_clip_changes_nothing() {
        let (p, lib) = warped(noise(96_000).channels[0].clone(), 97.0);
        let mut cut = p.clone();
        let t = cut.tracks[0].id;
        for i in 1..20 {
            nova_core::edit::split(&mut cut, &[t], Ticks(i * 190_123));
        }
        let a = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 110_000);
        let b = render_with(&cut, &lib, NO_FADES, 512, Ticks::ZERO, 110_000);
        let worst = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        let db = 20.0 * worst.max(1e-12).log10();
        assert!(db < -90.0, "{db}");
    }

    /// Short decaying noises, one on every half beat of a 120 BPM file.
    fn hits(count: usize) -> Vec<f32> {
        let grain = noise(12_000).channels[0].clone();
        let hit = |i: usize| grain[i] * 0.8 * (-(i as f32) / 1_500.0).exp();
        (0..count * 12_000).map(|i| hit(i % 12_000)).collect()
    }

    /// First frame of the sound nearest to `want`.
    fn start_near(out: &[f32], want: i64) -> i64 {
        let found = nova_dsp::analysis::transients(&[out.to_vec()], 48_000);
        found.into_iter().min_by_key(|f| (f - want).abs()).unwrap()
    }

    #[test]
    fn beats_puts_every_transient_in_its_place() {
        use nova_core::warp::{Preserve, TransientLoop};
        for fill in [TransientLoop::Off, TransientLoop::Forward, TransientLoop::BackAndForth] {
            let (mut p, lib) = warped_as(hits(16), 90.0, WarpMode::Beats);
            edit_warp(&mut p, |w| w.params.transient_loop = fill);
            let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 256_000));
            for i in 1..16 {
                let at = start_near(&out, i * 16_000);
                assert!((at - i * 16_000).abs() <= 48, "{fill:?}, sound {i}: {at}");
            }
            // Cut on a grid as fine as the sounds.
            edit_warp(&mut p, |w| w.params.preserve = Preserve::Division(8));
            let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 256_000));
            for i in 1..16 {
                let at = start_near(&out, i * 16_000);
                assert!((at - i * 16_000).abs() <= 48, "{fill:?}, sound {i} on the grid: {at}");
            }
        }
    }

    #[test]
    fn a_groove_moves_sounds_and_committing_it_changes_nothing() {
        use nova_core::groove::{self, Groove};
        for mode in [WarpMode::Beats, WarpMode::RePitch, WarpMode::Complex] {
            // Eighths at 120, every other one late by a tenth of a quarter note.
            let (mut p, lib) = warped_as(hits(16), 120.0, mode);
            let id = groove::add(&mut p, &Groove { velocity: 50, ..Groove::swing("s", 1, 60.0) });
            let c = p.tracks[0].clips[0].id;
            nova_core::edit::update_clips(&mut p, &[c], |c, _| c.groove = Some(id));
            let out = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 192_000);
            for i in 1..15 {
                let due = i * 12_000 + if i % 2 == 1 { 2_400 } else { 0 };
                let at = start_near(&left(&out), due);
                let most = if mode == WarpMode::Complex { 480 } else { 96 };
                assert!((at - due).abs() <= most, "{mode:?}, sound {i}: {at} for {due}");
            }
            let sounds = lib.analysis.values().next().unwrap().transients.clone();
            groove::commit(&mut p, c, &sounds);
            assert!(p.tracks[0].clips[0].clip.groove.is_none());
            assert_eq!(render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 192_000), out, "{mode:?}");
        }
    }

    fn edit_warp(p: &mut Project, f: impl Fn(&mut nova_core::warp::Warp)) {
        let ids: Vec<_> = p.tracks[0].clips.iter().map(|c| c.id).collect();
        nova_core::edit::update_clips(p, &ids, |c, _| f(c.warp.as_mut().unwrap()));
    }

    fn transpose(p: &mut Project, semitones: i8) {
        let id = p.tracks[0].clips[0].id;
        nova_core::edit::set_pitch(p, id, nova_core::arrangement::Pitch { semitones, cents: 0 });
    }

    fn tone(frames: usize) -> Vec<f32> {
        (0..frames).map(|i| (std::f64::consts::TAU * 440.0 / 48_000.0 * i as f64).sin() as f32 * 0.5).collect()
    }

    #[test]
    fn transients_stay_in_place_on_a_tempo_ramp() {
        for mode in WarpMode::ALL {
            let (mut p, lib) = warped_as(hits(16), 120.0, mode);
            p.tempo.points =
                vec![TempoPoint { at: Ticks::ZERO, bpm: 120.0 }, TempoPoint { at: Ticks::quarters(8), bpm: 80.0 }];
            let len = p.tempo.sample_at(Ticks::quarters(8), 48_000) as usize;
            let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, len));
            // Grains and spectra smear what starts.
            let most = match mode {
                WarpMode::Beats | WarpMode::RePitch => 48,
                _ => 48 * 25,
            };
            for i in 1..16 {
                let want = p.tempo.sample_at(Ticks(i * nova_core::time::PPQ / 2), 48_000);
                let at = start_near(&out, want);
                assert!((at - want).abs() <= most, "{mode:?}, sound {i}: {at} for {want}");
            }
        }
    }

    #[test]
    fn stretched_modes_keep_the_pitch_and_transpose_it() {
        for (mode, exact, moved) in
            [(WarpMode::Complex, 1.0, 10.0), (WarpMode::ComplexPro, 1.0, 10.0), (WarpMode::Tones, 5.0, 10.0)]
        {
            let (mut p, lib) = warped_as(tone(192_000), 90.0, mode);
            for (st, most) in [(0, exact), (3, moved), (-5, moved)] {
                transpose(&mut p, st);
                let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 256_000));
                let cents =
                    1200.0 * (frequency(&out[10_000..240_000], 48_000.0) / 440.0).log2() - f64::from(st) * 100.0;
                assert!(cents.abs() < most, "{mode:?} at {st} semitones: {cents} cents off");
                let level = (out[10_000..240_000].iter().map(|v| v * v).sum::<f32>() / 230_000.0).sqrt() / 0.3535;
                assert!((0.8..1.2).contains(&level), "{mode:?} at {st} semitones: level {level}");
            }
        }
    }

    #[test]
    fn every_mode_gives_the_file_back_at_its_own_tempo() {
        let src = noise(96_000).channels[0].clone();
        for mode in WarpMode::ALL {
            let (p, lib) = warped_as(src.clone(), 120.0, mode);
            let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 96_000));
            assert!(out == src, "{mode:?}");
        }
    }

    #[test]
    fn the_size_of_the_blocks_changes_nothing() {
        for mode in WarpMode::ALL {
            let (mut p, lib) = warped_as(hits(8), 97.0, mode);
            transpose(&mut p, 2);
            let a = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 60_000);
            let b = render_with(&p, &lib, NO_FADES, 77, Ticks::ZERO, 60_000);
            let worst = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(worst < 1e-6, "{mode:?}: {worst}");
        }
    }

    #[test]
    fn a_split_is_not_heard_in_any_mode() {
        for mode in WarpMode::ALL {
            let (p, lib) = warped_as(hits(8), 97.0, mode);
            let mut cut = p.clone();
            let t = cut.tracks[0].id;
            nova_core::edit::split(&mut cut, &[t], Ticks(1_900_123));
            nova_core::edit::split(&mut cut, &[t], Ticks(2_900_123));
            let a = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 110_000);
            let b = render_with(&cut, &lib, NO_FADES, 512, Ticks::ZERO, 110_000);
            let worst = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            // Those that follow a phase start again with another one.
            if matches!(mode, WarpMode::Beats | WarpMode::Texture | WarpMode::RePitch) {
                assert!(worst < 1e-3, "{mode:?}: {worst}");
            }
        }
    }

    #[test]
    fn a_loop_repeats_in_every_mode() {
        use nova_core::edit;
        for mode in WarpMode::ALL {
            // The loop: the second beat of the file.
            let (mut p, lib) = warped_as(hits(8), 90.0, mode);
            let id = p.tracks[0].clips[0].id;
            edit::set_loop(&mut p, id, true);
            edit::set_brace(&mut p, id, TickRange { start: Ticks::quarters(1), len: Ticks::quarters(1) });
            edit::resize(&mut p, id, edit::Edge::End, Ticks::quarters(12), Ticks(1));
            let out = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 12 * 32_000));
            let most = if matches!(mode, WarpMode::Beats | WarpMode::RePitch) { 48 } else { 48 * 25 };
            for i in 1..24 {
                let at = start_near(&out, i * 16_000);
                assert!((at - i * 16_000).abs() <= most, "{mode:?}, sound {i}: {at}");
            }
        }
    }

    #[test]
    fn jumps_and_scrub_slices_are_sample_accurate() {
        let frames = 96_000;
        let (p, lib, _) = clip_project(frames);
        let src = noise(frames);
        let plan = PlanUpdate::fresh(RenderPlan::compile_with(&p, 48_000, &lib, NO_FADES));
        let run = |r: &mut Renderer, frames: usize| {
            let mut out = vec![0.0f32; frames * 2];
            // An odd block size: boundaries fall inside blocks.
            for c in out.chunks_mut(2 * 333) {
                r.process(c, 2);
            }
            out.iter().step_by(2).copied().collect::<Vec<f32>>()
        };
        // The clip starts at beat 2 (sample 24 000). From beat 2, jump at beat 3 to beat 4.
        let mut r = Renderer::new(PlanUpdate { state: None, ..plan.clone() });
        r.play(Ticks::quarters(1));
        r.jump(Ticks::quarters(2), Ticks::quarters(3));
        let out = run(&mut r, 48_000);
        assert_eq!(out[..24_000], src.channels[0][..24_000]);
        assert_eq!(out[24_000..], src.channels[0][48_000..72_000]);
        // A jump asked too late happens at once.
        r.jump(Ticks::quarters(1), Ticks::quarters(1));
        assert_eq!(run(&mut r, 100), src.channels[0][..100]);
        // The slice repeats, then playback goes on when it is released.
        let mut r = Renderer::new(plan);
        r.play(Ticks::quarters(1));
        r.set_slice(Some((Ticks::quarters(1), Ticks::quarters(2))));
        let out = run(&mut r, 36_000);
        assert_eq!(out[24_000..], src.channels[0][..12_000]);
        r.set_slice(None);
        assert_eq!(run(&mut r, 24_000), src.channels[0][12_000..36_000]);
    }

    #[test]
    fn unwarped_clip_renders_its_source_exactly() {
        let frames = 96_000;
        let (p, lib, _) = clip_project(frames);
        let out = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 24_000 + frames + 1000);
        let src = noise(frames);
        // The clip starts on beat 2: 0.5 s at 120 BPM.
        let mut worst = 0.0f32;
        for i in 0..frames {
            worst = worst.max((out[(24_000 + i) * 2] - src.channels[0][i]).abs());
            worst = worst.max((out[(24_000 + i) * 2 + 1] - src.channels[1][i]).abs());
        }
        assert!(out[..24_000 * 2].iter().all(|&v| v == 0.0));
        assert!(out[(24_000 + frames) * 2..].iter().all(|&v| v == 0.0));
        let db = 20.0 * (worst as f64).max(1e-30).log10();
        assert!(db < -140.0, "error {db} dBFS");
    }

    #[test]
    fn hundred_splits_do_not_change_the_render() {
        let frames = 96_000;
        let (p, lib, t) = clip_project(frames);
        let reference = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 130_000);
        let mut cut = p.clone();
        // 100 pieces: 99 cuts at uneven positions inside the clip (which spans 4 quarters).
        for k in 1..100i64 {
            nova_core::edit::split(
                &mut cut,
                &[t],
                Ticks(Ticks::quarters(1).0 + k * Ticks::quarters(4).0 / 100 + k * 37),
            );
        }
        assert_eq!(cut.track(t).unwrap().clips.len(), 100);
        let out = render_with(&cut, &lib, NO_FADES, 333, Ticks::ZERO, 130_000);
        assert!(reference.iter().zip(&out).all(|(a, b)| a.to_bits() == b.to_bits()));
    }

    #[test]
    fn neighbours_crossfade_without_a_dip() {
        let frames = 96_000;
        let (p, lib, t) = clip_project(frames);
        // The same sound goes on across the cuts: with fades on the edges, nothing is heard.
        let opts = RenderOptions { edge_fades: true, ..NO_FADES };
        let reference = render_with(&p, &lib, opts, 512, Ticks::ZERO, 130_000);
        let mut cut = p.clone();
        for q in [2, 3, 4] {
            nova_core::edit::split(&mut cut, &[t], Ticks::quarters(q));
        }
        for warped in [false, true] {
            let mut cut = cut.clone();
            if warped {
                let ids: Vec<_> = cut.track(t).unwrap().clips.iter().map(|c| c.id).collect();
                for id in &ids {
                    let map = nova_core::edit::song_map(&cut, *id);
                    nova_core::edit::set_warp(&mut cut, *id, map, WarpMode::RePitch);
                }
            }
            let out = render_with(&cut, &lib, opts, 333, Ticks::ZERO, 130_000);
            let worst = reference.iter().zip(&out).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 1e-4, "warped {warped}: {worst}");
        }
        // Longer ones, asked for on both sides of a cut.
        let clips = cut.track(t).unwrap().clips.clone();
        nova_core::edit::set_fade(&mut cut, clips[0].id, false, Ticks::beat(16), 0.0);
        nova_core::edit::set_fade(&mut cut, clips[1].id, true, Ticks::beat(8), 0.0);
        let out = render_with(&cut, &lib, opts, 512, Ticks::ZERO, 130_000);
        let worst = reference.iter().zip(&out).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-6, "{worst}");
    }

    #[test]
    fn fades_shape_the_clip_edges() {
        let frames = 48_000;
        let (mut p, lib, _) = clip_project(frames);
        let id = p.tracks[0].clips[0].id;
        nova_core::edit::set_fade(&mut p, id, true, Ticks::quarters(1), 0.0);
        let out = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 80_000);
        let src = noise(frames);
        // Halfway through the linear fade-in, the gain is one half.
        let i = 12_000;
        let ratio = out[(24_000 + i) * 2] / src.channels[0][i];
        assert!((ratio - 0.5).abs() < 1e-3, "{ratio}");
        assert_eq!(out[(24_000 + 30_000) * 2], src.channels[0][30_000]);
    }

    #[test]
    fn metronome_off_is_silent() {
        let out = render(&Project::default(), 48_000, 512, Ticks::ZERO, 50_000);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    // Mixer, routing and latency compensation.

    use nova_core::arrangement::{Device, DeviceId, DeviceKind, Probe, SideChain, TrackKind};
    use nova_core::edit::{add_return, add_track, group_tracks, track_mut};
    use nova_core::mixer::{Input, MIN_DB, Monitor, Output, Pan, Tap, TrackDelay};

    /// `n` tracks that play the same noise.
    fn twins(n: usize) -> (Project, Library, Vec<TrackId>) {
        let (mut p, lib, t) = clip_project(48_000);
        // The clip starts on the second beat: bring it to the start.
        nova_core::edit::delete_time(&mut p, TickRange { start: Ticks::ZERO, len: Ticks::quarters(1) });
        assert!(db(&out(&p, &lib, 4_800)) > -6.0);
        let mut ids = vec![t];
        while ids.len() < n {
            ids.push(nova_core::edit::duplicate_track(&mut p, t).unwrap());
        }
        (p, lib, ids)
    }

    fn insert(p: &mut Project, t: TrackId, kind: Probe, sidechain: Option<(TrackId, Tap)>) {
        let id = DeviceId(p.alloc_id());
        let sidechain = sidechain.map(|(t, tap)| SideChain::new(t, tap));
        let d = Device { id, on: true, kind: DeviceKind::Probe(kind), sidechain };
        track_mut(p, t).unwrap().chain.push(Arc::new(d));
    }

    fn out(p: &Project, lib: &Library, frames: usize) -> Vec<f32> {
        render_with(p, lib, NO_FADES, 512, Ticks::ZERO, frames)
    }

    fn db(x: &[f32]) -> f32 {
        20.0 * x.iter().fold(0.0f32, |a, v| a.max(v.abs())).max(1e-12).log10()
    }

    #[test]
    fn a_late_track_cancels_its_inverted_twin() {
        let (mut p, lib, t) = twins(2);
        assert!(db(&out(&p, &lib, 48_000)) > -6.0);
        insert(&mut p, t[1], Probe::Invert, None);
        insert(&mut p, t[1], Probe::Delay(480), None);
        assert!(db(&out(&p, &lib, 48_000)) < -120.0);
        // Through a group, then through a return as well, with a delay in the group.
        let g = group_tracks(&mut p, &[t[1]]).unwrap();
        insert(&mut p, g, Probe::Delay(131), None);
        assert!(db(&out(&p, &lib, 48_000)) < -120.0);
        let r = add_return(&mut p).unwrap();
        track_mut(&mut p, t[0]).unwrap().mixer.sends.insert(r, 0.0);
        track_mut(&mut p, t[0]).unwrap().routing.output = Output::SendsOnly;
        assert!(db(&out(&p, &lib, 48_000)) < -120.0);
        // Without compensation they no longer meet.
        let off = RenderOptions { compensation: false, ..NO_FADES };
        assert!(db(&render_with(&p, &lib, off, 512, Ticks::ZERO, 48_000)) > -20.0);
    }

    #[test]
    fn a_side_chain_arrives_aligned() {
        // The key is late, then the listening track is: both ways the difference is silence.
        for late in [0, 1] {
            let (mut p, lib, t) = twins(2);
            track_mut(&mut p, t[1]).unwrap().routing.output = Output::SendsOnly;
            insert(&mut p, t[late], Probe::Delay(480), None);
            insert(&mut p, t[0], Probe::Subtract, Some((t[1], Tap::PostFx)));
            assert!(db(&out(&p, &lib, 48_000)) < -120.0, "late: {late}");
        }
    }

    #[test]
    fn latency_does_not_move_the_clicks_nor_the_loop() {
        let mut p = click_project();
        p.loop_on = true;
        p.loop_brace = TickRange { start: Ticks::quarters(4), len: Ticks::quarters(4) };
        let dry = render(&p, 48_000, 300, Ticks::quarters(4), 240_000);
        let t = add_track(&mut p, TrackKind::Audio, None);
        insert(&mut p, t, Probe::Delay(777), None);
        assert_eq!(render(&p, 48_000, 300, Ticks::quarters(4), 240_000), dry);
    }

    #[test]
    fn position_shown_is_what_is_heard() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Audio, None);
        insert(&mut p, t, Probe::Delay(4_800), None);
        p.loop_on = true;
        p.loop_brace = TickRange { start: Ticks::ZERO, len: Ticks::quarters(1) };
        let mut r = Renderer::new(PlanUpdate::fresh(RenderPlan::compile(&p, 48_000)));
        r.play(Ticks::ZERO);
        let mut buf = vec![0.0f32; 2 * 12_000];
        r.process(&mut buf, 2);
        assert_eq!(p.tempo.sample_at(r.position(), 48_000), 7_200);
        // Sample 26 400 is 2 400 into the second pass: what is heard is the end of the first.
        r.process(&mut buf, 2);
        r.process(&mut buf[..2 * 2_400], 2);
        assert_eq!(p.tempo.sample_at(r.position(), 48_000), 21_600);
    }

    #[test]
    fn clips_alone_ignore_the_mixer_and_do_not_clip() {
        let (mut p, lib, t) = twins(1);
        let dry = left(&out(&p, &lib, 20_000));
        let track = track_mut(&mut p, t[0]).unwrap();
        track.mixer.volume_db = -20.0;
        track.active = false;
        Arc::make_mut(&mut track.clips[0].clip).gain_db = 12.0;
        let alone = render_clips(&p, t[0], &lib, NO_FADES, Ticks::ZERO, 20_000);
        assert!(alone[0].iter().zip(&dry).all(|(a, b)| (a - b * 3.981_072).abs() < 1e-5));
        assert!(db(&alone[0]) > 6.0);
    }

    #[test]
    fn faders_sends_and_activator() {
        let (mut p, lib, t) = twins(1);
        let dry = out(&p, &lib, 20_000);
        let gain = |x: &[f32]| x[10_000] / dry[10_000];
        let r = add_return(&mut p).unwrap();
        let mixer = |p: &mut Project, f: &dyn Fn(&mut nova_core::arrangement::Track)| f(track_mut(p, t[0]).unwrap());
        mixer(&mut p, &|t| t.mixer.volume_db = -6.0);
        assert!((gain(&out(&p, &lib, 20_000)) - 0.501_187).abs() < 1e-5);
        // A send taken after the mixer follows the fader and the activator.
        mixer(&mut p, &|t| {
            t.mixer.sends.insert(r, 0.0);
            t.routing.output = Output::SendsOnly;
        });
        assert!((gain(&out(&p, &lib, 20_000)) - 0.501_187).abs() < 1e-5);
        mixer(&mut p, &|t| t.active = false);
        assert_eq!(gain(&out(&p, &lib, 20_000)), 0.0);
        // Taken before, it depends on neither.
        track_mut(&mut p, r).unwrap().pre_send = true;
        assert_eq!(gain(&out(&p, &lib, 20_000)), 1.0);
        mixer(&mut p, &|t| {
            t.mixer.sends.insert(r, MIN_DB);
        });
        assert_eq!(gain(&out(&p, &lib, 20_000)), 0.0);
    }

    #[test]
    fn solo_silences_the_other_tracks() {
        let (mut p, lib, t) = twins(3);
        let one = {
            let (p, lib, _) = twins(1);
            out(&p, &lib, 20_000)
        };
        let g = group_tracks(&mut p, &[t[1]]).unwrap();
        for id in [t[0], t[1], g] {
            track_mut(&mut p, id).unwrap().mixer.solo = true;
            assert_eq!(out(&p, &lib, 20_000), one);
            track_mut(&mut p, id).unwrap().mixer.solo = false;
        }
        // Solo in Place keeps the return of the soloed track, not what the others send.
        let r = add_return(&mut p).unwrap();
        for id in [t[0], t[2]] {
            track_mut(&mut p, id).unwrap().mixer.sends.insert(r, 0.0);
        }
        track_mut(&mut p, t[0]).unwrap().mixer.solo = true;
        assert_eq!(out(&p, &lib, 20_000), one);
        let in_place = RenderOptions { solo_in_place: true, ..NO_FADES };
        let both = render_with(&p, &lib, in_place, 512, Ticks::ZERO, 20_000);
        // Twice the signal, clipped by the output.
        assert!(both.iter().zip(&one).all(|(a, b)| (a - (2.0 * b).clamp(-1.0, 1.0)).abs() < 1e-6));
    }

    #[test]
    fn mono_output_sums_6_db_down() {
        let (mut p, lib, t) = twins(1);
        let dry = out(&p, &lib, 4_800);
        track_mut(&mut p, t[0]).unwrap().routing.output = Output::External { first: 3, stereo: false };
        let mut r = Renderer::new(PlanUpdate::fresh(RenderPlan::compile_with(&p, 48_000, &lib, NO_FADES)));
        r.play(Ticks::ZERO);
        let mut buf = vec![0.0f32; 4_800 * 4];
        r.process(&mut buf, 4);
        for (a, b) in buf.chunks(4).zip(dry.chunks(2)) {
            assert_eq!([a[0], a[1], a[2]], [0.0; 3]);
            assert!((a[3] - 0.5 * (b[0] + b[1])).abs() < 1e-7);
        }
    }

    #[test]
    fn monitoring_another_track() {
        // An empty track listens to a playing one, whose own output goes nowhere.
        let (mut p, lib, t) = twins(1);
        let dry = out(&p, &lib, 20_000);
        let l = add_track(&mut p, TrackKind::Audio, None);
        let a = track_mut(&mut p, t[0]).unwrap();
        a.routing.output = Output::SendsOnly;
        a.mixer.volume_db = -12.0;
        track_mut(&mut p, l).unwrap().routing.input = Input::Track { track: t[0], tap: Tap::PreFx };
        assert_eq!(db(&out(&p, &lib, 20_000)), -240.0);
        track_mut(&mut p, l).unwrap().routing.monitor = Monitor::In;
        assert_eq!(out(&p, &lib, 20_000), dry);
        track_mut(&mut p, l).unwrap().routing.monitor = Monitor::Auto;
        assert_eq!(db(&out(&p, &lib, 20_000)), -240.0);
        track_mut(&mut p, l).unwrap().mixer.arm = true;
        assert_eq!(out(&p, &lib, 20_000), dry);
    }

    #[test]
    fn track_delays_move_a_track_both_ways() {
        let (p, lib, t) = twins(2);
        let first = |ms: f32| {
            let mut p = p.clone();
            // The other track is the reference: left only, this one right only.
            track_mut(&mut p, t[0]).unwrap().mixer.pan = Pan::Stereo(-1.0);
            let b = track_mut(&mut p, t[1]).unwrap();
            b.mixer.pan = Pan::Stereo(1.0);
            b.mixer.delay = TrackDelay::Ms(ms);
            // From the second beat, to hear what comes early.
            nova_core::edit::insert_time(&mut p, Ticks::ZERO, Ticks::quarters(1));
            let o = out(&p, &lib, 40_000);
            let at = |c: usize| o.chunks(2).position(|f| f[c] != 0.0).unwrap() as i64;
            (at(0), at(1))
        };
        assert_eq!(first(0.0), (24_000, 24_000));
        assert_eq!(first(10.0), (24_000, 24_480));
        assert_eq!(first(-10.0), (24_000, 23_520));
    }

    #[test]
    fn changing_the_plan_while_playing_makes_no_click() {
        // A steady tone; the fader, then a new device elsewhere.
        let n = 96_000;
        let tone: Vec<f32> = (0..n).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let (mut p, lib) = warped(tone, 120.0);
        let id = p.tracks[0].id;
        let mut c = crate::plan::Compiler::default();
        let mut send = |r: Option<&mut Renderer>, p: &Project| {
            let u = c.compile(p, 48_000, &lib, NO_FADES);
            c.sent(&u);
            match r {
                Some(r) => {
                    let layout = u.state.is_some();
                    r.set_plan(u);
                    (None, layout)
                }
                None => (Some(Renderer::new(u)), true),
            }
        };
        let mut r = send(None, &p).0.unwrap();
        r.play(Ticks::ZERO);
        let mut all = Vec::new();
        for step in 0..60 {
            if step == 20 {
                track_mut(&mut p, id).unwrap().mixer.volume_db = -20.0;
                assert!(!send(Some(&mut r), &p).1, "a fader needs no new state");
            }
            if step == 40 {
                add_track(&mut p, TrackKind::Audio, None);
                assert!(send(Some(&mut r), &p).1);
            }
            let mut buf = vec![0.0f32; 2 * 480];
            r.process(&mut buf, 2);
            all.extend(left(&buf));
        }
        let jump = all.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        // The tone moves by 0.005 a sample at most, the 5 ms ramp by 0.002.
        assert!(jump < 0.008, "{jump}");
        assert!(db(&all[20_000..]) < -20.0);
    }

    /// Stands for a plug-in: late by 300 samples, with one extra output that carries the same
    /// signal, and a note of the transport it was given.
    #[derive(Debug, Default)]
    struct FakePlugin(Arc<std::sync::Mutex<Vec<crate::graph::Transport>>>, Given);

    /// Parameters given: position in the song, parameter, value.
    type Given = Arc<std::sync::Mutex<Vec<(i64, u32, f64)>>>;

    #[derive(Debug)]
    struct FakeProcessor(crate::graph::DelayLine, Arc<std::sync::Mutex<Vec<crate::graph::Transport>>>, Given);

    impl crate::graph::Hosted for FakePlugin {
        fn latency(&self) -> usize {
            300
        }
        fn extra_outputs(&self) -> usize {
            1
        }
        fn processor(&self) -> Box<dyn crate::graph::Processor> {
            Box::new(FakeProcessor(crate::graph::DelayLine::new(300), self.0.clone(), self.1.clone()))
        }
    }

    impl crate::graph::Processor for FakeProcessor {
        fn process(&mut self, [l, r]: [&mut [f32]; 2], block: crate::graph::Block<'_>) {
            for i in 0..l.len() {
                (l[i], r[i]) = self.0.next(l[i], r[i]);
                (block.aux[0][0][i], block.aux[0][1][i]) = (l[i], r[i]);
            }
            self.1.lock().unwrap().push(block.transport);
            let at = |p: &crate::automation::ParamPoint| (block.transport.sample + p.offset as i64, p.id, p.value);
            self.2.lock().unwrap().extend(block.params.iter().map(at));
        }
    }

    fn insert_fake(p: &mut Project, lib: &mut Library, t: TrackId) -> (DeviceId, Arc<FakePlugin>) {
        use nova_core::plugin::{Plugin, PluginFormat, PluginId};
        let id = PluginId { format: PluginFormat::Vst3, uid: "f".into(), name: "Fake".into(), vendor: "Nova".into() };
        let kind = DeviceKind::Plugin(Box::new(Plugin::new(id, false)));
        let id = nova_core::edit::insert_device(p, t, 9, kind).unwrap();
        let fake = Arc::new(FakePlugin::default());
        lib.hosted.insert(id, fake.clone());
        (id, fake)
    }

    #[test]
    fn a_plugins_latency_and_extra_output_are_compensated() {
        let (mut p, mut lib, t) = twins(2);
        insert(&mut p, t[1], Probe::Invert, None);
        let (id, _) = insert_fake(&mut p, &mut lib, t[0]);
        assert!(db(&out(&p, &lib, 48_000)) < -120.0);
        // The extra output, through a track of its own, instead of the main one.
        let a = add_track(&mut p, TrackKind::Audio, None);
        let r = &mut track_mut(&mut p, a).unwrap().routing;
        r.input = Input::Track { track: t[0], tap: Tap::Aux { device: id, bus: 1 } };
        r.monitor = Monitor::In;
        track_mut(&mut p, t[0]).unwrap().routing.output = Output::SendsOnly;
        assert!(db(&out(&p, &lib, 48_000)) < -120.0);
        // An output the device does not have is silent; so is the plug-in when it is missing.
        track_mut(&mut p, t[1]).unwrap().active = false;
        assert!(db(&out(&p, &lib, 48_000)) > -6.0);
        lib.hosted.clear();
        assert!(db(&out(&p, &lib, 48_000)) < -120.0);
        // Missing, it lets the audio of its track through.
        track_mut(&mut p, t[0]).unwrap().routing.output = Output::Default;
        assert!(db(&out(&p, &lib, 48_000)) > -6.0);
    }

    #[test]
    fn a_chain_is_taken_before_and_after_its_mixer() {
        use nova_core::edit::Home;
        use nova_core::rack::{Rack, RackKind};
        let (mut p, lib, t) = twins(2);
        // The first track plays through a rack: a late chain, and one that is quieter.
        let kind = DeviceKind::Rack(Box::new(Rack::new(RackKind::Audio)));
        let rack = nova_core::edit::insert_device(&mut p, t[0], 0, kind).unwrap();
        let a = nova_core::rack_edit::add_chain(&mut p, rack, false).unwrap();
        let b = nova_core::rack_edit::add_chain(&mut p, rack, false).unwrap();
        nova_core::edit::insert_device(&mut p, Home::Chain(a), 0, DeviceKind::Probe(Probe::Delay(480))).unwrap();
        nova_core::edit::chain_mut(&mut p, b).unwrap().volume_db = -6.0;
        track_mut(&mut p, t[0]).unwrap().routing.output = Output::SendsOnly;
        // The other one, inverted, against what is taken of it.
        insert(&mut p, t[1], Probe::Invert, None);
        let bus = add_track(&mut p, TrackKind::Audio, None);
        let first = t[0];
        let take = |p: &mut Project, chain, bus_: u8, db: f32| {
            let t = track_mut(p, bus).unwrap();
            t.routing.input = Input::Track { track: first, tap: Tap::Aux { device: chain, bus: bus_ } };
            t.routing.monitor = Monitor::In;
            t.mixer.volume_db = db;
        };
        for (chain, bus, db_) in [(a, 1, 0.0), (a, 2, 0.0), (b, 1, 0.0), (b, 2, 6.0)] {
            take(&mut p, chain, bus, db_);
            assert!(db(&out(&p, &lib, 48_000)) < -110.0, "{chain:?} {bus}");
        }
        // Gone with its chain.
        nova_core::rack_edit::delete_chains(&mut p, &[b]);
        assert_eq!(p.track(bus).unwrap().routing.input, Input::None);
    }

    #[test]
    fn plugins_get_the_transport_of_what_they_hear() {
        let (mut p, mut lib, t) = twins(1);
        p.loop_on = true;
        p.loop_brace = TickRange { start: Ticks::quarters(4), len: Ticks::quarters(8) };
        insert(&mut p, t[0], Probe::Delay(480), None);
        let (_, fake) = insert_fake(&mut p, &mut lib, t[0]);
        render_with(&p, &lib, NO_FADES, 512, Ticks::quarters(6), 1_024);
        let first = fake.0.lock().unwrap()[0];
        let at = p.tempo.sample_at(Ticks::quarters(6), 48_000);
        assert_eq!((first.playing, first.sample), (true, at - 480));
        assert!((first.position - 5.98).abs() < 1e-6, "{first:?}");
        assert_eq!((first.bar, first.cycle, first.bpm), (4.0, Some((4.0, 12.0)), 120.0));
        assert_eq!(first.signature, (4, 4));
    }

    use nova_core::automation::{Envelope, ParamId, Point, set_envelope};

    /// A clip that is one everywhere, on a track of its own.
    fn steady(quarters: i64) -> (Project, Library, TrackId) {
        let (p, lib) = warped(vec![1.0; 24_000 * quarters as usize], 120.0);
        let t = p.tracks[0].id;
        (p, lib, t)
    }

    fn automate(p: &mut Project, t: TrackId, id: ParamId, points: &[(f64, f64, f64)]) {
        let point = |&(q, value, curve): &(f64, f64, f64)| Point { at: Ticks::from_quarters(q), value, curve };
        set_envelope(p, t, id, Envelope::new(points.iter().map(point).collect(), id.is_switch()));
    }

    #[test]
    fn an_automated_volume_follows_its_ramp_within_a_hundredth_of_a_db() {
        use nova_core::automation::bend;
        use nova_core::mixer::{MAX_VOLUME_DB, level_at};
        for (curve, bpm_end, late) in [(0.0, 120.0, 0), (4.0, 120.0, 0), (0.0, 60.0, 0), (0.0, 120.0, 777)] {
            let (mut p, lib, t) = steady(8);
            p.tempo.points =
                vec![TempoPoint { at: Ticks::ZERO, bpm: 120.0 }, TempoPoint { at: Ticks::quarters(8), bpm: bpm_end }];
            automate(&mut p, t, ParamId::Volume, &[(1.0, 0.0, curve), (5.0, 1.0, 0.0)]);
            if late > 0 {
                insert(&mut p, t, Probe::Delay(late), None);
            }
            let end = p.tempo.sample_at(Ticks::quarters(6), 48_000) as usize;
            // Below full scale: the output clips there.
            p.tracks.iter_mut().for_each(|t| Arc::make_mut(&mut Arc::make_mut(t).clips[0].clip).gain_db = -12.0);
            let x = left(&out(&p, &lib, end));
            let mut worst = (0.0f64, 0);
            for (i, x) in x.iter().enumerate().skip(1_000) {
                let q = p.tempo.quarters_at_seconds(i as f64 / 48_000.0);
                let want = level_at(bend(((q - 1.0) / 4.0).clamp(0.0, 1.0), curve), MAX_VOLUME_DB) as f64;
                if want > -60.0 {
                    let off = (20.0 * (*x as f64).log10() + 12.0 - want).abs();
                    worst = if off > worst.0 { (off, i) } else { worst };
                }
            }
            println!("curve {curve}, to {bpm_end} BPM, {late} late: {:.5} dB", worst.0);
            assert!(worst.0 < 0.01, "{curve} {bpm_end} {late}: {worst:?}");
        }
    }

    #[test]
    fn parameters_reach_a_plugin_on_their_sample() {
        let (mut p, mut lib, t) = steady(8);
        insert(&mut p, t, Probe::Delay(480), None);
        let (d, fake) = insert_fake(&mut p, &mut lib, t);
        // A step on an odd place, a line, and a parameter that does not move.
        automate(
            &mut p,
            t,
            ParamId::Device(d, 7),
            &[(1.003, 0.2, 0.0), (1.003, 0.9, 0.0), (2.0, 0.9, 0.0), (4.0, 0.1, 0.0)],
        );
        automate(&mut p, t, ParamId::Device(d, 9), &[(0.0, 0.4, 0.0)]);
        for block in [512, 77] {
            fake.1.lock().unwrap().clear();
            render_with(&p, &lib, NO_FADES, block, Ticks::ZERO, 130_000);
            let all = fake.1.lock().unwrap().clone();
            let still: Vec<_> = all.iter().filter(|g| g.1 == 9).collect();
            assert_eq!((still.len(), still[0].2), (1, 0.4));
            let moving: Vec<_> = all.iter().filter(|g| g.1 == 7).collect();
            let step = p.tempo.sample_at(Ticks::from_quarters(1.003), 48_000);
            assert!(step % 32 != 0);
            let k = moving.iter().position(|g| g.2 == 0.9).unwrap();
            assert_eq!((moving[k].0, moving[k - 1].2), (step, 0.2));
            // Straight lines between what was given are the envelope.
            for w in moving[k..].windows(2) {
                for s in w[0].0..w[1].0 {
                    let line = w[0].2 + (w[1].2 - w[0].2) * (s - w[0].0) as f64 / (w[1].0 - w[0].0) as f64;
                    let want = 0.9 - 0.8 * ((s as f64 / 24_000.0 - 2.0) / 2.0).clamp(0.0, 1.0);
                    assert!((line - want).abs() < 1e-3, "{s}: {line} {want}");
                }
            }
        }
    }

    #[test]
    fn switches_and_sends_are_automated() {
        // The track is silent from the third beat to the fourth.
        let (mut p, lib, t) = steady(8);
        automate(&mut p, t, ParamId::TrackOn, &[(0.0, 1.0, 0.0), (2.0, 0.0, 0.0), (3.0, 1.0, 0.0)]);
        let x = left(&out(&p, &lib, 96_000));
        assert_eq!((x[47_900], x[48_100], x[71_900], x[72_100]), (1.0, 0.0, 0.0, 1.0));
        // A send closed by hand, opened by its envelope.
        let (mut p, lib, t) = steady(8);
        let r = add_return(&mut p).unwrap();
        track_mut(&mut p, t).unwrap().routing.output = Output::SendsOnly;
        assert_eq!(db(&out(&p, &lib, 96_000)), -240.0);
        automate(&mut p, t, ParamId::Send(r), &[(2.0, 0.0, 0.0), (2.0, 1.0, 0.0)]);
        let x = left(&out(&p, &lib, 96_000));
        assert_eq!((x[47_900], x[48_100]), (0.0, 1.0));
        // A device turned off lets its input through at the same time.
        let (mut p, lib, t) = steady(8);
        insert(&mut p, t, Probe::Invert, None);
        let d = p.track(t).unwrap().chain[0].id;
        automate(&mut p, t, ParamId::DeviceOn(d), &[(0.0, 1.0, 0.0), (2.0, 0.0, 0.0)]);
        let x = left(&out(&p, &lib, 96_000));
        assert_eq!((x[47_900], x[49_000]), (-1.0, 1.0));
        // Suspended, the control decides.
        track_mut(&mut p, t).unwrap().suspended.insert(ParamId::DeviceOn(d));
        assert_eq!(left(&out(&p, &lib, 96_000))[90_000], -1.0);
    }

    #[test]
    fn helper_threads_change_nothing() {
        // Forty tracks in groups and sends, with delays everywhere.
        let (mut p, lib, t) = twins(40);
        let r = add_return(&mut p).unwrap();
        for (i, id) in t.iter().enumerate() {
            insert(&mut p, *id, Probe::Delay(i as u32 * 7), None);
            let m = &mut track_mut(&mut p, *id).unwrap().mixer;
            m.volume_db = -20.0 - i as f32;
            m.pan = Pan::Stereo(i as f32 / 20.0 - 1.0);
            m.sends.insert(r, -12.0);
        }
        let g = group_tracks(&mut p, &t[3..20]).unwrap();
        group_tracks(&mut p, &[g, t[1]]).unwrap();
        let run = |pool: Option<crate::pool::Pool>| {
            let mut r = Renderer::new(PlanUpdate::fresh(RenderPlan::compile_with(&p, 48_000, &lib, NO_FADES)));
            if let Some(pool) = pool {
                r.set_pool(pool);
            }
            r.play(Ticks::ZERO);
            let mut buf = vec![0.0f32; 2 * 48_000];
            buf.chunks_mut(2 * 128).for_each(|c| r.process(c, 2));
            buf
        };
        let alone = run(None);
        for n in [1, 3, 7] {
            let helped = run(Some(crate::pool::eager(n)));
            assert!(alone.iter().zip(&helped).all(|(a, b)| a.to_bits() == b.to_bits()), "{n} helpers");
        }
    }

    /// A MIDI track played by the probe instrument, with one clip.
    fn keys(range: TickRange, notes: Vec<nova_core::notes::Note>) -> (Project, TrackId) {
        use nova_core::arrangement::{DeviceKind, Probe, TrackKind};
        use nova_core::edit;
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        edit::insert_device(&mut p, t, 0, DeviceKind::Probe(Probe::Keys)).unwrap();
        let c = edit::add_midi_clip(&mut p, t, range).unwrap();
        edit::edit_midi(&mut p, c, |m| m.put(notes));
        (p, t)
    }

    fn note(key: u8, start: Ticks, len: Ticks, velocity: u8) -> nova_core::notes::Note {
        nova_core::notes::Note::new(key, start, len, velocity)
    }

    /// Frames where notes start, and how many are held at the end.
    fn starts(out: &[f32]) -> (Vec<usize>, i32) {
        let on = out.chunks(2).enumerate().filter(|(_, f)| f[0] != 0.0).map(|(i, _)| i).collect();
        (on, (out[out.len() - 1] * 100.0).round() as i32)
    }

    #[test]
    fn notes_start_and_end_on_their_sample() {
        let q = Ticks::quarters;
        let s = Ticks::beat(16);
        // A clip at 2.1.1 whose one-bar loop plays twice and a half.
        let (mut p, _) =
            keys(TickRange { start: q(4), len: q(4) }, vec![note(60, q(0), s, 127), note(64, q(1) + s, q(1), 64)]);
        let c = p.tracks[0].clips[0].id;
        nova_core::edit::resize(&mut p, c, nova_core::edit::Edge::End, q(14), Ticks(1));
        for block in [64, 480, 512, 2_048] {
            let out = render(&p, 48_000, block, Ticks::ZERO, 500_000);
            let beats = [4.0, 5.25, 8.0, 9.25, 12.0, 13.25];
            assert_eq!(starts(&out), (beats.map(|b| (b * 24_000.0) as usize).to_vec(), 0), "block {block}");
            let held = |beat: f64| (out[(beat * 24_000.0) as usize * 2 + 1] * 100.0).round();
            assert_eq!(
                [held(4.0), held(4.2499), held(4.25), held(5.25), held(6.2499), held(6.25)],
                [1., 1., 0., 1., 1., 0.]
            );
            // The clip ends in the middle of the last note.
            assert_eq!([held(13.9999), held(14.0)], [1.0, 0.0]);
        }
    }

    #[test]
    fn notes_follow_the_tempo_and_the_song_loop() {
        let q = Ticks::quarters;
        let all = (0..8).map(|i| note(60, q(i), q(1), 100)).collect();
        let (mut p, _) = keys(TickRange { start: q(0), len: q(8) }, all);
        p.tempo.points =
            vec![TempoPoint { at: Ticks::ZERO, bpm: 97.0 }, TempoPoint { at: Ticks::quarters(8), bpm: 133.0 }];
        let at = |b: i64| p.tempo.sample_at(q(b), 48_000) as usize;
        let straight: Vec<usize> = (0..8).map(at).collect();
        assert_eq!(starts(&render(&p, 48_000, 333, Ticks::ZERO, at(8) + 10)).0, straight);
        p.loop_on = true;
        p.loop_brace = TickRange { start: q(2), len: q(3) };
        let turn = at(5) - at(2);
        let mut expected: Vec<usize> = (0..5).map(at).collect();
        expected.extend([2, 3, 4].map(|b| at(b) + turn));
        expected.extend([2, 3, 4].map(|b| at(b) + 2 * turn));
        let out = render(&p, 48_000, 333, Ticks::ZERO, at(5) + 2 * turn);
        assert_eq!(starts(&out), (expected, 1));
    }

    #[test]
    fn a_note_already_started_is_chased() {
        let q = Ticks::quarters;
        let (p, _) = keys(TickRange { start: q(0), len: q(8) }, vec![note(60, q(0), q(4), 100)]);
        let out = render(&p, 48_000, 512, q(2), 60_000);
        assert_eq!(starts(&out), (vec![0], 0));
        let library = Library { rate: 48_000, ..Default::default() };
        let opts = RenderOptions { chase_notes: false, ..Default::default() };
        assert!(starts(&render_with(&p, &library, opts, 512, q(2), 60_000)).0.is_empty());
    }

    #[test]
    fn notes_wait_for_a_late_sidechain() {
        use nova_core::arrangement::{DeviceKind, Probe, SideChain, TrackKind};
        use nova_core::edit;
        use nova_core::mixer::Tap;
        let q = Ticks::quarters;
        let (mut p, t) = keys(TickRange { start: q(0), len: q(4) }, vec![note(60, q(1), q(1), 127)]);
        let late = edit::add_track(&mut p, TrackKind::Audio, None);
        edit::insert_device(&mut p, late, 0, DeviceKind::Probe(Probe::Delay(700))).unwrap();
        let d = p.track(t).unwrap().chain[0].id;
        edit::device_mut(&mut p, d).unwrap().sidechain = Some(SideChain::new(late, Tap::PostFx));
        // `render` leaves out the latency of the graph.
        let out = render(&p, 48_000, 256, Ticks::ZERO, 60_000);
        assert_eq!(starts(&out), (vec![24_000], 0));
    }

    #[test]
    fn probability_and_groups_draw_again_on_each_pass() {
        use nova_core::notes::GroupMode;
        let q = Ticks::quarters;
        let s = Ticks::beat(64);
        let half = (0..800).map(|i| nova_core::notes::Note { probability: 50, ..note(60, Ticks(s.0 * i), s, 100) });
        let (p, _) = keys(TickRange { start: q(0), len: q(50) }, half.collect());
        let n = starts(&render(&p, 48_000, 512, Ticks::ZERO, 1_200_000)).0.len();
        assert!((330..470).contains(&n), "{n}");
        // One note out of three, each beat of a looped clip.
        let any = (0..3).map(|i| nova_core::notes::Note { group: Some(1), ..note(60 + i, q(0), s, 40 * (i + 1)) });
        let (mut p, _) = keys(TickRange { start: q(0), len: q(1) }, any.collect());
        let c = p.tracks[0].clips[0].id;
        nova_core::edit::resize(&mut p, c, nova_core::edit::Edge::End, q(60), Ticks(1));
        nova_core::edit::edit_midi(&mut p, c, |m| m.groups = vec![(1, GroupMode::PlayOne)]);
        let out = render(&p, 48_000, 512, Ticks::ZERO, 24_000 * 60);
        assert_eq!(starts(&out).0.len(), 60);
        let mut seen = [0; 3];
        for f in out.chunks(2).filter(|f| f[0] != 0.0) {
            seen[(f[0] * 127.0 / 40.0).round() as usize - 1] += 1;
        }
        assert!(seen.iter().all(|n| *n > 8), "{seen:?}");
    }

    #[test]
    fn a_note_ends_when_its_clip_goes_or_changes() {
        use crate::plan::Compiler;
        use nova_core::edit;
        let q = Ticks::quarters;
        let (p, t) = keys(TickRange { start: q(0), len: q(8) }, vec![note(60, q(0), q(8), 100)]);
        let c = p.track(t).unwrap().clips[0].id;
        let library = Library { rate: 48_000, ..Default::default() };
        let gone = |change: &dyn Fn(&mut Project)| {
            let mut compiler = Compiler::default();
            let first = compiler.compile(&p, 48_000, &library, RenderOptions::default());
            compiler.sent(&first);
            let mut r = Renderer::new(first);
            r.play(q(0));
            let mut out = vec![0.0f32; 2_000];
            r.process(&mut out, 2);
            assert_eq!(starts(&out).1, 1);
            let mut p = p.clone();
            change(&mut p);
            r.set_plan(compiler.compile(&p, 48_000, &library, RenderOptions::default()));
            r.process(&mut out, 2);
            starts(&out)
        };
        let ended = (vec![], 0);
        assert_eq!(gone(&|p| edit::delete(p, &[t], TickRange { start: q(0), len: q(8) })), ended);
        assert_eq!(gone(&|p| edit::update_clips(p, &[c], |c, _| c.active = false)), ended);
        let empty = |p: &mut nova_core::project::Project| {
            edit::edit_midi(p, c, |m| m.notes = Default::default());
        };
        assert_eq!(gone(&empty), ended);
        // One that only gets another colour goes on.
        assert_eq!(gone(&|p| edit::update_clips(p, &[c], |c, _| c.color = 3)), (vec![], 1));
    }

    /// A renderer on `p`, and the compiler that follows it.
    fn live(p: &Project, library: &Library) -> (Renderer, crate::plan::Compiler) {
        let mut c = crate::plan::Compiler::default();
        let first = c.compile(p, 48_000, library, RenderOptions::default());
        c.sent(&first);
        (Renderer::new(first), c)
    }

    fn update(r: &mut Renderer, c: &mut crate::plan::Compiler, p: &Project, library: &Library) {
        let u = c.compile(p, 48_000, library, RenderOptions::default());
        c.sent(&u);
        r.set_plan(u);
    }

    fn played(from: Source, channel: u8, message: Message) -> LiveEvent {
        LiveEvent { from, at: None, channel, message }
    }

    const ON: Message = Message::On { key: 50, velocity: 127 };
    const OFF: Message = Message::Off { key: 50, velocity: 0 };

    #[test]
    fn live_notes_follow_monitoring_and_always_end() {
        use nova_core::mixer::MidiSource;
        let q = Ticks::quarters;
        let (mut p, t) = keys(TickRange { start: q(1), len: q(4) }, vec![]);
        let library = Library { rate: 48_000, ports: vec!["Pads".into(), "Keys".into()].into(), ..Default::default() };
        let (mut r, mut c) = live(&p, &library);
        let mut out = vec![0.0f32; 2 * 1_000];
        let port = Source::Port(1);
        let mut hear = |r: &mut Renderer, events: &[(usize, Source, u8, Message)]| {
            events.iter().for_each(|(at, s, c, m)| r.play_live(*at, played(*s, *c, *m)));
            r.process(&mut out, 2);
            starts(&out)
        };
        // Auto, not armed: silence. The preview sounds anyway, on its sample.
        assert_eq!(hear(&mut r, &[(700, port, 0, ON)]), (vec![], 0));
        assert_eq!(hear(&mut r, &[(0, port, 0, OFF), (700, Source::Preview(t), 0, ON)]), (vec![700], 1));
        assert_eq!(hear(&mut r, &[(3, Source::Preview(t), 0, OFF)]), (vec![], 0));
        assert_eq!(hear(&mut r, &[(3, Source::Preview(TrackId(99)), 0, ON)]), (vec![], 0));
        // Armed: heard. Disarmed while the key is down: it still ends.
        track_mut(&mut p, t).unwrap().mixer.arm = true;
        update(&mut r, &mut c, &p, &library);
        assert_eq!(hear(&mut r, &[(10, port, 0, ON), (520, Source::Computer, 0, ON)]), (vec![10, 520], 2));
        track_mut(&mut p, t).unwrap().mixer.arm = false;
        update(&mut r, &mut c, &p, &library);
        assert_eq!(hear(&mut r, &[(0, port, 0, OFF)]), (vec![], 1));
        assert_eq!(hear(&mut r, &[(0, Source::Computer, 0, OFF)]), (vec![], 0));
        // Auto is silent while a clip plays, even an empty one; In is not.
        track_mut(&mut p, t).unwrap().mixer.arm = true;
        update(&mut r, &mut c, &p, &library);
        r.play(q(1) - Ticks(10_000_000));
        let first = p.tempo.sample_at(q(1), 48_000) - p.tempo.sample_at(q(1) - Ticks(10_000_000), 48_000);
        assert!(first > 1_000);
        assert_eq!(hear(&mut r, &[(5, port, 0, ON)]).0, vec![5]);
        r.play(q(2));
        assert_eq!(hear(&mut r, &[(0, port, 0, OFF), (5, port, 0, ON)]), (vec![], 0));
        track_mut(&mut p, t).unwrap().routing.monitor = Monitor::In;
        // One port, one channel.
        let m = &mut track_mut(&mut p, t).unwrap().midi;
        (m.input, m.channel) = (MidiSource::Port("Keys".into()), Some(3));
        update(&mut r, &mut c, &p, &library);
        let all = [(1, Source::Port(0), 3, ON), (2, port, 0, ON), (3, port, 3, ON), (4, Source::Computer, 3, ON)];
        assert_eq!(hear(&mut r, &all), (vec![3], 1));
        // The port goes away.
        let panic = Message::Control { controller: nova_core::midi::ALL_NOTES_OFF, value: 0 };
        assert_eq!(hear(&mut r, &[(0, port, 3, panic)]), (vec![], 0));
    }

    /// Stands for an instrument that makes notes itself: two for each it is given.
    #[derive(Debug)]
    struct Doubler;

    impl crate::graph::Hosted for Doubler {
        fn latency(&self) -> usize {
            0
        }
        fn extra_outputs(&self) -> usize {
            0
        }
        fn processor(&self) -> Box<dyn crate::graph::Processor> {
            Box::new(Doubler)
        }
    }

    impl crate::graph::Processor for Doubler {
        fn process(&mut self, io: [&mut [f32]; 2], block: crate::graph::Block<'_>) {
            io.into_iter().for_each(|c| c.fill(0.0));
            for e in block.events {
                for up in [12, 24] {
                    let message = match e.message {
                        Message::On { key, velocity } => Message::On { key: key + up, velocity },
                        Message::Off { key, velocity } => Message::Off { key: key + up, velocity },
                        m => m,
                    };
                    crate::live::insert(block.out, crate::live::MidiEvent { message, ..*e });
                }
            }
        }
    }

    #[test]
    fn the_notes_an_instrument_makes_reach_the_track_that_listens_to_it() {
        use nova_core::mixer::MidiSource;
        use nova_core::plugin::{Plugin, PluginFormat, PluginId};
        let q = Ticks::quarters;
        // The first track plays a note through a plug-in; the second one counts what it hears.
        let (mut p, a) = keys(TickRange { start: q(1), len: q(4) }, vec![note(60, q(0), q(1), 127)]);
        let (other, _) = keys(TickRange { start: q(1), len: q(4) }, vec![]);
        let id = PluginId { format: PluginFormat::Vst3, uid: "d".into(), name: "Twice".into(), vendor: "Nova".into() };
        let first = p.tracks[0].devices()[0].id;
        nova_core::edit::delete_devices(&mut p, &[first]);
        let d = DeviceKind::Plugin(Box::new(Plugin::new(id, true)));
        let d = nova_core::edit::insert_device(&mut p, a, 0, d).unwrap();
        let mut library = Library { rate: 48_000, ..Default::default() };
        library.hosted.insert(d, Arc::new(Doubler));
        let b = nova_core::edit::add_track(&mut p, nova_core::arrangement::TrackKind::Midi, None);
        let counts = other.tracks[0].devices()[0].kind.clone();
        nova_core::edit::insert_device(&mut p, b, 0, counts).unwrap();
        let t = track_mut(&mut p, b).unwrap();
        (t.midi.input, t.routing.monitor) = (MidiSource::Track(a), Monitor::In);

        let hear = |p: &Project, library: &Library, block: usize| {
            let (mut r, _) = live(p, library);
            r.play(q(0));
            let mut out = vec![0.0f32; 2 * 60_000];
            out.chunks_mut(2 * block).for_each(|o| r.process(o, 2));
            let held = |at: usize| (out[2 * at + 1] * 100.0).round() as i32;
            (starts(&out).0, held(47_999), held(48_000))
        };
        for block in [64, 480, 1_000] {
            // The track: what its instrument is given. The plug-in: what it makes of it.
            track_mut(&mut p, b).unwrap().midi.input = MidiSource::Track(a);
            assert_eq!(hear(&p, &library, block), (vec![24_000], 1, 0), "{block}");
            track_mut(&mut p, b).unwrap().midi.input = MidiSource::Plugin(a);
            assert_eq!(hear(&p, &library, block), (vec![24_000], 2, 0), "{block}");
        }
        // Only the listener is soloed: the plug-in still plays for it.
        track_mut(&mut p, b).unwrap().mixer.solo = true;
        assert_eq!(hear(&p, &library, 480), (vec![24_000], 2, 0));
        track_mut(&mut p, b).unwrap().mixer.solo = false;
        // Switched off, it gives nothing; grouped in a rack, it is heard as before.
        nova_core::edit::device_mut(&mut p, d).unwrap().on = false;
        assert_eq!(hear(&p, &library, 480), (vec![], 0, 0));
        nova_core::edit::device_mut(&mut p, d).unwrap().on = true;
        let mut q2 = p.clone();
        nova_core::rack_edit::group(&mut q2, &[d], false).unwrap();
        assert_eq!(hear(&q2, &library, 480), (vec![24_000], 2, 0));
        // The plug-in goes while its notes are down: they end.
        let (mut r, mut c) = live(&p, &library);
        r.play(q(1));
        let mut out = vec![0.0f32; 2 * 1_000];
        r.process(&mut out, 2);
        assert_eq!(starts(&out).1, 2);
        nova_core::edit::delete_devices(&mut p, &[d]);
        update(&mut r, &mut c, &p, &library);
        r.process(&mut out, 2);
        assert_eq!(starts(&out).1, 0);
    }

    /// Everything logged so far, read like the interface does.
    fn read_log(r: &mut Renderer, log: &mut crate::capture::Log) {
        r.drain_log(|e| {
            log.push(e);
            true
        });
    }

    #[test]
    fn what_is_played_in_time_is_recorded_in_time() {
        let q = Ticks::quarters;
        // 48 kHz at 120 BPM: a quarter note is 24,000 samples. Loop of one bar, four clicks in.
        let (mut p, t) = keys(TickRange { start: q(1), len: q(1) }, vec![note(60, q(0), q(1), 127)]);
        track_mut(&mut p, t).unwrap().mixer.arm = true;
        (p.loop_on, p.loop_brace) = (true, TickRange { start: q(0), len: q(4) });
        for (block, overdub) in [(480, false), (1_000, true), (700, false)] {
            p.overdub = overdub;
            let (mut r, _) = live(&p, &Library::default());
            let mut log = crate::capture::Log::default();
            r.lag = 300;
            r.record(true);
            r.play(q(0));
            r.count_in(q(4));
            assert_eq!(r.take_status().count_in, Some(q(4)));
            // A key pressed as the song is heard at beat 3, on the second pass, reaches the
            // engine `lag` samples later.
            let press = 96_000 + 96_000 + 48_000 + 300;
            let mut heard = vec![];
            let mut clock = 0;
            while clock < 260_000 {
                let wheel = Message::Control { controller: 1, value: 90 };
                for (at, m) in [(press, ON), (press + 6_000, wheel), (press + 12_000, OFF)] {
                    if (clock..clock + block as i64).contains(&at) {
                        r.play_live((at - clock) as usize, played(Source::Computer, 0, m));
                    }
                }
                let mut out = vec![0.0f32; 2 * block];
                r.process(&mut out, 2);
                heard.extend(starts(&out).0.iter().map(|i| *i as i64 + clock));
                clock += block as i64;
                read_log(&mut r, &mut log);
            }
            // The count-in clicks although the metronome is off, then the clip plays only when
            // it is added to.
            let clip = [96_000 + 24_000, 192_000 + 24_000];
            assert_eq!(clip.map(|c| heard.contains(&c)), [overdub; 2], "{block}");
            assert!(heard.contains(&press) && !heard.contains(&96_000));
            assert!([0, 24_000, 48_000, 72_000].iter().all(|c| heard.contains(c)), "no count-in");
            r.stop();
            read_log(&mut r, &mut log);
            let passes = log.take_passes(clock);
            let got: Vec<_> = passes.iter().map(|p| (p.song, p.len)).collect();
            assert_eq!(got, [(0, 96_000), (0, clock - 192_000 - 300)]);
            let (from, to) = (passes[1].clock, passes[1].end());
            let notes: Vec<_> = log.notes_of(t, from, to, false).map(|(n, a, b)| (n.key, a - from, b - from)).collect();
            assert_eq!(notes, [(50, 48_000, 60_000)]);
            let moves: Vec<_> = log.moves_of(t, from, to).map(|(c, m)| (c - from, m)).collect();
            assert_eq!(moves, [(54_000, Message::Control { controller: 1, value: 90 })]);
        }
    }

    #[test]
    fn a_new_tempo_keeps_the_beat() {
        let mut p = click_project();
        let mut c = crate::plan::Compiler::default();
        let first = c.compile(&p, 48_000, &Library::default(), NO_FADES);
        c.sent(&first);
        let mut r = Renderer::new(first);
        r.play(Ticks::ZERO);
        let mut all = vec![0.0f32; 2 * 60_000];
        all.chunks_mut(2 * 480).for_each(|o| r.process(o, 2));
        // At beat 2.5, twice as slow: the next click is half a slow beat away.
        p.tempo.bpm = 60.0;
        r.set_plan(c.compile(&p, 48_000, &Library::default(), NO_FADES));
        let mut out = vec![0.0f32; 2 * 60_000];
        out.chunks_mut(2 * 480).for_each(|o| r.process(o, 2));
        assert_eq!(onsets(&out).iter().find(|o| **o > 0), Some(&24_000));
    }

    #[test]
    fn punching_replaces_only_its_range() {
        use nova_core::project::ClickDivision;
        let q = Ticks::quarters;
        let all = (0..8).map(|i| note(60, q(i), Ticks(q(1).0 / 2), 127)).collect();
        let (mut p, t) = keys(TickRange { start: q(0), len: q(8) }, all);
        track_mut(&mut p, t).unwrap().mixer.arm = true;
        p.loop_brace = TickRange { start: q(2), len: q(3) };
        (p.punch_in, p.punch_out) = (true, true);
        let run = |p: &Project, record: bool| {
            let (mut r, _) = live(p, &Library::default());
            r.record(record);
            r.play(q(0));
            let mut out = vec![0.0f32; 2 * 190_000];
            out.chunks_mut(2 * 333).for_each(|o| r.process(o, 2));
            starts(&out).0
        };
        let at = |beats: &[usize]| beats.iter().map(|b| b * 24_000).collect::<Vec<_>>();
        assert_eq!(run(&p, false), at(&[0, 1, 2, 3, 4, 5, 6, 7]));
        assert_eq!(run(&p, true), at(&[0, 1, 5, 6, 7]));
        // The metronome that is only for recording clicks inside the punch.
        track_mut(&mut p, t).unwrap().active = false;
        (p.metronome.on, p.metronome.only_while_recording) = (true, true);
        p.metronome.division = ClickDivision::Note(4);
        let onsets = |v: Vec<usize>| {
            let mut last = None;
            v.into_iter().filter(|i| last.replace(*i).is_none_or(|l: usize| i - l > 1_000)).collect::<Vec<_>>()
        };
        assert_eq!(onsets(run(&p, true)), at(&[2, 3, 4]));
        assert!(run(&p, false).is_empty());
    }

    #[test]
    fn a_track_plays_the_instrument_of_another() {
        use nova_core::arrangement::TrackKind;
        use nova_core::edit;
        use nova_core::mixer::MidiTarget;
        let q = Ticks::quarters;
        // An instrument behind a delay, so that it is late, and a track that plays it.
        let (mut p, t) = keys(TickRange { start: q(0), len: q(4) }, vec![note(60, q(1), q(1), 127)]);
        let device = p.track(t).unwrap().chain[0].id;
        let other = edit::add_track(&mut p, TrackKind::Midi, None);
        let c = edit::add_midi_clip(&mut p, other, TickRange { start: q(0), len: q(4) }).unwrap();
        edit::edit_midi(&mut p, c, |m| m.put(vec![note(70, q(2), q(1), 127)]));
        let run = |p: &Project| starts(&render(p, 48_000, 333, Ticks::ZERO, 90_000)).0;
        assert_eq!(run(&p), [24_000]);
        track_mut(&mut p, other).unwrap().midi.output = MidiTarget::Device { track: t, device, channel: 2 };
        assert_eq!(run(&p), [24_000, 48_000]);
        // Through the input, only when that track monitors.
        track_mut(&mut p, other).unwrap().midi.output = MidiTarget::Track(t);
        assert_eq!(run(&p), [24_000]);
        track_mut(&mut p, t).unwrap().routing.monitor = Monitor::In;
        assert_eq!(run(&p), [48_000]);
        track_mut(&mut p, other).unwrap().active = false;
        assert!(run(&p).is_empty());
        track_mut(&mut p, other).unwrap().active = true;
        // Solo of the track that plays: its notes, through an instrument that is heard.
        track_mut(&mut p, t).unwrap().routing.monitor = Monitor::Auto;
        track_mut(&mut p, other).unwrap().midi.output = MidiTarget::Device { track: t, device, channel: 0 };
        track_mut(&mut p, other).unwrap().mixer.solo = true;
        assert_eq!(run(&p), [48_000]);
        track_mut(&mut p, other).unwrap().mixer.solo = false;
        // Its delay moves its notes, both ways.
        for ms in [10.0, -10.0] {
            track_mut(&mut p, other).unwrap().mixer.delay = TrackDelay::Ms(ms);
            assert_eq!(run(&p), [24_000, (48_000 + ms as i64 * 48) as usize]);
        }
        edit::delete_devices(&mut p, &[device]);
        assert_eq!(p.track(other).unwrap().midi.output, MidiTarget::None);
        // Two tracks cannot play each other.
        let two = |p: &mut Project| {
            track_mut(p, other).unwrap().midi.output = MidiTarget::Track(t);
            track_mut(p, t).unwrap().midi.output = MidiTarget::Track(other);
        };
        assert!(!nova_core::mixer::allowed(&p, two));
    }

    #[test]
    fn notes_leave_through_a_port() {
        use nova_core::mixer::MidiTarget;
        let q = Ticks::quarters;
        let (mut p, t) = keys(TickRange { start: q(0), len: q(4) }, vec![note(60, Ticks(0), q(8), 90)]);
        let port = |channel| MidiTarget::Port { name: "Synth".into(), channel };
        let d = p.track(t).unwrap().chain[0].id;
        nova_core::edit::delete_devices(&mut p, &[d]);
        track_mut(&mut p, t).unwrap().midi.output = port(4);
        let library = Library { rate: 48_000, ports: vec!["Synth".into()].into(), ..Default::default() };
        let (mut r, mut c) = live(&p, &library);
        let mut out = vec![0.0f32; 2 * 2_000];
        r.play(q(0));
        r.process(&mut out, 2);
        let on = SentEvent { frame: 0, port: 0, channel: 4, message: Message::On { key: 60, velocity: 90 } };
        assert_eq!(r.sent(), [on]);
        // Another channel while the note sounds: it ends on the first one.
        track_mut(&mut p, t).unwrap().midi.output = port(5);
        update(&mut r, &mut c, &p, &library);
        r.process(&mut out, 2);
        let off = Message::Off { key: 60, velocity: 64 };
        assert_eq!(r.sent(), [SentEvent { message: off, ..on }]);
        r.stop();
        r.process(&mut out, 2);
        assert!(r.sent().is_empty());
    }

    /// Whatever is done while playing, every note that starts ends.
    #[test]
    fn no_note_hangs() {
        use crate::plan::Compiler;
        use nova_core::arrangement::{DeviceKind, Probe};
        use nova_core::edit;
        let q = Ticks::quarters;
        let mut seed = 7u64;
        let mut rnd = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let notes =
            (0..200).map(|i| note(40 + (i % 40) as u8, Ticks(Ticks::beat(16).0 * i), q(1 + i % 5), 100)).collect();
        let (mut p, t) = keys(TickRange { start: q(0), len: q(50) }, notes);
        let other = edit::add_track(&mut p, nova_core::arrangement::TrackKind::Midi, None);
        let c = edit::add_midi_clip(&mut p, other, TickRange { start: q(0), len: q(50) }).unwrap();
        edit::edit_midi(&mut p, c, |m| m.put((0..50).map(|i| note(90, q(i), q(1), 100))));
        let device = p.track(t).unwrap().chain[0].id;
        let mut down = [false; 3];
        let original = p.clone();
        let library = Library { rate: 48_000, ..Default::default() };
        let mut compiler = Compiler::default();
        let first = compiler.compile(&p, 48_000, &library, RenderOptions::default());
        compiler.sent(&first);
        let mut r = Renderer::new(first);
        let mut out = vec![0.0f32; 2 * 700];
        let held = |out: &[f32]| (out[out.len() - 1] * 100.0).round() as i32;
        let mut heard = 0;
        for step in 0..3_000 {
            let clip = p.track(t).unwrap().clips.first().map(|c| c.id);
            match (rnd(17), clip) {
                (0, _) => r.play(q(rnd(48) as i64)),
                (1, _) => r.locate(q(rnd(48) as i64)),
                (2, _) => r.jump(q(rnd(48) as i64), q(rnd(48) as i64)),
                (3, Some(c)) => {
                    edit::edit_midi(&mut p, c, |m| {
                        let ids: Vec<_> = m.notes.iter().map(|n| n.id).filter(|_| rnd(3) == 0).collect();
                        m.take(&ids);
                    });
                }
                (4, Some(c)) => {
                    edit::edit_midi(&mut p, c, |m| {
                        let ids: Vec<_> = m.notes.iter().map(|n| n.id).collect();
                        let by = Ticks(rnd(1_000_000) as i64);
                        m.update(&ids, |n| (n.start, n.key) = (n.start + by, (n.key + 1) % 128));
                    });
                }
                (5, Some(c)) => edit::update_clips(&mut p, &[c], |c, _| c.active = !c.active),
                (6, _) => p.tempo = TempoMap::constant(60.0 + rnd(100) as f64),
                (7, Some(c)) => {
                    let at = edit::find(&p, c).unwrap().1.start + q(rnd(9) as i64);
                    edit::split(&mut p, &[t], at);
                }
                (8, _) => edit::track_mut(&mut p, t).unwrap().mixer.solo = rnd(2) == 0,
                (9, _) => p = original.clone(),
                (10, _) => {
                    p.loop_on = !p.loop_on;
                    p.loop_brace = TickRange { start: q(rnd(20) as i64), len: Ticks(rnd(5_000_000) as i64 + 100) };
                }
                (12, _) => {
                    let k = rnd(3) as usize;
                    down[k] = !down[k];
                    let m = Message::Off { key: 50 + k as u8, velocity: 1 };
                    let m = if down[k] { Message::On { key: 50 + k as u8, velocity: 1 } } else { m };
                    r.play_live(rnd(700) as usize, played(Source::Computer, k as u8, m));
                }
                (13, _) => edit::track_mut(&mut p, t).unwrap().mixer.arm = rnd(2) == 0,
                (14, _) => {
                    edit::track_mut(&mut p, t).unwrap().routing.monitor =
                        [Monitor::In, Monitor::Auto, Monitor::Off][rnd(3) as usize];
                }
                (15, _) => {
                    use nova_core::mixer::MidiTarget;
                    let to = [
                        MidiTarget::None,
                        MidiTarget::Track(t),
                        MidiTarget::Device { track: t, device, channel: rnd(3) as u8 },
                    ];
                    edit::track_mut(&mut p, other).unwrap().midi.output = to[rnd(3) as usize].clone();
                }
                (16, _) => edit::track_mut(&mut p, other).unwrap().active = rnd(3) > 0,
                (11, _) => {
                    // A delay in front changes the latency, hence the state of the graph.
                    if edit::track_mut(&mut p, t).unwrap().chain.len() < 3 {
                        let n = rnd(900) as u32;
                        edit::insert_device(&mut p, t, 9, DeviceKind::Probe(Probe::Delay(n)));
                    }
                }
                _ => {}
            }
            let update = compiler.compile(&p, 48_000, &library, RenderOptions::default());
            compiler.sent(&update);
            r.set_plan(update);
            r.process(&mut out, 2);
            heard += held(&out);
            if step % 10 == 9 {
                r.stop();
                for (k, down) in down.iter_mut().enumerate().filter(|(_, d)| **d) {
                    *down = false;
                    r.play_live(0, played(Source::Computer, k as u8, Message::Off { key: 50 + k as u8, velocity: 1 }));
                }
                (0..4).for_each(|_| r.process(&mut out, 2));
                assert_eq!(held(&out), 0, "step {step}");
            }
        }
        assert!(heard > 1_000);
    }

    use nova_core::clip_envelope::{ClipEnvelope, ClipParam};
    use nova_core::notes::Window;

    /// Gives the clip `i` of a track an envelope, from its places in quarters and its values.
    fn modulate(p: &mut Project, t: TrackId, i: usize, id: ClipParam, points: &[(f64, f64)]) {
        let points = points.iter().map(|&(q, v)| Point::new(Ticks::from_quarters(q), v)).collect();
        let clip = Arc::make_mut(&mut track_mut(p, t).unwrap().clips[i].clip);
        clip.envelopes.all.insert(id, ClipEnvelope { envelope: Envelope::new(points, false), window: None });
    }

    #[test]
    fn clips_modulate_the_controls_of_their_track() {
        let ramp = [(0.0, 0.0), (4.0, 1.0)];
        let level = |x: &[f32], q: f64| x[(q * 24_000.0) as usize];
        // The gain of the clip, then the volume on top of its automation: a share of each.
        for id in [ClipParam::Gain, ClipParam::Track(ParamId::Volume)] {
            let (mut p, lib, t) = steady(8);
            modulate(&mut p, t, 0, id, &ramp);
            automate(&mut p, t, ParamId::Volume, &[(0.0, value_of(0.5), 0.0)]);
            let x = left(&out(&p, &lib, 144_000));
            for (q, want) in [(1.0, 0.125), (3.0, 0.375), (5.0, 0.5)] {
                assert!((level(&x, q) - want).abs() < 1e-3, "{id:?} {q}: {}", level(&x, q));
            }
        }
        // A send, down to silence.
        let (mut p, lib, t) = steady(8);
        let r = add_return(&mut p).unwrap();
        let track = track_mut(&mut p, t).unwrap();
        track.routing.output = Output::SendsOnly;
        track.mixer.sends.insert(r, 0.0);
        modulate(&mut p, t, 0, ClipParam::Track(ParamId::Send(r)), &ramp);
        let x = left(&out(&p, &lib, 144_000));
        assert!((level(&x, 1.0) - 0.25).abs() < 1e-3 && (level(&x, 0.001)) < 1e-3);
        // Centred, a pan goes all the way; hard left it stays.
        let sides = |pan: f32| {
            let (mut p, lib, t) = steady(8);
            track_mut(&mut p, t).unwrap().mixer.pan = Pan::Stereo(pan);
            modulate(&mut p, t, 0, ClipParam::Track(ParamId::Pan), &[(0.0, 1.0)]);
            let x = out(&p, &lib, 48_000);
            (x[2 * 40_000], x[2 * 40_000 + 1])
        };
        assert!(sides(0.0).0.abs() < 1e-6 && sides(0.0).1 > 0.5, "{:?}", sides(0.0));
        assert!(sides(-1.0).1.abs() < 1e-6 && sides(-1.0).0 > 0.5, "{:?}", sides(-1.0));
    }

    #[test]
    fn clips_modulate_their_transposition() {
        let tone: Vec<f32> =
            (0..192_000).map(|i| (std::f32::consts::TAU * 440.0 / 48_000.0 * i as f32).sin()).collect();
        for mode in [None, Some(WarpMode::Beats), Some(WarpMode::Tones), Some(WarpMode::Complex)] {
            let (mut p, lib) = warped_as(tone.clone(), 120.0, mode.unwrap_or(WarpMode::Beats));
            let t = p.tracks[0].id;
            if mode.is_none() {
                let id = p.tracks[0].clips[0].id;
                nova_core::edit::set_warp(&mut p, id, None, WarpMode::Beats);
            }
            // A fifth up from the third quarter on, on top of a second.
            let id = p.tracks[0].clips[0].id;
            nova_core::edit::update_clips(&mut p, &[id], |c, _| c.pitch.semitones = 2);
            let fifth = 0.5 + 7.0 / 96.0;
            modulate(&mut p, t, 0, ClipParam::Transpose, &[(0.0, 0.5), (2.0, 0.5), (2.0, fifth)]);
            let x = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 96_000));
            for (part, semitones) in [(&x[6_000..42_000], 2.0), (&x[54_000..90_000], 9.0)] {
                let cents = 1200.0 * (frequency(part, 48_000.0) / 440.0).log2();
                assert!((cents - semitones * 100.0).abs() < 12.0, "{mode:?}: {cents} for {semitones} semitones");
            }
        }
    }

    #[test]
    fn a_sample_offset_plays_other_sixteenths() {
        // Pulses on the beats, higher each time.
        let mut src = vec![0.0f32; 192_000];
        for b in 0..8 {
            (0..200).for_each(|i| src[b * 24_000 + i] = 0.1 * (b + 1) as f32 * (1.0 - i as f32 / 200.0));
        }
        let (mut p, lib) = warped_as(src, 120.0, WarpMode::Beats);
        let t = p.tracks[0].id;
        // From the third beat to the fourth: four sixteenths later.
        let up = 0.5 + 4.0 / 16.0;
        let points = [(0.0, 0.5), (2.0, 0.5), (2.0, up), (3.0, up), (3.0, 0.5)];
        modulate(&mut p, t, 0, ClipParam::SampleOffset, &points);
        let x = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 120_000));
        let peak = |b: usize| x[b * 24_000..b * 24_000 + 400].iter().copied().fold(0.0f32, f32::max);
        for (b, due) in [(0, 0.1), (1, 0.2), (2, 0.4), (3, 0.4), (4, 0.5)] {
            assert!((peak(b) - due).abs() < 0.02, "beat {b}: {} for {due}", peak(b));
        }
    }

    #[test]
    fn a_led_tempo_moves_the_others_like_an_automation() {
        use nova_core::time::TempoPoint;
        let (mut p, lib) = warped_as(noise(192_000).channels[0].clone(), 120.0, WarpMode::RePitch);
        let point = |q: i64, bpm: f64| TempoPoint { at: Ticks::quarters(q), bpm };
        let points = vec![point(0, 120.0), point(3, 120.0), point(3, 80.0), point(5, 80.0), point(5, 150.0)];
        p.tempo.points = points.clone();
        let own = render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 180_000);
        (p.tempo.points, p.tempo.led) = (Vec::new(), points);
        assert!(own == render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 180_000));
    }

    #[test]
    fn a_clip_that_leads_plays_its_file_as_it_is() {
        let src = noise(192_000).channels[0].clone();
        let (mut p, lib) = warped_as(src.clone(), 97.0, WarpMode::Beats);
        let id = p.tracks[0].clips[0].id;
        nova_core::edit::update_clips(&mut p, &[id], |c, _| c.warp.as_mut().unwrap().lead = true);
        nova_core::lead::refresh(&mut p);
        assert_eq!(p.tempo.bpm_at(Ticks::quarters(2)), 120.0);
        let x = left(&render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 190_000));
        assert!(x[..] == src[..190_000], "bit for bit");
    }

    /// Place of the volume fader for a gain.
    fn value_of(gain: f32) -> f64 {
        nova_core::mixer::level_pos(20.0 * gain.log10(), nova_core::mixer::MAX_VOLUME_DB)
    }

    #[test]
    fn a_plugin_gets_its_automation_and_the_modulation_of_the_clip() {
        let (mut p, mut lib, t) = steady(8);
        let (d, fake) = insert_fake(&mut p, &mut lib, t);
        let id = ParamId::Device(d, 7);
        // One minus a quarter, on a line that goes from 0.4 to 0.6; and a control the document
        // does not know.
        automate(&mut p, t, id, &[(0.0, 0.4, 0.0), (4.0, 0.6, 0.0)]);
        modulate(&mut p, t, 0, ClipParam::Track(id), &[(0.0, 0.5), (2.0, 0.5), (2.0, 0.375)]);
        modulate(&mut p, t, 0, ClipParam::Track(ParamId::Device(d, 9)), &[(0.0, 0.6)]);
        lib.bases.insert(ParamId::Device(d, 9), 0.3);
        fake.1.lock().unwrap().clear();
        render_with(&p, &lib, NO_FADES, 512, Ticks::ZERO, 96_000);
        let all = fake.1.lock().unwrap().clone();
        let at = |k: u32, s: i64| all.iter().rev().find(|g| g.1 == k && g.0 <= s).unwrap().2;
        assert!((at(7, 47_999) - 0.5).abs() < 1e-3, "{}", at(7, 47_999));
        assert!((at(7, 48_000) - 0.25).abs() < 1e-3, "{}", at(7, 48_000));
        assert!((at(9, 0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn controllers_of_clips_are_sent_chased_and_reset() {
        use nova_core::arrangement::TrackKind;
        use nova_core::edit;
        let mut p = Project::default();
        let t = edit::add_track(&mut p, TrackKind::Midi, None);
        let port = nova_core::mixer::MidiTarget::Port { name: "Synth".into(), channel: 3 };
        track_mut(&mut p, t).unwrap().midi.output = port;
        for i in 0..2 {
            let r = TickRange { start: Ticks::quarters(4 * i), len: Ticks::quarters(4) };
            edit::add_midi_clip(&mut p, t, r).unwrap();
        }
        modulate(&mut p, t, 0, ClipParam::Bend, &[(1.0, 0.0), (3.0, 1.0)]);
        modulate(&mut p, t, 0, ClipParam::Control(7), &[(0.0, 0.0)]);
        // The bend plays half a bar in a loop of its own.
        let own = Window::looping(Ticks::quarters(2));
        Arc::make_mut(&mut track_mut(&mut p, t).unwrap().clips[0].clip)
            .envelopes
            .all
            .get_mut(&ClipParam::Bend)
            .unwrap()
            .window = Some(own);
        let lib = Library { rate: 48_000, ports: ["Synth".to_owned()].into(), ..Default::default() };
        let run = |from: f64, opts: RenderOptions| {
            let mut r = Renderer::new(PlanUpdate::fresh(RenderPlan::compile_with(&p, 48_000, &lib, opts)));
            r.play(Ticks::from_quarters(from));
            let start = (from * 24_000.0) as i64;
            let mut sent: Vec<(i64, Message)> = Vec::new();
            let mut buf = vec![0.0f32; 2 * 500];
            for from in (start..120_000).step_by(500) {
                r.process(&mut buf, 2);
                sent.extend(r.sent().iter().map(|e| (from + e.frame as i64, e.message)));
            }
            sent
        };
        let bends = |s: &[(i64, Message)]| -> Vec<(i64, u16)> {
            s.iter().filter_map(|(t, m)| if let Message::Bend(v) = m { Some((*t, *v)) } else { None }).collect()
        };
        let sent = run(0.0, Default::default());
        let all = bends(&sent);
        let at = |all: &[(i64, u16)], q: f64| all.iter().rev().find(|b| b.0 <= (q * 24_000.0) as i64).unwrap().1;
        assert_eq!(all[0], (0, 0));
        assert!(
            (i32::from(at(&all, 1.5)) - 4_096).abs() < 12 && at(&all, 2.5) == 0,
            "{} {}",
            at(&all, 1.5),
            at(&all, 2.5)
        );
        // The next clip has none: the bend goes back to its centre on its first sample, and the
        // volume stays.
        assert_eq!(*all.last().unwrap(), (96_000, 8_192));
        let volume = |m: &Message| matches!(m, Message::Control { controller: 7, .. });
        assert_eq!(sent.iter().filter(|(_, m)| volume(m)).count(), 1);
        let kept = bends(&run(0.0, RenderOptions { auto_reset: false, ..Default::default() }));
        assert!(kept.last().unwrap().0 < 96_000);
        // From the middle, the place it should be at is sent at once.
        let late = bends(&run(1.5, Default::default()));
        assert_eq!(late[0].0, 36_000);
        assert!((i32::from(late[0].1) - 4_096).abs() < 12);
    }

    /// Runs a take on a device that gives back what it plays `ROUND_TRIP` samples later, and
    /// tells where in the song each track heard its loudest samples, with their level.
    fn loopback(p: &Project, library: &Library, song: i64) -> Vec<(TrackId, i64, [f32; 2])> {
        use crate::capture::{Log, Packed};
        const ROUND_TRIP: usize = 700;
        let plan = PlanUpdate::fresh(RenderPlan::compile_with(p, 48_000, library, RenderOptions::default()));
        let (mut engine, mut handle) = crate::realtime::engine(plan);
        engine.input_lag = ROUND_TRIP as i64;
        let mut tape = handle.take_tape().unwrap();
        handle.send(crate::realtime::Command::Record(true));
        handle.send(crate::realtime::Command::Play(Ticks::ZERO));
        let mut played = vec![0.0f32; 2 * ROUND_TRIP];
        let mut out: Vec<(TrackId, i64, [f32; 2])> = Vec::new();
        let mut log = Log::default();
        for n in [256, 1_024, 37, 512].into_iter().cycle().take(120) {
            let input: Vec<f32> = played[played.len() - 2 * ROUND_TRIP..].iter().copied().take(2 * n).collect();
            // Blocks longer than the trip would hear themselves.
            let n = input.len() / 2;
            let mut buf = vec![0.0f32; 2 * n];
            engine.process_duplex(&input, 2, &mut buf, 2);
            played.extend(&buf);
            while let Some(e) = handle.next_logged() {
                log.push(e);
            }
            while let Ok(k) = tape.pop() {
                let Packed::Sound { track, late, .. } = k.what else { continue };
                for (i, x) in k.frames[..k.n].iter().enumerate() {
                    let Some((at, _)) = log.song_at(k.clock + i as i64 - late).filter(|a| a.0 < song) else { continue };
                    match out.iter_mut().find(|o| o.0 == track) {
                        Some(o) if o.2[0].abs() >= x[0].abs() => {}
                        Some(o) => *o = (track, at, *x),
                        None => out.push((track, at, *x)),
                    }
                }
            }
        }
        out
    }

    #[test]
    fn what_comes_back_is_recorded_where_it_was_played() {
        const AT: i64 = 9_000;
        let (mut p, mut library, t) = clip_project(20_000);
        let mut data =
            crate::audio_data::AudioData { rate: 48_000, frames: 20_000, channels: vec![vec![0.0; 20_000]; 2] };
        (data.channels[0][AT as usize], data.channels[1][AT as usize]) = (0.8, 0.4);
        library.files.values_mut().for_each(|f| *f = std::sync::Arc::new(data.clone()));
        let song = p.tempo.sample_at(p.track(t).unwrap().clips[0].start, 48_000) + AT;
        // Something late in the song: all of it comes out later.
        let slow = add_track(&mut p, TrackKind::Audio, None);
        insert(&mut p, slow, Probe::Delay(333), None);
        let mut armed = |input: Input, monitor: Monitor| {
            let id = add_track(&mut p, TrackKind::Audio, None);
            let t = track_mut(&mut p, id).unwrap();
            (t.routing.input, t.routing.monitor, t.mixer.arm) = (input, monitor, true);
            // Heard nowhere: the test listens to the takes.
            t.routing.output = Output::SendsOnly;
            id
        };
        let ids = [
            armed(Input::External { first: 0, stereo: true }, Monitor::Off),
            armed(Input::External { first: 1, stereo: false }, Monitor::Off),
            armed(Input::Track { track: t, tap: Tap::PreFx }, Monitor::Off),
            armed(Input::Track { track: t, tap: Tap::PostMixer }, Monitor::Off),
            armed(Input::Main, Monitor::Off),
        ];
        let kept = armed(Input::External { first: 0, stereo: true }, Monitor::In);
        let heard = loopback(&p, &library, song + 5_000);
        let of = |id: TrackId| *heard.iter().find(|h| h.0 == id).unwrap();
        for (id, level) in ids.into_iter().zip([[0.8, 0.4], [0.4, 0.4], [0.8, 0.4], [0.8, 0.4], [0.8, 0.4]]) {
            assert_eq!(of(id), (id, song, level));
        }
        // As late as it was heard: the way through the device, and what waits for the slow track.
        assert_eq!(of(kept), (kept, song + 700 + 333, [0.8, 0.4]));
    }

    #[test]
    fn a_track_that_resamples_is_silent_meanwhile() {
        let (mut p, library, t) = clip_project(48_000);
        let r = &mut track_mut(&mut p, t).unwrap();
        (r.routing.input, r.mixer.arm) = (Input::Main, true);
        let (mut r, _) = live(&p, &library);
        r.play(p.track(t).unwrap().clips[0].start);
        let mut out = vec![0.0f32; 2 * 4_800];
        r.process(&mut out, 2);
        assert!(out.iter().any(|x| x.abs() > 0.1));
        r.record(true);
        r.process(&mut out, 2);
        r.process(&mut out, 2);
        assert!(out.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn the_device_is_heard_when_it_is_monitored() {
        let mut p = Project::default();
        let t = add_track(&mut p, TrackKind::Audio, None);
        track_mut(&mut p, t).unwrap().routing.input = Input::External { first: 1, stereo: false };
        let input: Vec<f32> = (0..2_000).flat_map(|_| [0.0, 0.5]).collect();
        for (monitor, arm, level) in [
            (Monitor::Off, true, 0.0),
            (Monitor::Auto, false, 0.0),
            (Monitor::Auto, true, 0.5),
            (Monitor::In, false, 0.5),
        ] {
            let x = track_mut(&mut p, t).unwrap();
            (x.routing.monitor, x.mixer.arm) = (monitor, arm);
            let (mut r, _) = live(&p, &Library::default());
            let peaks = r.input_peaks();
            let mut out = vec![0.0f32; 2 * 2_000];
            r.process_duplex(&input, 2, &mut out, 2);
            assert_eq!([out[3_998], out[3_999]], [level; 2], "{monitor:?} {arm}");
            assert_eq!([peaks.take(0), peaks.take(1), peaks.take(1)], [0.0, 0.5, 0.0]);
        }
    }
}
