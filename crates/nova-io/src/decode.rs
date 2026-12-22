//! Reading and writing audio files, sample-rate conversion and the analysis cache.

use std::fs::File;
use std::path::{Path, PathBuf};

use nova_dsp::analysis::Analysis;
use nova_engine::audio_data::{AudioData, Peaks};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// File extensions Nova imports (`docs/spec/04-audio-warp.md` §1).
pub const EXTENSIONS: [&str; 10] = ["wav", "wave", "aif", "aiff", "flac", "mp3", "m4a", "aac", "ogg", "oga"];

pub fn is_audio_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Header information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub rate: u32,
    pub channels: u16,
    pub frames: i64,
}

fn open(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads the header; decodes the whole file only when the container does not give its length.
pub fn probe(path: &Path) -> Result<Info, String> {
    let format = open(path)?;
    let track = format.default_track(TrackType::Audio).ok_or("no audio track")?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("no audio parameters")?;
    let rate = params.sample_rate.ok_or("unknown sample rate")?;
    let channels = params.channels.as_ref().map_or(0, |c| c.count()) as u16;
    match track.num_frames {
        Some(n) if channels > 0 => Ok(Info { rate, channels, frames: n as i64 }),
        _ => {
            let d = decode(path)?;
            Ok(Info { rate: d.rate, channels: d.channels.len() as u16, frames: d.frames as i64 })
        }
    }
}

/// Decodes a whole file to planar `f32`.
pub fn decode(path: &Path) -> Result<AudioData, String> {
    let mut format = open(path)?;
    let track = format.default_track(TrackType::Audio).ok_or("no audio track")?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("no audio parameters")?.clone();
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| e.to_string())?;
    let mut rate = params.sample_rate.unwrap_or(0);
    let mut planar: Vec<Vec<f32>> = Vec::new();
    let mut inter: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id != id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(e.to_string()),
        };
        rate = buf.spec().rate();
        let ch = buf.spec().channels().count().max(1);
        if planar.is_empty() {
            planar = vec![Vec::new(); ch];
        }
        inter.resize(buf.samples_interleaved(), 0.0);
        buf.copy_to_slice_interleaved(&mut inter);
        for frame in inter.chunks_exact(ch) {
            for (c, &v) in frame.iter().enumerate().take(planar.len()) {
                planar[c].push(v);
            }
        }
    }
    if planar.is_empty() || rate == 0 {
        return Err(format!("{}: no audio decoded", path.display()));
    }
    let frames = planar[0].len();
    Ok(AudioData { rate, frames, channels: planar })
}

/// Converts to `rate` with a band-limited resampler. The length becomes
/// `round(frames × rate / source rate)`.
pub fn resample(data: &AudioData, rate: u32) -> Result<AudioData, String> {
    use rubato::Resampler;
    if data.rate == rate || data.frames == 0 {
        return Ok(AudioData { rate, ..data.clone() });
    }
    let ch = data.channels.len();
    let mut r = rubato::Fft::<f32>::new(data.rate as usize, rate as usize, 1024, ch, rubato::FixedSync::Input)
        .map_err(|e| e.to_string())?;
    let input = audioadapter_buffers::direct::SequentialSliceOfVecs::new(&data.channels, ch, data.frames)
        .map_err(|e| e.to_string())?;
    let needed = r.process_all_needed_output_len(data.frames);
    let mut out = vec![vec![0.0f32; needed]; ch];
    let mut output = audioadapter_buffers::direct::SequentialSliceOfVecs::new_mut(&mut out, ch, needed)
        .map_err(|e| e.to_string())?;
    let (_, produced) = r.process_all_into_buffer(&input, &mut output, data.frames, None).map_err(|e| e.to_string())?;
    let target = ((data.frames as u64 * rate as u64 + data.rate as u64 / 2) / data.rate as u64) as usize;
    for c in &mut out {
        c.truncate(produced);
        c.resize(target, 0.0);
    }
    Ok(AudioData { rate, frames: target, channels: out })
}

