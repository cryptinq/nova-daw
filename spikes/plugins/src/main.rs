//! Throwaway spike: VST3 hosting with `vst3-host` 0.12.
//!
//! spike-plugins scan [DIR]            crash-safe discovery (one probe process per bundle), timed
//! spike-plugins bench [DIR] [--lsp N] every class, each in its own child process: load, activate
//!                                     all buses, process 1 s, check NaN, save and restore state
//! spike-plugins one PATH CLASS_ID     the per-class test (run by `bench`)
//! spike-plugins classes PATH          list the classes of a bundle as `class_id\tname\tcategory`

mod vst2;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use vst3_host::audio::{BusDirection, MediaType};
use vst3_host::midi::MidiChannel;
use vst3_host::{Vst3Host, discovery};

const RATE: f64 = 48_000.0;
const BLOCK: usize = 512;
const TIMEOUT: Duration = Duration::from_secs(60);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = || PathBuf::from(args.get(1).filter(|a| !a.starts_with("--")).map_or("/usr/lib/vst3", String::as_str));
    match args.first().map(String::as_str) {
        Some("scan") => scan(&dir()),
        Some("bench") => {
            let lsp = args.iter().position(|a| a == "--lsp").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()).unwrap_or(7);
            let host_ok = bench(&dir(), lsp);
            exit_below(host_ok, min_arg(&args));
        }
        Some("one") => std::process::exit(match one(Path::new(&args[1]), &args[2]) {
            Ok(summary) => {
                println!("OK\t{summary}");
                0
            }
            Err((stage, e)) => {
                println!("FAIL\t{stage}\t{e}");
                1
            }
        }),
        Some("params") => {
            let mut host = Vst3Host::builder().sample_rate(RATE).block_size(BLOCK).build().expect("host");
            let pl = host.load_plugin_class(Path::new(&args[1]), &args[2]).expect("load");
            for p in pl.get_parameters().expect("params") {
                let shown = pl.format_parameter(p.id, p.value).unwrap_or_default();
                println!("{:>6} {:<24} {:.4}  {shown}", p.id, p.name, p.value);
            }
            println!("layout {:?}", pl.audio_bus_layout());
        }
        Some("flat") => {
            // Same plugin through the flat (non-bus) processing path, silent input.
            let mut host = Vst3Host::builder().sample_rate(RATE).block_size(BLOCK).build().expect("host");
            let mut pl = host.load_plugin_class(Path::new(&args[1]), &args[2]).expect("load");
            pl.start_processing().expect("start");
            let mut buf = vst3_host::AudioBuffers {
                inputs: vec![vec![0.0; BLOCK]; 1],
                outputs: vec![vec![0.0; BLOCK]; 1],
                sample_rate: RATE,
                block_size: BLOCK,
            };
            let mut bad = 0;
            for _ in 0..10 {
                pl.process_audio(&mut buf).expect("process");
                bad += buf.outputs.iter().flatten().filter(|s| !s.is_finite()).count();
            }
            println!("flat path: {bad} non-finite samples in 10 blocks; first outputs {:?}", &buf.outputs[0][..4]);
        }
        Some("editor") => editor(Path::new(&args[1]), &args[2], args.get(3).and_then(|n| n.parse().ok()).unwrap_or(20)),
        Some("vst2one") => std::process::exit(match vst2::one(Path::new(&args[1])) {
            Ok(summary) => {
                println!("OK\t{summary}");
                0
            }
            Err((stage, e)) => {
                println!("FAIL\t{stage}\t{e}");
                1
            }
        }),
        Some("vst2bench") => {
            let dir = PathBuf::from(args.get(1).filter(|a| !a.starts_with("--")).map_or("/usr/lib/vst", String::as_str));
            let libs = vst2::libraries(&dir);
            let mut passed = 0;
            let mut failures = Vec::new();
            let mut defects = Vec::new();
            for lib in &libs {
                let p = lib.to_string_lossy().to_string();
                let (ok, out) = child(&["vst2one", &p]);
                let res = out.lines().last().unwrap_or("FAIL\tcrash\tprocess died without a report").to_string();
                if ok {
                    passed += 1;
                } else if res.starts_with("FAIL\tnan") {
                    defects.push(format!("{}: {}", file_name(lib), res.replacen("FAIL\t", "", 1)));
                } else {
                    failures.push(format!("{}: {}", file_name(lib), res.replacen("FAIL\t", "", 1)));
                }
                println!("{:<36} {}", file_name(lib), res.replace('\t', "  "));
            }
            let host_ok = passed + defects.len();
            println!("\n{passed} / {n} VST2 libraries pass everything; {host_ok} / {n} pass the host checks", n = libs.len());
            for f in &failures {
                println!("  host failure  {f}");
            }
            for f in &defects {
                println!("  plug-in defect  {f}");
            }
            exit_below(host_ok, min_arg(&args));
        }
        Some("classes") => match discovery::list_plugin_classes(Path::new(&args[1])) {
            Ok(fc) => {
                for c in fc.classes.iter().filter(|c| c.category == "Audio Module Class") {
                    println!("{}\t{}\t{}", c.class_id, c.name, c.sub_categories.join("|"));
                }
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        },
        _ => eprintln!("usage: spike-plugins scan|bench|one|classes ..."),
    }
}

