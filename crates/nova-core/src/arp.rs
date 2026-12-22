//! The patterns of the arpeggiator, in the order of [`crate::native::notes::STYLES`].

/// The styles, by what they do with the notes from the lowest.
pub mod style {
    pub const PLAYED: usize = 13;
    pub const CHORD: usize = 14;
    pub const RANDOM: usize = 15;
}

/// Steps of a pattern of `n` notes.
pub fn style_len(style: usize, n: usize) -> usize {
    match style {
        2 | 3 | 8 => (2 * n).saturating_sub(2).max(1),
        4 | 5 => 2 * n,
        9 | 11 => (2 * n).saturating_sub(2).max(1),
        10 | 12 => (4 * n).saturating_sub(8).max(2 * n.min(2)).max(1),
        style::CHORD => 1,
        _ => n,
    }
}

/// From the outside to the middle: the lowest, the highest, the second...
fn converge(n: usize, i: usize) -> usize {
    if i.is_multiple_of(2) { i / 2 } else { n - 1 - i / 2 }
}

/// Up then down, the ends once.
fn there_and_back(n: usize, i: usize) -> usize {
    if i < n { i } else { 2 * n - 2 - i }
}

/// Which note, from the lowest, is at step `i`.
pub fn style_place(style: usize, n: usize, i: usize) -> usize {
    if n < 2 {
        return 0;
    }
    match style {
        1 => n - 1 - i,
        2 => there_and_back(n, i),
        3 => n - 1 - there_and_back(n, i),
        4 => {
            if i < n {
                i
            } else {
                2 * n - 1 - i
            }
        }
        5 => {
            if i < n {
                n - 1 - i
            } else {
                i - n
            }
        }
        6 => converge(n, i),
        7 => converge(n, n - 1 - i),
        8 => converge(n, there_and_back(n, i)),
        // The highest between the others, or the lowest.
        9 | 10 if i % 2 == 1 => n - 1,
        11 | 12 if i.is_multiple_of(2) => 0,
        9 => i / 2,
        11 => 1 + i / 2,
        10 => {
            if n < 3 {
                0
            } else {
                there_and_back(n - 1, i / 2)
            }
        }
        12 => 1 + if n < 3 { 0 } else { there_and_back(n - 1, i / 2) },
        _ => i,
    }
}