/// A name that every system takes for a file.
pub fn file_name(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect()
}

/// A WAV file that is not there yet, named after `stem` and a number.
pub fn unused(dir: &Path, stem: &str) -> PathBuf {
    let clean = file_name(stem);
    let mut all = (1u64..).map(|n| dir.join(format!("{clean} {n}.wav")));
    all.find(|p| !p.exists()).unwrap_or_else(|| dir.join(clean))
}

/// Writes 32-bit float WAV.
pub fn write_wav(path: &Path, data: &AudioData) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let spec = hound::WavSpec {
        channels: data.channels.len() as u16,
        sample_rate: data.rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for i in 0..data.frames {
        for c in &data.channels {
            w.write_sample(c[i]).map_err(|e| e.to_string())?;
        }
    }
    w.finalize().map_err(|e| e.to_string())
}

/// What Nova keeps for the user: recordings of projects that were never saved.
pub fn data_dir() -> PathBuf {
    directories::ProjectDirs::from("org", "Nova", "Nova")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join("nova-data"))
}

/// Nova's cache directory.
pub fn cache_dir() -> PathBuf {
    directories::ProjectDirs::from("org", "Nova", "Nova")
        .map(|d| d.cache_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join("nova-cache"))
}

/// FNV-1a: stable across builds, unlike `DefaultHasher`.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Analysis file for `path`, keyed by path, size and modification time.
pub fn analysis_path(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let key = format!("{}|{}|{}", path.display(), meta.len(), mtime);
    Some(cache_dir().join("analysis").join(format!("{:016x}.peaks", fnv(key.as_bytes()))))
}

/// What is in the cache for a file, or computed and stored.
fn cached<T>(at: Option<PathBuf>, read: impl Fn(&[u8]) -> Option<T>, make: impl Fn() -> (T, Vec<u8>)) -> T {
    if let Some(found) = at.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| read(&b)) {
        return found;
    }
    let (made, bytes) = make();
    if let Some(p) = at {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(Path::new(".")));
        // Written aside then renamed: another reader never sees half a file.
        let tmp = p.with_extension(format!("{}-{:?}.tmp", std::process::id(), std::thread::current().id()));
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, p);
        }
    }
    made
}

/// The file's peaks, from the cache when it is current.
pub fn peaks(path: &Path, data: &AudioData) -> Peaks {
    let read = |b: &[u8]| Peaks::from_bytes(b).filter(|p| p.frames == data.frames);
    cached(analysis_path(path), read, || {
        let p = Peaks::build(data);
        let bytes = p.to_bytes();
        (p, bytes)
    })
}

/// The file's transients, pitch and tempo, from the cache when it is current.
pub fn analysis(path: &Path, data: &AudioData) -> Analysis {
    cached(analysis_path(path).map(|p| p.with_extension("sounds")), Analysis::from_bytes, || {
        let a = Analysis::build(&data.channels, data.rate);
        let bytes = a.to_bytes();
        (a, bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, frames: usize) -> AudioData {
        let f = |i: usize| (std::f32::consts::TAU * 1000.0 * i as f32 / rate as f32).sin() * 0.5;
        AudioData { rate, frames, channels: vec![(0..frames).map(f).collect(), (0..frames).map(f).collect()] }
    }

    #[test]
    fn wav_round_trip_is_exact() {
        let dir = std::env::temp_dir().join(format!("nova-decode-{}", std::process::id()));
        let path = dir.join("t.wav");
        let d = tone(44_100, 10_000);
        write_wav(&path, &d).unwrap();
        assert_eq!(probe(&path).unwrap(), Info { rate: 44_100, channels: 2, frames: 10_000 });
        assert_eq!(decode(&path).unwrap(), d);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn resampling_keeps_length_and_level() {
        let d = tone(44_100, 44_100);
        let r = resample(&d, 48_000).unwrap();
        assert_eq!(r.frames, 48_000);
        // A 1 kHz tone keeps its amplitude in the steady part.
        let peak = r.channels[0][10_000..40_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.01, "{peak}");
    }
}
