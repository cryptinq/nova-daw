//! Throwaway spike: real-time input -> output through JACK (PipeWire's JACK layer on Linux),
//! with two separate cpal streams joined by an `rtrb` ring, as `docs/architecture.md` prescribes.
//!
//! Modes:
//! - `loopback`: Nova's output ports are wired to Nova's input ports inside the audio graph.
//!   An impulse is emitted every half second and timed on the shared JACK clock: this measures
//!   the software round trip. The hardware latencies the server declares are reported alongside.
//! - `thru`: the system capture goes through the ring to the system playback, optionally mixed
//!   with a quiet sine (`--tone`) so that any dropout is audible. Counts xruns, ring under- and
//!   overruns and late callbacks, for the ten-minute listening test.
//!
//! Run under PipeWire with a fixed quantum, e.g.
//! `PIPEWIRE_QUANTUM=128/48000 pw-jack cargo run --release -- thru --seconds 600 --tone`.
//! Add `--mute-input` to hear only the tone (the input still flows through the ring).

use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use assert_no_alloc::assert_no_alloc;
use cpal::platform::JackHost;
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{BufferSize, StreamConfig};

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOC: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

const CHANNELS: u16 = 2;
const CLIENT: &str = "nova";

#[derive(Default)]
struct Stats {
    in_callbacks: AtomicU64,
    out_callbacks: AtomicU64,
    xruns: AtomicU64,
    other_errors: AtomicU64,
    ring_underrun_frames: AtomicU64,
    ring_overrun_frames: AtomicU64,
    late_callbacks: AtomicU64,
    max_gap_us: AtomicU64,
    declared_out_us: AtomicU64,
    declared_in_us: AtomicU64,
    impulse_out_ns: AtomicU64,
    min_fill: AtomicU64,
    trimmed_frames: AtomicU64,
    max_fill: AtomicU64,
}

struct Args {
    mode: String,
    seconds: u64,
    tone: bool,
    mute_input: bool,
    prefill: u64,
}

fn parse_args() -> Args {
    let mut it = std::env::args().skip(1);
    let mode = it.next().unwrap_or_else(|| "loopback".into());
    let mut args = Args { mode, seconds: 10, tone: false, mute_input: false, prefill: 1 };
    while let Some(a) = it.next() {
        match a.as_str() {
            "--seconds" => args.seconds = it.next().and_then(|s| s.parse().ok()).expect("--seconds N"),
            "--tone" => args.tone = true,
            "--mute-input" => args.mute_input = true,
            "--prefill" => args.prefill = it.next().and_then(|s| s.parse().ok()).expect("--prefill N"),
            other => panic!("unknown argument {other}"),
        }
    }
    assert!(matches!(args.mode.as_str(), "loopback" | "thru"), "mode: loopback | thru");
    args
}

