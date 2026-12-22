//! Warp modes Complex and Complex Pro: a phase vocoder. The only one that keeps something from
//! one block to the next. It reads ahead, so that its latency is never heard.

use std::sync::Arc;

use signalsmith_stretch::Stretch;

use crate::line::{Line, Turn};
use crate::voice::Source;

/// Above this, partials shift instead of scaling: it keeps the brightness.
const TONALITY_HZ: f32 = 8_000.0;
/// Least number of frames taken at once.
const INPUT: usize = 1 << 14;

/// What a stretched clip plays.
#[derive(Debug, Clone)]
pub struct Stretching {
    /// Frames taken in since the start of the clip, jumps left out, by sample.
    pub taken: Line,
    /// Where they are in the file: (count, frame) from which they follow each other.
    pub pieces: Arc<[(i64, i64)]>,
    pub turn: Turn,
    /// Complex Pro: share of the formants that stay in place, and how finely they are followed.
    pub formants: Option<(f32, f32)>,
}

impl Stretching {
    /// `path`: the frame due at each sample.
    pub fn new(path: &Line, turn: Turn, formants: Option<(f32, f32)>) -> Stretching {
        let p = path.points();
        let mut taken = vec![(p[0].0, 0.0)];
        let mut pieces = vec![(0, p[0].1.round() as i64)];
        let mut count = 0.0;
        for k in 1..p.len() {
            let ((i0, f0), (i1, f1)) = (p[k - 1], p[k]);
            if i1 == i0 {
                pieces.push((count as i64, f1.round() as i64));
                continue;
            }
            count += f1 - f0;
            if p.get(k + 1).is_some_and(|q| q.0 == i1) {
                // Whole at the jumps, so that both sides agree.
                count = count.round();
            }
            taken.push((i1, count));
        }
        Stretching { taken: Line::new(taken), pieces: pieces.into(), turn, formants }
    }

    /// Adds the frames counted from `a` to `b` to `into`.
    fn gather(&self, src: &Source, a: i64, b: i64, into: &mut [Vec<f32>; 2]) {
        let mut k = self.pieces.partition_point(|p| p.0 <= a).max(1) - 1;
        let mut at = a;
        while at < b {
            let (count, frame) = self.pieces[k];
            let until = self.pieces.get(k + 1).map_or(b, |p| p.0.min(b));
            for (c, data) in [src.left, src.right].into_iter().enumerate() {
                let get = |i: i64| usize::try_from(frame + i - count).ok().and_then(|i| data.get(i));
                into[c].extend((at..until).map(|i| get(i).copied().unwrap_or(0.0)));
            }
            at = until.max(at);
            k += 1;
        }
    }
}

/// A running vocoder, for one clip at a time.
#[derive(Debug)]
pub struct Stretcher {
    inner: Stretch,
    rate: f32,
    interval: usize,
    ahead_in: i64,
    ahead_out: i64,
    /// What it plays, and the sample of the song that comes next.
    playing: Option<(u64, i64)>,
    /// Samples to run before the output is settled.
    left: usize,
    /// Pass that used it last.
    used: u64,
    /// Samples since the last block started.
    phase: usize,
    /// Most frames taken at once.
    room: usize,
    input: [Vec<f32>; 2],
    scrap: [Vec<f32>; 2],
}

impl Stretcher {
    /// Allocates: not for the audio thread.
    pub fn new(rate: u32) -> Stretcher {
        let block = (f64::from(rate) * 0.12) as usize;
        let interval = (f64::from(rate) * 0.03) as usize;
        let inner = Stretch::new(block, interval, true, 1);
        Stretcher {
            rate: rate as f32,
            interval,
            ahead_in: inner.input_latency() as i64,
            ahead_out: inner.output_latency() as i64,
            inner,
            playing: None,
            left: 0,
            used: 0,
            phase: 0,
            room: INPUT.max(interval * 6),
            input: [0, 1].map(|_| Vec::with_capacity(INPUT.max(interval * 6))),
            scrap: [0, 1].map(|_| vec![0.0; interval]),
        }
    }

    /// Whether it is ready to play, or getting ready for, clip `key` at sample `song`.
    fn follows(&self, key: u64, song: i64) -> bool {
        self.playing == Some((key, song))
    }

    fn count(&self, s: &Stretching, i: i64, near: &mut usize) -> i64 {
        s.taken.at((i + self.ahead_out) as f64, near).0.round() as i64 + self.ahead_in
    }

    /// Samples to run before the first one that is right.
    fn warm_up(&self) -> usize {
        2 * self.ahead_out as usize
    }

    /// Starts over, to play from sample `i` of the clip once it has warmed up.
    fn start(&mut self, s: &Stretching, src: &Source, i: i64) {
        self.inner.reset();
        self.phase = 0;
        self.left = self.warm_up();
        let from = i - self.left as i64;
        let mut near = 1;
        let count = self.count(s, from, &mut near);
        let speed = s.taken.at((from + self.ahead_out) as f64, &mut near).1;
        for c in &mut self.input {
            c.clear();
        }
        let before = (self.interval * 5) as i64;
        s.gather(src, count - before, count, &mut self.input);
        self.inner.seek([&self.input[0], &self.input[1]], speed);
    }

