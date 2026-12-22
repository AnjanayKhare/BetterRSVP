use crate::core::models::WordSlice;

/// Returns the 0-based character index of the Optimal Recognition Point (ORP).
pub fn orp_index(char_len: usize) -> usize {
    match char_len {
        0..=1 => 0,
        2..=5 => 1,
        6..=9 => 2,
        10..=13 => 3,
        _ => 4,
    }
}

/// Splits a word into `(left, pivot, right)` slices safely on UTF-8 char boundaries.
pub fn split_word(word: &str) -> WordSlice<'_> {
    let char_count = word.chars().count();
    if char_count == 0 {
        return WordSlice {
            left: "",
            pivot: "",
            right: "",
        };
    }

    let target = orp_index(char_count);
    let mut iter = word.char_indices();

    let (pivot_start, pivot_ch) = iter.nth(target).unwrap_or((0, '\0'));
    let pivot_end = pivot_start + pivot_ch.len_utf8();

    WordSlice {
        left: &word[..pivot_start],
        pivot: &word[pivot_start..pivot_end],
        right: &word[pivot_end..],
    }
}
