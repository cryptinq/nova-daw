//! The plug-in bench: what is installed, whether each one works, whether projects reload.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use nova_core::arrangement::{Asset, DeviceId, DeviceKind, TrackKind};
use nova_core::edit;
use nova_core::midi::Message;
use nova_core::plugin::Plugin;
use nova_core::project::Project;
use nova_core::time::Ticks;
use nova_engine::audio_data::AudioData;
use nova_engine::automation::ParamPoint;
use nova_engine::graph::{Block, CHUNK, Processor, Transport};
use nova_engine::live::MidiEvent;
use nova_engine::plan::{Library, RenderOptions};
use nova_plugins::catalog::{self, Catalog, Entry, Scan};
use nova_plugins::instance::Instance;
use nova_plugins::rack::{Rack, Trouble};

use crate::opt;

const RATE: u32 = 48_000;
/// Marks the answer of a child process among what the plug-in prints.
const ANSWER: &str = "nova-answer ";

fn installed(args: &[String]) -> Result<Catalog, String> {
    let file = catalog::default_file();
    let known = match &file {
        Some(f) if !args.iter().any(|a| a == "--rescan") => Catalog::load(f),
        _ => Catalog::default(),
    };
    let mut folders = catalog::system_folders();
    if let Some(dir) = opt::<PathBuf>(args, "--folder")? {
        folders.extend(nova_plugins::formats().iter().map(|f| (*f, dir.clone())));
    }
    let next = known.scan(&Scan { folders, retry: Vec::new() }, &AtomicBool::new(false), &|n, of, p| {
        eprintln!("{n}/{of} {}", p.display())
    });
    if let Some(f) = &file {
        next.save(f).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok(next)
}

/// The plug-ins of a project, ready for an offline render. Those that are missing are named
/// and pass the audio unchanged.
pub fn rack_for(p: &Project, rate: u32, args: &[String]) -> Result<Rack, String> {
    let mut rack = Rack::default();
    if p.all_tracks().flat_map(|t| t.devices()).any(|d| d.plugin().is_some()) {
        rack.sync(p, &installed(args)?, rate);
        for d in p.all_tracks().flat_map(|t| t.devices()) {
            if let (Some(plugin), Some(t)) = (d.plugin(), rack.trouble(d.id)) {
                eprintln!("{} left out: {t:?}", plugin.id.name);
            }
        }
        rack.configure(rate, true)?;
    }
    Ok(rack)
}

pub fn run(args: &[String]) -> Result<(), String> {
    if let Some(i) = args.iter().position(|a| a == "--one") {
        let (mode, entry) = args.get(i + 1).zip(args.get(i + 2)).ok_or("--one needs a mode and an entry")?;
        let entry: Entry = serde_json::from_str(entry).map_err(|e| e.to_string())?;
        let answer = match mode.as_str() {
            "smoke" => smoke(&entry),
            "offsets" => offsets(&entry),
            _ => editors(&entry, opt::<usize>(args, "--cycles")?.unwrap_or(10)),
        };
        println!("\n{ANSWER}{}", serde_json::to_string(&answer).map_err(|e| e.to_string())?);
        return Ok(());
    }
    let all = installed(args)?;
    for (path, why) in all.failures() {
        println!("set aside: {}: {why:?}", path.display());
    }
    let mut entries = all.entries();
    if let Some(name) = opt::<String>(args, "--only")? {
        entries.retain(|e| e.id.name.contains(&name));
    }
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("--smoke") {
        each(&entries, "smoke", args)?;
    }
    if has("--editors") {
        each(&entries, "editors", args)?;
    }
    if has("--offsets") {
        entries.retain(|e| !e.instrument);
        each(&entries, "offsets", args)?;
    }
    if has("--reload") {
        reload(&all)?;
    }
    if !["--smoke", "--reload", "--editors", "--offsets"].iter().any(|m| has(m)) {
        for e in &entries {
            let kind = if e.instrument { "instrument" } else { "effect" };
            println!("{} {kind:<10} {} ({}) {}", e.id.format.name(), e.id.name, e.id.vendor, e.version);
        }
        println!("{} plug-ins", entries.len());
    }
    Ok(())
}

/// Reference plug-ins that fail by themselves, in any host: (bench, start of the name, cause).
const KNOWN: [(&str, &str, &str); 7] = [
    ("smoke", "Multi-Sampler", "silent until a sound file is chosen in its window"),
    ("smoke", "Sampler", "silent until a sound file is chosen in its window"),
    ("smoke", "ZamEQ2", "divides 0 by 0 at its default settings; Nova cuts it"),
    ("smoke", "ProM", "refuses the state it saved"),
    ("smoke", "ZamAutoSat", "refuses the state it saved"),
    ("editors", "ZamEQ2", "divides 0 by 0 at its default settings; Nova cuts it"),
    ("editors", "ProM", "ends the program when a font of older systems is missing"),
];

/// Tries every plug-in in a process of its own: one that crashes does not hide the others.
fn each(entries: &[&Entry], mode: &str, args: &[String]) -> Result<(), String> {
    let (mut good, mut known, mut bad) = (0, 0, 0);
    for e in entries {
        let name = format!("{} {}", e.id.format.name(), e.id.name);
        let cause = KNOWN.iter().find(|(m, n, _)| *m == mode && e.id.name.starts_with(n)).map(|(.., c)| c);
        match (one(e, mode, args), cause) {
            (Ok(info), _) => {
                good += 1;
                println!("ok    {name}: {info}");
            }
            (Err(why), Some(cause)) => {
                known += 1;
                println!("known {name}: {why} ({cause})");
            }
            (Err(why), None) => {
                bad += 1;
                println!("FAIL  {name}: {why}");
            }
        }
    }
    println!("{mode}: {good} of {} plug-ins, {known} known exceptions, {bad} failures", entries.len());
    let min = opt::<usize>(args, "--min")?.unwrap_or(0);
    match (bad, good < min) {
        (0, false) => Ok(()),
        (0, true) => Err(format!("{mode}: at least {min} expected")),
        _ => Err(format!("{mode}: {bad} failures")),
    }
}

fn one(e: &Entry, mode: &str, args: &[String]) -> Result<String, String> {
    let text = |e: std::io::Error| e.to_string();
    let log = std::env::temp_dir().join(format!("nova-bench-{}", std::process::id()));
    let out = std::fs::File::create(&log).map_err(text)?;
    let mut cmd = Command::new(std::env::current_exe().map_err(text)?);
    cmd.args(["plugins", "--one", mode, &serde_json::to_string(e).map_err(|e| e.to_string())?]);
    if let Some(n) = opt::<usize>(args, "--cycles")? {
        cmd.args(["--cycles", &n.to_string()]);
    }
    let mut child =
        cmd.stdin(Stdio::null()).stdout(out.try_clone().map_err(text)?).stderr(out).spawn().map_err(text)?;
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(text)? {
            break s;
        }
        if start.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("still running after 180 s".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let printed = String::from_utf8_lossy(&std::fs::read(&log).map_err(text)?).into_owned();
    let _ = std::fs::remove_file(&log);
    let answer = printed.lines().rev().find_map(|l| l.strip_prefix(ANSWER));
    match answer.and_then(|a| serde_json::from_str::<Result<String, String>>(a).ok()) {
        Some(Ok(info)) if !status.success() => Err(format!("{info}, then {status} while ending")),
        Some(answer) => answer,
        None => {
            let last = printed.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default();
            Err(format!("{status}: {last}"))
        }
    }
}

/// Feeds a plug-in the way the engine does.
struct Feed {
    processor: Box<dyn Processor>,
    aux: Vec<[Vec<f32>; 2]>,
    block: usize,
    instrument: bool,
    seed: u32,
    /// Automation of the next block.
    params: Vec<ParamPoint>,
}

impl Feed {
    fn new(i: &dyn Instance, instrument: bool) -> Feed {
        let hosted = i.hosted();
        let aux = (0..hosted.extra_outputs()).map(|_| [vec![0.0; CHUNK], vec![0.0; CHUNK]]).collect();
        Feed { processor: hosted.processor(), aux, block: 0, instrument, seed: 1, params: Vec::new() }
    }

    fn noise(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1u32 << 24) as f32 * 0.4 - 0.2
    }

    /// Runs `n` blocks; the audio of the main output, left then right.
    fn run(&mut self, n: usize) -> [Vec<f32>; 2] {
        let mut out = [Vec::new(), Vec::new()];
        for _ in 0..n {
            let mut l = vec![0.0f32; CHUNK];
            if !self.instrument {
                l.iter_mut().for_each(|s| *s = self.noise());
            }
            let mut r = l.clone();
            let sample = (self.block * CHUNK) as i64;
            let position = sample as f64 / RATE as f64 * 2.0;
            // A chord every 32 blocks, let go halfway.
            let step = self.block % 32;
            let chord = |on| {
                [48u8, 60, 67].map(|key| {
                    let velocity = 100;
                    let message = if on { Message::On { key, velocity } } else { Message::Off { key, velocity } };
                    MidiEvent { offset: 7, channel: 0, message }
                })
            };
            let notes = match step {
                0 if self.instrument => chord(true).to_vec(),
                16 if self.instrument => chord(false).to_vec(),
                _ => Vec::new(),
            };
            let transport = Transport {
                playing: true,
                rate: RATE as f64,
                sample,
                position,
                bar: (position / 4.0).floor() * 4.0,
                cycle: None,
                bpm: 120.0,
                signature: (4, 4),
            };
            let params = std::mem::take(&mut self.params);
            let aux = &mut self.aux;
            let block = Block {
                sound: None,
                scale: Default::default(),
                groove: 1.0,
                side: None,
                transport,
                events: &notes,
                params: &params,
                fresh: false,
                aux,
                values: &[],
                moving: &[],
                out: &mut Vec::new(),
                meter: &Default::default(),
            };
            nova_dsp::denormals::flush_to_zero(|| self.processor.process([&mut l, &mut r], block));
            out[0].extend(l);
            out[1].extend(r);
            self.block += 1;
        }
        out
    }
}

fn peak(audio: &[Vec<f32>; 2]) -> f32 {
    audio.iter().flatten().fold(0.0, |a, s| a.max(s.abs()))
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-10).log10()
}

