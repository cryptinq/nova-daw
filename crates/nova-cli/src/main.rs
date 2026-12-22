//! Headless rendering and test benches.
//!
//! nova-cli new PROJECT [--bpm N] [--metronome]
//! nova-cli render PROJECT OUT.wav [--rate HZ] [--block FRAMES] [--bars N]
//! nova-cli audio-stress [--cycles N]   reopen the output with other drivers, rates and buffer
//!                                      sizes while the transport runs (silent)
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use nova_core::project::Project;
use nova_core::time::{MAX_BPM, MIN_BPM, Ticks};

const USAGE: &str = "\
usage:
  nova-cli new PROJECT [--bpm N] [--metronome]
  nova-cli render PROJECT OUT.wav [--rate HZ] [--block FRAMES] [--bars N] [--no-edge-fades]
  nova-cli import PROJECT AUDIO_FILE [--bar N]
  nova-cli audio-stress [--cycles N]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("new") if args.len() >= 2 => new(&args[1], &args[2..]),
        Some("render") if args.len() >= 3 => render(&args[1], &args[2], &args[3..]),
        Some("import") if args.len() >= 3 => import(&args[1], &args[2], &args[3..]),
        Some("audio-stress") => audio_stress(&args[1..]),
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
    let (library, errors) = nova_io::library::load_all(&p, rate);
    for (id, e) in errors {
        eprintln!("file {id:?} left out: {e}");
    }
    let opts = nova_engine::plan::RenderOptions { edge_fades: !args.iter().any(|a| a == "--no-edge-fades") };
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

fn audio_stress(args: &[String]) -> Result<(), String> {
    use nova_engine::plan::RenderPlan;
    use nova_engine::realtime::{Command, engine};
    use nova_io::audio::{self, AudioSettings};
    use std::sync::Arc;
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
                configs.push(AudioSettings { host: Some(host.clone()), output: None, rate: Some(rate), buffer: b });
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
            let (mut eng, mut h) = engine(Arc::new(RenderPlan::compile(&project, rate)), audio::MAX_FRAMES);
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
