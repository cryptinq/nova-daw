//! Headless rendering and test benches.
//!
//! nova-cli new PROJECT [--bpm N] [--metronome]
//! nova-cli render PROJECT OUT.wav [--rate HZ] [--block FRAMES] [--bars N]
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use nova_core::project::Project;
use nova_core::time::{MAX_BPM, MIN_BPM, Ticks};

const USAGE: &str = "\
usage:
  nova-cli new PROJECT [--bpm N] [--metronome]
  nova-cli render PROJECT OUT.wav [--rate HZ] [--block FRAMES] [--bars N]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("new") if args.len() >= 2 => new(&args[1], &args[2..]),
        Some("render") if args.len() >= 3 => render(&args[1], &args[2], &args[3..]),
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

fn render(project: &str, out: &str, args: &[String]) -> Result<(), String> {
    let p = nova_project::load(Path::new(project)).map_err(|e| format!("{project}: {e}"))?;
    let rate = opt::<u32>(args, "--rate")?.unwrap_or(48_000);
    let block = opt::<usize>(args, "--block")?.unwrap_or(512);
    let bars = opt::<i64>(args, "--bars")?.unwrap_or(8);
    let end = p.meter.from_bar_beat(bars + 1, 1, 1);
    let frames = p.tempo.sample_at(end, rate).max(0) as usize;
    let samples = nova_engine::offline::render(&p, rate, block, Ticks::ZERO, frames);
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