fn smoke(e: &Entry) -> Result<String, String> {
    let mut a = nova_plugins::load(e, RATE)?;
    let mut feed = Feed::new(&*a, e.instrument);
    let first = feed.run(94);
    a.poll();
    if a.faulty() {
        return Err("invalid samples".into());
    }
    if e.instrument && peak(&first) == 0.0 {
        return Err("silent when it receives notes".into());
    }
    let settable = |i: &dyn Instance| -> Vec<(u32, String)> {
        i.params()
            .iter()
            .filter(|p| !p.read_only && p.automatable && !p.program)
            .map(|p| (p.id, p.name.clone()))
            .collect()
    };
    for (k, (id, _)) in settable(&*a).into_iter().take(8).enumerate() {
        a.set(id, 0.25 + 0.05 * k as f64);
        a.text(id, 0.5);
    }
    feed.run(20);
    a.poll();
    if a.faulty() {
        return Err("invalid samples after parameter changes".into());
    }
    let state = a.state()?;
    let mut b = nova_plugins::load(e, RATE)?;
    b.restore(&state)?;
    let mut fb = Feed::new(&*b, e.instrument);
    fb.run(20);
    b.poll();
    let differ: Vec<String> = settable(&*a)
        .into_iter()
        .filter(|(id, _)| (a.value(*id) - b.value(*id)).abs() > 1e-3)
        .map(|(id, name)| format!("{name} {:.4} became {:.4}", a.value(id), b.value(id)))
        .collect();
    if !differ.is_empty() {
        let n = differ.len();
        return Err(format!(
            "{n} parameters not restored: {}",
            differ.into_iter().take(3).collect::<Vec<_>>().join(", ")
        ));
    }
    if b.faulty() {
        return Err("invalid samples after the state was restored".into());
    }
    let hosted = a.hosted();
    Ok(format!(
        "{} parameters, latency {}, {} extra outputs, state {} bytes, peak {:.1} dBFS{}",
        a.params().len(),
        hosted.latency(),
        hosted.extra_outputs(),
        state.0.len(),
        db(peak(&first)),
        if a.side_input() { ", side-chain" } else { "" }
    ))
}

