//! Headless rendering and test benches.
//!
//! nova-cli new PROJECT [--bpm N] [--metronome]
//! nova-cli render PROJECT OUT.wav [--rate HZ] [--block FRAMES] [--bars N]
//! nova-cli audio-stress [--cycles N]   reopen the output with other drivers, rates and buffer
//!                                      sizes while the transport runs (silent)
//! nova-cli audio-loopback             record a click that is played: the output must be wired to
//!                                      the input
//! nova-cli engine-bench [--tracks N]   time per block, alone and with helper threads
//! nova-cli plugins [--smoke]           list the installed plug-ins, or try each of them
#![forbid(unsafe_code)]

mod plugins;

use std::path::Path;
use std::process::ExitCode;

use nova_core::project::Project;
use nova_core::time::{MAX_BPM, MIN_BPM, Ticks};

const USAGE: &str = "\
usage:
  nova-cli new PROJECT [--bpm N] [--metronome]
  nova-cli render PROJECT OUT.wav [--rate HZ] [--block FRAMES] [--bars N] [--no-edge-fades]
  nova-cli import PROJECT AUDIO_FILE [--bar N]
  nova-cli audio-devices
  nova-cli audio-stress [--cycles N]
  nova-cli audio-soak [--minutes N] [--buffer N] [--driver NAME] [--output NAME] [--no-input]
  nova-cli audio-loopback [--rate HZ] [--wait SECONDS]
  nova-cli engine-bench [--tracks N] [--block FRAMES] [--mode N] [--cut BEATS]
  nova-cli plugins [--folder DIR] [--rescan] [--only NAME] [--smoke [--min N]] [--reload] [--editors [--cycles N]]";

