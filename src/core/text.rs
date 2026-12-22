use crate::core::models::{Book, BookMeta, Part, Section};

/// Returns true if a word ends a sentence (e.g., `word.`, `word!"`, `word?)`).
pub fn is_sentence_end(word: &str) -> bool {
    let mut chars = word.chars().rev();
    let Some(last) = chars.next() else {
        return false;
    };

    if matches!(last, '"' | '”' | '’' | ')' | ']') {
        matches!(chars.next(), Some('.' | '!' | '?'))
    } else {
        matches!(last, '.' | '!' | '?')
    }
}

/// Returns true if a word ends a major clause (`;` or `:`, optionally followed by quote/bracket).
pub fn is_major_clause_end(word: &str) -> bool {
    let mut chars = word.chars().rev();
    let Some(last) = chars.next() else {
        return false;
    };

    if matches!(last, '"' | '”' | '’' | ')' | ']') {
        matches!(chars.next(), Some(';' | ':'))
    } else {
        matches!(last, ';' | ':')
    }
}

/// Returns true if a word ends a minor clause (`,`, `—`, or `–`, optionally followed by quote/bracket).
pub fn is_minor_clause_end(word: &str) -> bool {
    let mut chars = word.chars().rev();
    let Some(last) = chars.next() else {
        return false;
    };

    if matches!(last, '"' | '”' | '’' | ')' | ']') {
        matches!(chars.next(), Some(',' | '—' | '–'))
    } else {
        matches!(last, ',' | '—' | '–')
    }
}

/// Splits words joined by em-dashes (`—`) or en-dashes (`–`) so each side flashes separately.
/// Example: `"well—maybe"` -> `["well—", "maybe"]`.
pub fn split_dashes(token: &str) -> Vec<String> {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() < 3 {
        return vec![token.to_string()];
    }

    let mut out = Vec::new();
    let mut current = String::new();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        let is_dash = ch == '—' || ch == '–';

        if is_dash && !current.is_empty() {
            // Consume a contiguous run of dashes.
            while i < chars.len() && (chars[i] == '—' || chars[i] == '–') {
                current.push(chars[i]);
                i += 1;
            }
            // Only split if there is another non-whitespace character after the dash run.
            if i < chars.len() {
                out.push(std::mem::take(&mut current));
            }
            continue;
        }

        current.push(ch);
        i += 1;
    }

    if !current.is_empty() {
        out.push(current);
    }

    if out.is_empty() {
        vec![token.to_string()]
    } else {
        out
    }
}

/// Computes the starting word index of every sentence in `words`.
pub fn build_sentences(words: &[String]) -> Vec<usize> {
    let mut sent = vec![0];
    for i in 1..words.len() {
        if is_sentence_end(&words[i - 1]) {
            sent.push(i);
        }
    }
    sent
}

/// Ensures long plain texts still have navigable paragraph breaks.
pub fn fix_paragraphs(words: &[String], sentences: &[usize], paragraphs: &mut Vec<usize>) {
    if paragraphs.len() >= words.len() / 600 {
        return;
    }
    paragraphs.clear();
    paragraphs.push(0);
    let mut last = 0;
    for &s in sentences {
        if s.saturating_sub(last) >= 90 {
            paragraphs.push(s);
            last = s;
        }
    }
}

/// Parses imported `Part`s (from PDF/EPUB/TXT) into a structured `Book`.
pub fn parse_parts(
    id: String,
    name: String,
    parts: &[Part],
    pdf_pages: usize,
    added: f64,
) -> Book {
    let mut words: Vec<String> = Vec::new();
    let mut sections: Vec<Section> = Vec::new();
    let mut paragraphs: Vec<usize> = Vec::new();
    let mut headings: Vec<usize> = Vec::new();

    for part in parts {
        let mut first = true;
        for chunk in split_blank_lines(&part.text) {
            let is_heading = chunk.starts_with('\u{0001}');
            let cleaned = chunk.replace('\u{0001}', "");

            let mut chunk_words = Vec::new();
            for raw_word in cleaned.split_whitespace() {
                chunk_words.extend(split_dashes(raw_word));
            }
            if chunk_words.is_empty() {
                continue;
            }

            if first {
                sections.push(Section {
                    i: words.len(),
                    label: part.label.clone(),
                    pg: part.pg,
                });
            }

            let starts_lowercase = chunk_words[0]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase());
            let is_continued_pdf_line = first && part.pg.unwrap_or(0) > 1 && starts_lowercase;
            if !is_continued_pdf_line {
                paragraphs.push(words.len());
            }

            if is_heading {
                headings.push(words.len());
            }

            first = false;
            words.extend(chunk_words);
        }
    }

    let sentences = build_sentences(&words);
    fix_paragraphs(&words, &sentences, &mut paragraphs);

    Book {
        id,
        name,
        words,
        sentences,
        sections,
        paragraphs,
        headings,
        pdf_pages,
        added,
    }
}

/// Splits text on one or more blank lines (`\n\s*\n`), matching the original JS parser.
fn split_blank_lines(text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut block_start = 0;
    let mut saw_newline = false;
    let mut i = 0;
    let bytes = text.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if !saw_newline {
                // Record potential separator start.
                let sep_start = i;
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() && bytes[j] != b'\n' {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'\n' {
                    // Consume any trailing whitespace/newlines in the blank line gap.
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    blocks.push(&text[block_start..sep_start]);
                    block_start = j;
                    i = j;
                    saw_newline = false;
                    continue;
                }
                saw_newline = true;
            }
        } else if !bytes[i].is_ascii_whitespace() {
            saw_newline = false;
        }
        i += 1;
    }

    if block_start < text.len() {
        blocks.push(&text[block_start..]);
    }
    blocks
}

/// Migrates a v1 book (saved before em/en-dash splitting) to v2 and returns the remapped position.
pub fn migrate_v1_book(mut meta: BookMeta, raw_text: &str, saved_pos: usize) -> (Book, usize) {
    let old_words: Vec<&str> = raw_text.split(' ').collect();
    let mut map = Vec::with_capacity(old_words.len() + 1);
    let mut new_words = Vec::with_capacity(old_words.len());

    for word in &old_words {
        map.push(new_words.len());
        new_words.extend(split_dashes(word));
    }
    map.push(new_words.len());

    let remap = |index: usize| map[index.min(old_words.len())];

    let sections: Vec<Section> = meta
        .secs
        .drain(..)
        .map(|mut s| {
            s.i = remap(s.i);
            s
        })
        .collect();
    let mut paragraphs: Vec<usize> = meta.paras.iter().map(|&i| remap(i)).collect();
    let headings: Vec<usize> = meta.heads.iter().map(|&i| remap(i)).collect();
    let new_pos = remap(saved_pos);

    let sentences = build_sentences(&new_words);
    fix_paragraphs(&new_words, &sentences, &mut paragraphs);

    let book = Book {
        id: meta.id,
        name: meta.name,
        words: new_words,
        sentences,
        sections,
        paragraphs,
        headings,
        pdf_pages: meta.pdf_pages,
        added: meta.added,
    };

    (book, new_pos)
}

/// Strips non-letter/number characters (preserving apostrophes and hyphens) and lowercases.
pub fn normalize_word(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '\'' | '’' | '-'))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Strips non-letter/number characters (preserving apostrophes and hyphens), keeping case.
pub fn clean_word(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '\'' | '’' | '-'))
        .collect()
}