fn bundles(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "vst3")).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn scan(dir: &Path) {
    let paths = bundles(dir);
    let t = Instant::now();
    let report = discovery::discover_plugins_safe(&[dir.to_path_buf()], Duration::from_secs(20));
    if let Some(err) = &report.error {
        println!("scan error: {err}");
    }
    println!(
        "{} bundles scanned in {:.2} s: {} described, {} skipped",
        paths.len(),
        t.elapsed().as_secs_f64(),
        report.plugins.len(),
        report.skipped.len()
    );
    for s in &report.skipped {
        println!("  skipped {}", s.path().display());
    }
}

/// Runs `self <args>` with a timeout; returns (exit ok, stdout).
fn child(args: &[&str]) -> (bool, String) {
    let exe = std::env::current_exe().expect("current exe");
    let mut c = Command::new(exe).args(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("spawn");
    let start = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut o) = c.stdout.take() {
                    use std::io::Read;
                    let _ = o.read_to_string(&mut out);
                }
                return (status.success(), out);
            }
            Ok(None) if start.elapsed() > TIMEOUT => {
                let _ = c.kill();
                let _ = c.wait();
                return (false, "FAIL\ttimeout\tno answer within 60 s".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return (false, format!("FAIL\twait\t{e}")),
        }
    }
}

fn min_arg(args: &[String]) -> usize {
    args.iter().position(|a| a == "--min").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()).unwrap_or(0)
}

fn exit_below(host_ok: usize, min: usize) {
    if host_ok < min {
        println!("FAILED: {host_ok} pass the host checks, at least {min} required");
        std::process::exit(1);
    }
}