fn main() -> ExitCode {
    if let Some(code) = nova_plugins::catalog::run_probe() {
        return code;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("new") if args.len() >= 2 => new(&args[1], &args[2..]),
        Some("render") if args.len() >= 3 => render(&args[1], &args[2], &args[3..]),
        Some("import") if args.len() >= 3 => import(&args[1], &args[2], &args[3..]),
        Some("audio-devices") => audio_devices(),
        Some("audio-stress") => audio_stress(&args[1..]),
        Some("audio-soak") => audio_soak(&args[1..]),
        Some("audio-loopback") => audio_loopback(&args[1..]),
        Some("engine-bench") => engine_bench(&args[1..]),
        Some("plugins") => plugins::run(&args[1..]),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn opt<T: std::str::FromStr>(args: &[String], name: &str) -> Result<Option<T>, String> {
    match args.iter().position(|a| a == name) {
        None => Ok(None),
        Some(i) => {
            args.get(i + 1).and_then(|v| v.parse().ok()).map(Some).ok_or_else(|| format!("{name} needs a valid value"))
        }
    }
}

fn new(path: &str, args: &[String]) -> Result<(), String> {
    let mut p = Project::default();
    if let Some(bpm) = opt::<f64>(args, "--bpm")? {
        if !(MIN_BPM..=MAX_BPM).contains(&bpm) {
            return Err(format!("tempo must be between {MIN_BPM} and {MAX_BPM} BPM"));
        }
        p.tempo.bpm = bpm;
    }
    p.metronome.on = args.iter().any(|a| a == "--metronome");
    nova_project::save(&p, Path::new(path)).map_err(|e| e.to_string())
}

/// Adds a track holding the file as a clip starting at bar N (default 1).
fn import(project: &str, file: &str, args: &[String]) -> Result<(), String> {
    let path = Path::new(project);
    let mut p = nova_project::load(path).map_err(|e| format!("{project}: {e}"))?;
    let abs = std::fs::canonicalize(file).map_err(|e| format!("{file}: {e}"))?;
    let info = nova_io::decode::probe(&abs)?;
    let bar = opt::<i64>(args, "--bar")?.unwrap_or(1);
    let at = p.meter.from_bar_beat(bar, 1, 1);
    let t = nova_core::edit::add_track(&mut p, nova_core::arrangement::TrackKind::Audio, None);
    let asset = nova_core::arrangement::Asset {
        path: abs.to_string_lossy().into_owned(),
        rate: info.rate,
        channels: info.channels,
        frames: info.frames,
    };
    let name = abs.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    nova_core::edit::import_audio(&mut p, t, asset, at, &name).ok_or("cannot place the clip")?;
    nova_project::save(&p, path).map_err(|e| e.to_string())?;
    println!("{name}: {} Hz, {} channels, {} frames, at bar {bar}", info.rate, info.channels, info.frames);
    Ok(())
}

fn render(project: &str, out: &str, args: &[String]) -> Result<(), String> {
    let p = nova_project::load(Path::new(project)).map_err(|e| format!("{project}: {e}"))?;
    let rate = opt::<u32>(args, "--rate")?.unwrap_or(48_000);
    let block = opt::<usize>(args, "--block")?.unwrap_or(512);
    let bars = opt::<i64>(args, "--bars")?.unwrap_or(8);
    let end = p.meter.from_bar_beat(bars + 1, 1, 1);
    let frames = p.tempo.sample_at(end, rate).max(0) as usize;
    let (mut library, errors) = nova_io::library::load_all(&p, rate);
    for (id, e) in errors {
        eprintln!("file {id:?} left out: {e}");
    }
    // Kept until the end: the plug-ins live as long as it does.
    let rack = plugins::rack_for(&p, rate, args)?;
    library.hosted = rack.hosted().clone();
    library.bases = rack.bases(&p);
    let opts = nova_engine::plan::RenderOptions {
        edge_fades: !args.iter().any(|a| a == "--no-edge-fades"),
        ..Default::default()
    };
    let samples = nova_engine::offline::render_with(&p, &library, opts, block, Ticks::ZERO, frames);
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(out, spec).map_err(|e| format!("{out}: {e}"))?;
    for s in samples {
        w.write_sample(s).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())?;
    println!("{out}: {frames} frames at {rate} Hz ({bars} bars)");
    Ok(())
}

/// What the audio settings offer, driver by driver.
fn audio_devices() -> Result<(), String> {
    use nova_io::audio;
    println!("default driver: {}", audio::host_info(None)?.name);
    for host in audio::hosts() {
        let info = match audio::host_info(Some(&host)) {
            Ok(i) => i,
            Err(e) => {
                println!("{host}: {e}");
                continue;
            }
        };
        println!("{host}");
        println!("  outputs, default {:?}: {:#?}", info.default_output, info.outputs);
        println!("  inputs, default {:?}: {:#?}", info.default_input, info.inputs);
    }
    Ok(())
}

fn audio_stress(args: &[String]) -> Result<(), String> {
    use nova_engine::plan::{PlanUpdate, RenderPlan};
    use nova_engine::realtime::{Command, engine};
    use nova_io::audio::{self, AudioSettings};
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    let cycles = opt::<usize>(args, "--cycles")?.unwrap_or(20);
    let project = Project::default();
    // Every (driver, rate, buffer) combination this machine offers.
    let mut configs = Vec::new();
    for host in audio::hosts() {
        let base = AudioSettings { host: Some(host.clone()), ..Default::default() };
        let Ok(caps) = audio::device_caps(&base) else { continue };
        for &rate in caps.rates.iter().filter(|r| [44_100, 48_000].contains(*r)) {
            let buffers: Vec<Option<u32>> = match caps.buffer {
                Some((lo, hi)) => [128u32, 256, 1024].iter().map(|b| Some((*b).clamp(lo, hi))).collect(),
                None => vec![None],
            };
            for b in buffers {
                configs.push(AudioSettings {
                    host: Some(host.clone()),
                    rate: Some(rate),
                    buffer: b,
                    ..Default::default()
                });
            }
        }
    }
    if configs.is_empty() {
        return Err("no audio output to test".into());
    }
    println!("{} configurations", configs.len());
    let mut position = Ticks::ZERO;
    let mut held = None;
    for i in 0..cycles {
        let s = &configs[i % configs.len()];
        drop(held.take());
        let mut handle_slot = None;
        let out = audio::open(s, |rate| {
            let (mut eng, mut h) = engine(PlanUpdate::fresh(RenderPlan::compile(&project, rate)));
            eng.restore(&nova_engine::render::Status { playing: true, position, ..Default::default() });
            h.collect();
            handle_slot = Some(h);
            eng
        })
        .map_err(|e| format!("cycle {i} {s:?}: {e}"))?;
        let mut h = handle_slot.ok_or("engine not created")?;
        std::thread::sleep(Duration::from_millis(100));
        let before = h.status().song_sample;
        std::thread::sleep(Duration::from_millis(300));
        let st = h.status();
        let advanced = st.song_sample - before;
        println!(
            "cycle {i:>2}: {:<5} {:>6} Hz buffer {:>5} (callback {:>4}) | position {} -> {} | advanced {advanced} frames{}",
            out.host,
            out.rate,
            out.buffer.map_or("auto".into(), |b| b.to_string()),
            out.frames.load(Relaxed),
            project.meter.to_bar_beat(position),
            project.meter.to_bar_beat(st.position),
            if out.failed.load(Relaxed) { " | DEVICE ERROR" } else { "" }
        );
        if !st.playing || advanced <= 0 {
            return Err(format!("cycle {i}: the transport did not advance"));
        }
        position = st.position;
        let _ = h.send(Command::Resume);
        held = Some((out, h));
    }
    println!("{cycles} reopenings without a crash, transport kept its position");
    Ok(())
}

/// Forty warped tracks, sixteen instruments that play all the time, effects on every one, two
/// returns and envelopes that move.
fn big_song(rate: u32) -> (Project, nova_engine::plan::Library) {
    use nova_core::arrangement::{Asset, DeviceKind, TrackKind};
    use nova_core::automation::{Envelope, ParamId, Point};
    use nova_core::edit;
    use nova_core::native::{Model, Native};
    use nova_core::notes::Note;
    use nova_core::project::TickRange;
    use nova_core::warp::WarpMode;
    use nova_engine::audio_data::AudioData;
    use std::sync::Arc;

    let bars = 64;
    let mut p = Project::default();
    let mut lib = nova_engine::plan::Library { rate, ..Default::default() };
    let frames = rate as usize * 16;
    let hit = rate as usize / 4;
    let sound: Vec<f32> = (0..frames)
        .map(|i| (i as f32 * 0.03).sin() * 0.05 * (-((i % hit) as f32) / (hit as f32 / 6.0)).exp())
        .collect();
    let data = Arc::new(AudioData { rate, frames, channels: vec![sound] });
    let sounds = Arc::new(nova_dsp::analysis::Analysis::build(&data.channels, rate));
    let device = |p: &mut Project, t, m| {
        edit::insert_device(p, t, usize::MAX, DeviceKind::Native(Box::new(Native::new(m))));
    };
    let returns: Vec<_> = (0..2).filter_map(|_| edit::add_return(&mut p)).collect();
    for (r, m) in returns.iter().zip([Model::Reverb, Model::Delay]) {
        device(&mut p, *r, m);
    }
    for k in 0..56 {
        let audio = k < 40;
        let t = edit::add_track(&mut p, if audio { TrackKind::Audio } else { TrackKind::Midi }, None);
        if audio {
            let mode = [WarpMode::Beats, WarpMode::Tones, WarpMode::Complex, WarpMode::RePitch][k % 4];
            for i in 0..bars / 8 {
                let asset = Asset { path: "soak".into(), rate, channels: 1, frames: frames as i64 };
                let at = Ticks::quarters(i * 32);
                if let Some(id) = edit::import_audio(&mut p, t, asset, at, "soak") {
                    let map = edit::song_map(&p, id);
                    edit::set_warp(&mut p, id, map, mode);
                }
            }
        } else {
            device(&mut p, t, Model::Synth);
            let range = TickRange { start: Ticks::ZERO, len: Ticks::quarters(bars * 4) };
            if let Some(c) = edit::add_midi_clip(&mut p, t, range) {
                let step = Ticks::beat(16);
                let note = |i: i64| Note::new(40 + ((i * 7 + k as i64) % 36) as u8, Ticks(step.0 * i), step, 90);
                edit::edit_midi(&mut p, c, |m| m.put((0..bars * 16).map(note)));
            }
        }
        device(&mut p, t, Model::Eq);
        device(&mut p, t, Model::Compressor);
        if let Some(t) = edit::track_mut(&mut p, t) {
            t.mixer.volume_db = -20.0;
            returns.iter().for_each(|r| {
                t.mixer.sends.insert(*r, -12.0);
            });
            let points = (0..bars * 2).map(|i| Point::new(Ticks::quarters(i * 2), 0.3 + 0.3 * (i % 2) as f64));
            t.automation.insert(ParamId::Pan, Envelope::new(points.collect(), false));
        }
    }
    p.tempo.bpm = 123.0;
    (p.loop_on, p.loop_brace) = (true, TickRange { start: Ticks::ZERO, len: Ticks::quarters(bars * 4) });
    // Heard by nobody, worked out all the same.
    std::sync::Arc::make_mut(&mut p.main).mixer.volume_db = f32::NEG_INFINITY;
    lib.analysis.extend(p.assets.keys().map(|id| (*id, sounds.clone())));
    lib.files.extend(p.assets.keys().map(|id| (*id, data.clone())));
    (p, lib)
}

/// Plays a big song on the real device, silently, and counts what goes wrong.
fn audio_soak(args: &[String]) -> Result<(), String> {
    use nova_engine::plan::{PlanUpdate, RenderOptions, RenderPlan};
    use nova_engine::realtime::{Command, engine};
    use nova_io::audio::{self, AudioSettings, InputDevice};
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    let minutes = opt::<u64>(args, "--minutes")?.unwrap_or(60);
    let settings = AudioSettings {
        host: opt(args, "--driver")?,
        output: opt(args, "--output")?,
        input: if args.iter().any(|a| a == "--no-input") { InputDevice::None } else { InputDevice::Default },
        buffer: Some(opt(args, "--buffer")?.unwrap_or(512)),
        ..Default::default()
    };
    let mut slot = None;
    let out = audio::open(&settings, |rate| {
        let (p, lib) = big_song(rate);
        let (eng, h) = engine(PlanUpdate::fresh(RenderPlan::compile_with(&p, rate, &lib, RenderOptions::default())));
        slot = Some(h);
        eng
    })?;
    let mut h = slot.ok_or("engine not created")?;
    std::thread::sleep(Duration::from_secs(1));
    h.send(Command::Play(Ticks::ZERO));
    std::thread::sleep(Duration::from_secs(1));
    let before = out.xruns.load(Relaxed);
    let (start, clock) = (Instant::now(), h.status().clock);
    println!("{} at {} Hz, blocks of {}, {minutes} min", out.device, out.rate, out.frames.load(Relaxed));
    println!("output latency {:.1} ms", f64::from(out.declared_latency_us.load(Relaxed)) / 1e3);
    let mut most = 0;
    for m in 1..=minutes {
        let (mut top, mut sum, mut n) = (0, 0u64, 0u64);
        while start.elapsed() < Duration::from_secs(m * 60) {
            std::thread::sleep(Duration::from_millis(5));
            let load = out.load.load(Relaxed);
            if load > 1000 && load != top {
                eprintln!("at {:.2} s: a block took {:.0} %", start.elapsed().as_secs_f64(), f64::from(load) / 10.0);
            }
            (top, sum, n) = (load.max(top), sum + u64::from(load), n + 1);
            h.collect();
        }
        most = most.max(top);
        let st = h.status();
        // Samples played, against the clock on the wall.
        let due = start.elapsed().as_secs_f64() * f64::from(out.rate);
        let late = (due - (st.clock - clock) as f64) / f64::from(out.rate) * 1e3;
        let xruns = out.xruns.load(Relaxed) - before;
        let mean = sum as f64 / n.max(1) as f64 / 10.0;
        println!("{m:>3} min: load {mean:.1} %, {:.1} % at most, {xruns} dropouts, {late:+.1} ms", top as f64 / 10.0);
        if !st.playing || out.failed.load(Relaxed) {
            return Err("the audio stopped".into());
        }
    }
    let xruns = out.xruns.load(Relaxed) - before;
    println!("{minutes} min, {xruns} dropouts, load {:.1} % at most", most as f64 / 10.0);
    if xruns > 0 { Err(format!("{xruns} dropouts")) } else { Ok(()) }
}

/// Plays a click, records it with the real streams and tells where it lands.
fn audio_loopback(args: &[String]) -> Result<(), String> {
    use nova_core::arrangement::{Asset, TrackKind};
    use nova_core::edit;
    use nova_core::mixer::Input;
    use nova_engine::audio_data::AudioData;
    use nova_engine::capture::Log;
    use nova_engine::plan::{Library, PlanUpdate, RenderOptions, RenderPlan};
    use nova_engine::realtime::{Command, engine};
    use nova_io::audio::{self, AudioSettings};
    use nova_io::tape::{Setup, Tape};
    use std::sync::Arc;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    let settings = AudioSettings { rate: opt(args, "--rate")?, ..Default::default() };
    let mut slot = None;
    let mut click = 0;
    let out = audio::open(&settings, |rate| {
        let mut p = Project::default();
        let mut lib = Library { rate, ..Default::default() };
        click = rate as usize;
        let mut sound = vec![0.0; click * 2];
        sound[click] = 0.8;
        let played = edit::add_track(&mut p, TrackKind::Audio, None);
        let asset = Asset { path: "click".into(), rate, channels: 1, frames: sound.len() as i64 };
        edit::import_audio(&mut p, played, asset, Ticks::ZERO, "click");
        let data = Arc::new(AudioData { rate, frames: sound.len(), channels: vec![sound] });
        let sounds = Arc::new(nova_dsp::analysis::Analysis::build(&data.channels, rate));
        lib.analysis.extend(p.assets.keys().map(|id| (*id, sounds.clone())));
        lib.files.extend(p.assets.keys().map(|id| (*id, data.clone())));
        let armed = edit::add_track(&mut p, TrackKind::Audio, None);
        if let Some(t) = edit::track_mut(&mut p, armed) {
            t.routing.input = Input::External { first: 0, stereo: false };
            t.mixer.arm = true;
        }
        let (eng, h) = engine(PlanUpdate::fresh(RenderPlan::compile_with(&p, rate, &lib, RenderOptions::default())));
        slot = Some(h);
        eng
    })?;
    let mut h = slot.ok_or("engine not created")?;
    if let Some(e) = &out.input_error {
        return Err(e.clone());
    }
    let input = out.input.as_ref().ok_or("no audio input")?;
    println!("{} -> {} at {} Hz", out.device, input.device, out.rate);
    let dir = std::env::temp_dir().join(format!("nova-loopback-{}", std::process::id()));
    let packets = h.take_tape().ok_or("the engine has no tape")?;
    let mut tape = Tape::start(packets, out.rate, Setup { dir: dir.clone(), ..Default::default() });
    // Time to wire the ports, and for the dates to settle.
    std::thread::sleep(Duration::from_secs(opt(args, "--wait")?.unwrap_or(2)));
    h.send(Command::Record(true));
    h.send(Command::Play(Ticks::ZERO));
    std::thread::sleep(Duration::from_secs(2));
    h.send(Command::Record(false));
    std::thread::sleep(Duration::from_millis(500));
    let mut log = Log::default();
    while let Some(e) = h.next_logged() {
        log.push(e);
    }
    let round_trip = out.round_trip.load(Relaxed);
    let blocks = (out.frames.load(Relaxed), input.frames.load(Relaxed));
    let xruns = out.xruns.load(Relaxed);
    drop((out, h));
    tape.close();
    let reels = tape.lock().reels();
    let reel = reels.first().ok_or("nothing was written")?;
    let pass = log.take_passes(i64::MAX).into_iter().next().ok_or("nothing was recorded")?;
    let sound = nova_io::decode::decode(&reel.path)?;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    println!("blocks {blocks:?}, round trip {round_trip} samples, {} lost, {xruns} dropouts", reel.missing);
    let at = sound.channels[0].iter().position(|x| x.abs() > 0.1).ok_or("the click did not come back")?;
    let landed = reel.clock - reel.late + at as i64 - pass.clock + pass.song;
    println!("click played at {click}, recorded at {landed}: {:+} samples", landed - click as i64);
    Ok(())
}

/// Time per block of a project where every track plays a warped clip, in one thread and with
/// the helpers, at the pace of a real device.
fn engine_bench(args: &[String]) -> Result<(), String> {
    use nova_core::arrangement::{Asset, TrackKind};
    use nova_core::edit;
    use nova_core::warp::WarpMode;
    use nova_engine::audio_data::AudioData;
    use nova_engine::plan::{Library, PlanUpdate, RenderOptions, RenderPlan};
    use nova_engine::pool::{HelperSetup, Pool};
    use nova_engine::render::Renderer;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let tracks = opt::<usize>(args, "--tracks")?.unwrap_or(64);
    let block = opt::<usize>(args, "--block")?.unwrap_or(128).max(1);
    let modes = WarpMode::ALL;
    let mode = modes[opt::<usize>(args, "--mode")?.unwrap_or(3).min(modes.len() - 1)];
    let rate = 48_000u32;
    let frames = rate as usize * 20;
    let mut p = Project::default();
    let mut lib = Library { rate, ..Default::default() };
    let tone: Vec<f32> = (0..frames).map(|i| (i as f32 * 0.03).sin() * 0.01).collect();
    let data = Arc::new(AudioData { rate, frames, channels: vec![tone] });
    for _ in 0..tracks {
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let asset = Asset { path: "bench".into(), rate, channels: 1, frames: frames as i64 };
        if let Some(id) = edit::import_audio(&mut p, t, asset, Ticks::ZERO, "bench") {
            let map = edit::song_map(&p, id);
            edit::set_warp(&mut p, id, map, mode);
        }
    }
    if let Some(beats) = opt::<i64>(args, "--cut")? {
        // Clips that start while the song plays.
        let all = p.lane_ids();
        (1..32 / beats.max(1)).for_each(|i| edit::split(&mut p, &all, Ticks::quarters(i * beats)));
    }
    p.tempo.bpm = 97.0;
    let sounds = Arc::new(nova_dsp::analysis::Analysis::build(&data.channels, rate));
    lib.analysis.extend(p.assets.keys().map(|id| (*id, sounds.clone())));
    lib.files.extend(p.assets.keys().map(|id| (*id, data.clone())));
    let setup = Arc::new(nova_io::audio::RealTime { rate });
    println!("{tracks} tracks in {mode:?}, blocks of {block}");
    let period = Duration::from_secs_f64(block as f64 / rate as f64);
    for helped in [false, true] {
        let mut r =
            Renderer::new(PlanUpdate::fresh(RenderPlan::compile_with(&p, rate, &lib, RenderOptions::default())));
        if helped {
            r.set_pool(Pool::new(setup.clone()));
            std::thread::sleep(Duration::from_millis(200));
        }
        r.play(Ticks::ZERO);
        let mut buf = vec![0.0f32; block * 2];
        let blocks = rate as usize * 5 / block;
        let mut times = Vec::with_capacity(blocks);
        // Only the callback's work is real-time, as in the application.
        let setup = setup.clone();
        let work = move || {
            if !setup.start() {
                println!("no real-time priority");
            }
            // The start is measured apart.
            let start = Instant::now();
            nova_dsp::denormals::flush_to_zero(|| r.process(&mut buf, 2));
            println!("first block: {:.2} ms", start.elapsed().as_secs_f64() * 1e3);
            std::thread::sleep(Duration::from_millis(50));
            let mut overload = nova_io::audio::Overload::default();
            for _ in 0..blocks {
                if !overload.render() {
                    overload.record(0, period.as_micros() as i64);
                    std::thread::sleep(period);
                    continue;
                }
                let start = Instant::now();
                nova_dsp::denormals::flush_to_zero(|| r.process(&mut buf, 2));
                let t = start.elapsed();
                overload.record(t.as_micros() as i64, period.as_micros() as i64);
                times.push(t);
                std::thread::sleep(period.saturating_sub(t));
            }
            times
        };
        let mut times = std::thread::spawn(work).join().map_err(|_| "the audio thread stopped")?;
        let skipped = blocks - times.len();
        times.sort_unstable();
        let share = |q: f64| {
            let t = times[((times.len() - 1) as f64 * q) as usize];
            100.0 * t.as_secs_f64() / period.as_secs_f64()
        };
        let name = if helped { "helpers" } else { "alone  " };
        println!(
            "{name}: p50 {:.1} %, p99 {:.1} %, max {:.1} % of the period, {skipped} silent blocks",
            share(0.5),
            share(0.99),
            share(1.0)
        );
    }
    Ok(())
}
