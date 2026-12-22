//! Tempo of synthetic drum loops.

use nova_dsp::analysis::{mono, rises, transients};
use nova_dsp::beats::{Accents, Bars, bars, is_loop, loop_bars, tempo};

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[(self.next() * all.len() as f64) as usize]
    }
}

/// Kick, snare and hats over one bar of sixteenths, `x` loud and `-` soft.
const STYLES: [[&str; 3]; 8] = [
    ["x...x...x...x...", "....x.......x...", "..x...x...x...x."],
    ["x.......x.x.....", "....x.......x...", "x.-.x.-.x.-.x.-."],
    ["x.........x.....", "....x.......x..-", "x.x.x.x.x.x.x.x."],
    ["x.x.......xx....", "....x..-.-..x..-", "x.x.x.x.x.x.x.x."],
    ["x..x..x.x.......", "....x.......x...", "x-x-x-x-x-x-x-x-"],
    ["x.......x.......", "....x.......x...", "................"],
    ["x...x...x...x..x", "............x...", "x-x-x-x-x-x-x-x-"],
    ["x.....x.........", "....x.......x...", "x...x...x...x..."],
];

/// A loop of whole bars at a tempo.
fn drum_loop(r: &mut Random, bpm: f64, bars: usize, style: usize, rate: u32) -> Vec<f32> {
    let sixteenth = f64::from(rate) * 15.0 / bpm;
    drums(r, &|i| i * sixteenth, bars, style, rate)
}

/// Whole bars whose sixteenths are at the frames `due`.
fn drums(r: &mut Random, due: &dyn Fn(f64) -> f64, bars: usize, style: usize, rate: u32) -> Vec<f32> {
    let frames = due(bars as f64 * 16.0).round() as usize;
    let mut x = vec![0.0f32; frames];
    let swing = r.pick(&[0.0, 0.0, 0.1, 0.2]);
    let bass = r.next() < 0.5;
    let tau = std::f64::consts::TAU;
    for i in 0..bars * 16 {
        let late = if i % 2 == 1 { swing } else { 0.0 };
        let shake = if i == 0 { 0.0 } else { (r.next() - 0.5) * 0.006 * f64::from(rate) };
        let at = (due(i as f64 + late) + shake).max(0.0) as usize;
        for (k, row) in STYLES[style].iter().enumerate() {
            let hit = row.as_bytes()[i % 16];
            // Some hits are left out, and a few are added.
            if hit == b'.' && r.next() > 0.03 || hit != b'.' && i > 0 && r.next() < 0.05 {
                continue;
            }
            let loud = if hit == b'x' { 0.7 + 0.3 * r.next() } else { 0.25 + 0.2 * r.next() };
            for (n, out) in x[at.min(frames)..].iter_mut().take(rate as usize / 4).enumerate() {
                let t = n as f64 / f64::from(rate);
                let noise = r.next() * 2.0 - 1.0;
                let v = match k {
                    0 => (tau * (50.0 * t + 5.0 * (1.0 - (-t * 35.0).exp()))).sin() * (-t * 14.0).exp() * 0.8,
                    1 => ((tau * 190.0 * t).sin() * 0.4 + noise * 0.6) * (-t * 20.0).exp() * 0.7,
                    _ => noise * (-t * 70.0).exp() * 0.25,
                };
                *out += (v * loud) as f32;
            }
        }
        if bass && i % 4 == 0 {
            let hz = r.pick(&[41.2, 49.0, 55.0, 65.4]);
            for (n, out) in
                x[at.min(frames)..].iter_mut().take((due(i as f64 + 3.5) - due(i as f64)) as usize).enumerate()
            {
                let t = n as f64 / f64::from(rate);
                *out += ((tau * hz * t).sin() * (t * 200.0).min(1.0) * 0.15) as f32;
            }
        }
    }
    x
}

fn right(seed: u64, count: usize, report: bool) -> usize {
    let mut r = Random(seed);
    (0..count)
        .filter(|i| {
            let bpm = 70.0 + 100.0 * r.next();
            let (bars, style, rate) = (r.pick(&[1, 2, 4]), i % STYLES.len(), r.pick(&[44_100, 48_000]));
            let x = drum_loop(&mut r, bpm, bars, style, rate);
            let frames = x.len();
            let found =
                loop_bars(&Accents::new(&rises(&mono(&[x]), rate), rate), frames as f64 / f64::from(rate), 4.0, 120.0);
            let ok = found.is_some_and(|f| (f.1 - bpm).abs() < 0.1);
            if !ok && report {
                println!("{bpm:.1} BPM, {bars} bars, style {style}: {found:?}");
            }
            ok
        })
        .count()
}