/// Moves a parameter in the middle of a block, and looks for where the sound changes. What the
/// plug-in does with the place it is given is its own affair: only a change without any value
/// is a failure.
fn offsets(e: &Entry) -> Result<String, String> {
    const AT: usize = 300;
    let (a, b) = (nova_plugins::load(e, RATE)?, nova_plugins::load(e, RATE)?);
    let mut twins = [Feed::new(&*a, false), Feed::new(&*b, false)];
    let differ =
        |[x, y]: &[[Vec<f32>; 2]; 2]| (0..x[0].len()).find(|&i| (0..2).any(|c| (x[c][i] - y[c][i]).abs() > 1e-4));
    let mut run = |n: usize, points: [&[ParamPoint]; 2]| {
        twins.iter_mut().zip(points).for_each(|(t, p)| t.params = p.to_vec());
        [twins[0].run(n), twins[1].run(n)]
    };
    if differ(&run(40, [&[], &[]])).is_some() {
        return Ok("never sounds the same twice".into());
    }
    let late = a.hosted().latency();
    let mut found = Vec::new();
    let mut waits = None;
    for p in a.params().iter().filter(|p| !p.read_only && p.automatable && !p.program).take(24) {
        let now = a.value(p.id);
        let point = |offset| ParamPoint { offset, id: p.id, value: if now > 0.5 { 0.1 } else { 0.9 } };
        let heard = differ(&run(1, [&[], &[point(AT)]]));
        // The other one gets there too, and both settle. At its start, the change may be heard
        // where the first was not: the place was then read, and put off to the next block.
        let then = differ(&run(1, [&[], &[]]));
        run(1, [&[point(0)], &[]]);
        waits = waits.or(then.filter(|_| heard.is_none()).map(|i| (p.name.clone(), i)));
        found.extend(heard.map(|i| (p.name.clone(), i)));
        if differ(&run(200, [&[], &[]])).is_some_and(|_| differ(&run(1, [&[], &[]])).is_some()) {
            break;
        }
    }
    let exact = found.iter().find(|(_, i)| *i == AT + late);
    Ok(match (exact, found.first()) {
        (Some((name, i)), _) => format!("on its sample: {name}, at {i}"),
        (None, Some((name, i))) if *i >= AT => format!("after its sample: {name}, at {i} (latency {late})"),
        (None, Some((name, i))) => format!("for the whole block: {name}, at {i}"),
        _ => match waits {
            Some((name, i)) => format!("in the next block: {name}, at {i}"),
            None => "nothing heard".into(),
        },
    })
}

