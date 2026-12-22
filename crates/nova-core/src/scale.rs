//! Scales (`docs/spec/05-midi.md`, « Gammes »).

use serde::{Deserialize, Serialize};

/// Names and semitones from the root. Saved by index: new ones go at the end.
pub const SCALES: [(&str, &[u8]); 35] = [
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("Whole Tone", &[0, 2, 4, 6, 8, 10]),
    ("Half-Whole Diminished", &[0, 1, 3, 4, 6, 7, 9, 10]),
    ("Whole-Half Diminished", &[0, 2, 3, 5, 6, 8, 9, 11]),
    ("Minor Blues", &[0, 3, 5, 6, 7, 10]),
    ("Minor Pentatonic", &[0, 3, 5, 7, 10]),
    ("Major Pentatonic", &[0, 2, 4, 7, 9]),
    ("Harmonic Minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Harmonic Major", &[0, 2, 4, 5, 7, 8, 11]),
    ("Dorian #4", &[0, 2, 3, 6, 7, 9, 10]),
    ("Phrygian Dominant", &[0, 1, 4, 5, 7, 8, 10]),
    ("Melodic Minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("Lydian Augmented", &[0, 2, 4, 6, 8, 9, 11]),
    ("Lydian Dominant", &[0, 2, 4, 6, 7, 9, 10]),
    ("Super Locrian", &[0, 1, 3, 4, 6, 8, 10]),
    ("Eight-Tone Spanish", &[0, 1, 3, 4, 5, 6, 8, 10]),
    ("Bhairav", &[0, 1, 4, 5, 7, 8, 11]),
    ("Hungarian Minor", &[0, 2, 3, 6, 7, 8, 11]),
    ("Hirajoshi", &[0, 2, 3, 7, 8]),
    ("In-Sen", &[0, 1, 5, 7, 10]),
    ("Iwato", &[0, 1, 5, 6, 10]),
    ("Kumoi", &[0, 2, 3, 7, 9]),
    ("Pelog Selisir", &[0, 1, 3, 7, 8]),
    ("Pelog Tembung", &[0, 1, 5, 7, 8]),
    ("Messiaen 3", &[0, 2, 3, 4, 6, 7, 8, 10, 11]),
    ("Messiaen 4", &[0, 1, 2, 5, 6, 7, 8, 11]),
    ("Messiaen 5", &[0, 1, 5, 6, 7, 11]),
    ("Messiaen 6", &[0, 2, 4, 5, 6, 8, 10, 11]),
    ("Messiaen 7", &[0, 1, 2, 3, 5, 6, 7, 8, 9, 11]),
];

/// A root and a scale, used or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Scale {
    pub on: bool,
    /// 0 is C.
    pub root: u8,
    /// Index in [`SCALES`].
    pub kind: u8,
}

impl Scale {
    pub fn name(&self) -> &'static str {
        SCALES[self.kind as usize % SCALES.len()].0
    }

    fn degrees(&self) -> &'static [u8] {
        SCALES[self.kind as usize % SCALES.len()].1
    }

    /// Semitones above the root, whatever the octave.
    fn above_root(&self, key: i32) -> i32 {
        (key - self.root as i32).rem_euclid(12)
    }

    pub fn contains(&self, key: u8) -> bool {
        self.degrees().contains(&(self.above_root(key as i32) as u8))
    }

    pub fn is_root(&self, key: u8) -> bool {
        self.above_root(key as i32) == 0
    }

    /// The nearest key of the scale; the lower one when two are as near.
    pub fn nearest(&self, key: u8) -> u8 {
        (0..12)
            .flat_map(|d| [key.checked_sub(d), key.checked_add(d)])
            .flatten()
            .find(|k| *k < 128 && self.contains(*k))
            .unwrap_or(key)
    }

    /// `key` moved by `n` degrees. A key off the scale keeps its distance from the degree
    /// below it.
    pub fn moved(&self, key: u8, n: i32) -> i32 {
        let d = self.degrees();
        let above = self.above_root(key as i32);
        let i = d.iter().rposition(|x| *x as i32 <= above).unwrap_or(0);
        let off = above - d[i] as i32;
        let to = i as i32 + n;
        let len = d.len() as i32;
        key as i32 - above + 12 * to.div_euclid(len) + d[to.rem_euclid(len) as usize] as i32 + off
    }

    /// How many degrees there are from `a` to `b`.
    pub fn degrees_between(&self, a: u8, b: u8) -> i32 {
        let place = |k: u8| {
            let above = self.above_root(k as i32);
            let i = self.degrees().iter().rposition(|x| *x as i32 <= above).unwrap_or(0) as i32;
            (k as i32 - above - self.root as i32).div_euclid(12) * self.degrees().len() as i32 + i
        };
        place(b) - place(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degrees_of_c_major_and_a_minor() {
        let c = Scale { on: true, root: 0, kind: 0 };
        assert_eq!([60, 64, 71].map(|k| c.moved(k, 1)), [62, 65, 72]);
        assert_eq!([60, 64, 71].map(|k| c.moved(k, -7)), [48, 52, 59]);
        // C sharp stays a semitone above its degree.
        assert_eq!(c.moved(61, 1), 63);
        assert_eq!((c.nearest(61), c.nearest(66), c.nearest(64)), (60, 65, 64));
        let a = Scale { on: true, root: 9, kind: 1 };
        assert!(a.contains(60) && !a.contains(61) && a.is_root(57));
        assert_eq!(a.moved(57, 2), 60);
        for (x, y) in [(57, 60), (60, 57), (48, 72), (71, 72)] {
            assert_eq!(a.moved(x, a.degrees_between(x, y)), y as i32);
        }
    }

    #[test]
    fn every_scale_starts_on_its_root_and_rises() {
        for (name, d) in SCALES {
            assert!(d[0] == 0 && d.windows(2).all(|w| w[0] < w[1]) && d[d.len() - 1] < 12, "{name}");
        }
    }
}
