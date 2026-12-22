//! Writing audio files for others: WAV, AIFF and FLAC, dither, loudness.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use nova_engine::audio_data::AudioData;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Wav,
    Aiff,
    Flac,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Wav, Format::Aiff, Format::Flac];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Wav => "wav",
            Format::Aiff => "aif",
            Format::Flac => "flac",
        }
    }
}

/// 32 bits are floating point, except in FLAC, which only has integers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Depth {
    B16,
    #[default]
    B24,
    B32,
}

impl Depth {
    pub const ALL: [Depth; 3] = [Depth::B16, Depth::B24, Depth::B32];

    pub fn bits(self) -> u16 {
        match self {
            Depth::B16 => 16,
            Depth::B24 => 24,
            Depth::B32 => 32,
        }
    }
}

/// Noise that keeps rounding from following the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Dither {
    None,
    Rectangular,
    #[default]
    Triangular,
}

impl Dither {
    pub const ALL: [Dither; 3] = [Dither::None, Dither::Rectangular, Dither::Triangular];
}

/// The same noise each time: exporting twice gives the same file.
struct Noise(u64);

impl Noise {
    /// From −0.5 to 0.5.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    }

    fn of(&mut self, d: Dither) -> f64 {
        match d {
            Dither::None => 0.0,
            Dither::Rectangular => self.next(),
            Dither::Triangular => self.next() + self.next(),
        }
    }
}

/// Writes a file. What goes over full scale is cut, except in floating point. `go` is asked
/// from time to time whether to go on; a file that is not complete is an error.
pub fn write(
    path: &Path,
    data: &AudioData,
    format: Format,
    depth: Depth,
    dither: Dither,
    go: &dyn Fn() -> bool,
) -> Result<(), String> {
    let bits = depth.bits();
    let float = depth == Depth::B32 && format != Format::Flac;
    let scale = (1i64 << (bits - 1)) as f64;
    let dither = if depth == Depth::B32 { Dither::None } else { dither };
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    let mut whole = |v: f32| ((v as f64 * scale + noise.of(dither)).round()).clamp(-scale, scale - 1.0) as i32;
    let ch = data.channels.len();
    let e = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let stop = |i: usize| i.is_multiple_of(65_536) && !go();
    let cancelled = || "cancelled".to_owned();
    match format {
        Format::Wav => {
            let spec = hound::WavSpec {
                channels: ch as u16,
                sample_rate: data.rate,
                bits_per_sample: bits,
                sample_format: if float { hound::SampleFormat::Float } else { hound::SampleFormat::Int },
            };
            let mut w = hound::WavWriter::create(path, spec).map_err(|x| e(&x))?;
            for i in 0..data.frames {
                if stop(i) {
                    return Err(cancelled());
                }
                for c in &data.channels {
                    if float { w.write_sample(c[i]) } else { w.write_sample(whole(c[i])) }.map_err(|x| e(&x))?;
                }
            }
            w.finalize().map_err(|x| e(&x))
        }
        Format::Aiff => {
            let mut w = BufWriter::new(File::create(path).map_err(|x| e(&x))?);
            let head = aiff_header(data, bits, float).ok_or_else(|| e(&"too long for AIFF"))?;
            w.write_all(&head).map_err(|x| e(&x))?;
            for i in 0..data.frames {
                if stop(i) {
                    return Err(cancelled());
                }
                for c in &data.channels {
                    let done = match depth {
                        _ if float => w.write_all(&c[i].to_be_bytes()),
                        Depth::B16 => w.write_all(&(whole(c[i]) as i16).to_be_bytes()),
                        _ => w.write_all(&whole(c[i]).to_be_bytes()[1..]),
                    };
                    done.map_err(|x| e(&x))?;
                }
            }
            if (data.frames * ch * (bits / 8) as usize) % 2 == 1 {
                w.write_all(&[0]).map_err(|x| e(&x))?;
            }
            w.flush().map_err(|x| e(&x))
        }
        Format::Flac => {
            use flac_codec::encode::{FlacSampleWriter, Options};
            let total = (data.frames * ch) as u64;
            let out = BufWriter::new(File::create(path).map_err(|x| e(&x))?);
            let known = Some(total).filter(|t| *t > 0);
            let mut w = FlacSampleWriter::new(out, Options::default(), data.rate, bits.into(), ch as u8, known)
                .map_err(|x| e(&x))?;
            let mut block = Vec::with_capacity(4_096 * ch);
            for start in (0..data.frames).step_by(4_096) {
                if !go() {
                    return Err(cancelled());
                }
                block.clear();
                for i in start..(start + 4_096).min(data.frames) {
                    block.extend(data.channels.iter().map(|c| whole(c[i])));
                }
                w.write(&block).map_err(|x| e(&x))?;
            }
            w.finalize().map_err(|x| e(&x))
        }
    }
}

