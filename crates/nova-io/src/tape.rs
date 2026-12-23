//! Writes the sound of the armed tracks to files (`docs/spec/10-enregistrement.md` §2).
//!
//! The audio thread sends what every armed track takes in, all the time. The writer remembers
//! the last seconds, so a take starts on its first sample even if that one came before the
//! button was seen. Headers are brought up to date several times per second: a file that is cut
//! off stays readable.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use nova_core::arrangement::TrackId;
use nova_engine::audio_data::{PEAK_BASE, Peaks};
use nova_engine::capture::{Packed, Packet};

/// Seconds remembered before a take.
const PRE_ROLL: i64 = 3;
/// A longer hole starts another file: the track was not armed.
const HOLE_SECONDS: i64 = 1;
/// Times per second the headers are written.
const HEADERS: i64 = 4;
/// WAV and AIFF files count their bytes on 32 bits.
const MOST_BYTES: i64 = 4_000_000_000;
/// Finest level of the peaks of a file being written.
const LIVE_LEVEL: usize = 5;
const LIVE_FRAMES: i64 = (PEAK_BASE << LIVE_LEVEL) as i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Bits {
    Int16,
    #[default]
    Int24,
    Float32,
}

impl Bits {
    pub const ALL: [Bits; 3] = [Bits::Int16, Bits::Int24, Bits::Float32];

    pub fn count(self) -> u16 {
        match self {
            Bits::Int16 => 16,
            Bits::Int24 => 24,
            Bits::Float32 => 32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    #[default]
    Wav,
    Aiff,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Wav, Kind::Aiff];

    fn extension(self) -> &'static str {
        match self {
            Kind::Wav => "wav",
            Kind::Aiff => "aif",
        }
    }
}

/// What samples are written to.
enum Sink {
    Wav(hound::WavWriter<BufWriter<File>>),
    Aiff { to: BufWriter<File>, rate: u32, channels: u16, bits: Bits, bytes: i64 },
}

fn failed(e: hound::Error) -> io::Error {
    match e {
        hound::Error::IoError(e) => e,
        e => io::Error::other(e),
    }
}

impl Sink {
    fn new(kind: Kind, file: File, rate: u32, channels: u16, bits: Bits) -> io::Result<Sink> {
        let to = BufWriter::new(file);
        let mut sink = match kind {
            Kind::Wav => {
                let float = bits == Bits::Float32;
                let spec = hound::WavSpec {
                    channels,
                    sample_rate: rate,
                    bits_per_sample: bits.count(),
                    sample_format: if float { hound::SampleFormat::Float } else { hound::SampleFormat::Int },
                };
                Sink::Wav(hound::WavWriter::new(to, spec).map_err(failed)?)
            }
            Kind::Aiff => Sink::Aiff { to, rate, channels, bits, bytes: 0 },
        };
        sink.flush()?;
        Ok(sink)
    }

    fn write(&mut self, x: f32, bits: Bits) -> io::Result<()> {
        // What a converter of this depth gave comes back exactly. The casts clip.
        let short = || (x * 32_768.0).round() as i16;
        let whole = || ((x * 8_388_608.0).round() as i32).clamp(-8_388_608, 8_388_607);
        match self {
            Sink::Wav(w) => match bits {
                Bits::Int16 => w.write_sample(short()),
                Bits::Int24 => w.write_sample(whole()),
                Bits::Float32 => w.write_sample(x),
            }
            .map_err(failed),
            Sink::Aiff { to, bytes, .. } => {
                *bytes += i64::from(bits.count() / 8);
                match bits {
                    Bits::Int16 => to.write_all(&short().to_be_bytes()),
                    Bits::Int24 => to.write_all(&whole().to_be_bytes()[1..]),
                    Bits::Float32 => to.write_all(&x.to_be_bytes()),
                }
            }
        }
    }