/// Opens and closes the editor while another thread processes at the pace of a device. A
/// block refused because the interface held the plug-in would be a hole in the sound.
fn editors(e: &Entry, cycles: usize) -> Result<String, String> {
    let mut a = nova_plugins::load(e, RATE)?;
    if !a.has_editor() {
        return Ok("no editor".into());
    }
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let mut feed = Feed::new(&*a, false);
    let flag = stop.clone();
    let audio = std::thread::spawn(move || {
        let period = Duration::from_secs_f64(CHUNK as f64 / RATE as f64);
        let (mut blocks, mut late, mut next) = (0usize, 0usize, Instant::now());
        while !flag.load(std::sync::atomic::Ordering::Relaxed) {
            let start = Instant::now();
            feed.run(1);
            late += (start.elapsed() > period) as usize;
            blocks += 1;
            next += period;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        (blocks, late)
    });
    let mut worst = Duration::ZERO;
    let mut result = Ok(());
    for _ in 0..cycles {
        let start = Instant::now();
        result = a.open_editor(1.0, None);
        worst = worst.max(start.elapsed());
        if result.is_err() {
            break;
        }
        for _ in 0..6 {
            a.poll();
            std::thread::sleep(Duration::from_millis(16));
        }
        a.close_editor();
        a.poll();
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let (blocks, late) = audio.join().map_err(|_| "the audio thread stopped")?;
    result?;
    if a.faulty() {
        return Err("invalid samples".into());
    }
    Ok(format!("{cycles} openings, slowest {} ms, {late} late blocks of {blocks}", worst.as_millis()))
}

/// Ten effects in a project, saved, closed and opened again: both renders must match.
fn reload(all: &Catalog) -> Result<(), String> {
    let mut p = Project::default();
    let frames = RATE as usize * 4;
    let mut seed = 7u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 * 0.2 - 0.1
    };
    let channels = (0..2).map(|_| (0..frames).map(|_| noise()).collect()).collect();
    let audio = std::sync::Arc::new(AudioData { rate: RATE, frames, channels });
    let mut used = 0;
    let mut left_out = Vec::new();
    for e in all.entries().into_iter().filter(|e| !e.instrument) {
        if used == 10 {
            break;
        }
        // Reverbs and choruses often draw random numbers: only those that repeat themselves.
        if !repeats(e) {
            left_out.push(e.id.name.clone());
            continue;
        }
        let t = edit::add_track(&mut p, TrackKind::Audio, None);
        let asset = Asset { path: "noise".into(), rate: RATE, channels: 2, frames: frames as i64 };
        edit::import_audio(&mut p, t, asset, Ticks::ZERO, &e.id.name).ok_or("cannot place the clip")?;
        let kind = DeviceKind::Plugin(Box::new(Plugin::new(e.id.clone(), false)));
        edit::insert_device(&mut p, t, 0, kind).ok_or("cannot insert the plug-in")?;
        used += 1;
    }
    if used < 10 {
        return Err(format!("only {used} effects repeat themselves, ten needed (not: {})", left_out.join(", ")));
    }
    let ids: Vec<DeviceId> = p.all_tracks().flat_map(|t| t.devices()).map(|d| d.id).collect();
    let mut rack = Rack::default();
    rack.sync(&p, all, RATE);
    // Moves parameters in the document, then lets the plug-ins save themselves.
    for id in &ids {
        let i = rack.get(*id).ok_or_else(|| format!("{:?}", rack.trouble(*id)))?;
        let moved = moves(i);
        if let Some(plugin) = edit::device_mut(&mut p, *id).and_then(|d| d.plugin_mut()) {
            plugin.now.values.extend(moved);
        }
    }
    let render = |p: &Project, rack: &Rack| {
        let mut lib = Library { rate: RATE, hosted: rack.hosted().clone(), ..Default::default() };
        lib.files.extend(p.assets.keys().map(|id| (*id, audio.clone())));
        nova_engine::offline::render_with(p, &lib, RenderOptions::default(), 512, Ticks::ZERO, frames)
    };
    rack.sync(&p, all, RATE);
    // Once for nothing: the plug-ins receive their values.
    render(&p, &rack);
    let path = std::env::temp_dir().join(format!("nova-reload-{}.nova", std::process::id()));
    nova_project::save(&rack.stamp(&p), Path::new(&path)).map_err(|e| e.to_string())?;
    let open = || -> Result<(Project, Rack), String> {
        let p = nova_project::load(&path).map_err(|e| e.to_string())?;
        let mut rack = Rack::default();
        rack.sync(&p, all, RATE);
        match ids.iter().find_map(|id| rack.trouble(*id)) {
            Some(Trouble::Failed(e)) => Err(e.clone()),
            Some(Trouble::Missing) => Err("missing plug-in".into()),
            None => Ok((p, rack)),
        }
    };
    // The live instances still hold the end of the render above in their filters, which no
    // file can restore: they are compared after one second. Two reopenings, from the start.
    let gap = |x: &[f32], y: &[f32], from: usize| {
        x.iter().zip(y).skip(from * 2).fold(0.0f32, |a, (x, y)| a.max((x - y).abs()))
    };
    let settled = RATE as usize;
    let before = render(&p, &rack);
    let (q, second) = open()?;
    let after = render(&q, &second);
    let (q3, third) = open()?;
    let again = render(&q3, &third);
    let (live, twice) = (gap(&before, &after, settled), gap(&after, &again, 0));
    let peak = before.iter().fold(0.0f32, |a, s| a.max(s.abs()));
    println!("not used, their sound does not only depend on their parameters: {}", left_out.join(", "));
    println!(
        "reload: ten plug-ins, peak {:.1} dBFS, difference {:.1} dBFS, between two reopenings {:.1} dBFS",
        db(peak),
        db(live),
        db(twice)
    );
    if db(live.max(twice)) <= -120.0 {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    // One track at a time, to name who differs.
    for t in p.tracks.iter().map(|t| t.id) {
        let alone = |p: &Project| {
            let mut p = p.clone();
            let others: Vec<_> = p.tracks.iter().map(|t| t.id).filter(|i| *i != t).collect();
            edit::delete_tracks(&mut p, &others);
            p
        };
        let (x, y) = (render(&alone(&p), &rack), render(&alone(&q), &open()?.1));
        let gap = gap(&x, &y, settled);
        let name = p.track(t).map(|t| t.name.clone()).unwrap_or_default();
        let latency = |r: &Rack| p.track(t).and_then(|t| r.hosted().get(&t.chain.first()?.id)).map(|h| h.latency());
        println!("  {name}: difference {:.1} dBFS, latency {:?} then {:?}", db(gap), latency(&rack), latency(&second));
    }
    let _ = std::fs::remove_file(&path);
    Err("the reloaded project sounds different".into())
}

/// The parameters the reload bench moves, and where to.
fn moves(i: &dyn Instance) -> Vec<(u32, f64)> {
    let free = i.params().iter().filter(|p| p.automatable && !p.read_only && p.steps == 0);
    free.take(4).enumerate().map(|(k, p)| (p.id, 0.3 + 0.1 * k as f64)).collect()
}

/// Whether the sound only depends on the parameters. Two instances get the same moves; one of
/// them was first given each of its own values again, which some do not take as nothing:
/// 3 Band EQ keeps filters computed for 44.1 kHz until then.
fn repeats(e: &Entry) -> bool {
    // Both stay loaded: a library that is unloaded starts its random numbers over.
    let (Ok(mut first), Ok(mut second)) = (nova_plugins::load(e, RATE), nova_plugins::load(e, RATE)) else {
        return false;
    };
    let once = |i: &mut Box<dyn Instance>, again: bool| -> [Vec<f32>; 2] {
        if again {
            for p in i.params().to_vec().iter().filter(|p| !p.read_only) {
                i.set(p.id, i.value(p.id));
            }
        }
        for (id, v) in moves(&**i) {
            i.set(id, v);
        }
        // As long as the bench: a slow random modulation only shows after a while.
        Feed::new(&**i, false).run(375)
    };
    let (a, b) = (once(&mut first, false), once(&mut second, true));
    (0..2).all(|c| a[c].iter().zip(&b[c]).skip(RATE as usize).all(|(x, y)| (x - y).abs() < 1e-7))
}