fn main() {
    let args = parse_args();
    let loopback = args.mode == "loopback";

    let mut host = JackHost::new().expect("JACK server not reachable (run under pw-jack)");
    host.set_connect_automatically(!loopback);
    let input = host.input_device_with_name(CLIENT).expect("no JACK input");
    let output = host.output_device_with_name(CLIENT).expect("no JACK output");
    let def = output.default_output_config().expect("output config");
    let rate = def.sample_rate();
    let config = StreamConfig { channels: CHANNELS, sample_rate: rate, buffer_size: BufferSize::Default };
    let period = match def.buffer_size() {
        cpal::SupportedBufferSize::Range { min, .. } => *min,
        cpal::SupportedBufferSize::Unknown => 0,
    };
    println!("server: {rate} Hz, period {period} frames ({:.2} ms)", period as f64 * 1e3 / rate as f64);

    let stats = Arc::new(Stats::default());
    stats.min_fill.store(u64::MAX, Relaxed);
    // Ring holds interleaved stereo, prefilled with `--prefill` periods of silence.
    let (mut prod, mut cons) = rtrb::RingBuffer::<f32>::new(rate as usize * CHANNELS as usize);
    for _ in 0..(period.max(64) as usize * args.prefill as usize * CHANNELS as usize) {
        let _ = prod.push(0.0);
    }

    let err = |stats: Arc<Stats>| {
        move |e: cpal::Error| {
            if e.kind() == cpal::ErrorKind::Xrun {
                stats.xruns.fetch_add(1, Relaxed);
            } else {
                stats.other_errors.fetch_add(1, Relaxed);
            }
        }
    };

    let s = stats.clone();
    let mut in_frames: u64 = 0;
    let mut armed = true;
    let (mut rt_tx, mut rt_rx) = rtrb::RingBuffer::<i64>::new(1024);
    let in_stream = input
        .build_input_stream::<f32, _, _>(
            config.clone(),
            move |data, info| {
                assert_no_alloc(|| {
                    s.in_callbacks.fetch_add(1, Relaxed);
                    let ts = info.timestamp();
                    let cap_ns = ts.callback.as_nanos() as i64;
                    s.declared_in_us.store(
                        ts.callback.saturating_duration_since(ts.capture).as_micros() as u64,
                        Relaxed,
                    );
                    let frames = data.len() / CHANNELS as usize;
                    if loopback {
                        for f in 0..frames {
                            let v = data[f * CHANNELS as usize];
                            if armed && v > 0.25 {
                                let t = cap_ns + (f as i64 * 1_000_000_000 / rate as i64);
                                let sent = s.impulse_out_ns.load(Relaxed) as i64;
                                if sent > 0 {
                                    let _ = rt_tx.push((t - sent) * rate as i64 / 1_000_000_000);
                                }
                                armed = false;
                            } else if v < 0.05 {
                                armed = true;
                            }
                        }
                    } else {
                        let free = prod.slots();
                        let n = data.len().min(free);
                        if n < data.len() {
                            s.ring_overrun_frames.fetch_add(((data.len() - n) / CHANNELS as usize) as u64, Relaxed);
                        }
                        for &v in &data[..n] {
                            let _ = prod.push(v);
                        }
                    }
                    in_frames += frames as u64;
                });
            },
            err(stats.clone()),
            None,
        )
        .expect("input stream");

    let s = stats.clone();
    let mut out_frames: u64 = 0;
    let mut phase = 0.0f32;
    let mut last_cb: Option<Instant> = None;
    let tone = args.tone;
    let mute_input = args.mute_input;
    let prefill_frames = period.max(64) as u64 * args.prefill;
    let impulse_every = rate as u64 / 2;
    let out_stream = output
        .build_output_stream::<f32, _, _>(
            config,
            move |data, info| {
                assert_no_alloc(|| {
                    s.out_callbacks.fetch_add(1, Relaxed);
                    let now = Instant::now();
                    if let Some(prev) = last_cb {
                        let gap = now.duration_since(prev).as_micros() as u64;
                        s.max_gap_us.fetch_max(gap, Relaxed);
                        let expected = (data.len() / CHANNELS as usize) as u64 * 1_000_000 / rate as u64;
                        if gap > expected * 3 / 2 + 500 {
                            s.late_callbacks.fetch_add(1, Relaxed);
                        }
                    }
                    last_cb = Some(now);
                    let ts = info.timestamp();
                    s.declared_out_us.store(
                        ts.playback.saturating_duration_since(ts.callback).as_micros() as u64,
                        Relaxed,
                    );
                    let frames = data.len() / CHANNELS as usize;
                    if loopback {
                        data.fill(0.0);
                        for f in 0..frames {
                            if (out_frames + f as u64) % impulse_every == 0 {
                                data[f * CHANNELS as usize] = 0.5;
                                let t = ts.callback.as_nanos() as u64 + f as u64 * 1_000_000_000 / rate as u64;
                                s.impulse_out_ns.store(t, Relaxed);
                            }
                        }
                    } else {
                        // Separate streams start at different cycles: whatever exceeds this
                        // block plus the configured reserve is stale latency, drop it.
                        let target = (frames as u64 + prefill_frames) * CHANNELS as u64;
                        let excess = (cons.slots() as u64).saturating_sub(target);
                        if excess > 0 {
                            if let Ok(chunk) = cons.read_chunk(excess as usize) {
                                chunk.commit_all();
                            }
                            s.trimmed_frames.fetch_add(excess / CHANNELS as u64, Relaxed);
                        }
                        let fill = (cons.slots() / CHANNELS as usize) as u64;
                        s.min_fill.fetch_min(fill, Relaxed);
                        s.max_fill.fetch_max(fill, Relaxed);
                        let avail = cons.slots().min(data.len());
                        for (i, v) in data.iter_mut().enumerate() {
                            let x = if i < avail { cons.pop().unwrap_or(0.0) } else { 0.0 };
                            *v = if mute_input { 0.0 } else { x };
                        }
                        if avail < data.len() {
                            s.ring_underrun_frames.fetch_add(((data.len() - avail) / CHANNELS as usize) as u64, Relaxed);
                        }
                        if tone {
                            let step = std::f32::consts::TAU * 440.0 / rate as f32;
                            for f in 0..frames {
                                let x = 0.125 * phase.sin();
                                phase = (phase + step) % std::f32::consts::TAU;
                                for c in 0..CHANNELS as usize {
                                    data[f * CHANNELS as usize + c] += x;
                                }
                            }
                        }
                    }
                    out_frames += frames as u64;
                });
            },
            err(stats.clone()),
            None,
        )
        .expect("output stream");

    in_stream.play().expect("play input");
    out_stream.play().expect("play output");

    if loopback {
        // Ports appear in the graph shortly after activation: retry for up to two seconds.
        for c in 0..CHANNELS {
            // cpal's JACK backend ignores the requested client name and uses cpal_client_<pid>.
            let client = format!("cpal_client_{}", std::process::id());
            let (from, to) = (format!("{client}_out:out_{c}"), format!("{client}_in:in_{c}"));
            let linked = (0..20).any(|_| {
                let ok = Command::new("pw-link")
                    .args([&from, &to])
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if !ok {
                    std::thread::sleep(Duration::from_millis(100));
                }
                ok
            });
            if !linked {
                let ports = Command::new("pw-link").args(["-o", "-i"]).output().expect("pw-link");
                let ports = String::from_utf8_lossy(&ports.stdout);
                let ours: Vec<&str> = ports.lines().filter(|l| l.contains("cpal_client")).collect();
                panic!("cannot link {from} -> {to}; our ports: {ours:?}");
            }
        }
    }

    let start = Instant::now();
    let mut rts: Vec<i64> = Vec::new();
    let mut next_report = 10;
    while start.elapsed() < Duration::from_secs(args.seconds) {
        std::thread::sleep(Duration::from_millis(200));
        while let Ok(v) = rt_rx.pop() {
            rts.push(v);
        }
        let el = start.elapsed().as_secs();
        if el >= next_report {
            next_report += 10;
            report(&stats, el, period, rate);
        }
    }
    drop(out_stream);
    drop(in_stream);
    report(&stats, start.elapsed().as_secs(), period, rate);

    if loopback {
        // Skip the first measurements, taken while the graph settles.
        let settled: Vec<i64> = rts.iter().copied().skip(2).collect();
        if settled.is_empty() {
            println!("round trip: no impulse came back");
            std::process::exit(1);
        }
        let min = *settled.iter().min().unwrap_or(&0);
        let max = *settled.iter().max().unwrap_or(&0);
        let d_out = stats.declared_out_us.load(Relaxed);
        let d_in = stats.declared_in_us.load(Relaxed);
        println!(
            "graph round trip (out port -> in port) over {} impulses: min {min} max {max} frames ({:.2} .. {:.2} ms)",
            settled.len(),
            min as f64 * 1e3 / rate as f64,
            max as f64 * 1e3 / rate as f64
        );
        println!("declared by server: output {d_out} us, input {d_in} us");
        println!("(graph-only path; the thru path adds the ring fill reported by `thru`)");
    }
}

fn report(s: &Stats, secs: u64, period: u32, rate: u32) {
    println!(
        "[{secs:>4} s] callbacks in {} out {} | xruns {} | errors {} | ring under {} over {} frames, fill {}..{}, trimmed {} | late callbacks {} | max gap {:.2} ms (period {:.2} ms)",
        s.in_callbacks.load(Relaxed),
        s.out_callbacks.load(Relaxed),
        s.xruns.load(Relaxed),
        s.other_errors.load(Relaxed),
        s.ring_underrun_frames.load(Relaxed),
        s.ring_overrun_frames.load(Relaxed),
        s.min_fill.load(Relaxed),
        s.max_fill.load(Relaxed),
        s.trimmed_frames.load(Relaxed),
        s.late_callbacks.load(Relaxed),
        s.max_gap_us.load(Relaxed) as f64 / 1e3,
        period as f64 * 1e3 / rate as f64,
    );
}