    /// Everything so far, with a header that tells it.
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Sink::Wav(w) => w.flush().map_err(failed),
            Sink::Aiff { to, rate, channels, bits, bytes } => {
                let frame = i64::from(*channels) * i64::from(bits.count() / 8);
                let (ch, frames) = (usize::from(*channels), (*bytes / frame) as usize);
                let head = crate::encode::aiff_header(ch, *rate, frames, bits.count(), *bits == Bits::Float32);
                to.seek(SeekFrom::Start(0))?;
                to.write_all(&head.ok_or_else(|| io::Error::other("too long for AIFF"))?)?;
                to.seek(SeekFrom::End(0))?;
                to.flush()
            }
        }
    }

    fn close(mut self) -> io::Result<()> {
        self.flush()?;
        match self {
            Sink::Wav(w) => w.finalize().map_err(failed),
            Sink::Aiff { mut to, bytes, .. } => {
                // Parts have an even length.
                if bytes % 2 == 1 {
                    to.write_all(&[0])?;
                }
                to.flush()
            }
        }
    }
}

/// Where the next files go.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Setup {
    pub dir: PathBuf,
    pub bits: Bits,
    pub kind: Kind,
    /// Names of the files, by track.
    pub names: HashMap<TrackId, String>,
}

/// A file, being written or done.
#[derive(Debug, Clone)]
pub struct Reel {
    pub track: TrackId,
    pub path: PathBuf,
    pub rate: u32,
    pub channels: u16,
    /// Clock of its first frame.
    pub clock: i64,
    /// Its sound belongs to what the song rendered this much earlier.
    pub late: i64,
    pub frames: i64,
    pub peaks: Arc<Peaks>,
    /// Frames that were lost and replaced by silence.
    pub missing: i64,
    pub done: bool,
}

struct Open {
    reel: Reel,
    sink: Option<Sink>,
    bits: Bits,
    /// `[min, max, sum of squares]` of each block of frames.
    bins: Vec<[f32; 4]>,
    /// Frames when the header was last written.
    header: i64,
}

impl Open {
    fn create(setup: &Setup, track: TrackId, rate: u32, clock: i64, late: i64, mono: bool) -> Result<Open, String> {
        let error = |e: &dyn std::fmt::Display| format!("{}: {e}", setup.dir.display());
        std::fs::create_dir_all(&setup.dir).map_err(|e| error(&e))?;
        let name = setup.names.get(&track).map_or("Audio", String::as_str);
        let clean: String =
            name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).collect();
        let channels = if mono { 1 } else { 2 };
        for n in 1.. {
            let path = setup.dir.join(format!("{} {n:04}.{}", clean.trim(), setup.kind.extension()));
            let file = match File::create_new(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                other => other.map_err(|e| error(&e))?,
            };
            let sink = Sink::new(setup.kind, file, rate, channels, setup.bits).map_err(|e| error(&e))?;
            let peaks = Arc::default();
            let reel = Reel { track, path, rate, channels, clock, late, frames: 0, peaks, missing: 0, done: false };
            return Ok(Open { reel, sink: Some(sink), bits: setup.bits, bins: Vec::new(), header: 0 });
        }
        Err(error(&"no free name"))
    }

    fn write(&mut self, frame: [f32; 2]) -> io::Result<()> {
        let Some(sink) = &mut self.sink else { return Ok(()) };
        let channels = self.reel.channels as usize;
        for x in &frame[..channels] {
            sink.write(*x, self.bits)?;
        }
        if self.reel.frames % LIVE_FRAMES == 0 {
            self.bins.push([f32::MAX, f32::MIN, 0.0, 0.0]);
        }
        if let Some(b) = self.bins.last_mut() {
            for x in &frame[..channels] {
                *b = [b[0].min(*x), b[1].max(*x), b[2] + x * x / channels as f32, 0.0];
            }
        }
        self.reel.frames += 1;
        if self.reel.frames - self.header >= i64::from(self.reel.rate) / HEADERS {
            self.header = self.reel.frames;
            sink.flush()?;
        }
        Ok(())
    }

    fn close(&mut self) -> io::Result<()> {
        self.reel.done = true;
        self.sink.take().map_or(Ok(()), Sink::close)
    }

    fn bytes(&self) -> i64 {
        self.reel.frames * i64::from(self.reel.channels) * i64::from(self.bits.count() / 8)
    }

    fn shown(&self) -> Reel {
        let of = |i: usize| (self.reel.frames - i as i64 * LIVE_FRAMES).clamp(1, LIVE_FRAMES) as f32;
        let rms = |(i, b): (usize, &[f32; 4])| [b[0], b[1], (b[2] / of(i)).sqrt(), 0.0];
        let mut levels = vec![Vec::new(); LIVE_LEVEL];
        levels.push(self.bins.iter().enumerate().map(rms).collect());
        Peaks::extend(&mut levels);
        Reel { peaks: Arc::new(Peaks { frames: self.reel.frames as usize, levels }), ..self.reel.clone() }
    }
}