#[test]
fn tempo_of_fifty_loops() {
    let n = right(0x5EED_CAFE, 50, true);
    assert!(n >= 45, "{n} of 50");
}

/// Long: run by hand when the measure changes.
#[test]
#[ignore = "statistics over many loops"]
fn tempo_of_many_loops() {
    for seed in 1..=4 {
        println!("{} of 200", right(seed * 7_919, 200, seed == 1));
    }
}

fn follow(x: Vec<f32>, rate: u32) -> Option<Bars> {
    let starts = transients(std::slice::from_ref(&x), rate);
    let a = Accents::new(&rises(&x, rate), rate);
    bars(&a, &starts, 4, 0.0, tempo(&a, 0.0, f64::MAX)?, false)
}

#[test]
fn a_steady_song_has_its_exact_tempo_and_bars() {
    let mut r = Random(77);
    let mut wrong = Vec::new();
    for (bpm, style, lead) in [
        (124.0, 0, 0.0),
        (128.0, 0, 1.7),
        (97.3, 1, 0.4),
        (90.0, 2, 3.0),
        (140.0, 0, 0.0),
        (112.52, 4, 0.9),
        (105.0, 3, 0.2),
    ] {
        let rate = 44_100;
        let (first, step) = (lead * f64::from(rate), f64::from(rate) * 15.0 / bpm);
        let x = drums(&mut r, &|i| first + i * step, 20, style, rate);
        let found = follow(x, rate);
        let ok = found.as_ref().is_some_and(|f| {
            let at = f.at.iter().filter(|b| {
                let bar = (*b - first) / step / 16.0;
                (bar - bar.round()).abs() * step * 16.0 < 0.01 * f64::from(rate)
            });
            f.steady.is_some_and(|b| (b - bpm).abs() < 0.03) && at.count() == f.at.len() && f.at.len() >= 18
        });
        if !ok {
            wrong.push((bpm, style, found.map(|f| (f.steady, f.at.len(), (f.at[0] - first) / step / 16.0))));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_song_that_speeds_up_is_followed() {
    let mut r = Random(5);
    let rate = 48_000;
    // From 100 to 112 BPM in forty bars.
    let period = |i: f64| f64::from(rate) * 15.0 / (100.0 + 12.0 * i / 640.0);
    let mut due = vec![0.0];
    for i in 0..700 {
        due.push(due[i] + period(i as f64));
    }
    let at = |i: f64| due[i as usize] + i.fract() * period(i);
    let x = drums(&mut r, &at, 40, 1, rate);
    let found = follow(x, rate).unwrap();
    assert!(found.steady.is_none());
    let far: Vec<f64> = found
        .at
        .iter()
        .map(|b| (0..=40).map(|k| (at(f64::from(k) * 16.0) - b).abs()).fold(f64::MAX, f64::min) / f64::from(rate))
        .collect();
    let worst = far.iter().copied().fold(0.0, f64::max);
    assert!(worst < 0.02 && found.at.len() >= 38, "{worst} {}", found.at.len());
}

#[test]
fn isolated_sounds_are_not_loops() {
    let mut r = Random(9);
    let seconds =
        |x: &[f32]| transients(&[x.to_vec()], 48_000).iter().map(|t| *t as f64 / 48_000.0).collect::<Vec<_>>();
    let x = drum_loop(&mut r, 110.0, 2, 1, 48_000);
    assert!(is_loop(&seconds(&x), 110.0));
    assert!(!is_loop(&seconds(&x[..12_000]), 110.0), "one kick");
    // Sounds at any time, like speech.
    assert!(!is_loop(&[0.0, 0.31, 0.77, 1.16, 1.4, 1.97, 2.23, 2.9], 110.0));
}

/// Long: run by hand when the measure changes.
#[test]
#[ignore = "statistics over many songs"]
fn tempo_of_many_songs() {
    let mut r = Random(3 * 104_729);
    let rate = 44_100;
    let right = (0..64)
        .filter(|i| {
            let bpm = (70.0 + 100.0 * r.next()).round();
            let (first, step) = (r.next() * 2.0 * f64::from(rate), f64::from(rate) * 15.0 / bpm);
            let x = drums(&mut r, &|i| first + i * step, 16, i % 8, rate);
            let found = follow(x, rate);
            found.is_some_and(|f| f.steady.is_some_and(|b| (b - bpm).abs() < 0.05))
        })
        .count();
    println!("{right} of 64");
    assert!(right >= 50, "{right} of 64");
}