/// Returns how many classes pass the host checks (load, process, restore); a plug-in whose own
/// output is non-finite passes them but is reported as a plug-in defect.
fn bench(dir: &Path, lsp_limit: usize) -> usize {
    let mut lsp_taken = 0;
    let (mut tried, mut passed) = (0, 0);
    let mut failures = Vec::new();
    let mut defects = Vec::new();
    for path in bundles(dir) {
        let p = path.to_string_lossy().to_string();
        let (ok, out) = child(&["classes", &p]);
        if !ok {
            println!("{:<40} bundle refused (class listing crashed or failed)", file_name(&path));
            failures.push(format!("{}: class listing", file_name(&path)));
            continue;
        }
        let is_lsp = file_name(&path).starts_with("lsp");
        for line in out.lines() {
            let mut f = line.split('\t');
            let (Some(id), Some(name)) = (f.next(), f.next()) else { continue };
            if is_lsp {
                if lsp_taken >= lsp_limit {
                    continue;
                }
                lsp_taken += 1;
            }
            tried += 1;
            let (ok, res) = child(&["one", &p, id]);
            let res = res.lines().last().unwrap_or("FAIL\tcrash\tprocess died without a report").to_string();
            if ok {
                passed += 1;
            } else if res.starts_with("FAIL\tnan") {
                defects.push(format!("{name}: {}", res.replacen("FAIL\t", "", 1)));
            } else {
                failures.push(format!("{name}: {}", res.replacen("FAIL\t", "", 1)));
            }
            println!("{:<40} {}", name, res.replace('\t', "  "));
        }
    }
    let host_ok = passed + defects.len();
    println!("\n{passed} / {tried} classes pass everything; {host_ok} / {tried} pass the host checks");
    for f in &failures {
        println!("  host failure  {f}");
    }
    for f in &defects {
        println!("  plug-in defect  {f}");
    }
    host_ok
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

type Stage = (&'static str, String);

fn one(path: &Path, class_id: &str) -> Result<String, Stage> {
    let e = |stage: &'static str| move |err: vst3_host::Error| (stage, err.to_string());
    let mut host = Vst3Host::builder().sample_rate(RATE).block_size(BLOCK).build().map_err(e("host"))?;
    let mut plugin = host.load_plugin_class(path, class_id).map_err(e("load"))?;
    let instrument = plugin.info().category.contains("Instrument");

    // Activate every audio bus, side-chains included, before processing starts.
    let layout = plugin.audio_bus_layout().map_err(e("layout"))?;
    for (i, b) in layout.inputs.iter().enumerate() {
        if !b.active {
            plugin.set_bus_active(MediaType::Audio, BusDirection::Input, i as i32, true).map_err(e("bus"))?;
        }
    }
    for (i, b) in layout.outputs.iter().enumerate() {
        if !b.active {
            plugin.set_bus_active(MediaType::Audio, BusDirection::Output, i as i32, true).map_err(e("bus"))?;
        }
    }
    if std::env::var_os("PUSH_PARAMS").is_some() {
        // Send every parameter's current value once, as some hosts do at first process.
        for p in plugin.get_parameters().map_err(e("params"))? {
            plugin.set_parameter(p.id, p.value).map_err(e("push"))?;
        }
    }
    plugin.reserve_output_parameters(16, 64).map_err(e("reserve"))?;
    plugin.capture_parameter_edits(64).map_err(e("capture"))?;
    plugin.start_processing().map_err(e("start"))?;

    let mut buffers = plugin.create_bus_audio_buffers(BLOCK).map_err(e("buffers"))?;
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let silent = std::env::var_os("SILENT").is_some();
    let mut peak = 0.0f32;
    let mut bad: Vec<usize> = Vec::new();
    let blocks = (RATE as usize).div_ceil(BLOCK);
    for b in 0..blocks {
        for bus in &mut buffers.inputs {
            for ch in &mut bus.channels {
                for s in ch.iter_mut() {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    *s = if silent { 0.0 } else { ((seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.2 };
                }
            }
        }
        if instrument && b == 0 {
            plugin.send_midi_note(60, 100, MidiChannel::Ch1).map_err(e("midi"))?;
        }
        if instrument && b == blocks / 2 {
            plugin.send_midi_note_off(60, MidiChannel::Ch1).map_err(e("midi"))?;
        }
        plugin.process_bus_audio(&mut buffers).map_err(e("process"))?;
        for bus in &buffers.outputs {
            for ch in &bus.channels {
                for &s in ch {
                    if !s.is_finite() {
                        if bad.last() != Some(&b) {
                            bad.push(b);
                        }
                    } else {
                        peak = peak.max(s.abs());
                    }
                }
            }
        }
    }
    if !bad.is_empty() {
        return Err((
            "nan",
            format!("non-finite samples in {} of {blocks} blocks (first {}, last {})", bad.len(), bad[0], bad[bad.len() - 1]),
        ));
    }
    let latency = plugin.latency_samples();
    let state = plugin.save_state().map_err(e("save"))?;
    let params: Vec<(u32, f64)> = plugin.get_parameters().map_err(e("params"))?.iter().map(|p| (p.id, p.value)).collect();
    plugin.stop_processing().map_err(e("stop"))?;
    drop(plugin);

    let mut fresh = host.load_plugin_class(path, class_id).map_err(e("reload"))?;
    fresh.load_state(&state).map_err(e("restore"))?;
    let restored: Vec<(u32, f64)> = fresh.get_parameters().map_err(e("params"))?.iter().map(|p| (p.id, p.value)).collect();
    let differing = params.iter().zip(&restored).filter(|(a, b)| a.0 != b.0 || (a.1 - b.1).abs() > 1e-6).count();
    if differing > 0 {
        return Err(("restore", format!("{differing} parameters differ after restoring the saved state")));
    }
    Ok(format!(
        "in {} out {} buses | latency {latency} | peak {:.1} dBFS | state {} B | {} params",
        layout.inputs.len(),
        layout.outputs.len(),
        20.0 * peak.max(1e-12).log10(),
        state.len(),
        params.len()
    ))
}

/// Opens and closes the editor `cycles` times while a paced "audio thread" processes blocks.
/// The audio thread only uses `try_lock`; a failed lock would be a block of silence.
fn editor(path: &Path, class_id: &str, cycles: usize) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};

    let mut host = Vst3Host::builder().sample_rate(RATE).block_size(BLOCK).build().expect("host");
    let mut plugin = host.load_plugin_class(path, class_id).expect("load");
    let name = plugin.info().name.clone();
    plugin.reserve_output_parameters(16, 64).expect("reserve");
    plugin.capture_parameter_edits(64).expect("capture");
    plugin.start_processing().expect("start");
    let mut buffers = plugin.create_bus_audio_buffers(BLOCK).expect("buffers");
    let link = plugin.control_link().expect("control link");
    let plugin = Arc::new(Mutex::new(plugin));

    let stop = Arc::new(AtomicBool::new(false));
    let (blocks, missed, late, worst_us) =
        (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let audio = {
        let (plugin, stop, blocks, missed, late, worst_us) =
            (plugin.clone(), stop.clone(), blocks.clone(), missed.clone(), late.clone(), worst_us.clone());
        std::thread::spawn(move || {
            let period = Duration::from_secs_f64(BLOCK as f64 / RATE);
            let mut next = Instant::now() + period;
            let mut seed = 0x9E37_79B9u64;
            while !stop.load(Relaxed) {
                for bus in &mut buffers.inputs {
                    for ch in &mut bus.channels {
                        for s in ch.iter_mut() {
                            seed ^= seed << 13;
                            seed ^= seed >> 7;
                            seed ^= seed << 17;
                            *s = ((seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.2;
                        }
                    }
                }
                let t = Instant::now();
                match plugin.try_lock() {
                    Ok(mut p) => {
                        let _ = p.process_bus_audio(&mut buffers);
                    }
                    Err(_) => {
                        missed.fetch_add(1, Relaxed);
                    }
                }
                let took = t.elapsed();
                worst_us.fetch_max(took.as_micros() as u64, Relaxed);
                if took > period {
                    late.fetch_add(1, Relaxed);
                }
                blocks.fetch_add(1, Relaxed);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                next += period;
            }
        })
    };

    for c in 0..cycles {
        let mut window = vst3_host::PluginWindow::with_link(plugin.clone(), Some((link.clone(), name.clone())));
        if let Err(e) = window.open() {
            println!("cycle {c}: editor did not open: {e}");
            break;
        }
        let shown = Instant::now();
        let hold = if c == 0 { Duration::from_secs(4) } else { Duration::from_millis(300) };
        while shown.elapsed() < hold {
            link.service();
            link.service_run_loop();
            let _ = window.service_platform_events();
            std::thread::sleep(Duration::from_millis(16));
        }
        window.close();
    }
    stop.store(true, Relaxed);
    let _ = audio.join();
    println!(
        "{name}: {cycles} open/close cycles | {} blocks processed | {} lock misses | {} blocks over budget | worst block {} us (budget {} us)",
        blocks.load(Relaxed),
        missed.load(Relaxed),
        late.load(Relaxed),
        worst_us.load(Relaxed),
        (BLOCK as f64 / RATE * 1e6) as u64
    );
}