/// Turns packets into files.
#[derive(Default)]
pub struct Writer {
    pub setup: Setup,
    rate: u32,
    /// What the tracks took in lately.
    recent: HashMap<TrackId, VecDeque<Packet>>,
    /// Clocks the take starts and ends at, as heard.
    from: Option<i64>,
    until: Option<i64>,
    files: Vec<Open>,
    failed: HashSet<TrackId>,
    ended: Option<i64>,
    error: Option<String>,
}

impl std::fmt::Debug for Writer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writer").field("setup", &self.setup).field("files", &self.files.len()).finish_non_exhaustive()
    }
}

impl Writer {
    pub fn new(rate: u32) -> Writer {
        Writer { rate, ..Default::default() }
    }

    /// Files of the last take.
    pub fn reels(&self) -> Vec<Reel> {
        self.files.iter().map(Open::shown).collect()
    }

    /// Clock at the end of the last take whose files are complete.
    pub fn ended(&self) -> Option<i64> {
        self.ended
    }

    /// What went wrong since the last call.
    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    pub fn push(&mut self, p: &Packet) {
        match p.what {
            Packed::Record(true) => {
                self.end();
                self.files.clear();
                self.failed.clear();
                (self.from, self.until) = (Some(p.clock), None);
                let recent: Vec<Packet> = self.recent.values().flatten().copied().collect();
                recent.iter().for_each(|p| self.write(p));
            }
            Packed::Record(false) => {
                if self.from.is_some() {
                    self.until = Some(p.clock);
                }
            }
            Packed::Sound { track, .. } => {
                let recent = self.recent.entry(track).or_default();
                recent.push_back(*p);
                while recent.front().is_some_and(|f| p.clock - f.clock > PRE_ROLL * i64::from(self.rate)) {
                    recent.pop_front();
                }
                self.write(p);
            }
            Packed::Tick => {
                self.recent
                    .retain(|_, r| r.back().is_some_and(|b| p.clock - b.clock <= PRE_ROLL * i64::from(self.rate)));
                let Some(until) = self.until else { return };
                if self.files.iter().all(|f| f.reel.done || p.clock >= until + f.reel.late) {
                    self.end();
                }
            }
        }
    }

    /// Closes the files of the take in progress.
    pub fn end(&mut self) {
        let Some(from) = self.from.take() else { return };
        self.ended = self.until.take().map(|u| u.max(from));
        for f in self.files.iter_mut().filter(|f| !f.reel.done) {
            if let Err(e) = f.close() {
                self.error = Some(format!("{}: {e}", f.reel.path.display()));
            }
        }
    }

    fn write(&mut self, p: &Packet) {
        let (Some(from), Packed::Sound { track, late, mono }) = (self.from, p.what) else { return };
        if self.failed.contains(&track) {
            return;
        }
        if let Err(e) = self.try_write(p, from, track, late, mono) {
            self.failed.insert(track);
            self.error = Some(e);
        }
    }

