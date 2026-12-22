//! Warp markers found from the sound (`docs/spec/04-audio-warp.md` §4 and §5): what an imported
//! file gets, and what "Warp From Here" writes. Slow: not for the audio thread.

use nova_core::arrangement::Asset;
use nova_core::project::TickRange;
use nova_core::time::Ticks;
use nova_core::warp::{MAX_CLIP_BPM, MIN_CLIP_BPM, Warp, WarpMap, WarpMarker, WarpMode};
use nova_dsp::analysis::{Analysis, LONG};
use nova_dsp::beats::{self, Accents, Bars};

/// "Loop/Warp Short Samples".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ShortSamples {
    UnwarpedOneShot,
    WarpedOneShot,
    WarpedLoop,
    #[default]
    Auto,
}

impl ShortSamples {
    pub const ALL: [ShortSamples; 4] =
        [ShortSamples::Auto, ShortSamples::UnwarpedOneShot, ShortSamples::WarpedOneShot, ShortSamples::WarpedLoop];
}

/// Settings for new files.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Import {
    pub short: ShortSamples,
    /// "Auto-Warp Long Samples".
    pub long: bool,
    pub mode: WarpMode,
}

impl Default for Import {
    fn default() -> Self {
        Import { short: ShortSamples::Auto, long: true, mode: WarpMode::Beats }
    }
}

/// Tempo and quarter notes in a bar, where the file goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Song {
    pub bpm: f64,
    pub bar: f64,
}

/// A file and what was found in it.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    pub asset: &'a Asset,
    pub sounds: &'a Analysis,
}

impl File<'_> {
    fn seconds(&self) -> f64 {
        self.asset.frames as f64 / f64::from(self.asset.rate)
    }

    fn accents(&self) -> Accents {
        Accents::new(&self.sounds.rises, self.asset.rate)
    }

    fn whole(&self, bpm: f64) -> WarpMap {
        WarpMap::constant(self.asset.frames, self.asset.rate, bpm)
    }

    /// The warp of a new clip that plays this file; `None` leaves it unwarped.
    pub fn import(&self, song: Song, how: &Import) -> Option<Warp> {
        if self.asset.frames < 2 || self.asset.rate == 0 {
            return None;
        }
        if self.seconds() > LONG {
            return if how.long { self.long(song, how.mode) } else { None };
        }
        let found = beats::loop_bars(&self.accents(), self.seconds(), song.bar, song.bpm);
        let starts =
            || self.sounds.transients.iter().map(|t| *t as f64 / f64::from(self.asset.rate)).collect::<Vec<_>>();
        let looped = match how.short {
            ShortSamples::UnwarpedOneShot => return None,
            ShortSamples::WarpedOneShot => false,
            ShortSamples::WarpedLoop => true,
            ShortSamples::Auto => {
                if !found.is_some_and(|(_, bpm)| beats::is_loop(&starts(), bpm)) {
                    return None;
                }
                true
            }
        };
        let map = match found {
            // Whole bars, to the tick.
            Some((bars, _)) => WarpMap::new(vec![
                WarpMarker { frame: 0, at: Ticks::ZERO },
                WarpMarker { frame: self.asset.frames, at: quarters(f64::from(bars) * song.bar) },
            ])?,
            None => self.whole(song.bpm),
        };
        let brace = TickRange { start: Ticks::ZERO, len: map.time_floor(self.asset.frames as f64) };
        Some(Warp { brace, looped, ..Warp::new(map, how.mode, Ticks::ZERO) })
    }

    fn long(&self, song: Song, mode: WarpMode) -> Option<Warp> {
        let a = self.accents();
        let bpm = Some(self.sounds.tempo).filter(|t| *t > 0.0)?;
        let count = (song.bar.round() as usize).max(1);
        let follow = |from: f64, first| beats::bars(&a, &self.sounds.transients, count, from, bpm, first);
        let mut bars = follow(0.0, false)?;
        let bar = bars.at[1] - bars.at[0];
        let mut start = Ticks::ZERO;
        if bars.lead > 0 {
            if bars.at[0] >= bar {
                // Something plays before the first bar: the one before is kept.
                start = quarters(-(count as f64));
            } else {
                // A file cut in the middle of a bar: its first beat is one.
                let first = bars.at[0] - bar * bars.lead as f64 / count as f64;
                bars = follow(first.max(0.0), true)?;
            }
        }
        Some(Warp::new(markers(&[], Ticks::ZERO, &bars, count, None)?, mode, start))
    }

    /// "Warp From Here": new markers from the frame `from`, which keeps its time. What is on
    /// its left stays.
    pub fn from_here(&self, map: &WarpMap, from: f64, song: Song, how: From) -> Option<WarpMap> {
        let at = map.time_at(from);
        let kept: Vec<WarpMarker> = map.markers().iter().copied().filter(|m| (m.frame as f64) < from - 1.0).collect();
        let straight = |bpm: f64| {
            let bpm = bpm.clamp(MIN_CLIP_BPM, MAX_CLIP_BPM);
            let second = from + f64::from(self.asset.rate) * 240.0 / bpm;
            let pair = [(from, at), (second, at + Ticks::quarters(4))];
            let new = pair.map(|(f, at)| WarpMarker { frame: f.round() as i64, at });
            WarpMap::new(kept.iter().copied().chain(new).collect())
        };
        if how == From::SongTempo {
            return straight(song.bpm);
        }
        let a = self.accents();
        let hop = self.sounds.rises.hop.max(1) as f64;
        let bpm = match how {
            From::NearSong => song.bpm,
            _ => beats::tempo(&a, from / hop, f64::MAX)?,
        };
        let count = (song.bar.round() as usize).max(1);
        let bars = beats::bars(&a, &self.sounds.transients, count, from, bpm, true)?;
        match how {
            From::Straight => {
                let n = (bars.at.len() - 1) as f64 * count as f64;
                let average = n * 60.0 * f64::from(self.asset.rate) / (bars.at[bars.at.len() - 1] - bars.at[0]);
                straight(bars.steady.unwrap_or(average))
            }
            _ => markers(&kept, at, &bars, count, Some(from)),
        }
    }
}

/// Where "Warp From Here" takes its tempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    /// The sound.
    Sound,
    /// The sound, near the song's tempo.
    NearSong,
    /// The sound, one tempo for all of it.
    Straight,
    /// The song.
    SongTempo,
}

fn quarters(q: f64) -> Ticks {
    Ticks((q * nova_core::time::PPQ as f64).round() as i64)
}

/// One marker on the first beat of each bar.
fn markers(kept: &[WarpMarker], at: Ticks, bars: &Bars, count: usize, first: Option<f64>) -> Option<WarpMap> {
    let new = bars.at.iter().enumerate().map(|(i, f)| WarpMarker {
        frame: first.filter(|_| i == 0).unwrap_or(*f).round() as i64,
        at: at + Ticks::quarters((i * count) as i64),
    });
    WarpMap::new(kept.iter().copied().chain(new).collect())
}