/// Everything before the samples. `None`: more than the format can count.
fn aiff_header(data: &AudioData, bits: u16, float: bool) -> Option<Vec<u8>> {
    let ch = data.channels.len();
    let bytes = data.frames.checked_mul(ch * (bits / 8) as usize)?;
    let mut comm = Vec::new();
    comm.extend((ch as u16).to_be_bytes());
    comm.extend(u32::try_from(data.frames).ok()?.to_be_bytes());
    comm.extend(bits.to_be_bytes());
    // The rate is an 80-bit floating point number.
    let up = data.rate.leading_zeros();
    comm.extend((16_383 + 31 - up as u16).to_be_bytes());
    comm.extend((u64::from(data.rate << up) << 32).to_be_bytes());
    if float {
        // The name is a string: its length, then an even number of bytes in all.
        comm.extend(b"fl32");
        comm.extend(b"\x0c32-bit float\0");
    }
    let mut out = Vec::new();
    let mut body = Vec::new();
    body.extend(if float { b"AIFC" } else { b"AIFF" });
    if float {
        body.extend(b"FVER\0\0\0\x04\xa2\x80\x51\x40");
    }
    body.extend(b"COMM");
    body.extend((comm.len() as u32).to_be_bytes());
    body.extend(&comm);
    body.extend(b"SSND");
    body.extend(u32::try_from(bytes + 8).ok()?.to_be_bytes());
    body.extend([0; 8]);
    out.extend(b"FORM");
    out.extend(u32::try_from(body.len() + bytes + bytes % 2).ok()?.to_be_bytes());
    out.extend(body);
    Some(out)
}

/// Integrated loudness (ITU-R BS.1770, EBU R 128) in LUFS, and the highest true peak in dBTP.
/// Minus infinity for silence.
pub fn loudness(data: &AudioData) -> Result<(f64, f64), String> {
    use ebur128::{EbuR128, Mode};
    let ch = data.channels.len() as u32;
    let mut m = EbuR128::new(ch, data.rate, Mode::I | Mode::TRUE_PEAK).map_err(|e| e.to_string())?;
    if ch == 1 {
        // A mono file is heard on both sides.
        m.set_channel(0, ebur128::Channel::DualMono).map_err(|e| e.to_string())?;
    }
    for start in (0..data.frames).step_by(data.rate as usize) {
        let end = (start + data.rate as usize).min(data.frames);
        let part: Vec<&[f32]> = data.channels.iter().map(|c| &c[start..end]).collect();
        m.add_frames_planar_f32(&part).map_err(|e| e.to_string())?;
    }
    let peak = (0..ch).filter_map(|c| m.true_peak(c).ok()).fold(0.0, f64::max);
    Ok((m.loudness_global().map_err(|e| e.to_string())?, 20.0 * peak.log10()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, seconds: f64, gain: f32) -> AudioData {
        let frames = (rate as f64 * seconds) as usize;
        let f = |i: usize| (std::f32::consts::TAU * 997.0 * i as f32 / rate as f32).sin() * gain;
        let l: Vec<f32> = (0..frames).map(f).collect();
        AudioData { rate, frames, channels: vec![l.clone(), l.iter().map(|v| -v * 0.5).collect()] }
    }

    #[test]
    fn every_format_reads_back_within_half_a_step() {
        let dir = std::env::temp_dir().join(format!("nova-encode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for rate in [44_100, 96_000] {
            let d = tone(rate, 0.21, 0.9);
            for format in Format::ALL {
                for depth in Depth::ALL {
                    let path = dir.join(format!("{rate}-{}.{}", depth.bits(), format.extension()));
                    write(&path, &d, format, depth, Dither::None, &|| true).unwrap();
                    let back = crate::decode::decode(&path).unwrap_or_else(|e| panic!("{format:?} {depth:?}: {e}"));
                    assert_eq!((back.rate, back.frames, back.channels.len()), (rate, d.frames, 2), "{format:?}");
                    let far = (0..2).flat_map(|c| back.channels[c].iter().zip(&d.channels[c]));
                    let far = far.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                    let step = if depth == Depth::B32 { 6e-8 } else { 0.5001 / (1u32 << (depth.bits() - 1)) as f32 };
                    assert!(far <= step + 6e-8, "{format:?} {depth:?}: {far}");
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dither_keeps_a_tone_smaller_than_a_step() {
        let dir = std::env::temp_dir().join(format!("nova-dither-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = tone(48_000, 2.0, 0.4 / 32_768.0);
        let level = |dither| {
            let path = dir.join("t.wav");
            write(&path, &d, Format::Wav, Depth::B16, dither, &|| true).unwrap();
            let back = crate::decode::decode(&path).unwrap();
            // How much of the tone is left.
            let pairs = back.channels[0].iter().zip(&d.channels[0]);
            let own: f64 = d.channels[0].iter().map(|v| (*v as f64).powi(2)).sum();
            pairs.map(|(a, b)| *a as f64 * *b as f64).sum::<f64>() / own
        };
        assert_eq!(level(Dither::None), 0.0);
        assert!((level(Dither::Triangular) - 1.0).abs() < 0.05);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loudness_matches_the_reference_tone() {
        // EBU Tech 3341, case 1: a stereo 1 kHz tone at −23 dBFS reads −23 LUFS.
        let mut d = tone(48_000, 20.0, 10f32.powf(-23.0 / 20.0));
        d.channels[1] = d.channels[0].clone();
        let (lufs, peak) = loudness(&d).unwrap();
        assert!((lufs + 23.0).abs() < 0.1, "{lufs}");
        assert!((peak + 23.0).abs() < 0.2, "{peak}");
        d.channels.pop();
        assert!((loudness(&d).unwrap().0 + 23.0).abs() < 0.1);
        d.channels[0].fill(0.0);
        assert_eq!(loudness(&d).unwrap().0, f64::NEG_INFINITY);
    }
}