    fn try_write(&mut self, p: &Packet, from: i64, track: TrackId, late: i64, mono: bool) -> Result<(), String> {
        let open = self.files.iter().rposition(|f| f.reel.track == track && !f.reel.done);
        // The latency measured at the start holds for the whole file.
        let late = open.map_or(late, |i| self.files[i].reel.late);
        let first = (from + late - p.clock).clamp(0, p.n as i64);
        let last = self.until.map_or(p.n as i64, |u| (u + late - p.clock).clamp(0, p.n as i64));
        if first >= last {
            return Ok(());
        }
        let clock = p.clock + first;
        let fits = |f: &Open| {
            let hole = clock - f.reel.clock - f.reel.frames;
            hole < HOLE_SECONDS * i64::from(self.rate) && (f.reel.channels == 1) == mono && f.bytes() < MOST_BYTES
        };
        let i = match open {
            Some(i) if fits(&self.files[i]) => i,
            other => {
                if let Some(i) = other {
                    self.files[i].close().map_err(|e| e.to_string())?;
                }
                self.files.push(Open::create(&self.setup, track, self.rate, clock, late, mono)?);
                self.files.len() - 1
            }
        };
        let f = &mut self.files[i];
        let mut go = || {
            while f.reel.clock + f.reel.frames < clock {
                f.write([0.0; 2])?;
                f.reel.missing += 1;
            }
            p.frames[first as usize..last as usize].iter().try_for_each(|x| f.write(*x))
        };
        go().map_err(|e: io::Error| format!("{}: {e}", f.reel.path.display()))
    }
}

/// The writer and its thread.
#[derive(Debug)]
pub struct Tape {
    writer: Arc<Mutex<Writer>>,
    thread: Option<JoinHandle<()>>,
}

/// Time between two looks at the queue.
const PAUSE: Duration = Duration::from_millis(10);
/// Packets written before the interface may look in.
const BATCH: usize = 256;

impl Tape {
    /// Writes what the engine sends until the engine is gone.
    pub fn start(mut packets: rtrb::Consumer<Packet>, rate: u32, setup: Setup) -> Tape {
        let writer = Arc::new(Mutex::new(Writer { setup, ..Writer::new(rate) }));
        let shared = writer.clone();
        let work = move || {
            loop {
                let gone = packets.is_abandoned();
                let mut some = false;
                {
                    let mut w = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    for _ in 0..BATCH {
                        let Ok(p) = packets.pop() else { break };
                        some = true;
                        w.push(&p);
                    }
                    if gone && !some {
                        return w.end();
                    }
                }
                if !some {
                    std::thread::sleep(PAUSE);
                }
            }
        };
        let thread = std::thread::Builder::new().name("nova-tape".into()).spawn(work).ok();
        Tape { writer, thread }
    }

