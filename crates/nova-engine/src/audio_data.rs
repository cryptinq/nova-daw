//! Decoded audio held in memory, and its peak pyramid for drawing.

/// Planar `f32` audio.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudioData {
    pub rate: u32,
    pub frames: usize,
    /// One vector per channel, each `frames` long.
    pub channels: Vec<Vec<f32>>,
}

impl AudioData {
    pub fn channel(&self, c: usize) -> &[f32] {
        let n = self.channels.len();
        if n == 0 { &[] } else { &self.channels[c.min(n - 1)] }
    }
}

/// Frames summarised by one entry of the finest pyramid level.
pub const PEAK_BASE: usize = 16;
/// Level `l` summarises `PEAK_BASE << l` frames per entry.
pub const PEAK_LEVELS: usize = 12;

/// Peak pyramid of a file: per level, one `[min, max, rms, 0]` per block, channels mixed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Peaks {
    pub frames: usize,
    pub levels: Vec<Vec<[f32; 4]>>,
}

impl Peaks {
    pub fn build(data: &AudioData) -> Peaks {
        let n = data.channels.len().max(1);
        let base: Vec<[f32; 4]> = (0..data.frames.div_ceil(PEAK_BASE))
            .map(|b| {
                let (s, e) = (b * PEAK_BASE, ((b + 1) * PEAK_BASE).min(data.frames));
                let (mut lo, mut hi, mut sq) = (f32::MAX, f32::MIN, 0.0f32);
                for ch in &data.channels {
                    for &v in &ch[s..e] {
                        lo = lo.min(v);
                        hi = hi.max(v);
                        sq += v * v;
                    }
                }
                [lo, hi, (sq / ((e - s) * n) as f32).sqrt(), 0.0]
            })
            .collect();
        let mut levels = vec![base];
        Peaks::extend(&mut levels);
        Peaks { frames: data.frames, levels }
    }

    /// Adds the levels that are missing, each from the one before.
    pub fn extend(levels: &mut Vec<Vec<[f32; 4]>>) {
        while levels.len() < PEAK_LEVELS {
            let prev = &levels[levels.len() - 1];
            let next = prev
                .chunks(2)
                .map(|c| {
                    let lo = c.iter().map(|x| x[0]).fold(f32::MAX, f32::min);
                    let hi = c.iter().map(|x| x[1]).fold(f32::MIN, f32::max);
                    let rms = (c.iter().map(|x| x[2] * x[2]).sum::<f32>() / c.len() as f32).sqrt();
                    [lo, hi, rms, 0.0]
                })
                .collect();
            levels.push(next);
        }
    }

    /// Serialized form for the analysis cache: little-endian frames, then every level.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.frames as u64).to_le_bytes());
        for l in &self.levels {
            out.extend_from_slice(&(l.len() as u64).to_le_bytes());
            for e in l {
                for v in e {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        out
    }

    pub fn from_bytes(b: &[u8]) -> Option<Peaks> {
        let frames = u64::from_le_bytes(b.get(0..8)?.try_into().ok()?) as usize;
        let mut levels = Vec::with_capacity(PEAK_LEVELS);
        let mut p = 8;
        for _ in 0..PEAK_LEVELS {
            let n = u64::from_le_bytes(b.get(p..p + 8)?.try_into().ok()?) as usize;
            p += 8;
            let bytes = b.get(p..p + n * 16)?;
            p += n * 16;
            let lv = bytes
                .as_chunks::<16>()
                .0
                .iter()
                .map(|e| {
                    let f = |i: usize| f32::from_le_bytes([e[i], e[i + 1], e[i + 2], e[i + 3]]);
                    [f(0), f(4), f(8), f(12)]
                })
                .collect();
            levels.push(lv);
        }
        (p == b.len()).then_some(Peaks { frames, levels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_round_trip_and_cover_the_file() {
        let data = AudioData {
            rate: 48_000,
            frames: 1000,
            channels: vec![(0..1000).map(|i| (i as f32 / 50.0).sin()).collect()],
        };
        let p = Peaks::build(&data);
        assert_eq!(p.levels.len(), PEAK_LEVELS);
        assert_eq!(p.levels[0].len(), 63);
        assert!(p.levels[0].iter().all(|e| e[0] >= -1.0 && e[1] <= 1.0));
        assert_eq!(Peaks::from_bytes(&p.to_bytes()), Some(p));
    }
}
