//! Joins the input stream of a device to its output stream (`docs/architecture.md`, « Audio »).
//!
//! The two run on their own, one before the other or not. A ring takes what comes in; the
//! output keeps one block of it in reserve and drops the rest, which would only be delay. The
//! device dates both ends, so the time between hearing a sample and playing in the same frame
//! is known, whatever the ring holds.

/// Seconds the ring can hold.
const RING_SECONDS: usize = 1;
/// The dates of some systems shake: they are averaged over this many blocks.
const AVERAGE: u32 = 256;
/// A jump larger than this is not shaking, in samples.
const JUMP: f64 = 32.0;

/// Date of a frame.
#[derive(Debug, Clone, Copy)]
struct Mark {
    frame: u64,
    captured: i64,
    /// Frames that came together.
    n: usize,
}

/// The side of the input stream.
#[derive(Debug)]
pub struct InputEnd {
    samples: rtrb::Producer<f32>,
    marks: rtrb::Producer<Mark>,
    channels: usize,
    pushed: u64,
}

/// The side of the output stream.
#[derive(Debug)]
pub struct OutputEnd {
    samples: rtrb::Consumer<f32>,
    marks: rtrb::Consumer<Mark>,
    channels: usize,
    rate: f64,
    popped: u64,
    last: Option<Mark>,
    buf: Vec<f32>,
    pulled: usize,
    lag: f64,
    averaged: u32,
    /// Blocks that came too late.
    pub missed: u32,
}

/// `most`: largest block asked for at once, in frames.
pub fn duplex(channels: usize, rate: u32, most: usize) -> (InputEnd, OutputEnd) {
    let channels = channels.max(1);
    let (sp, sc) = rtrb::RingBuffer::new(rate as usize * RING_SECONDS * channels);
    let (mp, mc) = rtrb::RingBuffer::new(4_096);
    (
        InputEnd { samples: sp, marks: mp, channels, pushed: 0 },
        OutputEnd {
            samples: sc,
            marks: mc,
            channels,
            rate: f64::from(rate),
            popped: 0,
            last: None,
            buf: vec![0.0; most * channels],
            pulled: 0,
            lag: 0.0,
            averaged: 0,
            missed: 0,
        },
    )
}

impl InputEnd {
    /// A block of the device, whose first frame was captured at this time, in nanoseconds.
    pub fn push(&mut self, data: &[f32], captured: i64) {
        // Nobody reads: the output is not running yet.
        if self.samples.slots() < data.len() || self.marks.is_full() {
            return;
        }
        let n = data.len() / self.channels;
        let _ = self.marks.push(Mark { frame: self.pushed, captured, n });
        for x in &data[..n * self.channels] {
            let _ = self.samples.push(*x);
        }
        self.pushed += n as u64;
    }
}

impl OutputEnd {
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// What the last [`OutputEnd::pull`] took.
    pub fn block(&self) -> &[f32] {
        &self.buf[..self.pulled]
    }

    /// Takes the frames to play with a block that is heard at this time, in nanoseconds:
    /// silence when they are late.
    pub fn pull(&mut self, frames: usize, heard: i64) {
        let frames = frames.min(self.buf.len() / self.channels);
        let reserve = self.last.map_or(frames, |m| m.n);
        let there = self.samples.slots() / self.channels;
        let excess = there.saturating_sub(frames + reserve);
        self.skip(excess);
        // Late: a whole block is left to come, or the next ones would be late as well.
        let n = if there < frames { 0 } else { frames };
        while let Ok(m) = self.marks.peek()
            && m.frame <= self.popped
        {
            self.last = Some(*m);
            let _ = self.marks.pop();
        }
        if let Some(m) = self.last.filter(|_| n > 0) {
            let captured = m.captured as f64 + (self.popped - m.frame) as f64 * 1e9 / self.rate;
            let lag = (heard as f64 - captured) * self.rate / 1e9;
            if excess > 0 || (lag - self.lag).abs() > JUMP {
                self.averaged = 0;
            }
            self.averaged = (self.averaged + 1).min(AVERAGE);
            self.lag += (lag - self.lag) / f64::from(self.averaged);
        }
        for x in &mut self.buf[..n * self.channels] {
            *x = self.samples.pop().unwrap_or(0.0);
        }
        self.buf[n * self.channels..frames * self.channels].fill(0.0);
        self.popped += n as u64;
        if n < frames && self.last.is_some() {
            self.missed += 1;
            // What follows comes later than before.
            self.averaged = 0;
        }
        self.pulled = frames * self.channels;
    }

    fn skip(&mut self, frames: usize) {
        for _ in 0..frames * self.channels {
            let _ = self.samples.pop();
        }
        self.popped += frames as u64;
    }

    /// From the sound that comes in to the sound that goes out in the same frame, in samples.
    pub fn lag(&self) -> i64 {
        self.lag.round() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device at 48 kHz that numbers the frames it captures. Checks that the lag tells which
    /// one comes with each block.
    fn run(input: usize, output: usize, input_late: i64, output_late: i64, first: i64) -> u32 {
        let (mut i, mut o) = duplex(1, 48_000, 4_096);
        let ns = |frames: i64| frames * 1_000_000_000 / 48_000;
        let (mut in_at, mut out_at) = (first, 0i64);
        let mut wrong = 0;
        while out_at < 48_000 {
            if in_at <= out_at {
                // Frames captured until `input_late` before now.
                let start = in_at - input as i64 - input_late;
                let block: Vec<f32> = (0..input as i64).map(|k| (start + k) as f32).collect();
                i.push(&block, ns(start));
                in_at += input as i64;
            } else {
                let heard = out_at + output_late;
                o.pull(output, ns(heard));
                let got = o.block()[0];
                // Settled after the first blocks.
                if out_at > 12_000 {
                    wrong += u32::from(heard - got as i64 != o.lag());
                }
                out_at += output as i64;
            }
        }
        assert_eq!(wrong, 0, "{input} {output}");
        o.missed
    }

    #[test]
    fn the_lag_is_exact_whatever_the_blocks_and_their_order() {
        for (input, output) in [(128, 128), (512, 128), (128, 512), (441, 480)] {
            for first in [0, 1, 64] {
                assert!(run(input, output, 97, 211, first) < 8);
            }
        }
    }
}