    pub fn lock(&self) -> MutexGuard<'_, Writer> {
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the last files. The engine must be gone.
    pub fn close(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: TrackId = TrackId(1);

    fn setup(name: &str, bits: Bits) -> Setup {
        let dir = std::env::temp_dir().join(format!("nova-tape-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Setup { dir, bits, kind: Kind::Wav, names: [(T, "1-Audio/L".to_owned())].into() }
    }

    fn sound(clock: i64, late: i64) -> Packet {
        let mut p = Packet::new(clock, Packed::Sound { track: T, late, mono: false });
        p.n = 128;
        for (i, f) in p.frames.iter_mut().enumerate() {
            *f = [((clock + i as i64) % 1_000) as f32 / 1_000.0, -0.5];
        }
        p
    }

    fn feed(w: &mut Writer, from: i64, to: i64, late: i64) {
        for c in (from..to).step_by(128) {
            w.push(&sound(c, late));
            w.push(&Packet::new(c + 128, Packed::Tick));
        }
    }

    #[test]
    fn a_take_has_its_first_and_its_last_sample() {
        for (bits, kind) in Bits::ALL.into_iter().flat_map(|b| Kind::ALL.map(|k| (b, k))) {
            let setup = Setup { kind, ..setup(&format!("ends{}{kind:?}", bits.count()), bits) };
            let mut w = Writer { setup, ..Writer::new(48_000) };
            feed(&mut w, 0, 12_800, 300);
            // Seen late: the take began at 10 000, heard 300 samples behind.
            w.push(&Packet::new(10_000, Packed::Record(true)));
            feed(&mut w, 12_800, 25_600, 300);
            w.push(&Packet::new(20_000, Packed::Record(false)));
            // What was already written past the end is left out by the interface.
            feed(&mut w, 25_600, 25_728, 300);
            assert_eq!(w.ended(), Some(20_000));
            let r = &w.reels()[0];
            assert!(r.done && r.missing == 0 && r.path.ends_with(format!("1-Audio-L 0001.{}", kind.extension())));
            assert_eq!((r.clock, r.late), (10_300, 300));
            assert!(r.frames >= 10_000);
            let d = crate::decode::decode(&r.path).unwrap();
            assert_eq!((d.frames as i64, d.channels.len(), d.rate), (r.frames, 2, 48_000));
            for i in [0usize, 1, 699, 9_999] {
                let want = ((10_300 + i) % 1_000) as f32 / 1_000.0;
                assert!((d.channels[0][i] - want).abs() < 1.0 / 32_000.0, "{bits:?} {i}");
            }
            assert!(r.peaks.levels[LIVE_LEVEL].iter().all(|b| b[0] <= -0.5 && b[1] > 0.4 && b[2] > 0.3));
            std::fs::remove_dir_all(&w.setup.dir).unwrap();
        }
    }

    #[test]
    fn holes_keep_their_place_and_a_track_armed_again_gets_another_file() {
        let mut w = Writer { setup: setup("holes", Bits::Float32), ..Writer::new(48_000) };
        w.push(&Packet::new(0, Packed::Record(true)));
        feed(&mut w, 0, 1_280, 0);
        feed(&mut w, 1_536, 2_560, 0);
        feed(&mut w, 96_000, 97_280, 0);
        w.push(&Packet::new(97_280, Packed::Record(false)));
        w.push(&Packet::new(97_280, Packed::Tick));
        let r = w.reels();
        assert_eq!(
            r.iter().map(|r| (r.clock, r.frames, r.missing)).collect::<Vec<_>>(),
            [(0, 2_560, 256), (96_000, 1_280, 0)]
        );
        let d = crate::decode::decode(&r[0].path).unwrap();
        assert_eq!((d.channels[1][1_279], d.channels[1][1_300], d.channels[1][1_536]), (-0.5, 0.0, -0.5));
        std::fs::remove_dir_all(&w.setup.dir).unwrap();
    }

    #[test]
    fn a_disk_that_refuses_is_told_once() {
        let mut w = Writer::new(48_000);
        // No system makes a folder inside a file.
        w.setup.dir = std::env::current_exe().unwrap().join("nova");
        w.push(&Packet::new(0, Packed::Record(true)));
        feed(&mut w, 0, 12_800, 0);
        assert!(w.take_error().is_some() && w.take_error().is_none() && w.reels().is_empty());
    }

    /// Writes for ever; run by the next test, which kills it.
    #[test]
    #[ignore = "run by the next one"]
    fn endless_take() {
        let Ok(dir) = std::env::var("NOVA_TAPE_DIR") else { return };
        let (mut tx, rx) = rtrb::RingBuffer::new(4_096);
        let _tape = Tape::start(rx, 48_000, Setup { dir: dir.into(), ..Default::default() });
        let _ = tx.push(Packet::new(0, Packed::Record(true)));
        let start = std::time::Instant::now();
        for c in (0..).step_by(128) {
            let _ = tx.push(sound(c, 0));
            // At the pace of a device.
            let at = Duration::from_secs_f64((c + 128) as f64 / 48_000.0);
            std::thread::sleep(at.saturating_sub(start.elapsed()));
        }
    }

    #[test]
    fn a_killed_take_loses_less_than_a_second() {
        let dir = setup("killed", Bits::Int24).dir;
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "tape::tests::endless_take"])
            .env("NOVA_TAPE_DIR", &dir)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let path = dir.join("Audio 0001.wav");
        while !path.exists() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let start = std::time::Instant::now();
        std::thread::sleep(Duration::from_millis(2_600));
        // SIGKILL: nothing in the process gets to run.
        child.kill().unwrap();
        let recorded = start.elapsed().as_secs_f64();
        child.wait().unwrap();
        let d = crate::decode::decode(&path).unwrap();
        let kept = d.frames as f64 / 48_000.0;
        assert!(recorded - kept < 1.0, "{recorded} s recorded, {kept} s kept");
        assert_eq!(d.channels[1][1_000], -0.5);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
