use crate::core::models::{Book, WORDS_PER_PAGE};

/// Binary search returning the index of the greatest element in `sorted` that is `<= target`.
pub fn upper_bound_index(sorted: &[usize], target: usize) -> usize {
    if sorted.is_empty() {
        return 0;
    }
    let mut lo = 0usize;
    let mut hi = sorted.len() - 1;
    while lo < hi {
        let mid = (lo + hi + 1) >> 1;
        if sorted[mid] <= target {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

pub fn total_pages(book: &Book) -> usize {
    if book.pdf_pages > 0 {
        book.pdf_pages
    } else {
        (book.words.len() as f64 / WORDS_PER_PAGE as f64)
            .ceil()
            .max(1.0) as usize
    }
}

pub fn page_of(book: &Book, word_idx: usize) -> usize {
    if book.pdf_pages == 0 {
        return (word_idx / WORDS_PER_PAGE) + 1;
    }
    if book.sections.is_empty() {
        return 1;
    }
    let mut lo = 0usize;
    let mut hi = book.sections.len() - 1;
    while lo < hi {
        let mid = (lo + hi + 1) >> 1;
        if book.sections[mid].i <= word_idx {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    book.sections[lo].pg.unwrap_or(1)
}

pub fn page_start(book: &Book, page: usize) -> usize {
    if book.words.is_empty() {
        return 0;
    }
    let last = book.words.len() - 1;
    if book.pdf_pages == 0 {
        return page.saturating_sub(1).saturating_mul(WORDS_PER_PAGE).min(last);
    }
    for sec in &book.sections {
        if sec.pg.unwrap_or(0) >= page {
            return sec.i;
        }
    }
    last
}

pub fn sentence_index(book: &Book, word_idx: usize) -> usize {
    upper_bound_index(&book.sentences, word_idx)
}

pub fn prev_sentence(book: &Book, word_idx: usize) -> usize {
    if book.sentences.is_empty() {
        return 0;
    }
    let s = sentence_index(book, word_idx);
    if word_idx.saturating_sub(book.sentences[s]) > 2 {
        book.sentences[s]
    } else {
        book.sentences[s.saturating_sub(1)]
    }
}

pub fn next_sentence(book: &Book, word_idx: usize) -> usize {
    if book.sentences.is_empty() {
        return 0;
    }
    let s = sentence_index(book, word_idx);
    book.sentences[(s + 1).min(book.sentences.len() - 1)]
}

pub fn prev_paragraph(book: &Book, word_idx: usize) -> usize {
    if book.paragraphs.is_empty() {
        return word_idx;
    }
    let p = upper_bound_index(&book.paragraphs, word_idx);
    if word_idx.saturating_sub(book.paragraphs[p]) > 2 {
        book.paragraphs[p]
    } else {
        book.paragraphs[p.saturating_sub(1)]
    }
}

/// Formats estimated remaining reading time in minutes (matching the original UI strings).
pub fn format_eta(remaining_words: usize, wpm: u32) -> String {
    let minutes = remaining_words as f64 / wpm.max(1) as f64;
    if minutes < 1.0 {
        "<1 min left".to_string()
    } else {
        format!("{} min left", minutes.round() as u32)
    }
}

/// Formats remaining time for library shelf cards (shows hours for >= 60 min).
pub fn format_shelf_eta(remaining_words: usize, wpm: u32) -> String {
    let minutes = (remaining_words as f64 / wpm.max(1) as f64).round() as i64;
    if minutes < 1 {
        "<1 min left".to_string()
    } else if minutes >= 60 {
        format!("{:.1} h left", minutes as f64 / 60.0)
    } else {
        format!("{minutes} min left")
    }
}