    /// Runs up to `most` samples of what is left before sample `i` of the clip.
    fn warm(&mut self, s: &Stretching, src: &Source, i: i64, most: usize) {
        let mut scrap = std::mem::take(&mut self.scrap);
        let mut todo = self.left.min(most);
        while todo > 0 {
            let n = todo.min(self.interval);
            let [l, r] = &mut scrap;
            self.advance(s, src, i - self.left as i64, [&mut l[..n], &mut r[..n]]);
            self.left -= n;
            todo -= n;
        }
        self.scrap = scrap;
    }

    fn advance(&mut self, s: &Stretching, src: &Source, from: i64, out: [&mut [f32]; 2]) {
        let [l, r] = out;
        let (mut near, mut turned) = (1, 1);
        let mut done = 0;
        while done < l.len() {
            let i = from + done as i64;
            if self.phase == 0 {
                let ratio = s.turn.at((i + self.ahead_out) as f64, &mut turned).1;
                self.inner.set_transpose(ratio as f32, TONALITY_HZ / self.rate);
                match s.formants {
                    // What is not kept follows the pitch.
                    Some((kept, order)) if kept > 0.0 => {
                        self.inner.set_formants((ratio as f32).powf(1.0 - kept), true, 1.0 / order.max(1.0));
                    }
                    _ => self.inner.set_formants(1.0, false, 0.0),
                }
            }
            let mut n = (l.len() - done).min(self.interval - self.phase);
            let a = self.count(s, i, &mut near);
            let mut b = self.count(s, i + n as i64, &mut near);
            while (b - a) as usize > self.room && n > 1 {
                n = n.div_ceil(2);
                b = self.count(s, i + n as i64, &mut near);
            }
            for c in &mut self.input {
                c.clear();
            }
            s.gather(src, a, b.min(a + self.room as i64), &mut self.input);
            let input = [&self.input[0][..], &self.input[1][..]];
            self.inner.process(input, [&mut l[done..done + n], &mut r[done..done + n]]);
            self.phase = (self.phase + n) % self.interval;
            done += n;
        }
    }

    /// Plays a clip from its sample `from`.
    fn render(&mut self, s: &Stretching, src: &Source, at: At, out: [&mut [f32]; 2]) {
        if !self.follows(at.key, at.song) {
            self.start(s, src, at.from);
        }
        self.warm(s, src, at.from, usize::MAX);
        self.playing = Some((at.key, at.song + out[0].len() as i64));
        self.advance(s, src, at.from, out);
    }
}

/// A place in a clip.
#[derive(Debug, Clone, Copy)]
pub struct At {
    /// Of the clip: the same from one plan to the next.
    pub key: u64,
    /// Sample of the song.
    pub song: i64,
    /// Sample of the clip.
    pub from: i64,
}

/// Warming up, a vocoder runs this many times as fast as it will play.
const HURRY: usize = 2;

/// The vocoders of one track: those that play, and those that get ready for what comes.
#[derive(Debug, Default)]
pub struct Stretchers {
    all: Vec<Stretcher>,
    pass: u64,
}

impl Stretchers {
    /// Allocates: not for the audio thread.
    pub fn new(rate: u32) -> Stretchers {
        // A clip, its neighbour in a crossfade, and where the song loops to.
        Stretchers { all: (0..3).map(|_| Stretcher::new(rate)).collect(), pass: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// To call before each block: those that the last two did not use are free.
    pub fn next_pass(&mut self) {
        self.pass += 1;
    }

    /// How long before a clip its vocoder must start to get ready.
    pub fn notice(&self) -> i64 {
        self.all.first().map_or(0, |s| (s.warm_up() / HURRY) as i64 + 1_024)
    }

    fn pick(&mut self, at: At) -> Option<&mut Stretcher> {
        let ready = self.all.iter().position(|s| s.follows(at.key, at.song));
        let i = ready.or_else(|| (0..self.all.len()).min_by_key(|&i| self.all[i].used))?;
        self.all[i].used = self.pass;
        Some(&mut self.all[i])
    }

    /// Does a part of what it takes to play a clip from `at`, for `n` samples that go by.
    pub fn prepare(&mut self, s: &Stretching, src: &Source, at: At, n: usize) {
        let pass = self.pass;
        // Never one that plays.
        let free = self.all.iter().any(|s| s.follows(at.key, at.song) || s.used + 1 < pass);
        let Some(v) = self.pick(at).filter(|_| free) else { return };
        if !v.follows(at.key, at.song) {
            v.start(s, src, at.from);
            v.playing = Some((at.key, at.song));
        }
        v.warm(s, src, at.from, n * HURRY);
    }

    pub fn render(&mut self, s: &Stretching, src: &Source, at: At, out: [&mut [f32]; 2]) {
        match self.pick(at) {
            Some(v) => v.render(s, src, at, out),
            None => out.into_iter().for_each(|o| o.fill(0.0)),
        }
    }
}
